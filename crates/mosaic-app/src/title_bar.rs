//! Uncached `32px` custom Windows title bar with `PixelMark`, continuous drag strip, persistent
//! flat opaque Settings/About `Popover`, and `46×32` native Windows 11 Snap Layouts controls.

use gpui_kit::{
    Anchor, AnyElement, ClickEvent, FontWeight, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    WindowControlArea,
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
    material::{
        BackdropPreference, EffectiveBackdrop, OsCapabilities, ResolvedMaterial,
        supported_backdrops,
    },
    theme::{RADIUS_CARD, RADIUS_CONTROL, ResolvedAppearance, ThemeMode, ThemeTokens},
};

use crate::{pixel_mark::pixel_mark_sm, shell::MosaicShell, theme_bridge::to_gpui_hsla};

/// Fixed height of the custom desktop title bar (`DESIGN.md` & `ADR-0001`).
pub const TITLE_BAR_HEIGHT_PX: f32 = 32.0;

/// Native Windows caption button width required for Windows 11 Snap Layouts hit targets.
pub const CAPTION_BUTTON_WIDTH_PX: f32 = 46.0;

/// Snapshot of shell state needed to paint the title bar and its flat opaque Settings popover.
pub struct TitleBarProps<'a> {
    pub shell: WeakEntity<MosaicShell>,
    pub theme_mode: ThemeMode,
    pub backdrop_pref: BackdropPreference,
    pub in_app_reduce_transparency: bool,
    pub os: &'a OsCapabilities,
    pub resolved: &'a ResolvedMaterial,
    pub font_probe_summary: &'a str,
}

fn appearance_label(appearance: ResolvedAppearance) -> &'static str {
    match appearance {
        ResolvedAppearance::Light => "浅色",
        ResolvedAppearance::Dark => "深色",
        ResolvedAppearance::Oled => "OLED 纯黑",
    }
}

fn backdrop_label(backdrop: EffectiveBackdrop) -> &'static str {
    match backdrop {
        EffectiveBackdrop::Mica => "Mica",
        EffectiveBackdrop::MicaAlt => "Mica Alt",
        EffectiveBackdrop::Acrylic => "Acrylic",
        EffectiveBackdrop::Opaque => "纯色",
    }
}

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

/// Renders the uncached `32px` custom title bar.
///
/// Never wrap this tree in `.cached(...)`: Windows `WM_NCHITTEST` and Windows 11 Snap Layouts
/// depend on live `WindowControlArea` hitboxes registered every frame.
pub fn render_title_bar(props: TitleBarProps<'_>, window: &mut Window) -> AnyElement {
    let tokens = props.resolved.tokens;
    let is_maximized = window.is_maximized();
    let badge_text = format!(
        "{} · {}",
        backdrop_label(props.resolved.backdrop),
        appearance_label(props.resolved.appearance),
    );

    div()
        .id("mosaic-title-bar")
        .w_full()
        .h(px(TITLE_BAR_HEIGHT_PX))
        .flex()
        .flex_row()
        .items_center()
        .bg(to_gpui_hsla(tokens.bar_bg))
        .border_b_1()
        .border_color(to_gpui_hsla(tokens.divider))
        .text_color(to_gpui_hsla(tokens.ink))
        .child(
            // Brand identity + active material pill (non-interactive drag-through area)
            div()
                .id("titlebar-brand")
                .h_full()
                .pl_3()
                .pr_2()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .window_control_area(WindowControlArea::Drag)
                .child(pixel_mark_sm(&tokens))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Mosaic"),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(to_gpui_hsla(tokens.tile_bg))
                        .border_1()
                        .border_color(to_gpui_hsla(tokens.border))
                        .text_size(px(11.0))
                        .text_color(to_gpui_hsla(tokens.muted))
                        .child(badge_text),
                ),
        )
        .child(
            // Continuous drag region
            div()
                .id("titlebar-drag-strip")
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag)
                .when(!cfg!(target_os = "windows"), |this| {
                    this.on_click(|event: &ClickEvent, window, _| {
                        if event.click_count() == 2 {
                            window.zoom_window();
                        }
                    })
                }),
        )
        .child(
            // Persistent always-reachable Settings & About flat opaque Popover trigger
            div()
                .h_full()
                .px_1()
                .flex()
                .flex_row()
                .items_center()
                .child(render_settings_popover(props)),
        )
        .child(
            // Native 46x32 Windows caption controls (Min / Max / Close)
            div()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .child(render_caption_button(
                    "caption-minimize",
                    "最小化",
                    IconName::WindowMinimize,
                    WindowControlArea::Min,
                    false,
                    &tokens,
                ))
                .child(render_caption_button(
                    "caption-maximize",
                    if is_maximized {
                        "向下还原"
                    } else {
                        "最大化"
                    },
                    if is_maximized {
                        IconName::WindowRestore
                    } else {
                        IconName::WindowMaximize
                    },
                    WindowControlArea::Max,
                    false,
                    &tokens,
                ))
                .child(render_caption_button(
                    "caption-close",
                    "关闭",
                    IconName::WindowClose,
                    WindowControlArea::Close,
                    true,
                    &tokens,
                )),
        )
        .into_any_element()
}

