//! Folder Tree sidebar host sizing, `0px` collapse/restore, always-reachable chrome toggle, and
//! Seam 3 headless GPUI regression tests (`#4`).

use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, Window,
    assets::IconName as LucideIcon,
    component::{
        Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
#[cfg(test)]
use gpui_kit::{KeyDownEvent, Keystroke};
use mosaic_core::theme::{
    SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, SIDEBAR_SPLITTER_WIDTH, SPACE_SM,
    ThemeTokens,
};

use crate::theme_bridge::to_gpui_hsla;

/// Stable element ID for the always-reachable chrome sidebar collapse/restore toggle button.
pub const SIDEBAR_TOGGLE_BUTTON_ID: &str = "chrome-sidebar-toggle";

/// Stable element ID for the Folder Tree sidebar container whose width collapses to `0px`.
pub const SIDEBAR_CONTAINER_ID: &str = "mosaic-sidebar-host";

/// Stable element ID for the sidebar drag-resize handle.
pub const SIDEBAR_RESIZE_HANDLE_ID: &str = "mosaic-sidebar-resize-handle";

/// Host-side width and collapse state for Mosaic's `FolderTree` sidebar (`180px..=420px`,
/// default `240px`, `0px` when collapsed while preserving prior expanded width).
#[derive(Debug, Clone, PartialEq)]
pub struct SidebarHostState {
    expanded_width: f32,
    collapsed: bool,
}

impl Default for SidebarHostState {
    fn default() -> Self {
        Self {
            expanded_width: SIDEBAR_DEFAULT_WIDTH,
            collapsed: false,
        }
    }
}

impl SidebarHostState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_collapsed(&self) -> bool {
        self.collapsed
    }

    pub fn expanded_width(&self) -> f32 {
        self.expanded_width
    }

    /// Returns `0.0` when collapsed, or the clamped expanded width (`180.0..=420.0`) when open.
    pub fn effective_width(&self) -> f32 {
        if self.collapsed {
            0.0
        } else {
            self.expanded_width
        }
    }

    /// Fit the rail to this frame without overwriting the user's preferred width.
    pub(crate) fn for_window(&self, client: f32) -> Self {
        let limit = client - SIDEBAR_SPLITTER_WIDTH - crate::toolbar::MIN_TOOLBAR_WIDTH;
        Self {
            expanded_width: self.expanded_width.min(limit.max(SIDEBAR_MIN_WIDTH)),
            collapsed: self.collapsed,
        }
    }

    /// Available editor width after both parts of the resizable rail.
    pub fn editor_width(&self, client: f32) -> f32 {
        if self.collapsed {
            client
        } else {
            (client - self.expanded_width - SIDEBAR_SPLITTER_WIDTH).max(0.0)
        }
    }

    /// Clamp the restored width independently of the collapsed state.
    pub fn set_width(&mut self, width: f32) {
        if width.is_finite() {
            self.expanded_width = width.clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
        }
    }

    /// Adjusts the expanded sidebar width by `delta_px`, clamped to `180px..=420px`.
    #[cfg(test)]
    pub fn resize_by(&mut self, delta_px: f32) {
        if delta_px.is_finite() {
            self.set_width(self.expanded_width + delta_px);
        }
    }

    /// Collapses the sidebar to `0px` while preserving `expanded_width`.
    #[cfg(test)]
    pub fn collapse(&mut self) {
        self.collapsed = true;
    }

    /// Restores the sidebar to its prior `expanded_width`.
    #[cfg(test)]
    pub fn restore(&mut self) {
        self.collapsed = false;
    }

    /// Toggles collapsed/expanded state while preserving `expanded_width`.
    pub fn toggle(&mut self) {
        self.collapsed = !self.collapsed;
    }

    /// Matches the `Ctrl+B` sidebar toggle shortcut (no Alt/Shift).
    #[cfg(test)]
    pub fn is_toggle_shortcut(keystroke: &Keystroke) -> bool {
        keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.shift
            && keystroke.key.eq_ignore_ascii_case("b")
    }

    /// Handles `Ctrl+B` when no overlay (`Settings` / `ConfirmDialog`) is active.
    #[cfg(test)]
    pub fn handle_key_down(&mut self, event: &KeyDownEvent, overlay_active: bool) -> bool {
        if overlay_active || !Self::is_toggle_shortcut(&event.keystroke) {
            return false;
        }
        self.toggle();
        true
    }
}

