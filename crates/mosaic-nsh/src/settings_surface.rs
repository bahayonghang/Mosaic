//! Embedded NSH Settings surface (`#3` AC2, AC3, AC4).
//!
//! Consumes exclusively `crate::ui::*` narrow wrapper primitives (zero direct `nsh_base` imports,
//! zero raw colour literals) and communicates with the GPUI Kit Host Shell over `on_host_event`
//! (`"settings_state"`) and `host_post` (`"settings_action"`).

use mosaic_core::material::{BackdropPreference, supported_backdrops};
use mosaic_core::settings::{
    AppSettings, DEFAULT_EXPORT_SUFFIX, ExportSuffixError, default_backdrop_for_os,
    format_export_filename_preview, validate_and_normalize_export_suffix,
};
use mosaic_core::theme::{SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, ThemeMode};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiTextRole, setting_card_remaining_label_width,
    settings_rail_width, should_collapse_settings_rail, should_wrap_setting_card, ui_action_button,
    ui_button, ui_danger_text, ui_divider, ui_nav_rail, ui_nav_rail_item, ui_option_button,
    ui_scroll_canvas, ui_section_header, ui_selectable_text, ui_setting_card, ui_switch, ui_text,
    ui_text_input,
};

/// Host-to-NSH event carrying the authoritative settings snapshot.
pub const SETTINGS_STATE_EVENT: &str = "settings_state";

/// NSH-to-host channel delivering user settings mutations and close requests.
pub const SETTINGS_ACTION_CHANNEL: &str = "settings_action";

/// Settings navigation rail section filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsCategory {
    #[default]
    All,
    Export,
    Appearance,
}

/// Snapshot pushed by the GPUI Host Shell into [`SettingsSurface`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsSurfaceState {
    pub export_suffix: String,
    pub theme: ThemeMode,
    pub backdrop: BackdropPreference,
    pub reduce_transparency: bool,
    pub windows_build: Option<u32>,
    #[serde(default)]
    pub material_override_note: Option<String>,
}

impl Default for SettingsSurfaceState {
    fn default() -> Self {
        Self {
            export_suffix: DEFAULT_EXPORT_SUFFIX.to_owned(),
            theme: ThemeMode::System,
            backdrop: default_backdrop_for_os(None),
            reduce_transparency: false,
            windows_build: None,
            material_override_note: None,
        }
    }
}

impl SettingsSurfaceState {
    /// Builds a surface snapshot from persisted [`AppSettings`] and host OS build metadata.
    pub fn from_settings(
        settings: &AppSettings,
        windows_build: Option<u32>,
        material_override_note: Option<String>,
    ) -> Self {
        Self {
            export_suffix: settings.export_suffix.clone(),
            theme: settings.theme,
            backdrop: settings.backdrop,
            reduce_transparency: settings.reduce_transparency,
            windows_build,
            material_override_note,
        }
    }

    /// Returns only the Windows Material Tiers honestly supported on this OS build (`#3` AC4).
    pub fn available_backdrops(&self) -> &'static [BackdropPreference] {
        supported_backdrops(self.windows_build)
    }
}

/// Actions posted by [`SettingsSurface`] back to the GPUI Host Shell via `host_post`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingsSurfaceAction {
    SaveExportSuffix { export_suffix: String },
    SetTheme { theme: ThemeMode },
    SetBackdrop { backdrop: BackdropPreference },
    SetReduceTransparency { enabled: bool },
    Close,
}

/// Pure controller state managing draft suffix editing, shared core validation, non-persisting
/// reset-to-default, discard-on-close, and immediate theme/material updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsDraftState {
    committed: SettingsSurfaceState,
    draft_suffix: String,
}

impl SettingsDraftState {
    pub fn from_surface_state(state: SettingsSurfaceState) -> Self {
        let draft_suffix = state.export_suffix.clone();
        Self {
            committed: state,
            draft_suffix,
        }
    }

