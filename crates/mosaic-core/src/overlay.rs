//! Shared layered overlay stack and `overlay_active` input guard (`#3`, `#4`, `#6`, `#7`).
//!
//! Governs Settings and modal confirmation dialogs with deterministic z-order
//! (`ConfirmDialog` always above `Settings`), single-level `Escape` dismissal,
//! workspace shortcut/file-drop suppression, and focus restoration back to `#2`'s persistent
//! `32px` title-bar Settings trigger.

use serde::{Deserialize, Serialize};

/// Modal confirmation dialog payload hosted above any other overlay layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConfirmDialogKind {
    /// Confirm removing a single document in **Unexported State**.
    RemoveDocument { doc_id: String, file_name: String },
    /// Confirm resetting the entire **Workspace** when at least one document is unexported.
    ResetWorkspace {
        total_count: usize,
        unexported_count: usize,
    },
    /// Confirm closing the application window when at least one document is unexported.
    CloseWindow { unexported_count: usize },
}

/// Overlay layer managed by the Host Shell.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverlayLayer {
    Settings,
    ConfirmDialog(ConfirmDialogKind),
}

impl OverlayLayer {
    /// Deterministic z-order priority: modal confirmation dialogs always sit above Settings.
    const fn priority(&self) -> u8 {
        match self {
            Self::Settings => 0,
            Self::ConfirmDialog(_) => 1,
        }
    }

    const fn same_slot(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Settings, Self::Settings) | (Self::ConfirmDialog(_), Self::ConfirmDialog(_))
        )
    }
}

/// Outcome of dismissing the topmost overlay layer via `Escape` or explicit close.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayDismissOutcome {
    pub dismissed: OverlayLayer,
    /// `true` when keyboard focus must return to `#2`'s persistent title-bar Settings trigger.
    pub restore_settings_trigger_focus: bool,
}

/// Ordered stack of active overlays driving Mosaic's shared `overlay_active` input guard.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverlayStack {
    layers: Vec<OverlayLayer>,
}

impl OverlayStack {
    pub fn new() -> Self {
        Self::default()
    }

    /// Authoritative shared `overlay_active` guard (`#3` / `#4` / `#6`).
    pub fn is_active(&self) -> bool {
        !self.layers.is_empty()
    }

    /// Suppresses global workspace shortcuts whenever any overlay is open.
    pub fn should_suppress_workspace_shortcuts(&self) -> bool {
        self.is_active()
    }

    /// Suppresses window-level file/folder drops whenever any overlay is open.
    pub fn should_suppress_file_drops(&self) -> bool {
        self.is_active()
    }

    /// Returns the topmost overlay layer, if any.
    pub fn top(&self) -> Option<&OverlayLayer> {
        self.layers.last()
    }

    /// Returns all active layers from bottom to top.
    pub fn layers(&self) -> &[OverlayLayer] {
        &self.layers
    }

    pub fn contains_settings(&self) -> bool {
        self.layers
            .iter()
            .any(|layer| matches!(layer, OverlayLayer::Settings))
    }

    pub fn confirm_dialog(&self) -> Option<&ConfirmDialogKind> {
        self.layers.iter().rev().find_map(|layer| match layer {
            OverlayLayer::ConfirmDialog(kind) => Some(kind),
            _ => None,
        })
    }

    /// Pushes or replaces a layer while preserving strict z-order (`ConfirmDialog` > `Settings`).
    pub fn push(&mut self, layer: OverlayLayer) {
        self.layers.retain(|existing| !existing.same_slot(&layer));
        self.layers.push(layer);
        self.layers.sort_by_key(OverlayLayer::priority);
    }

    pub fn open_settings(&mut self) {
        self.push(OverlayLayer::Settings);
    }

    pub fn open_confirm(&mut self, kind: ConfirmDialogKind) {
        self.push(OverlayLayer::ConfirmDialog(kind));
    }

    /// Dismisses ONLY the topmost overlay layer one level at a time (`Escape` contract).
    pub fn dismiss_top(&mut self) -> Option<OverlayDismissOutcome> {
        let dismissed = self.layers.pop()?;
        let restore_settings_trigger_focus =
            matches!(dismissed, OverlayLayer::Settings) && self.layers.is_empty();
        Some(OverlayDismissOutcome {
            dismissed,
            restore_settings_trigger_focus,
        })
    }

    /// A delayed Back action must not bypass a newer modal confirmation.
    pub fn close_settings(&mut self) -> Option<OverlayDismissOutcome> {
        if self.top() == Some(&OverlayLayer::Settings) {
            self.dismiss_top()
        } else {
            None
        }
    }

    /// Explicitly closes any open confirmation dialog.
    pub fn close_confirm(&mut self) -> Option<ConfirmDialogKind> {
        let pos = self
            .layers
            .iter()
            .position(|layer| matches!(layer, OverlayLayer::ConfirmDialog(_)))?;
        match self.layers.remove(pos) {
            OverlayLayer::ConfirmDialog(kind) => Some(kind),
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        self.layers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfirmDialogKind, OverlayLayer, OverlayStack};

    #[test]
    fn overlay_stack_suppresses_shortcuts_and_drops_when_non_empty() {
        let mut stack = OverlayStack::new();
        assert!(!stack.is_active());
        assert!(!stack.should_suppress_workspace_shortcuts());
        assert!(!stack.should_suppress_file_drops());

        stack.open_settings();
        assert!(stack.is_active());
        assert!(stack.should_suppress_workspace_shortcuts());
        assert!(stack.should_suppress_file_drops());
    }

    #[test]
    fn confirm_dialog_always_sits_above_settings_and_escape_pops_one_layer_at_a_time() {
        let mut stack = OverlayStack::new();
        stack.open_confirm(ConfirmDialogKind::ResetWorkspace {
            total_count: 5,
            unexported_count: 2,
        });
        stack.open_settings();

        assert!(matches!(stack.top(), Some(OverlayLayer::ConfirmDialog(_))));
        assert!(stack.contains_settings());

        let first = stack.dismiss_top().expect("confirm dismissed first");
        assert!(matches!(first.dismissed, OverlayLayer::ConfirmDialog(_)));
        assert!(!first.restore_settings_trigger_focus);
        assert!(stack.contains_settings());
        assert!(stack.is_active());

        let second = stack.dismiss_top().expect("settings dismissed second");
        assert_eq!(second.dismissed, OverlayLayer::Settings);
        assert!(second.restore_settings_trigger_focus);
        assert!(!stack.is_active());
    }

    #[test]
    fn back_cannot_close_settings_under_a_pending_close_confirmation() {
        let mut stack = OverlayStack::new();
        stack.open_settings();
        stack.open_confirm(ConfirmDialogKind::CloseWindow {
            unexported_count: 1,
        });
        assert_eq!(stack.close_settings(), None);
        assert!(stack.close_confirm().is_some());
        assert!(
            stack
                .close_settings()
                .unwrap()
                .restore_settings_trigger_focus
        );
    }
}
