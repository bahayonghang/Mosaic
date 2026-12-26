//! Uncached `32px` custom Windows title bar with `PixelMark`, continuous drag strip, persistent
//! Settings launcher, and `46×32` native Windows 11 Snap Layouts controls.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::{
    AnyElement, App, ClickEvent, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Role, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, WindowControlArea, anchored,
    assets::IconName as LucideIcon,
    component::{
        Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    deferred, div, point,
    prelude::FluentBuilder as _,
    px,
};
use mosaic_core::{
    material::ResolvedMaterial,
    theme::{
        BODY_LINE_HEIGHT, CAPTION_BUTTON_WIDTH, RADIUS_CONTROL, SPACE_MD, SPACE_SM,
        TITLEBAR_HEIGHT, ThemeTokens,
    },
};

use crate::{
    overlay_guard::TITLEBAR_SETTINGS_TRIGGER_ID,
    pixel_mark::pixel_mark_sm,
    shell::MosaicShell,
    sidebar_host::render_sidebar_chrome_toggle,
    theme_bridge::to_gpui_hsla,
    toolbar::command::{HintedButton, label, text_metrics},
};

/// Snapshot of shell state needed to paint the uncached `32px` title bar.
pub struct TitleBarProps<'a> {
    pub shell: WeakEntity<MosaicShell>,
    pub resolved: &'a ResolvedMaterial,
    pub overlay_active: bool,
    pub settings_trigger_focus: FocusHandle,
    pub has_open_documents: bool,
    pub sidebar_collapsed: bool,
    pub active_doc_title: Option<(&'a str, bool)>,
}

fn active_name(
    name: &str,
    unexported: bool,
    em: f32,
    tokens: &ThemeTokens,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let state = window.use_keyed_state("titlebar-name-state", cx, |_, cx| {
        (cx.focus_handle().tab_stop(true), false)
    });
    let (focus, hovered) = state.read(cx);
    let reveal = *hovered || focus.is_focused(window);
    let focus = focus.clone();
    let name: SharedString = name.to_owned().into();
    let text_fits = em * BODY_LINE_HEIGHT <= TITLEBAR_HEIGHT - 2.0
        && text_metrics(window, name.clone(), em, FontWeight::SEMIBOLD).1 <= TITLEBAR_HEIGHT - 2.0;
    let color = to_gpui_hsla(tokens.accent);
    div()
        .id("titlebar-active-doc")
        .role(Role::Label)
        .aria_label(name.clone())
        .h_full()
        .min_w_0()
        .flex_1()
        .flex()
        .items_center()
        .gap(px(SPACE_SM))
        .px(px(SPACE_SM))
        .window_control_area(WindowControlArea::Drag)
        .focus(move |s| s.border_b_2().border_color(color))
        .on_hover(move |hover, _, cx| {
            state.update(cx, |(_, active), cx| {
                *active = *hover;
                cx.notify();
            })
        })
        .when(unexported, |row| {
            row.child(
                div()
                    .id("titlebar-unexported")
                    .role(Role::Status)
                    .aria_label("已编辑未导出")
                    .size(px(8.0))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(color)
                    .test_support(),
            )
        })
        .when(text_fits, |row| {
            row.child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(em))
                    .child(name.clone()),
            )
        })
        .when(!text_fits, |row| {
            row.child(Icon::new(IconName::File).with_size(px(16.0)))
        })
        .when(reveal, |row| {
            let scroll =
                window.use_keyed_state("titlebar-name-scroll", cx, |_, _| ScrollHandle::new());
            let scroll = scroll.read(cx).clone();
            let keys = scroll.clone();
            let hint_top = crate::toolbar::caption_hint_top(window);
            row.on_key_down(move |event, window, cx| {
                let step = px(em * BODY_LINE_HEIGHT);
                let y = match event.keystroke.key.as_str() {
                    "up" => keys.offset().y + step,
                    "down" => keys.offset().y - step,
                    _ => return,
                };
                keys.set_offset(point(px(0.), y.clamp(-keys.max_offset().y, px(0.))));
                window.refresh();
                cx.stop_propagation();
            })
            .child(deferred(
                anchored()
                    .position(point(px(48.0), px(hint_top)))
                    .snap_to_window()
                    .child(
                        div()
                            .id("titlebar-full-name")
                            .role(Role::Tooltip)
                            .aria_label(name.clone())
                            .max_w(window.viewport_size().width - px(96.0))
                            .max_h(window.viewport_size().height - px(hint_top + SPACE_SM))
                            .overflow_y_scroll()
                            .track_scroll(&scroll)
                            .occlude()
                            .px(px(SPACE_MD))
                            .py(px(SPACE_SM))
                            .whitespace_normal()
                            .text_size(px(em))
                            .bg(to_gpui_hsla(tokens.flyout_bg))
                            .border_1()
                            .shadow_none()
                            .border_color(to_gpui_hsla(tokens.flyout_border))
                            .rounded(px(RADIUS_CONTROL))
                            .child(div().id("titlebar-name-text").child(name).test_support())
                            .test_support(),
                    ),
            ))
        })
        .test_support()
        .track_focus(&focus)
        .into_any_element()
}