    /// Synchronizes a new host snapshot, resetting the draft suffix to match committed settings.
    pub fn apply_host_state(&mut self, state: SettingsSurfaceState) {
        self.draft_suffix = state.export_suffix.clone();
        self.committed = state;
    }

    pub fn committed(&self) -> &SettingsSurfaceState {
        &self.committed
    }

    pub fn draft_suffix(&self) -> &str {
        &self.draft_suffix
    }

    pub fn set_draft_suffix(&mut self, raw: String) {
        self.draft_suffix = raw;
    }

    /// Live filename preview (`证书.jpg → 证书<suffix>.jpg`) computed via core formatter.
    pub fn preview_filename(&self) -> String {
        format_export_filename_preview("证书", "jpg", &self.draft_suffix)
    }

    /// Live validation status computed via the single shared core Rust validator.
    pub fn validation_error(&self) -> Option<ExportSuffixError> {
        validate_and_normalize_export_suffix(&self.draft_suffix).err()
    }

    /// Returns `true` only when the current draft passes shared core validation.
    pub fn can_save(&self) -> bool {
        self.validation_error().is_none()
    }

    /// Restores the draft field to `"_打码版"` WITHOUT persisting (`#3` AC3).
    pub fn reset_suffix_to_default(&mut self) {
        self.draft_suffix = DEFAULT_EXPORT_SUFFIX.to_owned();
    }

    /// Validates, trims, commits, and returns `SaveExportSuffix`; returns `None` on error,
    /// blocking both Save button presses and `Enter` submission.
    pub fn try_save_suffix(&mut self) -> Option<SettingsSurfaceAction> {
        let normalized = validate_and_normalize_export_suffix(&self.draft_suffix).ok()?;
        self.committed.export_suffix = normalized.clone();
        self.draft_suffix = normalized.clone();
        Some(SettingsSurfaceAction::SaveExportSuffix {
            export_suffix: normalized,
        })
    }

    /// Discards any unsaved draft suffix edits and emits `Close` (for Close button or `Escape`).
    pub fn discard_and_close(&mut self) -> SettingsSurfaceAction {
        self.draft_suffix = self.committed.export_suffix.clone();
        SettingsSurfaceAction::Close
    }

    /// Updates theme polarity immediately without restart.
    pub fn select_theme(&mut self, theme: ThemeMode) -> SettingsSurfaceAction {
        self.committed.theme = theme;
        SettingsSurfaceAction::SetTheme { theme }
    }

    /// Updates Material Tier immediately only when honestly supported by the host Windows build.
    pub fn select_backdrop(
        &mut self,
        backdrop: BackdropPreference,
    ) -> Option<SettingsSurfaceAction> {
        if !self.committed.available_backdrops().contains(&backdrop) {
            return None;
        }
        self.committed.backdrop = backdrop;
        Some(SettingsSurfaceAction::SetBackdrop { backdrop })
    }

    /// Updates in-app Reduce Transparency immediately without restart.
    pub fn set_reduce_transparency(&mut self, enabled: bool) -> SettingsSurfaceAction {
        self.committed.reduce_transparency = enabled;
        SettingsSurfaceAction::SetReduceTransparency { enabled }
    }
}

fn post_settings_action(action: &SettingsSurfaceAction) {
    if let Ok(payload) = serde_json::to_value(action) {
        host_post(SETTINGS_ACTION_CHANNEL, payload);
    }
}

const fn theme_mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "跟随系统",
        ThemeMode::Light => "浅色",
        ThemeMode::Dark => "深色",
        ThemeMode::Black => "OLED 纯黑",
    }
}

const fn backdrop_label(pref: BackdropPreference) -> &'static str {
    match pref {
        BackdropPreference::Mica => "Mica",
        BackdropPreference::MicaAlt => "Mica Alt",
        BackdropPreference::Acrylic => "Acrylic",
        BackdropPreference::Solid => "纯色",
    }
}

const fn backdrop_key(pref: BackdropPreference) -> &'static str {
    match pref {
        BackdropPreference::Mica => "mica",
        BackdropPreference::MicaAlt => "mica_alt",
        BackdropPreference::Acrylic => "acrylic",
        BackdropPreference::Solid => "solid",
    }
}

