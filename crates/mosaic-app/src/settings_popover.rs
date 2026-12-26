//! Flat opaque `.shadow_none()` Settings & About `Popover` anchored to the custom title bar.
//!
//! Separated from `title_bar.rs` so the uncached `32px` Win11 Snap Layouts hit-test shell does
//! not churn when Settings/About entries evolve. Every option row uses `gpui_kit::component::Button`
//! for built-in keyboard focus (`Tab`/`Shift+Tab`), `Enter`/`Space` activation, and UIA naming,
//! with desktop arrow cursor (`DA15`, zero `.cursor_pointer()`).

use gpui_kit::{
    Anchor, AnyElement, FocusHandle, FontWeight, IntoElement, ParentElement as _, Styled as _,
    WeakEntity,
    assets::IconName as LucideIcon,
    component::{
        Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        popover::Popover,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use mosaic_core::{
    material::{BackdropPreference, MaterialInput, ResolvedMaterial, supported_backdrops},
    theme::{META_PX, RADIUS_CARD, RADIUS_CONTROL, ThemeMode, ThemeTokens},
};

use crate::{
    overlay_guard::TITLEBAR_SETTINGS_TRIGGER_ID, shell::MosaicShell, theme_bridge::to_gpui_hsla,
};

fn theme_mode_label(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "跟随系统",
        ThemeMode::Light => "浅色",
        ThemeMode::Dark => "深色",
        ThemeMode::Black => "OLED 纯黑",
    }
}

fn backdrop_pref_label(pref: BackdropPreference) -> &'static str {
    match pref {
        BackdropPreference::Mica => "Mica（默认）",
        BackdropPreference::MicaAlt => "Mica Alt",
        BackdropPreference::Acrylic => "Acrylic",
        BackdropPreference::Solid => "纯色（Opaque）",
    }
}

/// Builds the persistent `32px` title-bar Settings & About trigger `Button` with caller-owned
/// `FocusHandle` attached directly so keyboard focus restoration lands on the interactive trigger
/// and `Enter`/`Space` opens the popover immediately (`#3` AC5).
pub(crate) fn settings_trigger_button(
    settings_trigger_focus: &FocusHandle,
    tokens: &ThemeTokens,
    label_size: Option<f32>,
) -> crate::toolbar::command::HintedButton {
    let button = Button::new(TITLEBAR_SETTINGS_TRIGGER_ID)
        .ghost()
        .with_size(px(22.0))
        .h(px(28.0))
        .icon(Icon::new(LucideIcon::Settings))
        .when_some(label_size, |b, em| {
            b.px(px(8.0))
                .child(crate::toolbar::command::label("设置", em))
        })
        .when(label_size.is_none(), |b| b.w(px(32.0)));
    crate::toolbar::command::HintedButton::new(TITLEBAR_SETTINGS_TRIGGER_ID, button, "设置", tokens)
        .track_focus(settings_trigger_focus)
}