/// Renders the always-reachable window-chrome button that collapses or restores the sidebar.
///
/// Uses `gpui_kit::component::Button` with desktop arrow cursor (`DA15`, zero `.cursor_pointer()`),
/// built-in keyboard focus (`Tab` / `Enter` / `Space`), and accessible naming.
pub fn render_sidebar_chrome_toggle(
    collapsed: bool,
    tokens: &ThemeTokens,
    label_size: Option<f32>,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let icon = if collapsed {
        LucideIcon::PanelLeftOpen
    } else {
        LucideIcon::PanelLeftClose
    };
    let label = if collapsed {
        "展开侧边栏"
    } else {
        "收起侧边栏"
    };

    let button = Button::new(SIDEBAR_TOGGLE_BUTTON_ID)
        .ghost()
        .with_size(px(22.0))
        .h(px(28.0))
        .icon(Icon::new(icon))
        .when_some(label_size, |b, em| {
            b.px(px(SPACE_SM))
                .child(crate::toolbar::command::label(label, em))
        })
        .when(label_size.is_none(), |b| b.w(px(32.0)))
        .on_click(move |_, window, cx| on_toggle(window, cx));
    crate::toolbar::command::HintedButton::new(SIDEBAR_TOGGLE_BUTTON_ID, button, label, tokens)
        .below_commands()
        .into_any_element()
}

/// Renders the sidebar host container sized to `0px` when collapsed or `expanded_width` when open.
pub fn render_sidebar_container(
    state: &SidebarHostState,
    tokens: &ThemeTokens,
    content: AnyElement,
) -> AnyElement {
    let width = state.effective_width();
    let collapsed = state.is_collapsed();

    div()
        .id(SIDEBAR_CONTAINER_ID)
        .h_full()
        .w(px(width))
        .flex()
        .flex_shrink_0()
        .overflow_hidden()
        .bg(to_gpui_hsla(tokens.bar_bg))
        .when(!collapsed, |this| {
            this.border_r_1()
                .border_color(to_gpui_hsla(tokens.divider))
                .child(content)
        })
        .into_any_element()
}