/// Estimates usable inner card width inside the scrolling detail column (`<= 980px`) so setting
/// cards wrap trailing controls onto their own row whenever remaining label width `< 120px`.
fn detail_card_content_width(viewport_width: f32) -> f32 {
    let rail = settings_rail_width(viewport_width);
    let column = (viewport_width - rail).min(980.0);
    // Subtract outer horizontal padding (`2 * SPACE_XL`) and inner card horizontal padding (`2 * SPACE_LG`).
    (column - (SPACE_XL * 2.0) - (SPACE_LG * 2.0)).max(0.0)
}

/// Pure-Rust Embedded NSH Settings surface rendered inside Mosaic's Host Shell.
#[component]
pub fn SettingsSurface() -> impl IntoElement {
    let draft = signal(SettingsDraftState::from_surface_state(
        SettingsSurfaceState::default(),
    ));
    let category = signal(SettingsCategory::All);

    on_host_event(SETTINGS_STATE_EVENT, move |payload| {
        if let Ok(incoming) = serde_json::from_value::<SettingsSurfaceState>(payload.clone()) {
            draft.update(|state| state.apply_host_state(incoming));
        }
    });

    let close_and_discard = move || {
        let mut action = SettingsSurfaceAction::Close;
        draft.update(|state| {
            action = state.discard_and_close();
        });
        post_settings_action(&action);
    };

    on_key("escape", move |_| close_and_discard());

    let rail_collapsed = move || should_collapse_settings_rail(window().width.0);
    let rail_width = move || px(settings_rail_width(window().width.0));

    let wrap_export_card = move || {
        let content_w = detail_card_content_width(window().width.0);
        should_wrap_setting_card(setting_card_remaining_label_width(
            content_w, 320.0, SPACE_LG,
        ))
    };
    let wrap_picker_card = move || {
        let content_w = detail_card_content_width(window().width.0);
        should_wrap_setting_card(setting_card_remaining_label_width(
            content_w, 300.0, SPACE_LG,
        ))
    };
    let wrap_switch_card = move || {
        let content_w = detail_card_content_width(window().width.0);
        should_wrap_setting_card(setting_card_remaining_label_width(
            content_w, 48.0, SPACE_LG,
        ))
    };

    let save_suffix = move || {
        let mut emitted = None;
        draft.update(|state| {
            emitted = state.try_save_suffix();
        });
        if let Some(action) = emitted {
            post_settings_action(&action);
        }
    };

    let build_export_section = move || {
        let export_control = view()
            .flex_col()
            .gap(px(SPACE_SM))
            .w(px(320.0))
            .max_w_full()
            .child(
                ui_text_input(
                    move || draft.get().draft_suffix().to_owned(),
                    DEFAULT_EXPORT_SUFFIX.to_owned(),
                    move || draft.get().validation_error().is_some(),
                    move |text: &str| {
                        let next = text.to_owned();
                        draft.update(|state| state.set_draft_suffix(next));
                    },
                    move |_submitted: &str| save_suffix(),
                )
                .w_full()
                .label(SharedString::from("导出文件名后缀"))
                .on_key_press(move |key: &str| {
                    if key == "Escape" {
                        close_and_discard();
                    }
                }),
            )
            .child(ui_selectable_text(
                move || SharedString::from(draft.get().preview_filename()),
                UiTextRole::Meta,
            ))
            .child(when(
                move || draft.get().validation_error().is_some(),
                move || {
                    ui_danger_text(move || {
                        draft
                            .get()
                            .validation_error()
                            .map(|err| SharedString::from(err.message_zh()))
                            .unwrap_or_default()
                    })
                },
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(SPACE_SM))
                    .child(ui_button(
                        "恢复默认",
                        UiButtonVariant::Secondary,
                        UiButtonSize::Sm,
                        move || {
                            draft.update(SettingsDraftState::reset_suffix_to_default);
                        },
                    ))
                    .child(ui_action_button(
                        "保存",
                        UiButtonVariant::Primary,
                        UiButtonSize::Sm,
                        move || !draft.get().can_save(),
                        save_suffix,
                    )),
            );

        view()
            .w_full()
            .flex_col()
            .gap(px(SPACE_MD))
            .child(ui_section_header("导出设置"))
            .child(ui_setting_card(
                "导出文件名后缀",
                Some(SharedString::from(
                    "导出时，新文件名在原文件名后加上后缀，绝不覆盖原文件。",
                )),
                wrap_export_card,
                export_control,
            ))
    };

    let build_appearance_section = move || {
        let mut theme_row = view().flex_row().flex_wrap().gap(px(SPACE_SM));
        for mode in [
            ThemeMode::System,
            ThemeMode::Light,
            ThemeMode::Dark,
            ThemeMode::Black,
        ] {
            theme_row = theme_row.child(ui_option_button(
                theme_mode_label(mode),
                move || draft.get().committed().theme == mode,
                move || {
                    let mut action = SettingsSurfaceAction::SetTheme { theme: mode };
                    draft.update(|state| {
                        action = state.select_theme(mode);
                    });
                    post_settings_action(&action);
                },
            ));
        }

        let backdrop_control = view()
            .flex_col()
            .gap(px(SPACE_SM))
            .child(view().flex_row().flex_wrap().gap(px(SPACE_SM)).child(each(
                move || draft.get().committed().available_backdrops().to_vec(),
                |pref| backdrop_key(*pref),
                move |pref_sig, _| {
                    let pref = pref_sig.get_untracked();
                    ui_option_button(
                        backdrop_label(pref),
                        move || draft.get().committed().backdrop == pref,
                        move || {
                            let mut emitted = None;
                            draft.update(|state| {
                                emitted = state.select_backdrop(pref);
                            });
                            if let Some(action) = emitted {
                                post_settings_action(&action);
                            }
                        },
                    )
                },
            )))
            .child(when(
                move || draft.get().committed().material_override_note.is_some(),
                move || {
                    ui_text(
                        move || {
                            draft
                                .get()
                                .committed()
                                .material_override_note
                                .clone()
                                .map(SharedString::from)
                                .unwrap_or_default()
                        },
                        UiTextRole::Meta,
                    )
                },
            ));

        let reduce_transparency_control = ui_switch(
            "减弱透明效果",
            move || draft.get().committed().reduce_transparency,
            false,
            move |enabled: &bool| {
                let enabled = *enabled;
                let mut action = SettingsSurfaceAction::SetReduceTransparency { enabled };
                draft.update(|state| {
                    action = state.set_reduce_transparency(enabled);
                });
                post_settings_action(&action);
            },
        );

        view()
            .w_full()
            .flex_col()
            .gap(px(SPACE_MD))
            .child(ui_section_header("外观与材质"))
            .child(ui_setting_card(
                "外观模式",
                Some(SharedString::from(
                    "选择浅色、深色、OLED 纯黑或自动跟随 Windows 系统外观，立即生效。",
                )),
                wrap_picker_card,
                theme_row,
            ))
            .child(ui_setting_card(
                "窗口材质",
                Some(SharedString::from(
                    "仅展示当前 Windows 版本原生支持的材质选项，切换立即生效。",
                )),
                wrap_picker_card,
                backdrop_control,
            ))
            .child(ui_setting_card(
                "减弱透明效果",
                Some(SharedString::from(
                    "强制所有窗口表面使用不透明纯色背景并关闭透明材质。",
                )),
                wrap_switch_card,
                reduce_transparency_control,
            ))
    };

    let rail = ui_nav_rail(rail_width)
        .child(ui_nav_rail_item(
            "全部设置",
            "≡",
            move || category.get() == SettingsCategory::All,
            rail_collapsed,
            move || category.set(SettingsCategory::All),
        ))
        .child(ui_nav_rail_item(
            "导出设置",
            "↓",
            move || category.get() == SettingsCategory::Export,
            rail_collapsed,
            move || category.set(SettingsCategory::Export),
        ))
        .child(ui_nav_rail_item(
            "外观与材质",
            "◐",
            move || category.get() == SettingsCategory::Appearance,
            rail_collapsed,
            move || category.set(SettingsCategory::Appearance),
        ));

    let show_export = move || {
        matches!(
            category.get(),
            SettingsCategory::All | SettingsCategory::Export
        )
    };
    let show_appearance = move || {
        matches!(
            category.get(),
            SettingsCategory::All | SettingsCategory::Appearance
        )
    };

    let detail = ui_scroll_canvas().child(
        view()
            .w_full()
            .max_w(px(980.0))
            .flex_col()
            .gap(px(SPACE_LG))
            .p(px(SPACE_XL))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(ui_text("设置", UiTextRole::Display))
                    .child(ui_button(
                        "关闭",
                        UiButtonVariant::Secondary,
                        UiButtonSize::Md,
                        close_and_discard,
                    )),
            )
            .child(ui_divider())
            .child(when(show_export, build_export_section))
            .child(when(show_appearance, build_appearance_section)),
    );

    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_row()
        .child(rail)
        .child(detail)
}

