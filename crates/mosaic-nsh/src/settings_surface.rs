//! In-window Settings, including appearance, export naming and About.
//!
//! Consumes exclusively `crate::ui::*` narrow wrapper primitives (zero direct `nsh_base` imports,
//! zero raw colour literals) and communicates with the GPUI Kit Host Shell over `on_host_event`
//! (`"settings_state"`) and `host_post` (`"settings_action"`).

use mosaic_core::material::{BackdropPreference, supported_backdrops};
use mosaic_core::settings::{
    AppSettings, DEFAULT_EXPORT_SUFFIX, ExportSuffixError, format_export_filename_preview,
    validate_and_normalize_export_suffix,
};
use mosaic_core::theme::{SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS, ThemeMode};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiRailIcon, UiTextRole, settings_rail_width,
    should_collapse_settings_rail, ui_action_button, ui_button, ui_card, ui_divider,
    ui_external_link, ui_nav_rail, ui_nav_rail_item, ui_nav_tabs, ui_option_button,
    ui_option_group, ui_pixel_mark_lg, ui_scroll_canvas, ui_selectable_text, ui_setting_card,
    ui_settings_back, ui_settings_error, ui_switch, ui_text, ui_text_input,
};

/// Host-to-NSH event carrying the authoritative settings snapshot.
pub const SETTINGS_STATE_EVENT: &str = "settings_state";

/// NSH-to-host channel delivering user settings mutations and close requests.
pub const SETTINGS_ACTION_CHANNEL: &str = "settings_action";

/// The host opens this constant, never a URL supplied in an action.
pub const MOSAIC_REPOSITORY_URL: &str = "https://github.com/bahayonghang/Mosaic";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsCategory {
    Appearance,
    Export,
    About,
}

impl SettingsCategory {
    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::Export => "导出",
            Self::About => "关于",
        }
    }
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
    pub effective_material: String,
    pub font_diagnostics: String,
    pub write_failed: bool,
    pub suffix_write_failed: bool,
    pub session_id: u64,
}

impl Default for SettingsSurfaceState {
    fn default() -> Self {
        Self::from_settings(&AppSettings::default_for_os(None), None, None)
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
            effective_material: "尚未检测".to_owned(),
            font_diagnostics: "尚未检测".to_owned(),
            write_failed: false,
            suffix_write_failed: false,
            session_id: 0,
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
    Retry,
    OpenRepository,
    Close,
}

/// Pure controller state managing draft suffix editing, shared core validation, non-persisting
/// reset-to-default, discard-on-close, and immediate theme/material updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsDraftState {
    committed: SettingsSurfaceState,
    draft_suffix: String,
    save_requested: bool,
}

impl SettingsDraftState {
    pub fn from_surface_state(state: SettingsSurfaceState) -> Self {
        let draft_suffix = state.export_suffix.clone();
        Self {
            committed: state,
            draft_suffix,
            save_requested: false,
        }
    }

    /// Only the host can confirm a save. A refresh must not discard newer typing.
    pub fn apply_host_state(&mut self, state: SettingsSurfaceState) {
        if self.committed.session_id != state.session_id
            || self.draft_suffix == self.committed.export_suffix
            || (self.save_requested
                && !state.suffix_write_failed
                && self.draft_suffix.trim() == state.export_suffix)
        {
            self.draft_suffix.clone_from(&state.export_suffix);
            self.save_requested = false;
        }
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
        self.save_requested = false;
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
        self.set_draft_suffix(DEFAULT_EXPORT_SUFFIX.to_owned());
    }

    /// Requests a save without committing locally; returns `None` on error,
    /// blocking both Save button presses and `Enter` submission.
    pub fn try_save_suffix(&mut self) -> Option<SettingsSurfaceAction> {
        let normalized = validate_and_normalize_export_suffix(&self.draft_suffix).ok()?;
        self.save_requested = true;
        Some(SettingsSurfaceAction::SaveExportSuffix {
            export_suffix: normalized,
        })
    }