/// The title and every caption hitbox are rebuilt for each frame. Never reserve a border
/// inside the caption row: even a one-pixel inset shortens the Windows snap target.
pub fn render_title_bar(props: TitleBarProps<'_>, window: &mut Window, cx: &mut App) -> AnyElement {
    let tokens = props.resolved.tokens;
    let is_maximized = window.is_maximized();
    let em = f32::from(window.rem_size());
    let room = f32::from(window.viewport_size().width) - 3.0 * CAPTION_BUTTON_WIDTH;
    let (settings_width, settings_height) = text_metrics(window, "设置", em, FontWeight::NORMAL);
    let (sidebar_width, sidebar_height) = if props.has_open_documents {
        let text = if props.sidebar_collapsed {
            "展开侧边栏"
        } else {
            "收起侧边栏"
        };
        text_metrics(window, text, em, FontWeight::NORMAL)
    } else {
        (0.0, 0.0)
    };
    let labels = ((em * BODY_LINE_HEIGHT)
        .max(settings_height)
        .max(sidebar_height)
        <= 28.0
        && room >= 320.0 + sidebar_width + settings_width)
        .then_some(em);
    div()
        .id("mosaic-title-bar")
        .w_full()
        .h(px(TITLEBAR_HEIGHT))
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .bg(to_gpui_hsla(tokens.bar_bg))
        .text_color(to_gpui_hsla(tokens.ink))
        .child(
            div()
                .id("titlebar-brand")
                .h_full()
                .flex_shrink_0()
                .pl(px(SPACE_MD))
                .pr(px(SPACE_SM))
                .flex()
                .items_center()
                .gap(px(SPACE_SM))
                .window_control_area(WindowControlArea::Drag)
                .child(pixel_mark_sm(&tokens))
                .when(!props.has_open_documents && labels.is_some(), |brand| {
                    brand.child(
                        div()
                            .text_size(px(em))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Mosaic"),
                    )
                }),
        )
        .when(props.has_open_documents, |row| {
            let shell = props.shell.clone();
            row.child(render_sidebar_chrome_toggle(
                props.sidebar_collapsed,
                &tokens,
                labels,
                move |_, cx| {
                    let _ = shell.update(cx, |s, cx| s.toggle_sidebar(cx));
                },
            ))
        })
        .when_some(props.active_doc_title, |row, (name, unexported)| {
            row.child(active_name(name, unexported, em, &tokens, window, cx))
        })
        .child(
            div()
                .id("titlebar-drag-strip")
                .min_w(px(96.0))
                .h_full()
                .flex_shrink_0()
                .when(props.active_doc_title.is_none(), |s| s.flex_1())
                .window_control_area(WindowControlArea::Drag)
                .when(!cfg!(target_os = "windows"), |this| {
                    this.on_click(|event: &ClickEvent, window, _| {
                        if event.click_count() == 2 {
                            window.zoom_window();
                        }
                    })
                })
                .test_support(),
        )
        .when(!props.overlay_active, |row| {
            let shell = props.shell.clone();
            let button = Button::new(TITLEBAR_SETTINGS_TRIGGER_ID)
                .ghost()
                .with_size(px(22.0))
                .h(px(28.0))
                .icon(Icon::new(LucideIcon::Settings))
                .when_some(labels, |b, em| b.px(px(SPACE_SM)).child(label("设置", em)))
                .when(labels.is_none(), |b| b.w(px(32.0)))
                .on_click(move |_, window, cx| {
                    let _ = shell.update(cx, |s, cx| s.open_settings(window, cx));
                });
            row.child(
                HintedButton::new(TITLEBAR_SETTINGS_TRIGGER_ID, button, "设置", &tokens)
                    .when(props.has_open_documents, HintedButton::below_commands)
                    .track_focus(&props.settings_trigger_focus),
            )
        })
        .child(
            div()
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .flex_shrink_0()
                .child(render_caption_button(
                    "caption-minimize",
                    "最小化",
                    IconName::WindowMinimize,
                    WindowControlArea::Min,
                    None,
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
                    None,
                    &tokens,
                ))
                .child(render_caption_button(
                    "caption-close",
                    "关闭",
                    IconName::WindowClose,
                    WindowControlArea::Close,
                    Some(props.shell),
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
    close_target: Option<WeakEntity<MosaicShell>>,
    tokens: &ThemeTokens,
) -> AnyElement {
    let is_close = matches!(area, WindowControlArea::Close);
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
                    WindowControlArea::Close => {
                        if let Some(shell) = &close_target
                            && let Ok(true) =
                                shell.update(cx, |s, cx| s.handle_window_should_close(window, cx))
                        {
                            window.remove_window();
                        }
                    }
                    WindowControlArea::Drag => {}
                }
            })
        })
        .child(Icon::new(icon).with_size(px(12.0)))
        .test_support()
        .into_any_element()
}
