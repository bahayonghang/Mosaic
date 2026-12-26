//! Shared overlay input guard, layered `Escape` handler, and Seam 3 regression tests (`#3` AC5).
//!
//! Bridges `mosaic_core::overlay::OverlayStack` into the GPUI Kit Host Shell:
//! - Suppresses workspace shortcuts and external file drops whenever Settings, About, or any
//!   modal confirmation dialog is open.
//! - Dismisses ONLY the topmost overlay layer one level at a time on `Escape` (never closing
//!   Settings underneath a stacked modal dialog).
//! - Restores keyboard focus directly to `#2`'s persistent `32px` title-bar Settings trigger
//!   (`titlebar-settings-trigger`) when Settings (or standalone About) closes in both empty and
//!   non-empty Workspace states.

#[cfg(test)]
use std::any::Any;

#[cfg(test)]
use gpui_kit::ExternalPaths;
use gpui_kit::{App, FocusHandle, KeyDownEvent, Window};
use mosaic_core::overlay::{ConfirmDialogKind, OverlayDismissOutcome, OverlayLayer, OverlayStack};

/// Canonical element ID of `#2`'s persistent `32px` title-bar Settings & About trigger.
pub const TITLEBAR_SETTINGS_TRIGGER_ID: &str = "titlebar-settings-trigger";

/// Result of routing a window-level key-down event through [`OverlayInputGuard`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayKeyHandling {
    /// `Escape` dismissed the topmost overlay layer (focus restored when applicable).
    Dismissed(OverlayDismissOutcome),
    /// An overlay is active so workspace shortcuts must be suppressed.
    Suppressed,
    /// No overlay is active; workspace shortcuts may run normally.
    PassThrough,
}

/// Shared Host Shell input and file-drop guard backed by [`OverlayStack`] and `#2`'s
/// `titlebar-settings-trigger` [`FocusHandle`].
pub struct OverlayInputGuard {
    stack: OverlayStack,
    settings_trigger_focus: FocusHandle,
}

impl OverlayInputGuard {
    pub fn new(settings_trigger_focus: FocusHandle) -> Self {
        Self {
            stack: OverlayStack::new(),
            settings_trigger_focus,
        }
    }

    pub fn stack(&self) -> &OverlayStack {
        &self.stack
    }

    pub fn stack_mut(&mut self) -> &mut OverlayStack {
        &mut self.stack
    }

    pub fn settings_trigger_focus(&self) -> &FocusHandle {
        &self.settings_trigger_focus
    }

    /// Authoritative shared `overlay_active` state (`#3` AC5).
    pub fn is_overlay_active(&self) -> bool {
        self.stack.is_active()
    }

    /// Returns `true` only when no overlay is open and workspace shortcuts may execute.
    #[cfg(test)]
    pub fn allows_workspace_shortcuts(&self) -> bool {
        !self.stack.should_suppress_workspace_shortcuts()
    }

    /// Returns `true` only when no overlay is open and window file drops may be accepted.
    #[cfg(test)]
    pub fn allows_file_drops(&self) -> bool {
        !self.stack.should_suppress_file_drops()
    }

    pub fn open_settings(&mut self) {
        self.stack.open_settings();
    }

    pub fn open_about(&mut self) {
        self.stack.open_about();
    }

    pub fn open_confirm(&mut self, kind: ConfirmDialogKind) {
        self.stack.open_confirm(kind);
    }