#[cfg(test)]
mod tests {
    use mosaic_core::material::{BackdropPreference, WIN11_MICA_MIN_BUILD};
    use mosaic_core::settings::{AppSettings, DEFAULT_EXPORT_SUFFIX, ExportSuffixError};
    use mosaic_core::theme::ThemeMode;

    use super::{SettingsDraftState, SettingsSurfaceAction, SettingsSurfaceState};

    fn win11_state() -> SettingsSurfaceState {
        let settings = AppSettings::default_for_os(Some(WIN11_MICA_MIN_BUILD));
        SettingsSurfaceState::from_settings(&settings, Some(WIN11_MICA_MIN_BUILD), None)
    }

    #[test]
    fn live_preview_updates_and_valid_save_trims_and_commits() {
        let mut ctrl = SettingsDraftState::from_surface_state(win11_state());
        assert_eq!(ctrl.preview_filename(), "证书.jpg → 证书_打码版.jpg");
        assert!(ctrl.can_save());

        ctrl.set_draft_suffix("  _已脱敏  ".to_owned());
        assert_eq!(ctrl.preview_filename(), "证书.jpg → 证书_已脱敏.jpg");
        assert_eq!(ctrl.validation_error(), None);
        assert!(ctrl.can_save());

        let action = ctrl.try_save_suffix();
        assert_eq!(
            action,
            Some(SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: "_已脱敏".to_owned()
            })
        );
        assert_eq!(ctrl.committed().export_suffix, "_已脱敏");
        assert_eq!(ctrl.draft_suffix(), "_已脱敏");
    }

    #[test]
    fn invalid_suffix_surfaces_error_and_blocks_save_and_enter() {
        let mut ctrl = SettingsDraftState::from_surface_state(win11_state());
        ctrl.set_draft_suffix("bad/suffix".to_owned());

        assert_eq!(
            ctrl.validation_error(),
            Some(ExportSuffixError::ForbiddenChar('/'))
        );
        assert!(!ctrl.can_save());
        assert_eq!(ctrl.try_save_suffix(), None);
        // Committed value stays intact
        assert_eq!(ctrl.committed().export_suffix, DEFAULT_EXPORT_SUFFIX);

        // Control char U+007F also blocks Save/Enter
        ctrl.set_draft_suffix("_ok\u{007F}".to_owned());
        assert_eq!(
            ctrl.validation_error(),
            Some(ExportSuffixError::ControlChar('\u{007F}'))
        );
        assert!(!ctrl.can_save());
        assert_eq!(ctrl.try_save_suffix(), None);
    }

    #[test]
    fn reset_default_is_non_persisting_and_close_discards_unsaved_edits() {
        let mut initial = win11_state();
        initial.export_suffix = "_custom".to_owned();
        let mut ctrl = SettingsDraftState::from_surface_state(initial);

        // Reset Default populates "_打码版" in draft ONLY — does NOT mutate committed value
        ctrl.reset_suffix_to_default();
        assert_eq!(ctrl.draft_suffix(), DEFAULT_EXPORT_SUFFIX);
        assert_eq!(ctrl.committed().export_suffix, "_custom");
        assert_eq!(ctrl.preview_filename(), "证书.jpg → 证书_打码版.jpg");

        // Closing / Escape discards unsaved draft back to committed value
        let action = ctrl.discard_and_close();
        assert_eq!(action, SettingsSurfaceAction::Close);
        assert_eq!(ctrl.draft_suffix(), "_custom");
        assert_eq!(ctrl.committed().export_suffix, "_custom");

        // Reset Default followed by explicit Save persists "_打码版"
        ctrl.reset_suffix_to_default();
        assert_eq!(
            ctrl.try_save_suffix(),
            Some(SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: DEFAULT_EXPORT_SUFFIX.to_owned()
            })
        );
        assert_eq!(ctrl.committed().export_suffix, DEFAULT_EXPORT_SUFFIX);

        // Closing after typing an invalid suffix clears the validation error and restores committed value
        ctrl.set_draft_suffix("bad:name".to_owned());
        assert!(!ctrl.can_save());
        assert_eq!(ctrl.discard_and_close(), SettingsSurfaceAction::Close);
        assert!(ctrl.can_save());
        assert_eq!(ctrl.draft_suffix(), DEFAULT_EXPORT_SUFFIX);
    }

    #[test]
    fn backdrop_picker_hides_win11_options_on_win10_and_blocks_unsupported_selection() {
        let win10_settings = AppSettings::default_for_os(Some(19045));
        let win10 = SettingsSurfaceState::from_settings(&win10_settings, Some(19045), None);
        assert_eq!(win10.available_backdrops(), &[BackdropPreference::Solid]);

        let mut ctrl = SettingsDraftState::from_surface_state(win10);
        assert_eq!(ctrl.select_backdrop(BackdropPreference::Mica), None);
        assert_eq!(ctrl.select_backdrop(BackdropPreference::MicaAlt), None);
        assert_eq!(ctrl.select_backdrop(BackdropPreference::Acrylic), None);
        assert_eq!(
            ctrl.select_backdrop(BackdropPreference::Solid),
            Some(SettingsSurfaceAction::SetBackdrop {
                backdrop: BackdropPreference::Solid
            })
        );

        let win11 = win11_state();
        assert_eq!(
            win11.available_backdrops(),
            &[
                BackdropPreference::Mica,
                BackdropPreference::MicaAlt,
                BackdropPreference::Acrylic,
                BackdropPreference::Solid,
            ]
        );
    }

    #[test]
    fn theme_and_reduce_transparency_emit_immediate_host_actions_and_round_trip_json() {
        let mut ctrl = SettingsDraftState::from_surface_state(win11_state());

        let theme_action = ctrl.select_theme(ThemeMode::Black);
        assert_eq!(
            theme_action,
            SettingsSurfaceAction::SetTheme {
                theme: ThemeMode::Black
            }
        );
        assert_eq!(ctrl.committed().theme, ThemeMode::Black);

        let rt_action = ctrl.set_reduce_transparency(true);
        assert_eq!(
            rt_action,
            SettingsSurfaceAction::SetReduceTransparency { enabled: true }
        );
        assert!(ctrl.committed().reduce_transparency);

        for action in [
            theme_action,
            rt_action,
            SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: "_ok".to_owned(),
            },
            SettingsSurfaceAction::SetBackdrop {
                backdrop: BackdropPreference::Acrylic,
            },
            SettingsSurfaceAction::Close,
        ] {
            let encoded = serde_json::to_value(&action).expect("serialize action");
            let decoded: SettingsSurfaceAction =
                serde_json::from_value(encoded).expect("deserialize action");
            assert_eq!(decoded, action);
        }
    }
}