    /// Discards any unsaved draft suffix edits and emits `Close` (for Close button or `Escape`).
    pub fn discard_and_close(&mut self) -> SettingsSurfaceAction {
        self.set_draft_suffix(self.committed.export_suffix.clone());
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

fn about_section(draft: Signal<SettingsDraftState>) -> View {
    view()
        .w_full()
        .flex_col()
        .gap(px(SPACE_MD))
        .child(
            ui_card()
                .w_full()
                .p(px(SPACE_LG))
                .gap(px(SPACE_MD))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_LG))
                        .child(ui_pixel_mark_lg())
                        .child(
                            view()
                                .flex_1()
                                .flex_col()
                                .gap(px(SPACE_XS))
                                .child(ui_selectable_text("Mosaic", UiTextRole::Title))
                                .child(ui_selectable_text(
                                    concat!("版本 v", env!("CARGO_PKG_VERSION")),
                                    UiTextRole::Meta,
                                )),
                        ),
                )
                .child(ui_selectable_text(
                    "用于快速给图片和 PDF 打马赛克的 Windows 桌面工具。所有打码结果均导出到新文件，绝不覆盖原文件。",
                    UiTextRole::Body,
                ).w_full())
                .child(ui_selectable_text(
                    "支持格式：JPG、JPEG、PNG、WebP、BMP、PDF",
                    UiTextRole::Meta,
                ).w_full())
                .child(ui_divider())
                .child(view().flex_row().child(ui_external_link(
                    "在浏览器中打开 Mosaic 项目",
                    Some(MOSAIC_REPOSITORY_URL.into()),
                    |_| post_settings_action(&SettingsSurfaceAction::OpenRepository),
                ))),
        )
        .child(
            ui_card()
                .w_full()
                .p(px(SPACE_LG))
                .gap(px(SPACE_SM))
                .child(ui_text("系统信息", UiTextRole::Title))
                .child(ui_selectable_text(
                    move || draft.with(|state| {
                        state.committed().windows_build.map_or_else(
                            || SharedString::from("Windows 版本号：未知"),
                            |build| SharedString::from(format!("Windows 版本号：{build}")),
                        )
                    }),
                    UiTextRole::Body,
                ).tabular_nums())
                .child(ui_selectable_text(
                    move || draft.with(|state| {
                        SharedString::from(state.committed().font_diagnostics.clone())
                    }),
                    UiTextRole::Body,
                ).w_full()),
        )
}