fn render_settings_popover(props: TitleBarProps<'_>) -> AnyElement {
    let tokens = props.resolved.tokens;
    let shell = props.shell;
    let current_theme = props.theme_mode;
    let current_backdrop = props.backdrop_pref;
    let reduce_transparency = props.in_app_reduce_transparency;
    let os_build = props.os.windows_build;
    let override_reason = props.resolved.override_reason.clone();
    let font_probe_summary = props.font_probe_summary.to_owned();
    let available_backdrops = supported_backdrops(os_build);

    Popover::new("titlebar-settings-popover")
        .anchor(Anchor::TopRight)
        .offset(px(4.0))
        .shadow_none()
        .bg(to_gpui_hsla(tokens.flyout_bg))
        .border_1()
        .border_color(to_gpui_hsla(tokens.flyout_border))
        .rounded(px(RADIUS_CARD))
        .p_3()
        .w(px(288.0))
        .trigger(
            Button::new("titlebar-settings-trigger")
                .ghost()
                .xsmall()
                .icon(Icon::new(LucideIcon::Settings).xsmall())
                .label("外观与关于")
                .accessibility_label("外观、材质与关于 Mosaic"),
        )
        .content(move |popover_state, _window, cx| {
            let mut panel = div()
                .flex()
                .flex_col()
                .gap_3()
                .text_color(to_gpui_hsla(tokens.ink));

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
                        .text_size(px(11.0))
                        .text_color(to_gpui_hsla(tokens.muted))
                        .child(format!("当前已按 R1 规则自动回退至纯色：{reason}")),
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
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("Mosaic v{}", env!("CARGO_PKG_VERSION"))),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.0))
                            .text_color(to_gpui_hsla(tokens.muted))
                            .child(
                                "GPUI Kit 宿主壳 + 纯 Rust 嵌入式 NSH · 导出到新文件不覆盖原文件",
                            ),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_size(px(11.0))
                            .text_color(to_gpui_hsla(tokens.muted))
                            .child(format!("{build_text} · {font_probe_summary}")),
                    ),
            );

            let _ = popover_state;
            panel
        })
        .into_any_element()
}

fn section_heading(label: &'static str, tokens: &ThemeTokens) -> impl IntoElement {
    div()
        .px_2()
        .text_size(px(11.0))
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
    on_select: impl Fn(&mut Window, &mut gpui_kit::App) + 'static,
) -> impl IntoElement {
    let hover_bg = to_gpui_hsla(tokens.hover.over(tokens.flyout_bg));
    let selected_bg = to_gpui_hsla(tokens.selection.over(tokens.flyout_bg));
    let accent = to_gpui_hsla(tokens.accent);
    let ink = to_gpui_hsla(tokens.ink);

    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .w_full()
        .h(px(28.0))
        .px_2()
        .rounded(px(RADIUS_CONTROL))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .text_size(px(12.0))
        .text_color(ink)
        .when(selected, |this| {
            this.bg(selected_bg).font_weight(FontWeight::SEMIBOLD)
        })
        .hover(move |style| style.bg(hover_bg))
        .on_click(move |_, window, cx| on_select(window, cx))
        .child(label)
        .when(selected, |this| {
            this.child(Icon::new(IconName::Check).xsmall().text_color(accent))
        })
}

fn render_caption_button(
    id: &'static str,
    label: &'static str,
    icon: IconName,
    area: WindowControlArea,
    is_close: bool,
    tokens: &ThemeTokens,
) -> AnyElement {
    let hover_bg = if is_close {
        to_gpui_hsla(tokens.danger)
    } else {
        to_gpui_hsla(tokens.hover.over(tokens.window_bg))
    };
    let hover_fg = if is_close {
        to_gpui_hsla(tokens.on_accent)
    } else {
        to_gpui_hsla(tokens.ink)
    };
    let rest_fg = to_gpui_hsla(tokens.ink);

    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .w(px(CAPTION_BUTTON_WIDTH_PX))
        .h_full()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .text_color(rest_fg)
        .hover(move |style| style.bg(hover_bg).text_color(hover_fg))
        .when(cfg!(target_os = "windows"), |this| {
            this.window_control_area(area)
        })
        .when(!cfg!(target_os = "windows"), |this| {
            this.on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                match area {
                    WindowControlArea::Min => window.minimize_window(),
                    WindowControlArea::Max => window.zoom_window(),
                    WindowControlArea::Close => window.remove_window(),
                    WindowControlArea::Drag => {}
                }
            })
        })
        .child(Icon::new(icon).xsmall())
        .into_any_element()
}
