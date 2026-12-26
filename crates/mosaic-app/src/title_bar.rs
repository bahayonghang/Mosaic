//! Uncached `32px` custom Windows title bar with `PixelMark`, continuous drag strip, persistent
//! Settings/About trigger, and `46×32` native Windows 11 Snap Layouts controls.

use gpui_kit::{
    AnyElement, ClickEvent, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, WindowControlArea,
    component::{Icon, IconName, Sizable as _},
    div,
    prelude::FluentBuilder as _,
    px,
};
use mosaic_core::{
    material::{EffectiveBackdrop, MaterialInput, ResolvedMaterial},
    theme::{
        BODY_PX, CAPTION_BUTTON_WIDTH, META_PX, RADIUS_CHECK, ResolvedAppearance, TITLEBAR_HEIGHT,
        ThemeTokens,
    },
};

use crate::{
    pixel_mark::pixel_mark_sm, settings_popover::render_settings_popover, shell::MosaicShell,
    sidebar_host::render_sidebar_chrome_toggle, theme_bridge::to_gpui_hsla,
};

/// Snapshot of shell state needed to paint the uncached `32px` title bar.
pub struct TitleBarProps<'a> {
    pub shell: WeakEntity<MosaicShell>,
    pub material: &'a MaterialInput,
    pub resolved: &'a ResolvedMaterial,
    pub font_probe_summary: &'a str,
    pub settings_trigger_focus: FocusHandle,
    pub has_open_documents: bool,
    pub sidebar_collapsed: bool,
    pub active_doc_title: Option<(&'a str, bool)>,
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
        .h(px(TITLEBAR_HEIGHT))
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
                        .text_size(px(BODY_PX))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Mosaic"),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(RADIUS_CHECK))
                        .bg(to_gpui_hsla(tokens.tile_bg))
                        .border_1()
                        .border_color(to_gpui_hsla(tokens.border))
                        .text_size(px(META_PX))
                        .text_color(to_gpui_hsla(tokens.muted))
                        .child(badge_text),
                ),
        )
        .when(props.has_open_documents, |this| {
            let shell_sidebar = props.shell.clone();
            this.child(
                div()
                    .h_full()
                    .px_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(render_sidebar_chrome_toggle(
                        props.sidebar_collapsed,
                        &tokens,
                        move |_, cx| {
                            let _ = shell_sidebar.update(cx, |s, cx| s.toggle_sidebar(cx));
                        },
                    )),
            )
        })
        .when_some(
            props.active_doc_title,
            |this, (doc_title, is_unexported)| {
                this.child(
                    div()
                        .id("titlebar-active-doc")
                        .h_full()
                        .px_2()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .window_control_area(WindowControlArea::Drag)
                        .when(is_unexported, |row| {
                            row.child(
                                div()
                                    .w(px(6.0))
                                    .h(px(6.0))
                                    .rounded_full()
                                    .flex_shrink_0()
                                    .bg(to_gpui_hsla(tokens.accent)),
                            )
                        })
                        .child(
                            div()
                                .max_w(px(280.0))
                                .truncate()
                                .text_size(px(META_PX))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(to_gpui_hsla(tokens.ink))
                                .child(doc_title.to_owned()),
                        ),
                )
            },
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
            // Persistent always-reachable Settings & About trigger (focus handle bound directly
            // onto `Button("titlebar-settings-trigger")` so Enter/Space activates immediately)
            div()
                .id("titlebar-settings-trigger-slot")
                .h_full()
                .px_1()
                .flex()
                .flex_row()
                .items_center()
                .child(render_settings_popover(
                    props.shell,
                    props.material,
                    props.resolved,
                    props.font_probe_summary,
                    &props.settings_trigger_focus,
                )),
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
        .w(px(CAPTION_BUTTON_WIDTH))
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
