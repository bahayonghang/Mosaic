//! Shared chrome button hints. GPUI Kit's built-in tooltip only listens to the pointer.

use crate::theme_bridge::to_gpui_hsla;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::{
    App, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, Styled as _, Window, anchored,
    component::{Selectable, button::Button},
    deferred, div, point,
    prelude::FluentBuilder as _,
    px,
};
use mosaic_core::theme::{RADIUS_CONTROL, ThemeTokens};

/// Measure with the current root's font, fallback families and OpenType features.
pub(crate) fn text_width(window: &Window, text: &'static str, size: f32) -> f32 {
    let mut style = window.text_style();
    style.font_weight = FontWeight::SEMIBOLD;
    f32::from(
        window
            .text_system()
            .shape_line(text.into(), px(size), &[style.to_run(text.len())], None)
            .width,
    )
    .ceil()
}

/// The content of a Kit button otherwise inherits the button variant's smaller text size.
pub(crate) fn label(text: &'static str, em: f32) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(px(em))
        .child(text)
}

#[derive(IntoElement)]
pub(crate) struct HintedButton {
    id: &'static str,
    button: Button,
    hint: SharedString,
    tokens: ThemeTokens,
    focus: Option<FocusHandle>,
}

impl HintedButton {
    pub fn new(
        id: &'static str,
        button: Button,
        hint: impl Into<SharedString>,
        tokens: &ThemeTokens,
    ) -> Self {
        let hint = hint.into();
        Self {
            id,
            button: button.accessibility_label(hint.clone()),
            hint,
            tokens: *tokens,
            focus: None,
        }
    }

    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus = Some(handle.clone());
        self
    }
}

impl Selectable for HintedButton {
    fn selected(mut self, selected: bool) -> Self {
        self.button = self.button.open(selected);
        self
    }
    fn is_selected(&self) -> bool {
        self.button.is_open()
    }
}

impl RenderOnce for HintedButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id, cx, |_, cx| (cx.focus_handle(), false));
        let (handle, hovered) = state.read(cx);
        let focus = self.focus.as_ref().unwrap_or(handle);
        let show = !self.button.is_open() && (*hovered || focus.is_focused(window));
        let button = self
            .button
            .track_focus(focus)
            .on_hover(move |hovered, _, cx| {
                state.update(cx, |(_, active), cx| {
                    if *active != *hovered {
                        *active = *hovered;
                        cx.notify();
                    }
                });
            });
        let tokens = self.tokens;
        div()
            .relative()
            .flex()
            .flex_shrink_0()
            .child(button)
            .when(show, |row| {
                let hint = div()
                    .id((self.id, 1usize))
                    .role(Role::Tooltip)
                    .aria_label(self.hint.clone())
                    .max_w(window.viewport_size().width - px(32.0))
                    .bg(to_gpui_hsla(tokens.flyout_bg))
                    .shadow_none()
                    .border_1()
                    .border_color(to_gpui_hsla(tokens.flyout_border))
                    .rounded(px(RADIUS_CONTROL))
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_color(to_gpui_hsla(tokens.ink))
                    .text_size(window.rem_size())
                    .font_weight(FontWeight::NORMAL)
                    .child(self.hint);
                row.child(deferred(
                    anchored()
                        .snap_to_window()
                        .offset(point(px(0.0), window.rem_size().max(px(20.0)) * 2.0))
                        .child(super::finish_toolbar_element(hint)),
                ))
            })
    }
}