/// Pure-Rust Embedded NSH Settings surface rendered inside Mosaic's Host Shell.
#[component]
pub fn SettingsSurface() -> impl IntoElement {
    let draft = signal(SettingsDraftState::from_surface_state(
        SettingsSurfaceState::default(),
    ));
    let category = signal(SettingsCategory::Appearance);
    let appearance_tab = element_ref();
    let scroller = element_ref();

    on_host_event(SETTINGS_STATE_EVENT, move |payload| {
        if let Ok(incoming) = serde_json::from_value::<SettingsSurfaceState>(payload.clone()) {
            let opened =
                draft.with_untracked(|state| state.committed().session_id != incoming.session_id);
            draft.update(|state| state.apply_host_state(incoming));
            if opened {
                category.set(SettingsCategory::Appearance);
                scroller.scroll_to_offset(px(0.0), false);
                appearance_tab.focus();
            }
        }
    });

    let close_and_discard = move || {
        let mut action = SettingsSurfaceAction::Close;
        draft.update(|state| {
            action = state.discard_and_close();
        });
        post_settings_action(&action);
    };

    on_key_with(
        "escape",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| close_and_discard(),
    );

    let rail_width = move || px(settings_rail_width(window().width.0));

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
        let invalid = computed(move || draft.with(SettingsDraftState::validation_error));
        let export_control = view()
            .flex_col()
            .gap(px(SPACE_SM))
            .w(px(320.0))
            .max_w_full()
            .child(
                ui_text_input(
                    move || draft.with(|state| state.draft_suffix().to_owned()),
                    DEFAULT_EXPORT_SUFFIX.to_owned(),
                    move || invalid.get().is_some(),
                    move |text: &str| draft.update(|state| state.set_draft_suffix(text.to_owned())),
                    move |_submitted: &str| save_suffix(),
                )
                .w_full()
                .label(SharedString::from("导出文件名后缀")),
            )
            .child(
                ui_selectable_text(
                    move || SharedString::from(draft.with(SettingsDraftState::preview_filename)),
                    UiTextRole::Meta,
                )
                .w_full(),
            )
            .child(when(
                move || invalid.get().is_some(),
                move || {
                    ui_settings_error(move || {
                        invalid
                            .get()
                            .map(|err| SharedString::from(err.message_zh()))
                            .unwrap_or_default()
                    })
                },
            ))
            .child(when(
                move || draft.with(|state| state.committed().suffix_write_failed),
                || ui_settings_error("未能保存后缀。请再次选择“保存”。"),
            ))
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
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
                        move || invalid.get().is_some(),
                        save_suffix,
                    )),
            );

        ui_setting_card(
            "导出文件名后缀",
            Some(SharedString::from(
                "后缀加在文件名末尾，导出时不会覆盖原文件。",
            )),
            export_control,
        )
    };

    let build_appearance_section = move || {
        let mut theme_row = view().flex_row().flex_wrap().max_w_full().gap(px(SPACE_SM));
        for mode in [
            ThemeMode::System,
            ThemeMode::Light,
            ThemeMode::Dark,
            ThemeMode::Black,
        ] {
            theme_row = theme_row.child(ui_option_button(
                theme_mode_label(mode),
                Some(mode),
                move || draft.with(|state| state.committed().theme == mode),
                move || {
                    let mut action = SettingsSurfaceAction::SetTheme { theme: mode };
                    draft.update(|state| {
                        action = state.select_theme(mode);
                    });
                    post_settings_action(&action);
                },
            ));
        }

        let available =
            computed(move || draft.with(|state| state.committed().available_backdrops()));
        // Rebuild the complete radio group only when capabilities change.
        // Reusing the initial Solid item in a longer group leaves a second Tab stop.
        let backdrops = dynamic(move || {
            let mut options = view().flex_row().flex_wrap().gap(px(SPACE_SM));
            for &pref in available.get() {
                options = options.child(ui_option_button(
                    backdrop_label(pref),
                    None,
                    move || draft.with(|state| state.committed().backdrop == pref),
                    move || {
                        let mut emitted = None;
                        draft.update(|state| emitted = state.select_backdrop(pref));
                        if let Some(action) = emitted {
                            post_settings_action(&action);
                        }
                    },
                ));
            }
            ui_option_group("窗口材质", options)
        });
        let backdrop_control = view()
            .flex_col()
            .max_w_full()
            .gap(px(SPACE_SM))
            .child(backdrops)
            .child(
                ui_text(
                    move || {
                        draft.with(|state| {
                            let state = state.committed();
                            SharedString::from(format!(
                                "当前生效：{}　首选：{}",
                                state.effective_material,
                                backdrop_label(state.backdrop),
                            ))
                        })
                    },
                    UiTextRole::Meta,
                )
                .w_full(),
            )
            .child(when(
                move || draft.with(|state| state.committed().material_override_note.is_some()),
                move || {
                    ui_text(
                        move || {
                            draft.with(|state| {
                                SharedString::from(
                                    state
                                        .committed()
                                        .material_override_note
                                        .clone()
                                        .unwrap_or_default(),
                                )
                            })
                        },
                        UiTextRole::Meta,
                    )
                    .w_full()
                },
            ));

        let reduce_transparency_control = ui_switch(
            "减弱透明效果",
            move || draft.with(|state| state.committed().reduce_transparency),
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
            .child(ui_setting_card(
                "主题",
                Some(SharedString::from("更改后立即生效。")),
                ui_option_group("主题", theme_row),
            ))
            .child(ui_setting_card(
                "窗口材质",
                Some(SharedString::from("可选材质取决于 Windows 版本。")),
                backdrop_control.w(px(320.0)),
            ))
            .child(ui_setting_card(
                "减弱透明效果",
                Some(SharedString::from("暂时改用纯色背景，保留首选材质。")),
                reduce_transparency_control,
            ))
    };

    let mut entries = view().w_full().flex_col().gap(px(SPACE_XS));
    for (tab, icon, target) in [
        (
            SettingsCategory::Appearance,
            UiRailIcon::Appearance,
            appearance_tab,
        ),
        (SettingsCategory::Export, UiRailIcon::Export, element_ref()),
        (SettingsCategory::About, UiRailIcon::About, element_ref()),
    ] {
        entries = entries.child(ui_nav_rail_item(
            tab.label(),
            icon,
            move || category.get() == tab,
            target,
            move || {
                category.set(tab);
                scroller.scroll_to_offset(px(0.0), false);
            },
        ));
    }
    let rail = ui_nav_rail(rail_width)
        .child(ui_settings_back(close_and_discard))
        .child(ui_divider())
        .child(when(
            move || !should_collapse_settings_rail(window().width.0),
            || {
                view()
                    .p(px(SPACE_MD))
                    .child(ui_text("设置", UiTextRole::Title))
            },
        ))
        .child(ui_nav_tabs(entries));

    let detail = ui_scroll_canvas()
        .element_ref(&scroller)
        .min_w(px(0.0))
        .child(
            view()
                .w_full()
                .max_w(px(980.0))
                .flex_col()
                .gap(px(SPACE_LG))
                .p(px(SPACE_XL))
                .child(ui_text(
                    move || SharedString::from(category.get().label()),
                    UiTextRole::Display,
                ))
                .child(when(
                    move || draft.with(|state| state.committed().write_failed),
                    || {
                        ui_card()
                            .w_full()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(SPACE_MD))
                            .p(px(SPACE_LG))
                            .child(ui_settings_error("更改已生效，但未能保存到本机。"))
                            .child(ui_button(
                                "重试",
                                UiButtonVariant::Secondary,
                                UiButtonSize::Md,
                                || post_settings_action(&SettingsSurfaceAction::Retry),
                            ))
                    },
                ))
                .child(when(
                    move || category.get() == SettingsCategory::Appearance,
                    build_appearance_section,
                ))
                .child(when(
                    move || category.get() == SettingsCategory::Export,
                    build_export_section,
                ))
                .child(when(
                    move || category.get() == SettingsCategory::About,
                    move || about_section(draft),
                )),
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

    use crate::test_support::{assert_hint, control, mount, text_contains};
    use nsh_core::{
        ApproxTextEngine, Command, Core, EventKind, EventPayload, MountBatch, MountItem, NodeId,
        element::Root, host_channel::HostRequest,
    };

    use super::{
        SETTINGS_ACTION_CHANNEL, SETTINGS_STATE_EVENT, SettingsDraftState, SettingsSurface,
        SettingsSurfaceAction, SettingsSurfaceState,
    };

    fn mounted(width: f32) -> (Core<ApproxTextEngine>, MountBatch) {
        mount(
            Root::of::<SettingsSurface>(),
            SETTINGS_ACTION_CHANNEL,
            width,
        )
    }

    fn press(app: &mut Core<ApproxTextEngine>, id: NodeId) {
        assert!(app.component_event(id, EventKind::Press, &EventPayload::None));
    }

    fn posts(app: &mut Core<ApproxTextEngine>) -> Vec<SettingsSurfaceAction> {
        app.commit();
        let mut requests = Vec::new();
        app.take_host_requests(&mut requests);
        requests
            .into_iter()
            .map(|request| {
                let HostRequest::Post { name, args } = request else {
                    panic!("expected post")
                };
                assert_eq!(name, SETTINGS_ACTION_CHANNEL);
                serde_json::from_value(args).unwrap()
            })
            .collect()
    }

    #[test]
    fn settings_opens_on_appearance_and_about_posts_only_the_repository_intent() {
        let (mut app, page) = mounted(900.0);
        let appearance = control(&page, "外观").expect("appearance tab");
        assert!(control(&page, "跟随系统").is_some());
        assert!(control(&page, "导出文件名后缀").is_none());

        let mut snapshot = win11_state();
        snapshot.session_id = 1;
        snapshot.font_diagnostics = "示例字体".to_owned();
        app.host_event(
            SETTINGS_STATE_EVENT,
            &serde_json::to_value(snapshot).unwrap(),
        );
        let opened = app.commit().unwrap();
        assert!(opened.items.iter().any(|item| matches!(item,
            MountItem::Command { id, command: Command::Focus } if *id == appearance)));

        press(&mut app, control(&page, "关于").unwrap());
        let about = app.commit().unwrap();
        for text in [
            env!("CARGO_PKG_VERSION"),
            "图片",
            "PDF",
            "新文件",
            "绝不覆盖原文件",
            "示例字体",
            "22621",
        ] {
            assert!(text_contains(&about, text), "missing {text}");
        }
        press(
            &mut app,
            control(&about, "在浏览器中打开 Mosaic 项目").unwrap(),
        );
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::OpenRepository]);
        press(&mut app, control(&page, "返回工作台").unwrap());
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::Close]);
    }

    #[test]
    fn appearance_shows_supported_choices_override_and_retries_live_failure() {
        let (mut app, page) = mounted(900.0);
        for label in ["跟随系统", "浅色", "深色", "OLED 纯黑", "纯色"] {
            let id = control(&page, label).expect(label);
            assert!(page.items.iter().any(|item| matches!(item,
                MountItem::ViewProps { id: target, props }
                if *target == id && props.accessibility.role == nsh_core::AccessibilityRole::Radio)));
        }
        assert!(control(&page, "Mica").is_none());
        press(&mut app, control(&page, "OLED 纯黑").unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetTheme {
                theme: ThemeMode::Black
            }]
        );

        let mut state = win11_state();
        state.theme = ThemeMode::Black;
        state.effective_material = "纯色".to_owned();
        state.material_override_note = Some("OLED 纯黑已停用透明效果".to_owned());
        state.write_failed = true;
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
        let updated = app.commit().unwrap();
        assert!(text_contains(&updated, "当前生效：纯色"));
        assert!(text_contains(&updated, "OLED 纯黑已停用透明效果"));
        assert!(updated.items.iter().any(|item| matches!(item,
            MountItem::ViewProps { props, .. } if props.accessibility.role == nsh_core::AccessibilityRole::Alert)));
        press(&mut app, control(&updated, "Mica Alt").unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetBackdrop {
                backdrop: BackdropPreference::MicaAlt
            }]
        );
        press(&mut app, control(&updated, "重试").unwrap());
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::Retry]);
    }

    fn key(app: &mut Core<ApproxTextEngine>, batch: &MountBatch, stroke: &str) {
        key_while(app, batch, stroke, false);
    }

    fn key_while(
        app: &mut Core<ApproxTextEngine>,
        batch: &MountBatch,
        stroke: &str,
        editing: bool,
    ) {
        use nsh_core::{
            PayloadValue, ROOT_ID,
            keymap::{KeyMatch, Keystroke},
        };
        let map = batch
            .items
            .iter()
            .rev()
            .find_map(|item| match item {
                MountItem::Keymap(map) => Some(map),
                _ => None,
            })
            .expect("keyboard bindings");
        let stroke = Keystroke::parse_with(stroke, false).unwrap();
        let KeyMatch::Fire(binding) = map.find_at(ROOT_ID, stroke, editing, !editing, false) else {
            panic!("key {stroke:?} was not bound");
        };
        assert!(app.component_event(
            ROOT_ID,
            EventKind::KeyCommand,
            &EventPayload::Value(PayloadValue::Number(binding.into())),
        ));
    }

    #[test]
    fn escape_while_editing_consumes_the_key_without_saving_the_draft() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "导出").unwrap());
        let export = app.commit().unwrap();
        let input = control(&export, "导出文件名后缀").unwrap();
        app.component_event(input, EventKind::Focus, &EventPayload::None);
        let edit = EventPayload::Text {
            text: "_draft".into(),
            count: 1,
        };
        assert!(app.component_event(input, EventKind::ChangeText, &edit));
        assert!(text_contains(&app.commit().unwrap(), "证书_draft.jpg"));
        key_while(&mut app, &page, "escape", true);
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::Close]);
    }

    #[test]
    fn arrow_to_export_edit_and_retry_suffix_without_losing_draft_to_a_refresh() {
        let (mut app, page) = mounted(760.0);
        let appearance = control(&page, "外观").unwrap();
        assert!(app.component_event(appearance, EventKind::Focus, &EventPayload::None));
        let focused = app.commit().unwrap();
        key(&mut app, &focused, "down");
        let export = app.commit().unwrap();
        let input = control(&export, "导出文件名后缀").expect("export tab activated by Down");
        let edit = EventPayload::Text {
            text: "  _副本  ".into(),
            count: 1,
        };
        assert!(app.component_event(input, EventKind::ChangeText, &edit));
        assert!(text_contains(&app.commit().unwrap(), "证书_副本.jpg"));
        assert!(app.component_event(input, EventKind::SubmitEditing, &edit));
        let save = SettingsSurfaceAction::SaveExportSuffix {
            export_suffix: "_副本".into(),
        };
        assert_eq!(posts(&mut app).as_slice(), std::slice::from_ref(&save));

        let mut state = win11_state();
        state.suffix_write_failed = true;
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
        let failed = app.commit().expect("save failure rendered");
        assert!(text_contains(&failed, "未能保存后缀"));
        press(&mut app, appearance);
        app.commit();
        press(&mut app, control(&page, "导出").unwrap());
        let back = app.commit().unwrap();
        assert!(text_contains(&back, "证书_副本.jpg"));
        press(&mut app, control(&back, "保存").unwrap());
        assert_eq!(posts(&mut app), [save]);
        key(&mut app, &focused, "escape");
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::Close]);
    }

    #[test]
    fn reopened_session_replaces_the_focused_export_tab_with_appearance() {
        let (mut app, page) = mounted(900.0);
        let appearance = control(&page, "外观").unwrap();
        let export = control(&page, "导出").unwrap();
        press(&mut app, export);
        app.commit();
        assert!(app.component_event(export, EventKind::Focus, &EventPayload::None));
        app.commit();
        let mut snapshot = win11_state();
        snapshot.session_id = 2;
        app.host_event(
            SETTINGS_STATE_EVENT,
            &serde_json::to_value(snapshot).unwrap(),
        );
        let reopened = app.commit().unwrap();
        assert!(text_contains(&reopened, "跟随系统"));
        assert!(
            reopened.items.iter().any(|item| matches!(item,
                MountItem::ViewProps { id, props } if *id == appearance && props.focus_stop(true)
            )),
            "focus must target an enabled tab stop even after Escape on another category"
        );
    }

    #[test]
    fn compact_rail_names_the_back_button_on_hover() {
        let (mut app, page) = mounted(760.0);
        let back = control(&page, "返回工作台").unwrap();
        assert_hint(
            &mut app,
            back,
            nsh_core::platform::InputModality::Pointer,
            "返回工作台",
        );
    }

    #[test]
    fn compact_rail_explains_keyboard_focus_and_pointer_selection_moves_it() {
        use nsh_core::platform::InputModality;
        let (mut app, page) = mounted(740.0);
        let export = control(&page, "导出").unwrap();
        app.set_input_modality(InputModality::Pointer);
        press(&mut app, export);
        let selected = app.commit().unwrap();
        assert!(
            selected.items.iter().any(|item| matches!(item,
                MountItem::Command { id, command: Command::Focus } if *id == export
            )),
            "clicking a previously inactive tab leaves it ready for the next arrow"
        );
        let focused = assert_hint(&mut app, export, InputModality::Keyboard, "导出");
        key(&mut app, &focused, "up");
        assert!(text_contains(&app.commit().unwrap(), "跟随系统"));
    }

    #[test]
    fn tab_leaves_material_group_after_an_arrow_changes_the_preference() {
        let (mut app, page) = mounted(900.0);
        let mut stops = std::collections::BTreeMap::new();
        let mut observe = |batch: &MountBatch| {
            for item in &batch.items {
                match item {
                    MountItem::ViewProps { id, props }
                        if props.accessibility.role == nsh_core::AccessibilityRole::Radio =>
                    {
                        stops.insert(
                            *id,
                            (
                                props.accessibility.label.clone().unwrap(),
                                props.focus_stop(true),
                            ),
                        );
                    }
                    MountItem::Delete { id } => {
                        stops.remove(id);
                    }
                    _ => {}
                }
            }
        };
        observe(&page);
        app.host_event(
            SETTINGS_STATE_EVENT,
            &serde_json::to_value(win11_state()).unwrap(),
        );
        let loaded = app.commit().unwrap();
        observe(&loaded);
        let mica = control(&loaded, "Mica").unwrap();
        assert!(app.component_event(mica, EventKind::Focus, &EventPayload::None));
        let focused = app.commit().unwrap();
        observe(&focused);
        key(&mut app, &focused, "right");
        observe(&app.commit().unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetBackdrop {
                backdrop: BackdropPreference::MicaAlt
            }]
        );
        let mut tabs = stops
            .values()
            .filter(|(_, stop)| *stop)
            .map(|(label, _)| label.as_ref())
            .collect::<Vec<_>>();
        tabs.sort_unstable();
        assert_eq!(tabs, ["Mica Alt", "跟随系统"]);
    }

    fn label_bounds(
        app: &Core<ApproxTextEngine>,
        batch: &MountBatch,
        label: &str,
    ) -> nsh_core::Measurement {
        let id = batch
            .items
            .iter()
            .find_map(|item| match item {
                MountItem::Text { id, text, .. } if text.text == label => Some(*id),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing text {label}"));
        app.measure(id).unwrap()
    }

    #[test]
    fn responsive_rail_and_measured_control_wrap_keep_themes_inside_details() {
        for (width, rail, wraps) in [
            (480.0, 54.0, true),
            (760.0, 54.0, false),
            (761.0, 232.0, true),
            (873.0, 232.0, true),
            (874.0, 232.0, false),
            (900.0, 232.0, false),
            (1280.0, 232.0, false),
        ] {
            let (app, page) = mounted(width);
            let label = label_bounds(&app, &page, "主题");
            let first = app.measure(control(&page, "跟随系统").unwrap()).unwrap();
            let last = app.measure(control(&page, "OLED 纯黑").unwrap()).unwrap();
            let toggle = app
                .measure(control(&page, "减弱透明效果").unwrap())
                .unwrap();
            assert_eq!(label.page.x.0, rail + 41.0, "width {width}: {label:?}");
            assert_eq!(
                first.page.y.0 > label.page.y.0 + label.frame.size.height.0,
                wraps,
                "width {width}: {label:?}, {first:?}"
            );
            assert!(
                first.page.x.0 >= label.page.x.0
                    && last.page.x.0 + last.frame.size.width.0
                        <= rail + (width - rail).min(980.0) - 40.0,
                "width {width}: {first:?}, {last:?}"
            );
            assert!(
                toggle.page.y.0 > last.page.y.0 + last.frame.size.height.0,
                "width {width}: {toggle:?}, {last:?}"
            );
            if width == 873.0 {
                let material = label_bounds(&app, &page, "窗口材质");
                let picker = app.measure(control(&page, "纯色").unwrap()).unwrap();
                assert!(
                    picker.page.x.0 >= material.page.x.0 + 120.0,
                    "material fits beside its label: {picker:?}"
                );
            }
            assert!(control(&page, "关于").is_some());
            assert_eq!(text_contains(&page, "返回工作台"), width > 760.0);
        }
    }

    fn win11_state() -> SettingsSurfaceState {
        let settings = AppSettings::default_for_os(Some(WIN11_MICA_MIN_BUILD));
        SettingsSurfaceState::from_settings(&settings, Some(WIN11_MICA_MIN_BUILD), None)
    }

    #[test]
    fn live_preview_updates_and_only_successful_save_commits() {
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
        assert_eq!(ctrl.committed().export_suffix, DEFAULT_EXPORT_SUFFIX);
        let mut refresh = win11_state();
        refresh.theme = ThemeMode::Black;
        ctrl.apply_host_state(refresh.clone());
        assert_eq!(ctrl.committed().theme, ThemeMode::Black);
        assert_eq!(ctrl.draft_suffix(), "  _已脱敏  ");

        assert_eq!(ctrl.try_save_suffix(), action);
        refresh.export_suffix = "_已脱敏".to_owned();
        ctrl.apply_host_state(refresh);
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
        assert_eq!(ctrl.committed().export_suffix, "_custom");
        ctrl.apply_host_state(win11_state());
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
            SettingsSurfaceAction::Retry,
            SettingsSurfaceAction::OpenRepository,
            SettingsSurfaceAction::Close,
        ] {
            let encoded = serde_json::to_value(&action).expect("serialize action");
            let decoded: SettingsSurfaceAction =
                serde_json::from_value(encoded).expect("deserialize action");
            assert_eq!(decoded, action);
        }
    }
}