/// Renders a crisp `4px` resize rail positioned beside an expanded sidebar.
pub fn render_sidebar_resize_handle(tokens: &ThemeTokens) -> AnyElement {
    let hover_accent = to_gpui_hsla(tokens.accent);
    div()
        .id(SIDEBAR_RESIZE_HANDLE_ID)
        .w(px(SIDEBAR_SPLITTER_WIDTH))
        .h_full()
        .flex_shrink_0()
        .cursor_col_resize()
        .hover(move |s| s.bg(hover_accent))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
        KeyDownEvent, ParentElement as _, Render, Styled as _, TestAppContext, Window,
        base::Root,
        div, px, size,
        test::{TestSupportExt as _, TestWindowExt as _},
    };
    use mosaic_core::theme::{
        SIDEBAR_DEFAULT_WIDTH, SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, ThemeTokens,
    };

    use super::{
        SIDEBAR_CONTAINER_ID, SIDEBAR_TOGGLE_BUTTON_ID, SidebarHostState,
        render_sidebar_chrome_toggle,
    };

    #[test]
    fn sidebar_width_clamps_to_180_through_420_and_preserves_width_across_collapse_restore() {
        let mut state = SidebarHostState::new();
        assert_eq!(state.effective_width(), SIDEBAR_DEFAULT_WIDTH);

        state.set_width(50.0);
        assert_eq!(state.expanded_width(), SIDEBAR_MIN_WIDTH);
        state.set_width(999.0);
        assert_eq!(state.expanded_width(), SIDEBAR_MAX_WIDTH);
        let narrow = state.for_window(640.);
        assert!(narrow.effective_width() < SIDEBAR_MAX_WIDTH);
        assert_eq!(state.for_window(900.).effective_width(), SIDEBAR_MAX_WIDTH);

        state.set_width(300.0);
        state.resize_by(24.0);
        assert_eq!(state.effective_width(), 324.0);

        state.collapse();
        assert!(state.is_collapsed());
        assert_eq!(state.effective_width(), 0.0);
        assert_eq!(state.expanded_width(), 324.0);

        state.restore();
        assert!(!state.is_collapsed());
        assert_eq!(state.effective_width(), 324.0);
    }

    struct SidebarHarness {
        sidebar: SidebarHostState,
        overlay_active: bool,
        focus_handle: FocusHandle,
    }

    impl Focusable for SidebarHarness {
        fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
            self.focus_handle.clone()
        }
    }

    impl Render for SidebarHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let weak = cx.weak_entity();
            let collapsed = self.sidebar.is_collapsed();
            let width = self.sidebar.effective_width();

            div()
                .id("sidebar-harness-root")
                .size_full()
                .flex()
                .flex_col()
                .track_focus(&self.focus_handle)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                    if this.sidebar.handle_key_down(event, this.overlay_active) {
                        cx.notify();
                    }
                }))
                .child(
                    // Always-reachable top chrome bar containing the sidebar toggle button
                    div()
                        .id("harness-chrome")
                        .w_full()
                        .h(px(32.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .px_2()
                        .child(render_sidebar_chrome_toggle(
                            collapsed,
                            &tokens,
                            Some(15.),
                            move |_window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.sidebar.toggle();
                                    cx.notify();
                                });
                            },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .flex_row()
                        .child(
                            div()
                                .id(SIDEBAR_CONTAINER_ID)
                                .test_support()
                                .w(px(width))
                                .h_full()
                                .overflow_hidden()
                                .flex_shrink_0(),
                        )
                        .child(div().id("harness-canvas").flex_1().h_full()),
                )
        }
    }

    /// Seam 3 headless GPUI regression test (`#4` AC4):
    /// Collapses sidebar to `0px`, verifies width is `0px` while chrome restore button remains
    /// reachable, restores via toggle click AND via `Ctrl+B` shortcut, and verifies width returns
    /// cleanly to prior expanded width while respecting `overlay_active`.
    #[gpui_kit::test]
    fn seam3_sidebar_collapses_to_0px_and_restores_via_chrome_toggle_and_ctrl_b(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let mut harness_entity = None;
        let window_handle = cx.open_window(size(px(960.0), px(640.0)), |window, cx| {
            let view = cx.new(|cx| {
                let mut sidebar = SidebarHostState::new();
                sidebar.set_width(310.0);
                SidebarHarness {
                    sidebar,
                    overlay_active: false,
                    focus_handle: cx.focus_handle(),
                }
            });
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("harness mounted");

        cx.update_window(window_handle.into(), |_, window, cx| {
            let focus = harness.read(cx).focus_handle.clone();
            window.focus(&focus, cx);
            window.render_frame(cx);

            // 1. Starts expanded at prior width 310px.
            assert_eq!(
                window.find(SIDEBAR_CONTAINER_ID).bounds().size.width,
                px(310.0)
            );
            assert!(window.find(SIDEBAR_TOGGLE_BUTTON_ID).visible());

            // 2. Click chrome toggle -> collapses cleanly to 0px while chrome restore stays reachable.
            window.click(SIDEBAR_TOGGLE_BUTTON_ID, cx);
            assert_eq!(
                window.find(SIDEBAR_CONTAINER_ID).bounds().size.width,
                px(0.0)
            );
            let restore_btn = window.find(SIDEBAR_TOGGLE_BUTTON_ID);
            assert!(restore_btn.visible());
            assert!(restore_btn.bounds().size.width > px(0.0));

            // 3. Click chrome restore button -> returns cleanly to 310px.
            window.click(SIDEBAR_TOGGLE_BUTTON_ID, cx);
            assert_eq!(
                window.find(SIDEBAR_CONTAINER_ID).bounds().size.width,
                px(310.0)
            );

            // 4. Focus root and press Ctrl+B -> collapses to 0px, press Ctrl+B again -> restores to 310px.
            window.focus(&focus, cx);
            window.press("ctrl-b", cx);
            assert_eq!(
                window.find(SIDEBAR_CONTAINER_ID).bounds().size.width,
                px(0.0)
            );
            window.press("ctrl-b", cx);
            assert_eq!(
                window.find(SIDEBAR_CONTAINER_ID).bounds().size.width,
                px(310.0)
            );

            // 5. While an overlay is active, Ctrl+B is suppressed.
            harness.update(cx, |this, _| this.overlay_active = true);
            window.render_frame(cx);
            window.press("ctrl-b", cx);
            assert_eq!(
                window.find(SIDEBAR_CONTAINER_ID).bounds().size.width,
                px(310.0)
            );
        })
        .unwrap();
    }
}
