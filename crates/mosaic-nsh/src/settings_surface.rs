//! In-window Settings, including appearance, typography, export naming and About.
//!
//! Consumes exclusively `crate::ui::*` narrow wrapper primitives (zero direct `nsh_base` imports,
//! zero raw colour literals) and communicates with the GPUI Kit Host Shell over `on_host_event`
//! (`"settings_state"`) and `host_post` (`"settings_action"`).

use mosaic_core::material::{BackdropPreference, supported_backdrops};
use mosaic_core::settings::{
    AppSettings, DEFAULT_EXPORT_SUFFIX, DEFAULT_UI_FONT_SIZE, ExportSuffixError, MAX_UI_FONT_SIZE,
    MIN_UI_FONT_SIZE, format_export_filename_preview, validate_and_normalize_export_suffix,
};
use mosaic_core::theme::{SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XL, SPACE_XS, ThemeMode};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiRailIcon, UiTextRole, settings_rail_width,
    should_collapse_settings_rail, ui_action_button, ui_button, ui_card, ui_divider,
    ui_external_link, ui_nav_rail, ui_nav_rail_item, ui_nav_tabs, ui_option_button,
    ui_option_group, ui_pixel_mark_lg, ui_scroll_canvas, ui_selectable_text, ui_setting_card,
    ui_settings_back, ui_settings_error, ui_step_button, ui_switch, ui_tabular_meta_text, ui_text,
    ui_text_input,
};

mod font_picker;
use font_picker::{FontPicker, SYSTEM_FONT};

/// Host-to-NSH event carrying the authoritative settings snapshot.
pub const SETTINGS_STATE_EVENT: &str = "settings_state";

/// Local inventory is delivered once on demand, never in ordinary snapshots.
pub const SETTINGS_FONTS_EVENT: &str = "settings_fonts";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsFonts<'a> {
    pub session_id: u64,
    pub families: std::borrow::Cow<'a, [String]>,
}

/// Enqueued behind input events, never inferred from a possibly stale host snapshot.
pub const SETTINGS_EXIT_REQUEST_EVENT: &str = "settings_exit_request";

/// NSH-to-host channel delivering user settings mutations and close requests.
pub const SETTINGS_ACTION_CHANNEL: &str = "settings_action";

/// The host opens this constant, never a URL supplied in an action.
pub const MOSAIC_REPOSITORY_URL: &str = "https://github.com/bahayonghang/Mosaic";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsCategory {
    Appearance,
    Typography,
    Export,
    About,
}

impl SettingsCategory {
    fn label(self) -> &'static str {
        match self {
            Self::Appearance => "外观",
            Self::Typography => "字体与大小",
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
    pub ui_font_size: u8,
    pub ui_font_family: Option<String>,
    pub windows_build: Option<u32>,
    #[serde(default)]
    pub material_override_note: Option<String>,
    pub effective_material: Option<BackdropPreference>,
    pub font_diagnostics: String,
    pub write_failed: bool,
    pub suffix_write_failed: bool,
    /// Only the reply to an explicit save acknowledges an outstanding request.
    pub suffix_save_completed: bool,
    pub export_busy: bool,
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
            ui_font_size: settings.ui_font_size,
            ui_font_family: settings.ui_font_family.clone(),
            windows_build,
            material_override_note,
            effective_material: None,
            font_diagnostics: "尚未检测".to_owned(),
            write_failed: false,
            suffix_write_failed: false,
            suffix_save_completed: false,
            export_busy: false,
            session_id: 0,
        }
    }

    /// Returns only the Windows Material Tiers honestly supported on this OS build (`#3` AC4).
    pub fn available_backdrops(&self) -> &'static [BackdropPreference] {
        supported_backdrops(self.windows_build)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsExit {
    Workbench,
    Window,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsExitRequest {
    pub session_id: u64,
    pub intent: SettingsExit,
}

/// Messages queued by a previous visit cannot affect a newly opened session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsMessage {
    pub session_id: u64,
    pub action: SettingsSurfaceAction,
}

/// Actions posted by [`SettingsSurface`] back to the GPUI Host Shell via `host_post`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SettingsSurfaceAction {
    SaveExportSuffix { export_suffix: String },
    SetTheme { theme: ThemeMode },
    SetBackdrop { backdrop: BackdropPreference },
    SetReduceTransparency { enabled: bool },
    StepFontSize { delta: i8 },
    RequestFontFamilies,
    SetFontFamily { family: Option<String> },
    ResetTypography,
    Retry,
    OpenRepository,
    Exit { intent: SettingsExit },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SuffixSave {
    Idle,
    Pending,
    EditedWhileSaving,
}

/// The session owns the raw input, even while its category is unmounted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsDraftState {
    committed: SettingsSurfaceState,
    // Only this session's stepper and reset change size. A queued snapshot can lag either.
    chosen_font_size: Option<u8>,
    draft_suffix: String,
    save: SuffixSave,
}

impl SettingsDraftState {
    pub fn from_surface_state(state: SettingsSurfaceState) -> Self {
        let draft_suffix = state.export_suffix.clone();
        Self {
            committed: state,
            chosen_font_size: None,
            draft_suffix,
            save: SuffixSave::Idle,
        }
    }

    /// Only the host can confirm a save. A refresh must not discard newer typing.
    pub fn apply_host_state(&mut self, state: SettingsSurfaceState) {
        if self.committed.session_id != state.session_id {
            *self = Self::from_surface_state(state);
            return;
        }
        if state.suffix_save_completed {
            if !state.suffix_write_failed && self.save != SuffixSave::EditedWhileSaving {
                self.draft_suffix.clone_from(&state.export_suffix);
            }
            self.save = SuffixSave::Idle;
        }
        self.committed = state;
    }

    fn font_size(&self) -> u8 {
        self.chosen_font_size.unwrap_or(self.committed.ui_font_size)
    }