/// Renders the persistent always-reachable Settings & About trigger and flat opaque `Popover`.
pub fn render_settings_popover(
    shell: WeakEntity<MosaicShell>,
    material: &MaterialInput,
    resolved: &ResolvedMaterial,
    font_probe_summary: &str,
    settings_trigger_focus: &FocusHandle,
    label_size: Option<f32>,
) -> AnyElement {
    let tokens = resolved.tokens;
    let current_theme = material.theme;
    let current_backdrop = material.backdrop;
    let reduce_transparency = material.in_app_reduce_transparency;
    let os_build = material.os.windows_build;
    let override_reason = resolved.override_reason.clone();
    let font_probe_summary = font_probe_summary.to_owned();
    let available_backdrops = supported_backdrops(os_build);
    let effective = match resolved.backdrop {
        mosaic_core::material::EffectiveBackdrop::Mica => "Mica",
        mosaic_core::material::EffectiveBackdrop::MicaAlt => "Mica Alt",
        mosaic_core::material::EffectiveBackdrop::Acrylic => "Acrylic",
        mosaic_core::material::EffectiveBackdrop::Opaque => "纯色",
    };

    Popover::new("titlebar-settings-popover")
        .anchor(Anchor::TopRight)
        .offset(px(4.0))
        .shadow_none()
        .bg(to_gpui_hsla(tokens.flyout_bg))
        .border_1()
        .border_color(to_gpui_hsla(tokens.flyout_border))
        .rounded(px(RADIUS_CARD))
        .p_3()
        .w(px(304.0))
        .trigger(settings_trigger_button(
            settings_trigger_focus,
            &tokens,
            label_size,
        ))
        .content(move |_popover_state, _window, cx| {
            let mut panel = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_color(to_gpui_hsla(tokens.ink));

            // 0. Embedded NSH Settings & About surface launchers
            let shell_open_settings = shell.clone();
            let settings_state_entity = cx.entity();
            let shell_open_about = shell.clone();
            let about_state_entity = cx.entity();
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(section_heading("工作台面板", &tokens))
                    .child(menu_option_row(
                        "open-nsh-settings".to_owned(),
                        "打开完整设置（导出后缀与外观）…",
                        false,
                        &tokens,
                        move |window, cx| {
                            let _ =
                                shell_open_settings.update(cx, |s, cx| s.open_settings(window, cx));
                            settings_state_entity.update(cx, |st, cx| st.dismiss(window, cx));
                        },
                    ))
                    .child(menu_option_row(
                        "open-nsh-about".to_owned(),
                        "关于 Mosaic…",
                        false,
                        &tokens,
                        move |window, cx| {
                            let _ = shell_open_about.update(cx, |s, cx| s.open_about(window, cx));
                            about_state_entity.update(cx, |st, cx| st.dismiss(window, cx));
                        },
                    )),
            );
            panel = panel.child(menu_divider(&tokens));

            // 1. Theme mode section
            let mut theme_group = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_heading("外观模式", &tokens));
            for mode in [
                ThemeMode::System,
                ThemeMode::Light,
                ThemeMode::Dark,
                ThemeMode::Black,
            ] {
                let selected = current_theme == mode;
                let shell_ref = shell.clone();
                let state_entity = cx.entity();
                theme_group = theme_group.child(menu_option_row(
                    format!("theme-opt-{mode:?}"),
                    theme_mode_label(mode),
                    selected,
                    &tokens,
                    move |window, cx| {
                        let _ = shell_ref.update(cx, |s, cx| s.set_theme_mode(mode, window, cx));
                        state_entity.update(cx, |st, cx| st.dismiss(window, cx));
                    },
                ));
            }
            panel = panel.child(theme_group);
            panel = panel.child(menu_divider(&tokens));

            // 2. Material tier section (OS-stratified: Win10 hides Win11-only materials)
            let mut material_group = div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_heading("窗口材质", &tokens));
            for &pref in available_backdrops {
                let selected = current_backdrop == pref;
                let shell_ref = shell.clone();
                let state_entity = cx.entity();
                material_group = material_group.child(menu_option_row(
                    format!("backdrop-opt-{pref:?}"),
                    backdrop_pref_label(pref),
                    selected,
                    &tokens,
                    move |window, cx| {
                        let _ = shell_ref.update(cx, |s, cx| s.set_backdrop(pref, window, cx));
                        state_entity.update(cx, |st, cx| st.dismiss(window, cx));
                    },
                ));
            }

            let shell_toggle = shell.clone();
            let toggle_state_entity = cx.entity();
            material_group = material_group.child(menu_option_row(
                "toggle-reduce-transparency".to_owned(),
                if reduce_transparency {
                    "减弱透明效果：已开启"
                } else {
                    "减弱透明效果：已关闭"
                },
                reduce_transparency,
                &tokens,
                move |window, cx| {
                    let _ =
                        shell_toggle.update(cx, |s, cx| s.toggle_reduce_transparency(window, cx));
                    toggle_state_entity.update(cx, |st, cx| st.dismiss(window, cx));
                },
            ));

            if let Some(reason) = &override_reason {
                material_group = material_group.child(
                    div()
                        .px_2()
                        .pt_1()
                        .text_size(px(META_PX))
                        .text_color(to_gpui_hsla(tokens.muted))
                        .child(format!("已自动回退至纯色：{}", reason.display_zh())),
                );
            }

            panel = panel.child(material_group);
            panel = panel.child(menu_divider(&tokens));

            // 3. About Mosaic section
            let build_text = os_build
                .map(|b| format!("Windows Build {b}"))
                .unwrap_or_else(|| "非 Windows 平台".to_owned());
            panel = panel.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(section_heading("关于 Mosaic", &tokens))
                    .child(
                        div()
                            .px_2()
                            .text_size(px(META_PX))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Mosaic v{}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_size(px(META_PX))
                            .text_color(to_gpui_hsla(tokens.muted))
                            .child(
                                "GPUI Kit 宿主壳 + 纯 Rust 嵌入式 NSH · 导出到新文件不覆盖原文件",
                            ),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_size(px(META_PX))
                            .text_color(to_gpui_hsla(tokens.muted))
                            .child(format!(
                                "{build_text} · 当前材质：{effective} · {font_probe_summary}"
                            )),
                    ),
            );

            panel
        })
        .into_any_element()
}

fn section_heading(label: &'static str, tokens: &ThemeTokens) -> impl IntoElement {
    div()
        .px_2()
        .text_size(px(META_PX))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(to_gpui_hsla(tokens.muted))
        .child(label)
}

fn menu_divider(tokens: &ThemeTokens) -> impl IntoElement {
    div().w_full().h(px(1.0)).bg(to_gpui_hsla(tokens.divider))
}

fn menu_option_row(
    id: String,
    label: &'static str,
    selected: bool,
    tokens: &ThemeTokens,
    on_select: impl Fn(&mut gpui_kit::Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let selected_bg = to_gpui_hsla(tokens.selection.over(tokens.flyout_bg));
    let accent = to_gpui_hsla(tokens.accent);
    let ink = to_gpui_hsla(tokens.ink);

    Button::new(id)
        .ghost()
        .xsmall()
        .accessibility_label(label)
        .w_full()
        .h(px(28.0))
        .px_2()
        .rounded(px(RADIUS_CONTROL))
        .justify_between()
        .text_size(px(META_PX))
        .text_color(ink)
        .when(selected, |this| {
            this.bg(selected_bg).font_weight(FontWeight::SEMIBOLD)
        })
        .on_click(move |_, window, cx| on_select(window, cx))
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(label)
                .when(selected, |this| {
                    this.child(Icon::new(IconName::Check).xsmall().text_color(accent))
                }),
        )
}
