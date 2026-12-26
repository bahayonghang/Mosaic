//! Shared chrome button hints. GPUI Kit's built-in tooltip only listens to the pointer.

use crate::theme_bridge::to_gpui_hsla;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::{
    App, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, SharedString, Styled as _, Window, anchored,
    component::{Selectable, button::Button},
    deferred, div, point,
    prelude::FluentBuilder as _,
    px, relative,
};
use mosaic_core::theme::{
    BODY_LINE_HEIGHT, RADIUS_CONTROL, SPACE_LG, SPACE_SM, SPACE_XS, ThemeTokens,
};

/// Shape through the current root (including tnum and verified fallbacks).
/// DirectWrite's line box only reports the requested face, not taller fallback runs.
pub(crate) fn text_metrics(
    window: &Window,
    text: impl Into<SharedString>,
    size: f32,
    weight: FontWeight,
) -> (f32, f32) {
    let mut style = window.text_style();
    style.font_weight = weight;
    let text = text.into();
    let run = style.to_run(text.len());
    let system = window.text_system();
    let size = px(size);
    let line = system.layout_line(text, size, &[run], None);
    let mut ascent = line.ascent;
    let mut descent = line.descent.abs();
    for run in &line.runs {
        ascent = ascent.max(system.ascent(run.font_id, size));
        descent = descent.max(system.descent(run.font_id, size).abs());
    }
    (
        f32::from(line.width).ceil(),
        f32::from(ascent + descent).ceil(),
    )
}

pub(crate) fn text_width(
    window: &Window,
    text: &'static str,
    size: f32,
    weight: FontWeight,
) -> f32 {
    text_metrics(window, text, size, weight).0
}

/// The content of a Kit button otherwise inherits the button variant's smaller text size.
pub(crate) fn label(text: &'static str, em: f32) -> impl IntoElement {
    div()
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_size(px(em))
        .line_height(relative(BODY_LINE_HEIGHT))
        .child(text)
}

#[derive(IntoElement)]
pub(crate) struct HintedButton {
    id: &'static str,
    button: Button,
    hint: SharedString,
    tokens: ThemeTokens,
    focus: Option<FocusHandle>,
    below_commands: bool,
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
            below_commands: false,
        }
    }

    pub fn hint(mut self, hint: &'static str) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn below_commands(mut self) -> Self {
        self.below_commands = true;
        self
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
        let state = window.use_keyed_state(self.id, cx, |_, cx| {
            (
                self.focus.clone().unwrap_or_else(|| cx.focus_handle()),
                false,
            )
        });
        let (handle, hovered) = state.read(cx);
        let focus = self.focus.as_ref().unwrap_or(handle);
        let show = !self.button.is_open() && (*hovered || focus.is_focused(window));
        let button = self.button.track_focus(focus);
        let tokens = self.tokens;
        // Kit suppresses Button::on_hover when disabled. Explain the icon without
        // making a locked command clickable or adding it to the tab order.
        div()
            .id((self.id, 2usize))
            .relative()
            .flex()
            .flex_shrink_0()
            .on_hover(move |hovered, _, cx| {
                state.update(cx, |(_, active), cx| {
                    if *active != *hovered {
                        *active = *hovered;
                        cx.notify();
                    }
                });
            })
            .child(button)
            .when(show, |row| {
                let hint = div()
                    .id((self.id, 1usize))
                    .role(Role::Tooltip)
                    .aria_label(self.hint.clone())
                    .max_w(window.viewport_size().width - px(2.0 * SPACE_LG))
                    .bg(to_gpui_hsla(tokens.flyout_bg))
                    .shadow_none()
                    .border_1()
                    .border_color(to_gpui_hsla(tokens.flyout_border))
                    .rounded(px(RADIUS_CONTROL))
                    .px(px(SPACE_SM))
                    .py(px(SPACE_XS))
                    .text_color(to_gpui_hsla(tokens.ink))
                    .text_size(window.rem_size())
                    .line_height(relative(BODY_LINE_HEIGHT))
                    .font_weight(FontWeight::NORMAL)
                    .child(self.hint);
                let top = if self.below_commands {
                    px(super::caption_hint_top(window.rem_size().into()))
                } else {
                    window.rem_size().max(px(20.0)) * 2.0
                };
                row.child(deferred(
                    anchored()
                        .snap_to_window()
                        .offset(point(px(0.0), top))
                        .child(super::finish_toolbar_element(hint)),
                ))
            })
    }
}