    fn changed(&self) -> bool {
        self.draft_suffix != self.committed.export_suffix
    }

    pub fn committed(&self) -> &SettingsSurfaceState {
        &self.committed
    }

    pub fn draft_suffix(&self) -> &str {
        &self.draft_suffix
    }

    pub fn set_draft_suffix(&mut self, raw: String) {
        self.draft_suffix = raw;
        if self.save == SuffixSave::Pending {
            self.save = SuffixSave::EditedWhileSaving;
        }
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
        if self.save != SuffixSave::Idle {
            return None;
        }
        let normalized = validate_and_normalize_export_suffix(&self.draft_suffix).ok()?;
        self.save = SuffixSave::Pending;
        Some(SettingsSurfaceAction::SaveExportSuffix {
            export_suffix: normalized,
        })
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

fn post_settings_action(draft: Signal<SettingsDraftState>, action: SettingsSurfaceAction) {
    let session_id = draft.with_untracked(|s| s.committed.session_id);
    if let Ok(payload) = serde_json::to_value(SettingsMessage { session_id, action }) {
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

fn typography_section(session: SettingsSession) -> View {
    let draft = session.draft;
    let size = computed(move || draft.with(SettingsDraftState::font_size));
    let readout = computed(move || SharedString::from(format!("{} px", size.get())));
    let step = move |delta: i8| {
        let size = draft.with_untracked(|s| s.font_size().saturating_add_signed(delta));
        if (MIN_UI_FONT_SIZE..=MAX_UI_FONT_SIZE).contains(&size) {
            draft.update(|s| s.chosen_font_size = Some(size));
            post_settings_action(draft, SettingsSurfaceAction::StepFontSize { delta });
        }
    };
    let stepper = view()
        .flex_row()
        .items_center()
        .gap(px(SPACE_SM))
        .child(ui_step_button(
            "−",
            "减小字号",
            move || size.get() == MIN_UI_FONT_SIZE,
            move || step(-1),
        ))
        .child(
            view()
                .accessible(true)
                .role(AccessibilityRole::Status)
                // GPUI exposes a status by name, unlike interactive range controls.
                .label(move || SharedString::from(format!("界面字号：{}", readout.get())))
                .accessibility_live_region(|| nsh_core::LiveRegion::Polite)
                .accessibility_value(move || {
                    Some(nsh_core::AccessibilityValue {
                        min: Some(MIN_UI_FONT_SIZE.into()),
                        max: Some(MAX_UI_FONT_SIZE.into()),
                        now: Some(size.get().into()),
                        ..Default::default()
                    })
                })
                .child(ui_tabular_meta_text(move || readout.get())),
        )
        .child(ui_step_button(
            "+",
            "增大字号",
            move || size.get() == MAX_UI_FONT_SIZE,
            move || step(1),
        ));
    let control = ui_setting_card(
        "界面字号",
        Some("字体和字号不改变文档缩放。".into()),
        view()
            .flex_row()
            .flex_wrap()
            .max_w_full()
            .items_center()
            .gap(px(SPACE_MD))
            .child(stepper)
            .child(session.fonts.button(draft))
            .child(ui_button(
                "恢复默认",
                UiButtonVariant::Secondary,
                UiButtonSize::Sm,
                move || {
                    session.fonts.close();
                    draft.update(|s| {
                        s.chosen_font_size = Some(DEFAULT_UI_FONT_SIZE);
                        s.committed.ui_font_family = None;
                    });
                    post_settings_action(draft, SettingsSurfaceAction::ResetTypography);
                },
            )),
    );
    view()
        .w_full()
        .flex_col()
        .gap(px(SPACE_MD))
        .child(control)
        .child(session.fonts.panel(draft, session.composing))
        .child(
            ui_card()
                .w_full()
                .p(px(SPACE_LG))
                .gap(px(SPACE_SM))
                .child(ui_text("预览", UiTextRole::Title))
                .child(ui_selectable_text("PDF 第 3 页，共 12 页", UiTextRole::Body).w_full())
                .child(ui_selectable_text("报告_Q2_2026.pdf", UiTextRole::Meta).w_full())
                .child(
                    ui_selectable_text(
                        move || {
                            draft.with(|s| {
                                let name =
                                    s.committed.ui_font_family.as_deref().unwrap_or(SYSTEM_FONT);
                                SharedString::from(format!("所选字体：{name}"))
                            })
                        },
                        UiTextRole::Meta,
                    )
                    .w_full(),
                ),
        )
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
                    move |_| post_settings_action(draft, SettingsSurfaceAction::OpenRepository),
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

#[derive(Clone, Copy)]
struct SettingsSession {
    draft: Signal<SettingsDraftState>,
    category: Signal<SettingsCategory>,
    fonts: FontPicker,
    composing: Signal<bool>,
    exit_queued: Signal<bool>,
    leaving: Signal<Option<SettingsExit>>,
}

impl SettingsSession {
    fn request_exit(self, intent: SettingsExit) {
        if self.exit_queued.get_untracked() || self.leaving.get_untracked().is_some() {
            return;
        }
        self.fonts.close();
        if self
            .draft
            .with_untracked(|s| s.changed() || s.save != SuffixSave::Idle)
        {
            self.leaving.set(Some(intent));
        } else {
            post_settings_action(self.draft, SettingsSurfaceAction::Exit { intent });
        }
    }

    fn resume_exit(self) {
        if let Some(intent) = self.leaving.get_untracked() {
            self.leaving.set(None);
            post_settings_action(self.draft, SettingsSurfaceAction::Exit { intent });
        }
    }

    fn continue_editing(self) {
        self.category.set(SettingsCategory::Export);
        self.leaving.set(None);
    }

    fn save(self) {
        let mut action = None;
        self.draft.update(|s| action = s.try_save_suffix());
        if let Some(action) = action {
            post_settings_action(self.draft, action);
        }
    }

    fn prompt(self) -> impl IntoElement {
        let saving = move || self.draft.with(|s| s.save != SuffixSave::Idle);
        let content = view()
            .w_full()
            .min_h(move || window().height)
            .items_center()
            .justify_center()
            .child(
                ui_card()
                    .role(AccessibilityRole::AlertDialog)
                    .label(SharedString::from("保存导出后缀？"))
                    .w(px(420.0))
                    .max_w_full()
                    .gap(px(SPACE_MD))
                    .child(ui_text("保存导出后缀？", UiTextRole::Title))
                    .child(
                        ui_text("放弃更改后，导出仍使用上次保存的后缀。", UiTextRole::Body)
                            .w_full(),
                    )
                    .child(
                        view()
                            .w_full()
                            .flex_row()
                            .flex_wrap()
                            .justify_end()
                            .gap(px(SPACE_SM))
                            .child(ui_button(
                                "继续编辑",
                                UiButtonVariant::Secondary,
                                UiButtonSize::Md,
                                move || self.continue_editing(),
                            ))
                            .child(ui_action_button(
                                "放弃更改",
                                UiButtonVariant::Secondary,
                                UiButtonSize::Md,
                                saving,
                                move || {
                                    self.draft.update(|s| {
                                        s.draft_suffix.clone_from(&s.committed.export_suffix);
                                    });
                                    self.resume_exit();
                                },
                            ))
                            .child(ui_action_button(
                                "保存后缀",
                                UiButtonVariant::Primary,
                                UiButtonSize::Md,
                                saving,
                                move || {
                                    if self.draft.with_untracked(SettingsDraftState::can_save) {
                                        self.save();
                                    } else {
                                        self.continue_editing();
                                    }
                                },
                            )),
                    ),
            );
        ui_scroll_canvas().child(content)
    }
}

/// Pure-Rust Embedded NSH Settings surface rendered inside Mosaic's Host Shell.
#[component]
pub fn SettingsSurface() -> impl IntoElement {
    let session = SettingsSession {
        draft: signal(SettingsDraftState::from_surface_state(
            SettingsSurfaceState::default(),
        )),
        category: signal(SettingsCategory::Appearance),
        fonts: FontPicker::new(),
        composing: signal(false),
        exit_queued: signal(false),
        leaving: signal(None),
    };
    let appearance_tab = element_ref();
    let scroller = element_ref();

    on_host_event(SETTINGS_STATE_EVENT, move |payload| {
        if let Ok(incoming) = serde_json::from_value::<SettingsSurfaceState>(payload.clone()) {
            let opened = session
                .draft
                .with_untracked(|s| s.committed.session_id != incoming.session_id);
            let completed = incoming.suffix_save_completed;
            let failed = incoming.suffix_write_failed;
            session.draft.update(|s| s.apply_host_state(incoming));
            if opened {
                session.fonts.close();
                session.leaving.set(None);
                session.category.set(SettingsCategory::Appearance);
                scroller.scroll_to_offset(px(0.0), false);
                appearance_tab.focus();
            } else if completed && session.leaving.get_untracked().is_some() {
                if failed {
                    session.continue_editing();
                } else if !session.draft.with_untracked(SettingsDraftState::changed) {
                    session.resume_exit();
                }
            }
        }
    });

    on_host_event(SETTINGS_FONTS_EVENT, move |payload| {
        if let Ok(fonts) = SettingsFonts::deserialize(payload)
            && session.draft.with_untracked(|s| s.committed.session_id) == fonts.session_id
        {
            session.fonts.receive(fonts.families.into_owned());
        }
    });

    on_host_event(SETTINGS_EXIT_REQUEST_EVENT, move |payload| {
        let Ok(request) = serde_json::from_value::<SettingsExitRequest>(payload.clone()) else {
            return;
        };
        if request.session_id != session.draft.with_untracked(|s| s.committed.session_id)
            || session.leaving.get_untracked().is_some()
            || session.exit_queued.get_untracked()
        {
            return;
        }
        // The Host Shell forwards Escape from a focused text field via this event.
        if request.intent == SettingsExit::Workbench && session.fonts.dismiss() {
            return;
        }
        session.exit_queued.set(true);
        // GPUI holds input typed immediately after Tab until the engine acknowledges
        // Focus. The frame request follows that acknowledgement, so the resulting
        // ChangeText and SubmitEditing reach this session before we decide to exit.
        request_animation_frame(move |_| {
            session.exit_queued.set(false);
            if session.draft.with_untracked(|s| s.committed.session_id) == request.session_id {
                session.request_exit(request.intent);
            }
        });
    });

    on_key_with(
        "escape",
        KeyOptions {
            when: nsh_core::keymap::When::Always,
            ..Default::default()
        },
        move |_| {
            if session.composing.get_untracked() {
                return;
            }
            if session.leaving.get_untracked().is_some() {
                session.continue_editing();
            } else if !session.fonts.dismiss() {
                session.request_exit(SettingsExit::Workbench);
            }
        },
    );

    when(
        move || session.leaving.get().is_some(),
        move || {
            when(
                move || session.draft.with(|s| s.save == SuffixSave::Pending),
                || {
                    view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(ui_text("正在保存后缀…", UiTextRole::Body))
                },
            )
            .otherwise(move || session.prompt())
        },
    )
    .otherwise(move || settings_page(session, appearance_tab, scroller))
}

fn settings_page(
    session: SettingsSession,
    appearance_tab: ElementRef,
    scroller: ElementRef,
) -> View {
    let draft = session.draft;
    let category = session.category;
    let focus_suffix = signal(category.get_untracked() == SettingsCategory::Export);
    let rail_width = move || px(settings_rail_width(window().width.0));
    let save_suffix = move || session.save();

    let build_export_section = move || {
        let auto_focus = focus_suffix.get_untracked();
        focus_suffix.set(false);
        let focused = signal(false);
        let composing = session.composing;
        cleanup(move || composing.set(false));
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
                    move |_submitted: &str| {
                        if focused.get_untracked() && !composing.get_untracked() {
                            save_suffix();
                        }
                    },
                )
                .on_focus(move || focused.set(true))
                .on_blur(move || focused.set(false))
                .on_composition_change(move |ime: &Composition| composing.set(ime.composing))
                .auto_focus(auto_focus)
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
                        move || {
                            invalid.get().is_some()
                                || composing.get()
                                || draft.with(|s| s.save != SuffixSave::Idle)
                        },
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
                    post_settings_action(draft, action);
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
                            post_settings_action(draft, action);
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
                                state.effective_material.map_or("尚未检测", backdrop_label),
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
                post_settings_action(draft, action);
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
        (
            SettingsCategory::Typography,
            UiRailIcon::Typography,
            element_ref(),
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
                session.fonts.close();
                category.set(tab);
                scroller.scroll_to_offset(px(0.0), false);
            },
        ));
    }
    let rail = ui_nav_rail(rail_width)
        .child(ui_settings_back(move || {
            session.request_exit(SettingsExit::Workbench);
        }))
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
                    move || draft.with(|state| state.committed().export_busy),
                    || ui_text("正在导出，请在导出完成后再关闭窗口。", UiTextRole::Body),
                ))
                .child(when(
                    move || draft.with(|state| state.committed().write_failed),
                    move || {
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
                                move || post_settings_action(draft, SettingsSurfaceAction::Retry),
                            ))
                    },
                ))
                .child(when(
                    move || category.get() == SettingsCategory::Appearance,
                    build_appearance_section,
                ))
                .child(when(
                    move || category.get() == SettingsCategory::Typography,
                    move || typography_section(session),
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
        SETTINGS_ACTION_CHANNEL, SETTINGS_FONTS_EVENT, SETTINGS_STATE_EVENT, SettingsDraftState,
        SettingsExit, SettingsFonts, SettingsMessage, SettingsSurface, SettingsSurfaceAction,
        SettingsSurfaceState,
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
                serde_json::from_value::<SettingsMessage>(args)
                    .unwrap()
                    .action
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
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::Exit {
                intent: SettingsExit::Workbench
            }]
        );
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
        assert!(text_contains(&page, "当前生效：尚未检测"));
        press(&mut app, control(&page, "OLED 纯黑").unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetTheme {
                theme: ThemeMode::Black
            }]
        );

        let mut state = win11_state();
        state.theme = ThemeMode::Black;
        state.backdrop = BackdropPreference::Mica;
        state.effective_material = Some(BackdropPreference::Solid);
        state.material_override_note = Some("OLED 纯黑已停用透明效果".to_owned());
        state.write_failed = true;
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
        let updated = app.commit().unwrap();
        assert!(text_contains(&updated, "当前生效：纯色　首选：Mica"));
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
    fn font_picker_opens_only_on_demand_and_escape_restores_its_trigger() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "字体与大小").unwrap());
        let typography = app.commit().unwrap();
        assert!(control(&typography, "搜索本机字体").is_none());
        assert!(posts(&mut app).is_empty());
        let trigger = control(&typography, "界面字体").expect("choose UI font");
        press(&mut app, trigger);
        let picker = app.commit().unwrap();
        assert!(control(&picker, "搜索本机字体").is_some());
        assert!(text_contains(&picker, "系统默认"));
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::RequestFontFamilies]
        );
        key_while(&mut app, &page, "escape", true);
        let closed = app.commit().unwrap();
        assert!(closed.items.iter().any(|item| matches!(item,
            MountItem::Command { id, command: Command::Focus } if *id == trigger)));
        key(&mut app, &page, "escape");
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::Exit {
                intent: SettingsExit::Workbench
            }]
        );
    }

    fn send_fonts(app: &mut Core<ApproxTextEngine>, session_id: u64, families: Vec<String>) {
        let response = SettingsFonts {
            session_id,
            families: families.into(),
        };
        app.host_event(
            SETTINGS_FONTS_EVENT,
            &serde_json::to_value(response).unwrap(),
        );
    }

    #[test]
    fn font_picker_filters_locally_and_applies_the_mixed_script_match() {
        let (mut app, page) = mounted(760.0);
        press(&mut app, control(&page, "字体与大小").unwrap());
        let typography = app.commit().unwrap();
        let trigger = control(&typography, "界面字体").unwrap();
        press(&mut app, trigger);
        let picker = app.commit().unwrap();
        let search = control(&picker, "搜索本机字体").unwrap();
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::RequestFontFamilies]
        );
        let name = "审阅 Sans Édition";
        send_fonts(&mut app, 0, vec!["Atlas".into(), name.into()]);
        let update = app.commit().expect("show installed families");
        assert!(control(&update, name).is_some());
        app.component_event(search, EventKind::Focus, &EventPayload::None);
        let edit = |text: &str, count| EventPayload::Text {
            text: text.into(),
            count,
        };
        let typo = edit("不存在", 1);
        app.component_event(search, EventKind::ChangeText, &typo);
        let empty = app.commit().unwrap();
        assert!(text_contains(&empty, "没有匹配的字体"));
        let list = control(&picker, "字体列表").unwrap();
        assert!(empty.items.iter().any(|item| matches!(item,
            MountItem::Delete { id } if *id == list)));
        app.component_event(search, EventKind::SubmitEditing, &typo);
        assert!(posts(&mut app).is_empty());
        let query = edit("  阅 sANS é  ", 2);
        app.component_event(search, EventKind::ChangeText, &query);
        let filtered = app.commit().unwrap();
        assert!(control(&filtered, name).is_some());
        assert!(control(&filtered, "Atlas").is_none());

        let composition =
            |flag| EventPayload::Map(vec![("composing", nsh_core::PayloadValue::Bool(flag))]);
        app.component_event(search, EventKind::CompositionChange, &composition(true));
        app.component_event(search, EventKind::SubmitEditing, &query);
        key_while(&mut app, &page, "escape", true);
        assert!(posts(&mut app).is_empty(), "IME must keep the picker open");
        app.component_event(search, EventKind::CompositionChange, &composition(false));
        app.component_event(search, EventKind::SubmitEditing, &query);
        let selected = app.commit().unwrap();
        assert!(text_contains(&selected, name));
        assert!(selected.items.iter().any(|item| matches!(item,
            MountItem::Command { id, command: Command::Focus } if *id == trigger)));
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetFontFamily {
                family: Some(name.into())
            }]
        );
        press(&mut app, trigger);
        let reopened = app.commit().unwrap();
        let system = control(&reopened, "系统默认").unwrap();
        press(&mut app, system);
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetFontFamily { family: None }]
        );
    }

    #[test]
    fn font_picker_arrows_reach_beyond_the_initial_view_and_keep_search_focused() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "字体与大小").unwrap());
        let typography = app.commit().unwrap();
        let trigger = control(&typography, "界面字体").unwrap();
        press(&mut app, trigger);
        let picker = app.commit().unwrap();
        let search = control(&picker, "搜索本机字体").unwrap();
        let system = control(&picker, "系统默认").unwrap();
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::RequestFontFamilies]
        );
        let mut names: Vec<_> = (0..400).map(|n| format!("示例 {n}")).collect();
        let last = format!("{}终", "Example中文".repeat(12));
        names.push(last.clone());
        send_fonts(&mut app, 0, names);
        let loaded = app.commit().unwrap();
        assert!(control(&loaded, &last).is_none(), "only mount nearby rows");

        app.component_event(search, EventKind::Focus, &EventPayload::None);
        let focus = app.commit().unwrap();
        key_while(&mut app, &focus, "down", true);
        let first = app.commit().unwrap();
        assert!(first.items.iter().any(|item| matches!(item,
            MountItem::ViewProps { id, props } if *id == search
                && props.accessibility.active_descendant == Some(system))));
        key_while(&mut app, &focus, "up", true);
        let mut visible = app.commit().unwrap();
        let list = control(&picker, "字体列表").unwrap();
        let mut applied = 0;
        for item in first.items.iter().chain(&visible.items) {
            if let MountItem::Command {
                id,
                command: Command::ScrollTo { x, y, .. },
            } = item
                && *id == list
            {
                applied += 1;
                app.set_scroll_offset(list, nsh_core::Point::new(*x, *y), applied);
            }
        }
        if let Some(ack) = app.commit() {
            visible.items.extend(ack.items);
        }
        let final_row = control(&visible, &last).expect("scroll the last row into the viewport");
        assert!(visible.items.iter().any(|item| matches!(item,
            MountItem::ViewProps { id, props } if *id == search
                && props.accessibility.active_descendant == Some(final_row))));
        app.component_event(
            search,
            EventKind::SubmitEditing,
            &EventPayload::Text {
                text: "".into(),
                count: 0,
            },
        );
        let selected = app.commit().unwrap();
        assert!(text_contains(&selected, &last));
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SetFontFamily { family: Some(last) }]
        );
        press(&mut app, control(&typography, "恢复默认").unwrap());
        assert!(text_contains(&app.commit().unwrap(), "系统默认"));
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::ResetTypography]);
    }

    #[test]
    fn font_picker_rejects_stale_replies_and_preserves_the_draft_through_window_close() {
        use super::{SETTINGS_EXIT_REQUEST_EVENT, SettingsExitRequest};

        let (mut app, page) = mounted(900.0);
        let state = SettingsSurfaceState {
            session_id: 7,
            ui_font_family: Some("已移除".into()),
            ..Default::default()
        };
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
        app.commit();
        press(&mut app, control(&page, "导出").unwrap());
        let input = control(&app.commit().unwrap(), "导出文件名后缀").unwrap();
        let raw = "  _未完成?  ";
        app.component_event(
            input,
            EventKind::ChangeText,
            &EventPayload::Text {
                text: raw.into(),
                count: 1,
            },
        );
        app.commit();
        press(&mut app, control(&page, "字体与大小").unwrap());
        let typography = app.commit().unwrap();
        let trigger = control(&typography, "界面字体").unwrap();
        press(&mut app, trigger);
        let picker = app.commit().unwrap();
        let search = control(&picker, "搜索本机字体").unwrap();
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::RequestFontFamilies]
        );
        send_fonts(&mut app, 6, vec!["上次的字体".into()]);
        assert!(
            app.commit()
                .is_none_or(|b| !text_contains(&b, "上次的字体"))
        );
        send_fonts(&mut app, 7, Vec::new());
        assert!(text_contains(
            &app.commit().unwrap(),
            "未找到可用的本机字体"
        ));
        app.component_event(search, EventKind::Focus, &EventPayload::None);
        let edit = EventPayload::Text {
            text: "仅搜索".into(),
            count: 1,
        };
        app.component_event(search, EventKind::ChangeText, &edit);
        app.commit();
        let mut refreshed = state;
        refreshed.ui_font_size = 20;
        refreshed.write_failed = true;
        app.host_event(
            SETTINGS_STATE_EVENT,
            &serde_json::to_value(refreshed).unwrap(),
        );
        app.commit();
        app.component_event(search, EventKind::SubmitEditing, &edit);
        let exit = |intent| {
            serde_json::to_value(SettingsExitRequest {
                session_id: 7,
                intent,
            })
            .unwrap()
        };
        app.host_event(SETTINGS_EXIT_REQUEST_EVENT, &exit(SettingsExit::Workbench));
        let back = app.commit().unwrap();
        assert!(back.items.iter().any(|item| matches!(item,
            MountItem::Command { id, command: Command::Focus } if *id == trigger)));
        assert!(posts(&mut app).is_empty());
        press(&mut app, trigger);
        let reopened = app.commit().unwrap();
        assert!(control(&reopened, "系统默认").is_some());
        app.host_event(SETTINGS_EXIT_REQUEST_EVENT, &exit(SettingsExit::Window));
        app.run_component_tasks();
        assert!(app.wants_frame());
        app.run_frame(nsh_core::time::now());
        app.run_component_tasks();
        let prompt = app
            .commit()
            .expect("changing font must not bypass the suffix guard");
        press(&mut app, control(&prompt, "继续编辑").unwrap());
        let resumed = app.commit().unwrap();
        assert!(resumed.items.iter().any(|item| matches!(item,
            MountItem::InputValue { text, .. } if text == raw)));
        assert!(text_contains(&resumed, "保留字符"));
        assert!(posts(&mut app).is_empty());
    }

    #[test]
    fn delayed_size_snapshot_does_not_repeat_a_step_or_roll_back_the_preview() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "字体与大小").unwrap());
        let details = app.commit().unwrap();
        let increase = control(&details, "增大字号").unwrap();
        press(&mut app, increase);
        press(&mut app, increase);
        assert!(text_contains(&app.commit().unwrap(), "17 px"));

        let first_reply = SettingsSurfaceState {
            ui_font_size: 16,
            ..Default::default()
        };
        app.host_event(
            SETTINGS_STATE_EVENT,
            &serde_json::to_value(first_reply).unwrap(),
        );
        app.commit();
        press(&mut app, increase);
        assert!(text_contains(&app.commit().unwrap(), "18 px"));
        assert_eq!(
            posts(&mut app),
            vec![SettingsSurfaceAction::StepFontSize { delta: 1 }; 3]
        );
    }

    #[test]
    fn typography_steps_one_pixel_announces_the_value_and_disables_only_the_limit() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "字体与大小").unwrap());
        let details = app.commit().unwrap();
        let decrease = control(&details, "减小字号").unwrap();
        let increase = control(&details, "增大字号").unwrap();
        let reset = control(&details, "恢复默认").unwrap();
        let assert_value = |batch: &MountBatch, size: u8| {
            let expected = format!("{size} px");
            assert!(text_contains(batch, &expected));
            let announced = format!("界面字号：{expected}");
            let status = batch.items.iter().find_map(|item| match item {
                MountItem::ViewProps { props, .. }
                    if props.accessibility.role == nsh_core::AccessibilityRole::Status =>
                {
                    Some(&props.accessibility)
                }
                _ => None,
            });
            let status = status.expect("announce the changed size");
            assert_eq!(status.label.as_deref(), Some(announced.as_str()));
            assert_eq!(status.live_region, nsh_core::LiveRegion::Polite);
            let value = status.value.as_ref().unwrap();
            assert_eq!(value.now, Some(f32::from(size)));
            assert_eq!((value.min, value.max), (Some(14.0), Some(20.0)));
        };
        let assert_stop = |batch: &MountBatch, button, enabled| {
            assert!(
                batch.items.iter().any(|item| matches!(item,
                    MountItem::ViewProps { id, props }
                        if *id == button
                        && props.accessibility.role == nsh_core::AccessibilityRole::Button
                        && props.focus_stop(true) == enabled
                        && props.accessibility.state.disabled != enabled
                )),
                "expected {button:?} enabled: {enabled}"
            );
        };
        assert_value(&details, 15);
        for button in [decrease, increase, reset] {
            assert_stop(&details, button, true);
        }
        for size in [14, 15, 16, 17, 18, 19, 20] {
            let (step, delta) = if size == 14 {
                (decrease, -1)
            } else {
                (increase, 1)
            };
            press(&mut app, step);
            let update = app.commit().unwrap();
            assert_value(&update, size);
            assert_eq!(
                posts(&mut app),
                [SettingsSurfaceAction::StepFontSize { delta }]
            );
            if size == 15 {
                assert_stop(&update, decrease, true);
            }
            if size == 14 || size == 20 {
                assert_stop(&update, step, false);
                app.component_event(step, EventKind::Press, &EventPayload::None);
                assert!(posts(&mut app).is_empty(), "extra step at {size}");
            }
        }
        press(&mut app, reset);
        let restored = app.commit().unwrap();
        assert_value(&restored, 15);
        assert_stop(&restored, increase, true);
        assert_eq!(posts(&mut app), [SettingsSurfaceAction::ResetTypography]);
    }

    #[test]
    fn escape_while_editing_offers_a_choice_and_escape_again_keeps_the_draft() {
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
        let prompt = app.commit().expect("offer Save, Discard and Continue");
        for label in ["保存后缀", "放弃更改", "继续编辑"] {
            assert!(control(&prompt, label).is_some(), "{label}");
        }
        assert!(posts(&mut app).is_empty());
        key(&mut app, &page, "escape");
        assert!(text_contains(&app.commit().unwrap(), "证书_draft.jpg"));
        assert!(posts(&mut app).is_empty());
    }

    #[test]
    fn only_a_focused_non_composing_submission_saves_the_suffix() {
        use nsh_core::PayloadValue;

        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "导出").unwrap());
        let input = control(&app.commit().unwrap(), "导出文件名后缀").unwrap();
        let edit = EventPayload::Text {
            text: "  _证A9  ".into(),
            count: 1,
        };
        app.component_event(input, EventKind::ChangeText, &edit);
        app.component_event(input, EventKind::SubmitEditing, &edit);
        assert!(posts(&mut app).is_empty(), "submit outside the field");
        app.component_event(input, EventKind::Focus, &EventPayload::None);
        let composing = |active| {
            EventPayload::Map(vec![
                ("composing", PayloadValue::Bool(active)),
                (
                    "text",
                    PayloadValue::Str(if active { "shu" } else { "" }.into()),
                ),
            ])
        };
        assert!(app.component_event(input, EventKind::CompositionChange, &composing(true)));
        app.component_event(input, EventKind::SubmitEditing, &edit);
        assert!(posts(&mut app).is_empty(), "IME confirmation");
        key_while(&mut app, &page, "escape", true);
        assert!(
            app.commit()
                .is_none_or(|batch| control(&batch, "放弃更改").is_none()),
            "the Escape that cancels composition must not also request exit"
        );
        app.component_event(input, EventKind::CompositionChange, &composing(false));
        let committed = EventPayload::Text {
            text: "  _证A9书  ".into(),
            count: 2,
        };
        app.component_event(input, EventKind::ChangeText, &committed);
        app.component_event(input, EventKind::Blur, &EventPayload::None);
        assert!(posts(&mut app).is_empty(), "blur after IME commit");
        app.component_event(input, EventKind::Focus, &EventPayload::None);
        app.component_event(input, EventKind::SubmitEditing, &committed);
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: "_证A9书".into()
            }]
        );
    }

    #[test]
    fn arrow_to_export_edit_and_retry_suffix_without_losing_draft_to_a_refresh() {
        let (mut app, page) = mounted(760.0);
        let appearance = control(&page, "外观").unwrap();
        assert!(app.component_event(appearance, EventKind::Focus, &EventPayload::None));
        let focused = app.commit().unwrap();
        key(&mut app, &focused, "down");
        let typography = app.commit().unwrap();
        assert!(text_contains(&typography, "15 px"));
        let size_tab = control(&page, "字体与大小").expect("second tab");
        assert!(app.component_event(size_tab, EventKind::Focus, &EventPayload::None));
        app.commit();
        key(&mut app, &focused, "down");
        let export = app.commit().unwrap();
        let input = control(&export, "导出文件名后缀").expect("export tab activated by Down");
        assert!(app.component_event(input, EventKind::Focus, &EventPayload::None));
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
        state.suffix_save_completed = true;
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
        assert!(posts(&mut app).is_empty());
        state.suffix_write_failed = false;
        state.export_suffix = "_副本".into();
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(state).unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::Exit {
                intent: SettingsExit::Workbench
            }]
        );
    }

    #[test]
    fn invalid_draft_survives_live_updates_and_back_from_another_category() {
        let (mut app, page) = mounted(480.0);
        let mut state = win11_state();
        state.session_id = 7;
        state.export_suffix = "_已保存".into();
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
        app.commit();
        press(&mut app, control(&page, "导出").unwrap());
        let export = app.commit().unwrap();
        assert!(text_contains(&export, "证书_已保存.jpg"));
        press(&mut app, control(&export, "恢复默认").unwrap());
        assert!(text_contains(&app.commit().unwrap(), "证书_打码版.jpg"));
        assert!(posts(&mut app).is_empty());
        let input = control(&export, "导出文件名后缀").unwrap();
        let invalid = EventPayload::Text {
            text: "_审阅?9".into(),
            count: 1,
        };
        app.component_event(input, EventKind::ChangeText, &invalid);
        assert!(text_contains(&app.commit().unwrap(), "保留字符"));
        press(&mut app, control(&page, "外观").unwrap());
        let appearance = app.commit().unwrap();
        press(&mut app, control(&appearance, "深色").unwrap());
        press(&mut app, control(&appearance, "Mica Alt").unwrap());
        assert_eq!(
            posts(&mut app),
            [
                SettingsSurfaceAction::SetTheme {
                    theme: ThemeMode::Dark
                },
                SettingsSurfaceAction::SetBackdrop {
                    backdrop: BackdropPreference::MicaAlt
                }
            ]
        );
        state.theme = ThemeMode::Dark;
        state.backdrop = BackdropPreference::MicaAlt;
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
        app.commit();
        press(&mut app, control(&page, "返回工作台").unwrap());
        let prompt = app.commit().unwrap();
        for label in ["保存后缀", "放弃更改", "继续编辑"] {
            let button = app.measure(control(&prompt, label).unwrap()).unwrap();
            assert!(button.page.x.0 >= 0.0);
            assert!(button.page.x.0 + button.frame.size.width.0 <= 480.0);
        }
        press(&mut app, control(&prompt, "继续编辑").unwrap());
        let restored = app.commit().unwrap();
        assert!(text_contains(&restored, "证书_审阅?9.jpg"));
        assert!(text_contains(&restored, "保留字符"));
        assert!(posts(&mut app).is_empty());
        press(&mut app, control(&restored, "返回工作台").unwrap());
        let prompt = app.commit().unwrap();
        press(&mut app, control(&prompt, "放弃更改").unwrap());
        let page = app.commit().unwrap();
        assert!(text_contains(&page, "证书_已保存.jpg"));
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::Exit {
                intent: SettingsExit::Workbench
            }]
        );
    }

    #[test]
    fn typography_failure_retry_and_reset_preserve_the_raw_suffix_and_its_validation() {
        for (raw, invalid) in [("  _审阅?9  ", true), ("  _审阅9  ", false)] {
            let (mut app, page) = mounted(760.0);
            let export = control(&page, "导出").unwrap();
            press(&mut app, export);
            let input = control(&app.commit().unwrap(), "导出文件名后缀").unwrap();
            app.component_event(
                input,
                EventKind::ChangeText,
                &EventPayload::Text {
                    text: raw.into(),
                    count: 1,
                },
            );
            app.commit();
            press(&mut app, control(&page, "字体与大小").unwrap());
            let details = app.commit().unwrap();
            press(&mut app, control(&details, "增大字号").unwrap());
            assert_eq!(
                posts(&mut app),
                [SettingsSurfaceAction::StepFontSize { delta: 1 }]
            );
            let mut state = win11_state();
            state.ui_font_size = 16;
            state.write_failed = true;
            app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
            let failed = app.commit().unwrap();
            assert!(text_contains(&failed, "未能保存到本机"));
            press(&mut app, control(&failed, "重试").unwrap());
            assert_eq!(posts(&mut app), [SettingsSurfaceAction::Retry]);
            state.write_failed = false;
            app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(&state).unwrap());
            app.commit();
            press(&mut app, control(&details, "恢复默认").unwrap());
            assert!(text_contains(&app.commit().unwrap(), "15 px"));
            assert_eq!(posts(&mut app), [SettingsSurfaceAction::ResetTypography]);
            state.ui_font_size = 15;
            app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(state).unwrap());
            press(&mut app, export);
            let back = app.commit().unwrap();
            assert!(back.items.iter().any(|item| matches!(item,
                    MountItem::InputValue { text, .. } if text == raw)));
            assert_eq!(text_contains(&back, "保留字符"), invalid);
            assert!(posts(&mut app).is_empty());
        }
    }

    #[test]
    fn clean_return_waits_for_an_explicit_save_without_offering_to_discard_it() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "导出").unwrap());
        let export = app.commit().unwrap();
        press(&mut app, control(&export, "保存").unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: DEFAULT_EXPORT_SUFFIX.into()
            }]
        );
        key(&mut app, &page, "escape");
        assert!(
            app.commit()
                .is_none_or(|batch| control(&batch, "放弃更改").is_none())
        );
        assert!(posts(&mut app).is_empty());
        let mut saved = win11_state();
        saved.suffix_save_completed = true;
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(saved).unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::Exit {
                intent: SettingsExit::Workbench
            }]
        );
    }

    #[test]
    fn an_acknowledgement_does_not_replace_newer_input_or_resume_a_stale_exit() {
        let (mut app, page) = mounted(900.0);
        press(&mut app, control(&page, "导出").unwrap());
        let export = app.commit().unwrap();
        let input = control(&export, "导出文件名后缀").unwrap();
        let edit = |text: &str, count| EventPayload::Text {
            text: text.into(),
            count,
        };
        app.component_event(input, EventKind::ChangeText, &edit("_第一版", 1));
        app.commit();
        press(&mut app, control(&export, "保存").unwrap());
        assert_eq!(
            posts(&mut app),
            [SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: "_第一版".into()
            }]
        );
        // Reverting to the old saved text before the first save returns is itself a new edit.
        app.component_event(
            input,
            EventKind::ChangeText,
            &edit(DEFAULT_EXPORT_SUFFIX, 2),
        );
        key(&mut app, &page, "escape");
        let prompt = app.commit().unwrap();
        assert!(control(&prompt, "继续编辑").is_some());
        let mut state = win11_state();
        state.export_suffix = "_第一版".into();
        state.suffix_save_completed = true;
        app.host_event(SETTINGS_STATE_EVENT, &serde_json::to_value(state).unwrap());
        assert!(posts(&mut app).is_empty());
        key(&mut app, &page, "escape");
        let restored = app.commit().unwrap();
        assert!(text_contains(&restored, "证书_打码版.jpg"));
        assert!(posts(&mut app).is_empty());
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
        assert!(text_contains(&app.commit().unwrap(), "15 px"));
        let size_tab = control(&page, "字体与大小").unwrap();
        assert_hint(&mut app, size_tab, InputModality::Keyboard, "字体与大小");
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

        assert_eq!(ctrl.try_save_suffix(), None);
        refresh.suffix_save_completed = true;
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
    fn reset_default_is_non_persisting_until_saved() {
        let mut initial = win11_state();
        initial.export_suffix = "_custom".to_owned();
        let mut ctrl = SettingsDraftState::from_surface_state(initial);

        // Reset Default populates "_打码版" in draft ONLY — does NOT mutate committed value
        ctrl.reset_suffix_to_default();
        assert_eq!(ctrl.draft_suffix(), DEFAULT_EXPORT_SUFFIX);
        assert_eq!(ctrl.committed().export_suffix, "_custom");
        assert_eq!(ctrl.preview_filename(), "证书.jpg → 证书_打码版.jpg");

        assert_eq!(
            ctrl.try_save_suffix(),
            Some(SettingsSurfaceAction::SaveExportSuffix {
                export_suffix: DEFAULT_EXPORT_SUFFIX.to_owned()
            })
        );
        assert_eq!(ctrl.committed().export_suffix, "_custom");
        let mut saved = win11_state();
        saved.suffix_save_completed = true;
        ctrl.apply_host_state(saved);
        assert_eq!(ctrl.committed().export_suffix, DEFAULT_EXPORT_SUFFIX);
        assert!(!ctrl.changed());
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
            SettingsSurfaceAction::StepFontSize { delta: -1 },
            SettingsSurfaceAction::StepFontSize { delta: 1 },
            SettingsSurfaceAction::RequestFontFamilies,
            SettingsSurfaceAction::SetFontFamily {
                family: Some("示例宋体".into()),
            },
            SettingsSurfaceAction::ResetTypography,
            SettingsSurfaceAction::Retry,
            SettingsSurfaceAction::OpenRepository,
            SettingsSurfaceAction::Exit {
                intent: SettingsExit::Workbench,
            },
            SettingsSurfaceAction::Exit {
                intent: SettingsExit::Window,
            },
        ] {
            let message = SettingsMessage {
                session_id: 42,
                action,
            };
            let encoded = serde_json::to_value(&message).unwrap();
            let decoded: SettingsMessage = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, message);
        }
        for intent in [SettingsExit::Workbench, SettingsExit::Window] {
            let request = super::SettingsExitRequest {
                session_id: 42,
                intent,
            };
            let encoded = serde_json::to_value(&request).unwrap();
            let decoded: super::SettingsExitRequest = serde_json::from_value(encoded).unwrap();
            assert_eq!(decoded, request);
        }
    }
}
