//! Focus and keyboard boundary between the workbench and Embedded NSH Surfaces.

use gpui_kit::{App, FocusHandle, KeyDownEvent, Window};
use mosaic_core::overlay::{ConfirmDialogKind, OverlayDismissOutcome, OverlayStack};

pub const TITLEBAR_SETTINGS_TRIGGER_ID: &str = "titlebar-settings-trigger";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayKeyHandling {
    Dismissed(OverlayDismissOutcome),
    /// The active NSH surface owns this keystroke, never a workspace shortcut.
    Suppressed,
    PassThrough,
}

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

    pub fn is_overlay_active(&self) -> bool {
        self.stack.is_active()
    }

    pub fn open_settings(&mut self) {
        self.stack.open_settings();
    }

    pub fn open_confirm(&mut self, kind: ConfirmDialogKind) {
        self.stack.open_confirm(kind);
    }

    /// Only the host's modal is dismissed here. Settings must receive Escape itself so
    /// nested controls and text inputs can handle it before posting a Close action.
    pub fn handle_key_down(&mut self, event: &KeyDownEvent) -> OverlayKeyHandling {
        if !self.stack.is_active() {
            return OverlayKeyHandling::PassThrough;
        }
        if self.stack.confirm_dialog().is_some()
            && !event.is_held
            && event.keystroke.key == "escape"
            && event.keystroke.modifiers == Default::default()
            && let Some(outcome) = self.stack.dismiss_top()
        {
            return OverlayKeyHandling::Dismissed(outcome);
        }
        OverlayKeyHandling::Suppressed
    }

    pub fn close_settings_and_restore_focus(&mut self, window: &mut Window, cx: &mut App) {
        if let Some(outcome) = self.stack.close_settings()
            && outcome.restore_settings_trigger_focus
        {
            self.settings_trigger_focus.focus(window, cx);
        }
    }
}