    /// Captures window-level key events before workspace shortcuts run:
    /// - Plain `Escape` pops ONLY the topmost overlay layer one level at a time.
    /// - All other keys while any overlay is open return [`OverlayKeyHandling::Suppressed`] so
    ///   workspace shortcuts never fire underneath Settings, About, or ConfirmDialog.
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut App,
    ) -> OverlayKeyHandling {
        if !self.stack.is_active() {
            return OverlayKeyHandling::PassThrough;
        }
        if is_escape_key(event)
            && let Some(outcome) = self.dismiss_top_and_restore_focus(window, cx)
        {
            return OverlayKeyHandling::Dismissed(outcome);
        }
        OverlayKeyHandling::Suppressed
    }

    /// Dismisses ONLY the topmost overlay layer and restores keyboard focus to
    /// `titlebar-settings-trigger` when Settings or standalone About closes to an empty stack.
    pub fn dismiss_top_and_restore_focus(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<OverlayDismissOutcome> {
        handle_overlay_escape(&mut self.stack, &self.settings_trigger_focus, window, cx)
    }

    /// Explicitly closes Settings (e.g. via Settings' Close button) and restores focus to
    /// `titlebar-settings-trigger` when no other overlay remains active.
    pub fn close_settings_and_restore_focus(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<OverlayDismissOutcome> {
        let outcome = self.stack.close_settings()?;
        if outcome.restore_settings_trigger_focus {
            self.settings_trigger_focus.focus(window, cx);
        }
        Some(outcome)
    }
}

/// Returns `true` for an unmodified `Escape` keystroke.
pub fn is_escape_key(event: &KeyDownEvent) -> bool {
    let ks = &event.keystroke;
    ks.key.eq_ignore_ascii_case("escape")
        && !ks.modifiers.control
        && !ks.modifiers.alt
        && !ks.modifiers.platform
        && !ks.modifiers.shift
}

/// Shared GPUI `.can_drop(...)` predicate rejecting external file drops whenever any overlay
/// (`Settings`, `About`, or `ConfirmDialog`) is open.
#[cfg(test)]
pub fn can_accept_file_drop(stack: &OverlayStack, dragged: &dyn Any) -> bool {
    !stack.should_suppress_file_drops() && dragged.is::<ExternalPaths>()
}

/// Pops ONLY the topmost overlay layer one level at a time and restores keyboard focus to
/// `settings_trigger_focus` when Settings or standalone About returns to the base Workspace.
pub fn handle_overlay_escape(
    stack: &mut OverlayStack,
    settings_trigger_focus: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) -> Option<OverlayDismissOutcome> {
    let outcome = stack.dismiss_top()?;
    let restore_for_standalone_about =
        matches!(outcome.dismissed, OverlayLayer::About) && !stack.is_active();
    if outcome.restore_settings_trigger_focus || restore_for_standalone_about {
        settings_trigger_focus.focus(window, cx);
    }
    Some(outcome)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use gpui_kit::{
        App, AppContext as _, Context, Entity, ExternalPaths, FileDropEvent, FocusHandle,
        InputEvent as _, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _,
        Render, StatefulInteractiveElement as _, Styled as _, TestAppContext, Window,
        base::Root,
        component::popover::Popover,
        div, point, px, size,
        test::{TestSupportExt as _, TestWindowExt as _},
    };
    use mosaic_core::overlay::{ConfirmDialogKind, OverlayLayer};

    use crate::settings_popover::settings_trigger_button;

    use super::{
        OverlayInputGuard, OverlayKeyHandling, TITLEBAR_SETTINGS_TRIGGER_ID, can_accept_file_drop,
    };

    const HARNESS_POPOVER_CONTENT_ID: &str = "harness-settings-popover-content";

    struct OverlayGuardHarness {
        doc_count: usize,
        guard: OverlayInputGuard,
        workspace_focus: FocusHandle,
        overlay_focus: FocusHandle,
        shortcut_hits: usize,
        dropped_batches: Vec<Vec<PathBuf>>,
    }

    impl OverlayGuardHarness {
        fn new(doc_count: usize, cx: &mut Context<Self>) -> Self {
            Self {
                doc_count,
                guard: OverlayInputGuard::new(cx.focus_handle()),
                workspace_focus: cx.focus_handle(),
                overlay_focus: cx.focus_handle(),
                shortcut_hits: 0,
                dropped_batches: Vec::new(),
            }
        }
    }

    impl Render for OverlayGuardHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let stack_snapshot = self.guard.stack().clone();
            let overlay_active = self.guard.is_overlay_active();
            let doc_label = if self.doc_count == 0 {
                "empty-workspace"
            } else {
                "non-empty-workspace"
            };

            div()
                .id("harness-root")
                .size_full()
                .flex()
                .flex_col()
                .track_focus(&self.workspace_focus)
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    match this.guard.handle_key_down(event, window, cx) {
                        OverlayKeyHandling::Dismissed(_) => {
                            cx.stop_propagation();
                            cx.notify();
                        }
                        OverlayKeyHandling::Suppressed => {
                            cx.stop_propagation();
                        }
                        OverlayKeyHandling::PassThrough => {}
                    }
                }))
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                    if this.guard.allows_workspace_shortcuts()
                        && event.keystroke.modifiers.control
                        && matches!(event.keystroke.key.as_str(), "o" | "z" | "b")
                    {
                        this.shortcut_hits += 1;
                        cx.notify();
                    }
                }))
                // Persistent 32px titlebar trigger using the real production Popover + Button
                // with `settings_trigger_focus` attached directly onto `titlebar-settings-trigger`.
                .child(
                    div()
                        .id("harness-titlebar")
                        .w_full()
                        .h(px(32.0))
                        .flex()
                        .items_center()
                        .child(
                            Popover::new("harness-settings-popover")
                                .shadow_none()
                                .trigger(settings_trigger_button(
                                    self.guard.settings_trigger_focus(),
                                    &mosaic_core::theme::ThemeTokens::light(),
                                    Some(15.),
                                ))
                                .content(|_state, _window, _cx| {
                                    div()
                                        .id(HARNESS_POPOVER_CONTENT_ID)
                                        .test_support()
                                        .child("打开完整设置")
                                }),
                        ),
                )
                // Workspace drop target gated by shared overlay guard
                .child(
                    div()
                        .id("harness-workspace-stage")
                        .flex_1()
                        .w_full()
                        .aria_label(doc_label)
                        .test_support()
                        .can_drop(move |dragged, _window, _cx| {
                            can_accept_file_drop(&stack_snapshot, dragged)
                        })
                        .on_drop::<ExternalPaths>(cx.listener(
                            |this, paths: &ExternalPaths, _window, cx| {
                                if this.guard.allows_file_drops() {
                                    this.dropped_batches.push(paths.paths().to_vec());
                                    cx.notify();
                                }
                            },
                        ))
                        .child(if overlay_active {
                            div()
                                .id("harness-overlay-layer")
                                .size_full()
                                .track_focus(&self.overlay_focus)
                                .test_support()
                                .child("overlay-active")
                                .into_any_element()
                        } else {
                            div()
                                .id("harness-workspace-body")
                                .size_full()
                                .child(doc_label)
                                .into_any_element()
                        }),
                )
        }
    }

    fn dispatch_external_drop(window: &mut Window, cx: &mut App, file_name: &str) {
        let mut external = ExternalPaths::default();
        external.0.push(PathBuf::from(file_name));
        let drop_pos = point(px(300.0), px(300.0));

        window.dispatch_event(
            FileDropEvent::Entered {
                position: drop_pos,
                paths: external,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            FileDropEvent::Submit { position: drop_pos }.to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
        window.render_frame(cx);
    }

    fn open_harness(
        cx: &mut TestAppContext,
        doc_count: usize,
    ) -> (gpui_kit::WindowHandle<Root>, Entity<OverlayGuardHarness>) {
        cx.update(gpui_kit::init);
        let mut harness_entity = None;
        let handle = cx.open_window(size(px(900.0), px(600.0)), |window, cx| {
            let view = cx.new(|cx| OverlayGuardHarness::new(doc_count, cx));
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        (handle, harness_entity.expect("harness root entity"))
    }

    fn assert_layered_escape_and_focus_restore(cx: &mut TestAppContext, doc_count: usize) {
        let (handle, view) = open_harness(cx, doc_count);

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);

            // Baseline: focus workspace -> shortcuts & file drops work normally
            let ws_focus = view.read(cx).workspace_focus.clone();
            ws_focus.focus(window, cx);
            window.render_frame(cx);

            window.press("ctrl-o", cx);
            assert_eq!(view.read(cx).shortcut_hits, 1);

            dispatch_external_drop(window, cx, "sample.jpg");
            assert_eq!(view.read(cx).dropped_batches.len(), 1);

            // Open Settings and stack a modal ConfirmDialog above Settings
            view.update(cx, |this, cx| {
                this.guard.open_settings();
                this.guard.open_confirm(ConfirmDialogKind::ResetWorkspace {
                    total_count: doc_count.max(1),
                    unexported_count: 1,
                });
                cx.notify();
            });
            window.render_frame(cx);

            let overlay_focus = view.read(cx).overlay_focus.clone();
            overlay_focus.focus(window, cx);
            window.render_frame(cx);

            // While ConfirmDialog + Settings are open, shortcuts & file drops MUST be suppressed
            window.press("ctrl-o", cx);
            window.press("ctrl-z", cx);
            assert_eq!(
                view.read(cx).shortcut_hits,
                1,
                "shortcuts must be suppressed while ConfirmDialog + Settings are open"
            );
            dispatch_external_drop(window, cx, "blocked1.png");
            assert_eq!(
                view.read(cx).dropped_batches.len(),
                1,
                "file drops must be suppressed while ConfirmDialog + Settings are open"
            );

            // First Escape: MUST dismiss ONLY ConfirmDialog, keeping Settings open underneath
            window.press("escape", cx);
            let after_first = view.read(cx);
            assert!(
                after_first.guard.stack().confirm_dialog().is_none(),
                "ConfirmDialog must close on first Escape"
            );
            assert!(
                after_first.guard.stack().contains_settings(),
                "Settings MUST remain open underneath after dismissing ConfirmDialog"
            );
            assert_eq!(
                after_first.guard.stack().top(),
                Some(&OverlayLayer::Settings)
            );
            let trigger_focus = after_first.guard.settings_trigger_focus().clone();
            assert_ne!(
                window.focused(cx),
                Some(trigger_focus.clone()),
                "focus must NOT prematurely jump to titlebar trigger while Settings stays open"
            );

            // Shortcuts and file drops remain suppressed while Settings is still open
            window.press("ctrl-o", cx);
            assert_eq!(view.read(cx).shortcut_hits, 1);
            dispatch_external_drop(window, cx, "blocked2.png");
            assert_eq!(view.read(cx).dropped_batches.len(), 1);

            // Second Escape: MUST dismiss Settings and restore keyboard focus directly to
            // interactive Button("titlebar-settings-trigger") so Enter and Space open the Popover!
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(!view.read(cx).guard.is_overlay_active());
            assert_eq!(
                window.focused(cx),
                Some(trigger_focus.clone()),
                "dismissing Settings must restore keyboard focus to titlebar-settings-trigger (doc_count={doc_count})"
            );
            assert_eq!(
                window.find(TITLEBAR_SETTINGS_TRIGGER_ID).focused(),
                Some(true),
                "titlebar-settings-trigger Button must report focused=true"
            );

            // Pressing Enter immediately activates the restored trigger Button and opens Popover!
            assert!(window.try_find(HARNESS_POPOVER_CONTENT_ID).is_none());
            window.press("enter", cx);
            window.render_frame(cx);
            assert!(
                window.find(HARNESS_POPOVER_CONTENT_ID).visible(),
                "Enter on restored titlebar-settings-trigger MUST immediately open Popover (doc_count={doc_count})"
            );

            // Escape closes Popover and returns focus to trigger Button; Space opens it again!
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(window.try_find(HARNESS_POPOVER_CONTENT_ID).is_none());
            assert_eq!(window.focused(cx), Some(trigger_focus));

            window.press("space", cx);
            window.render_frame(cx);
            assert!(
                window.find(HARNESS_POPOVER_CONTENT_ID).visible(),
                "Space on restored titlebar-settings-trigger MUST immediately open Popover (doc_count={doc_count})"
            );
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(window.try_find(HARNESS_POPOVER_CONTENT_ID).is_none());

            // Workspace shortcuts & drops resume once all overlays are closed
            ws_focus.focus(window, cx);
            window.render_frame(cx);
            window.press("ctrl-o", cx);
            assert_eq!(view.read(cx).shortcut_hits, 2);
            dispatch_external_drop(window, cx, "accepted_after_close.png");
            assert_eq!(view.read(cx).dropped_batches.len(), 2);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn seam3_layered_escape_and_focus_restore_in_empty_workspace(cx: &mut TestAppContext) {
        assert_layered_escape_and_focus_restore(cx, 0);
    }

    #[gpui_kit::test]
    fn seam3_layered_escape_and_focus_restore_in_non_empty_workspace(cx: &mut TestAppContext) {
        assert_layered_escape_and_focus_restore(cx, 3);
    }

    #[gpui_kit::test]
    fn seam3_about_overlay_suppresses_inputs_and_restores_focus_on_escape(cx: &mut TestAppContext) {
        let (handle, view) = open_harness(cx, 1);

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);

            // Stack About over Settings
            view.update(cx, |this, cx| {
                this.guard.open_settings();
                this.guard.open_about();
                cx.notify();
            });
            window.render_frame(cx);

            let overlay_focus = view.read(cx).overlay_focus.clone();
            let trigger_focus = view.read(cx).guard.settings_trigger_focus().clone();
            overlay_focus.focus(window, cx);
            window.render_frame(cx);

            // Suppressed while About is open
            window.press("ctrl-o", cx);
            dispatch_external_drop(window, cx, "blocked_about.jpg");
            assert_eq!(view.read(cx).shortcut_hits, 0);
            assert_eq!(view.read(cx).dropped_batches.len(), 0);

            // First Escape closes About, leaving Settings open
            window.press("escape", cx);
            assert_eq!(
                view.read(cx).guard.stack().top(),
                Some(&OverlayLayer::Settings)
            );

            // Second Escape closes Settings and restores focus to titlebar-settings-trigger
            window.press("escape", cx);
            assert!(!view.read(cx).guard.is_overlay_active());
            assert_eq!(window.focused(cx), Some(trigger_focus.clone()));

            // Standalone About also suppresses inputs and restores focus to titlebar-settings-trigger
            let ws_focus = view.read(cx).workspace_focus.clone();
            ws_focus.focus(window, cx);
            view.update(cx, |this, cx| {
                this.guard.open_about();
                cx.notify();
            });
            window.render_frame(cx);
            overlay_focus.focus(window, cx);
            window.render_frame(cx);

            window.press("ctrl-o", cx);
            dispatch_external_drop(window, cx, "blocked_standalone_about.jpg");
            assert_eq!(view.read(cx).shortcut_hits, 0);
            assert_eq!(view.read(cx).dropped_batches.len(), 0);

            window.press("escape", cx);
            assert!(!view.read(cx).guard.is_overlay_active());
            assert_eq!(window.focused(cx), Some(trigger_focus));
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn seam3_explicit_settings_close_restores_focus_and_standalone_confirm_does_not_steal_trigger_focus(
        cx: &mut TestAppContext,
    ) {
        let (handle, view) = open_harness(cx, 2);

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);

            let ws_focus = view.read(cx).workspace_focus.clone();
            let overlay_focus = view.read(cx).overlay_focus.clone();
            let trigger_focus = view.read(cx).guard.settings_trigger_focus().clone();

            // Explicit Close button from Settings restores focus to titlebar-settings-trigger
            view.update(cx, |this, cx| {
                this.guard.open_settings();
                cx.notify();
            });
            window.render_frame(cx);
            overlay_focus.focus(window, cx);
            window.render_frame(cx);

            view.update(cx, |this, cx| {
                let outcome = this.guard.close_settings_and_restore_focus(window, cx);
                assert!(outcome.is_some_and(|o| o.restore_settings_trigger_focus));
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.focused(cx), Some(trigger_focus.clone()));

            // Standalone ConfirmDialog suppresses shortcuts/drops and closes without stealing focus to trigger
            ws_focus.focus(window, cx);
            view.update(cx, |this, cx| {
                this.guard.open_confirm(ConfirmDialogKind::CloseWindow {
                    unexported_count: 1,
                });
                cx.notify();
            });
            window.render_frame(cx);
            overlay_focus.focus(window, cx);
            window.render_frame(cx);

            window.press("ctrl-o", cx);
            dispatch_external_drop(window, cx, "blocked_confirm.jpg");
            assert_eq!(view.read(cx).shortcut_hits, 0);
            assert_eq!(view.read(cx).dropped_batches.len(), 0);

            window.press("escape", cx);
            assert!(!view.read(cx).guard.is_overlay_active());
            assert_ne!(window.focused(cx), Some(trigger_focus));
        })
        .unwrap();
    }
}
