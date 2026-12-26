//! Shared layered overlay stack and `overlay_active` input guard (`#3`, `#4`, `#6`, `#7`).
//!
//! Governs Settings, About, and modal confirmation dialogs with deterministic z-order
//! (`ConfirmDialog` always above `About` and `Settings`), single-level `Escape` dismissal,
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
    About,
    ConfirmDialog(ConfirmDialogKind),
}

impl OverlayLayer {
    /// Deterministic z-order priority: modal confirmation dialogs always sit above Settings/About.
    const fn priority(&self) -> u8 {
        match self {
            Self::Settings => 0,
            Self::About => 1,
            Self::ConfirmDialog(_) => 2,
        }
    }

    const fn same_slot(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Settings, Self::Settings)
                | (Self::About, Self::About)
                | (Self::ConfirmDialog(_), Self::ConfirmDialog(_))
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

    pub fn contains_about(&self) -> bool {
        self.layers
            .iter()
            .any(|layer| matches!(layer, OverlayLayer::About))
    }

    pub fn confirm_dialog(&self) -> Option<&ConfirmDialogKind> {
        self.layers.iter().rev().find_map(|layer| match layer {
            OverlayLayer::ConfirmDialog(kind) => Some(kind),
            _ => None,
        })
    }

    /// Pushes or replaces a layer while preserving strict z-order (`ConfirmDialog` > `About` > `Settings`).
    pub fn push(&mut self, layer: OverlayLayer) {
        self.layers.retain(|existing| !existing.same_slot(&layer));
        self.layers.push(layer);
        self.layers.sort_by_key(OverlayLayer::priority);
    }

    pub fn open_settings(&mut self) {
        self.push(OverlayLayer::Settings);
    }

    pub fn open_about(&mut self) {
        self.push(OverlayLayer::About);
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

    /// Explicitly closes Settings if present (used by Settings Close/Save button).
    pub fn close_settings(&mut self) -> Option<OverlayDismissOutcome> {
        let pos = self
            .layers
            .iter()
            .position(|layer| matches!(layer, OverlayLayer::Settings))?;
        let dismissed = self.layers.remove(pos);
        let restore_settings_trigger_focus = self.layers.is_empty();
        Some(OverlayDismissOutcome {
            dismissed,
            restore_settings_trigger_focus,
        })
    }

    /// Explicitly closes About if present.
    pub fn close_about(&mut self) -> Option<OverlayLayer> {
        let pos = self
            .layers
            .iter()
            .position(|layer| matches!(layer, OverlayLayer::About))?;
        Some(self.layers.remove(pos))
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
    fn about_above_settings_dismisses_independently() {
        let mut stack = OverlayStack::new();
        stack.open_settings();
        stack.open_about();

        assert_eq!(stack.top(), Some(&OverlayLayer::About));
        let first = stack.dismiss_top().expect("about popped");
        assert_eq!(first.dismissed, OverlayLayer::About);
        assert!(!first.restore_settings_trigger_focus);
        assert_eq!(stack.top(), Some(&OverlayLayer::Settings));

        let second = stack.dismiss_top().expect("settings popped");
        assert_eq!(second.dismissed, OverlayLayer::Settings);
        assert!(second.restore_settings_trigger_focus);
    }
}
