//! Pure-Rust Embedded NSH `FolderTree` sidebar surface (`#4`).
//!
//! Renders loose root files and nested folder hierarchies (subfolders before files) with:
//! - Unified left icon alignment rail
//! - `1px` vertical tree guides per nesting level
//! - `3px` left-edge terracotta accent selection pill on the active document
//! - Right-aligned `tabular-nums` recursive folder counts visually decoupled from orange
//!   **Unexported State** dots on edited files and collapsed ancestor folders
//! - Contextual Expand All / Collapse All controls hidden on flat file lists (`!has_folders`)
//! - Per-item remove buttons and a Reset Workspace trigger

use mosaic_core::{
    theme::{BODY_PX, META_PX, RADIUS_CHECK, RADIUS_CONTROL, SPACE_SM, SPACE_XS},
    workspace::{DocumentKind, FolderTreeNode, FolderTreeView, Workspace},
};
use nsh_base::{button, theme};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiControlState, UiTextRole, ui_button_with_state, ui_text,
};

/// Host event carrying serialized `FolderTreeSurfaceState` snapshots into `FolderTreeSurface`.
pub const FOLDER_TREE_STATE_EVENT: &str = "folder_tree_state";

/// Host channel carrying serialized `FolderTreeAction` commands back to the Host Shell.
pub const FOLDER_TREE_ACTION_CHANNEL: &str = "folder_tree_action";

/// Serializable snapshot synchronized from `Workspace` to the Embedded NSH `FolderTreeSurface`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderTreeSurfaceState {
    pub tree: FolderTreeView,
    /// Mirrors Host Shell's global export lock so destructive workspace resets and removals are
    /// visibly disabled while an export is in progress (`#7` AC4).
    #[serde(default)]
    pub export_busy: bool,
}

/// Flattened visible row rendered inside `FolderTreeSurface` via reactive `each(...)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderTreeRow {
    pub row_key: String,
    pub depth: usize,
    pub label: String,
    pub full_path: String,
    pub kind: FolderTreeRowKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "row_kind", rename_all = "snake_case")]
pub enum FolderTreeRowKind {
    Folder {
        folder_key: String,
        is_expanded: bool,
        file_count: usize,
        has_unexported_descendant: bool,
    },
    Document {
        doc_id: String,
        doc_kind: DocumentKind,
        is_active: bool,
        is_unexported: bool,
    },
}

impl FolderTreeRow {
    /// Orange **Unexported State** dot shows on edited files AND collapsed ancestor folders.
    pub fn shows_unexported_dot(&self) -> bool {
        match &self.kind {
            FolderTreeRowKind::Document { is_unexported, .. } => *is_unexported,
            FolderTreeRowKind::Folder {
                is_expanded,
                has_unexported_descendant,
                ..
            } => !*is_expanded && *has_unexported_descendant,
        }
    }
}

impl FolderTreeSurfaceState {
    pub fn from_workspace(workspace: &Workspace) -> Self {
        Self::from_workspace_with_export_busy(workspace, false)
    }

    pub fn from_workspace_with_export_busy(workspace: &Workspace, export_busy: bool) -> Self {
        Self {
            tree: workspace.build_folder_tree(),
            export_busy,
        }
    }

    pub fn can_expand_all(&self) -> bool {
        self.tree.has_folders && self.tree.collapsed_folder_count > 0
    }

    pub fn can_collapse_all(&self) -> bool {
        self.tree.has_folders && self.tree.collapsed_folder_count < self.tree.all_folder_keys.len()
    }

    pub fn can_reset(&self) -> bool {
        self.tree.total_documents > 0 && !self.export_busy
    }

    /// Flattens visible tree nodes in display order, omitting children of collapsed folders.
    pub fn flatten_visible_rows(&self) -> Vec<FolderTreeRow> {
        let mut out = Vec::new();
        flatten_nodes(&self.tree.nodes, 0, &mut out);
        out
    }
}

fn flatten_nodes(nodes: &[FolderTreeNode], depth: usize, out: &mut Vec<FolderTreeRow>) {
    for node in nodes {
        match node {
            FolderTreeNode::Folder {
                key,
                name,
                full_path,
                children,
                file_count,
                has_unexported_descendant,
                is_expanded,
            } => {
                out.push(FolderTreeRow {
                    row_key: format!("folder:{key}"),
                    depth,
                    label: name.clone(),
                    full_path: full_path.clone(),
                    kind: FolderTreeRowKind::Folder {
                        folder_key: key.clone(),
                        is_expanded: *is_expanded,
                        file_count: *file_count,
                        has_unexported_descendant: *has_unexported_descendant,
                    },
                });
                if *is_expanded {
                    flatten_nodes(children, depth + 1, out);
                }
            }
            FolderTreeNode::Document {
                doc_id,
                display_name,
                full_path,
                doc_kind,
                is_active,
                is_unexported,
            } => {
                out.push(FolderTreeRow {
                    row_key: format!("doc:{doc_id}"),
                    depth,
                    label: display_name.clone(),
                    full_path: full_path.clone(),
                    kind: FolderTreeRowKind::Document {
                        doc_id: doc_id.clone(),
                        doc_kind: *doc_kind,
                        is_active: *is_active,
                        is_unexported: *is_unexported,
                    },
                });
            }
        }
    }
}

/// Typed actions emitted by `FolderTreeSurface` over `host_post("folder_tree_action", ...)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FolderTreeAction {
    SelectDocument { doc_id: String },
    ToggleFolder { folder_key: String },
    ExpandAll,
    CollapseAll,
    RequestRemoveDocument { doc_id: String },
    RequestResetWorkspace,
}

fn post_tree_action(action: &FolderTreeAction) {
    let payload = serde_json::to_value(action).unwrap_or(nsh_core::JsonValue::Null);
    host_post(FOLDER_TREE_ACTION_CHANNEL, payload);
}

fn render_indent_guides(depth: usize) -> View {
    let mut guides = view().flex_row().h_full().flex_shrink_0();
    for _ in 0..depth {
        guides = guides.child(
            view()
                .w(px(16.0))
                .h_full()
                .flex_shrink_0()
                .pl(px(7.0))
                .child(
                    view()
                        .w(px(1.0))
                        .h_full()
                        .bg(move || theme().sidebar_border),
                ),
        );
    }
    guides
}

fn render_unexported_dot(visible: bool) -> View {
    let slot = view()
        .w(px(10.0))
        .h_full()
        .flex_shrink_0()
        .items_center()
        .justify_center();
    if visible {
        slot.child(
            view()
                .label(SharedString::from("已编辑未导出"))
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .bg(move || theme().primary),
        )
    } else {
        slot
    }
}

fn render_tree_row(row: FolderTreeRow, export_busy: bool) -> AnyElement {
    let shows_dot = row.shows_unexported_dot();

    match row.kind {
        FolderTreeRowKind::Folder {
            folder_key,
            is_expanded,
            file_count,
            ..
        } => {
            let toggle_key = folder_key.clone();
            let chevron = if is_expanded { "▾" } else { "▸" };
            let count_text = SharedString::from(file_count.to_string());
            let label_text = SharedString::from(row.label.clone());

            view()
                .w_full()
                .h(px(30.0))
                .flex_row()
                .items_center()
                .rounded(px(RADIUS_CONTROL))
                .child(
                    // Matching 3px leading rail spacer so folder icons align identically with
                    // document icons beneath the 3px terracotta selection pill column.
                    view().w(px(3.0)).flex_shrink_0(),
                )
                .child(render_indent_guides(row.depth))
                .child(
                    button()
                        .accessibility_label(Some(SharedString::from(format!(
                            "文件夹 {}，包含 {} 个文件",
                            row.label, file_count
                        ))))
                        .expanded(Some(is_expanded))
                        .on_press(move || {
                            post_tree_action(&FolderTreeAction::ToggleFolder {
                                folder_key: toggle_key.clone(),
                            });
                        })
                        .flex_1()
                        .h_full()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .px(px(SPACE_XS))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(AdaptiveColor::TRANSPARENT)
                        .hover(move |s| s.bg(move || theme().accent))
                        .focus_visible(move |s| s.border_2().border_color(move || theme().ring))
                        .child(
                            // Unified left icon alignment rail (18px fixed width)
                            view()
                                .w(px(18.0))
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(chevron)
                                        .text_size(px(META_PX))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(move || theme().muted_foreground),
                                ),
                        )
                        .child(
                            text(label_text)
                                .flex_1()
                                .truncate()
                                .text_size(px(BODY_PX))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().sidebar_foreground),
                        )
                        .child(render_unexported_dot(shows_dot))
                        .child(
                            // Right-aligned tabular-nums recursive count visually decoupled from dot
                            view()
                                .w(px(28.0))
                                .flex_shrink_0()
                                .flex_row()
                                .justify_end()
                                .child(
                                    text(count_text)
                                        .tabular_nums()
                                        .text_right()
                                        .text_size(px(META_PX))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(move || theme().muted_foreground),
                                ),
                        ),
                )
                .into_element()
        }
        FolderTreeRowKind::Document {
            doc_id,
            doc_kind,
            is_active,
            ..
        } => {
            let select_id = doc_id.clone();
            let remove_id = doc_id;
            let label_text = SharedString::from(row.label.clone());
            let remove_label = SharedString::from(format!("移除 {}", row.label));
            let kind_glyph = match doc_kind {
                DocumentKind::Image => "▢",
                DocumentKind::Pdf => "≡",
            };

            view()
                .w_full()
                .h(px(30.0))
                .flex_row()
                .items_center()
                .rounded(px(RADIUS_CONTROL))
                .bg(move || {
                    if is_active {
                        theme().sidebar_accent
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                })
                .hover(move |s| {
                    if is_active {
                        s.bg(move || theme().sidebar_accent)
                    } else {
                        s.bg(move || theme().accent)
                    }
                })
                .child(
                    // 3px left-edge terracotta accent selection pill (`DESIGN.md` & `#4` AC3)
                    view()
                        .w(px(3.0))
                        .h(px(16.0))
                        .flex_shrink_0()
                        .rounded_full()
                        .bg(move || {
                            if is_active {
                                theme().sidebar_primary
                            } else {
                                AdaptiveColor::TRANSPARENT
                            }
                        }),
                )
                .child(render_indent_guides(row.depth))
                .child(
                    button()
                        .accessibility_label(Some(label_text.clone()))
                        .selected(is_active)
                        .on_press(move || {
                            post_tree_action(&FolderTreeAction::SelectDocument {
                                doc_id: select_id.clone(),
                            });
                        })
                        .flex_1()
                        .h_full()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .px(px(SPACE_XS))
                        .rounded(px(RADIUS_CONTROL))
                        .bg(AdaptiveColor::TRANSPARENT)
                        .focus_visible(move |s| s.border_2().border_color(move || theme().ring))
                        .child(
                            // Unified left icon alignment rail matching folder rows
                            view()
                                .w(px(18.0))
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .child(
                                    text(kind_glyph)
                                        .text_size(px(META_PX))
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(move || {
                                            if is_active {
                                                theme().sidebar_primary
                                            } else {
                                                theme().muted_foreground
                                            }
                                        }),
                                ),
                        )
                        .child(
                            text(label_text)
                                .flex_1()
                                .truncate()
                                .text_size(px(BODY_PX))
                                .font_weight(if is_active {
                                    FontWeight::SEMIBOLD
                                } else {
                                    FontWeight::NORMAL
                                })
                                .text_color(move || theme().sidebar_foreground),
                        )
                        .child(render_unexported_dot(shows_dot)),
                )
                .child(
                    button()
                        .accessibility_label(Some(remove_label))
                        .disabled(export_busy)
                        .disabled_style(move |s| s.opacity(0.45))
                        .on_press(move || {
                            post_tree_action(&FolderTreeAction::RequestRemoveDocument {
                                doc_id: remove_id.clone(),
                            });
                        })
                        .w(px(22.0))
                        .h(px(22.0))
                        .mr(px(SPACE_XS))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .rounded(px(RADIUS_CHECK))
                        .bg(AdaptiveColor::TRANSPARENT)
                        .hover(move |s| s.bg(move || theme().accent))
                        .focus_visible(move |s| s.border_2().border_color(move || theme().ring))
                        .child(
                            text("×")
                                .text_size(px(BODY_PX))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(move || theme().muted_foreground),
                        ),
                )
                .into_element()
        }
    }
}

/// Embedded NSH `FolderTree` sidebar surface synchronized via `folder_tree_state` and
/// `folder_tree_action` host channels.
#[component]
pub fn FolderTreeSurface() -> impl IntoElement {
    let state = signal(FolderTreeSurfaceState::default());

    on_host_event(FOLDER_TREE_STATE_EVENT, move |payload| {
        if let Ok(next) = serde_json::from_value::<FolderTreeSurfaceState>(payload.clone()) {
            state.set(next);
        }
    });

    let rows = computed(move || state.get().flatten_visible_rows());

    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .bg(move || theme().sidebar)
        .border_r_1()
        .border_color(move || theme().sidebar_border)
        .child(
            // Sidebar header with tabular-nums document count, contextual folder controls, and Reset
            view()
                .w_full()
                .h(px(36.0))
                .flex_shrink_0()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(SPACE_SM))
                .border_b_1()
                .border_color(move || theme().sidebar_border)
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(SPACE_XS))
                        .child(ui_text("文件", UiTextRole::Body).font_weight(FontWeight::SEMIBOLD))
                        .child(
                            text(move || {
                                SharedString::from(state.get().tree.total_documents.to_string())
                            })
                            .tabular_nums()
                            .text_size(px(META_PX))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(move || theme().muted_foreground),
                        ),
                )
                .child(dynamic(move || {
                    let snapshot = state.get();
                    let mut actions = view().flex_row().items_center().gap(px(SPACE_XS));

                    // Contextual Expand All / Collapse All hidden on flat file lists (`!has_folders`)
                    if snapshot.tree.has_folders {
                        actions = actions
                            .child(ui_button_with_state(
                                "展开",
                                UiButtonVariant::Ghost,
                                UiButtonSize::Sm,
                                UiControlState {
                                    disabled: !snapshot.can_expand_all(),
                                    ..UiControlState::default()
                                },
                                || post_tree_action(&FolderTreeAction::ExpandAll),
                            ))
                            .child(ui_button_with_state(
                                "收起",
                                UiButtonVariant::Ghost,
                                UiButtonSize::Sm,
                                UiControlState {
                                    disabled: !snapshot.can_collapse_all(),
                                    ..UiControlState::default()
                                },
                                || post_tree_action(&FolderTreeAction::CollapseAll),
                            ));
                    }

                    actions.child(ui_button_with_state(
                        "重置",
                        UiButtonVariant::Ghost,
                        UiButtonSize::Sm,
                        UiControlState {
                            disabled: !snapshot.can_reset(),
                            ..UiControlState::default()
                        },
                        || post_tree_action(&FolderTreeAction::RequestResetWorkspace),
                    ))
                })),
        )
        .child(
            scroll().flex_1().w_full().child(
                view()
                    .w_full()
                    .flex_col()
                    .p(px(SPACE_XS))
                    .gap(px(2.0))
                    .child(each(
                        rows,
                        |row| row.row_key.clone(),
                        move |row_sig, _index| {
                            dynamic(move || render_tree_row(row_sig.get(), state.get().export_busy))
                        },
                    )),
            ),
        )
}

#[cfg(test)]
mod tests {
    use mosaic_core::workspace::{DocumentKind, ImportDocumentInput, Workspace};

    use super::{
        FOLDER_TREE_ACTION_CHANNEL, FOLDER_TREE_STATE_EVENT, FolderTreeAction, FolderTreeRowKind,
        FolderTreeSurfaceState,
    };

    #[test]
    fn flat_loose_file_list_hides_folder_controls_and_flattens_at_depth_zero() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![
            ImportDocumentInput::from_path(r"D:\a.jpg", DocumentKind::Image),
            ImportDocumentInput::from_path(r"D:\b.png", DocumentKind::Image),
        ]);
        let state = FolderTreeSurfaceState::from_workspace(&ws);
        assert!(!state.tree.has_folders);
        assert!(!state.can_expand_all());
        assert!(!state.can_collapse_all());
        assert!(state.can_reset());

        let rows = state.flatten_visible_rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].depth, 0);
        assert_eq!(rows[0].label, "a.jpg");
        assert!(matches!(
            rows[0].kind,
            FolderTreeRowKind::Document {
                is_active: true,
                is_unexported: false,
                ..
            }
        ));
    }

    #[test]
    fn collapsed_folder_hides_children_and_surfaces_unexported_dot_on_ancestor() {
        let mut ws = Workspace::new();
        let root = r"D:\certs";
        ws.import_batch(vec![
            ImportDocumentInput::from_path(r"D:\certs\2024\nested.png", DocumentKind::Image)
                .with_folder(root, vec!["2024".to_owned()]),
            ImportDocumentInput::from_path(r"D:\certs\top.jpg", DocumentKind::Image)
                .with_folder(root, vec![]),
        ]);
        let nested_id = ws.documents()[0].id.clone();
        ws.document_mut(&nested_id).unwrap().record_edit();

        // Expanded: folder shows recursive count=2, NO dot on expanded folder; dot IS on nested.png.
        let expanded = FolderTreeSurfaceState::from_workspace(&ws);
        assert!(expanded.tree.has_folders);
        assert!(!expanded.can_expand_all());
        assert!(expanded.can_collapse_all());
        let rows = expanded.flatten_visible_rows();
        assert_eq!(rows.len(), 4); // certs -> 2024 -> nested.png -> top.jpg
        assert_eq!(rows[0].label, "certs");
        assert!(!rows[0].shows_unexported_dot());
        assert_eq!(rows[2].label, "nested.png");
        assert!(rows[2].shows_unexported_dot());
        assert_eq!(rows[2].depth, 2);

        // Collapsed all: only root folder row visible, with dot shown on collapsed ancestor!
        ws.collapse_all_folders();
        let collapsed = FolderTreeSurfaceState::from_workspace(&ws);
        assert!(collapsed.can_expand_all());
        assert!(!collapsed.can_collapse_all());
        let collapsed_rows = collapsed.flatten_visible_rows();
        assert_eq!(collapsed_rows.len(), 1);
        assert_eq!(collapsed_rows[0].label, "certs");
        assert!(collapsed_rows[0].shows_unexported_dot());
    }

    #[test]
    fn folder_tree_state_and_action_payloads_serialize_cleanly() {
        assert_eq!(FOLDER_TREE_STATE_EVENT, "folder_tree_state");
        assert_eq!(FOLDER_TREE_ACTION_CHANNEL, "folder_tree_action");

        let action = FolderTreeAction::RequestRemoveDocument {
            doc_id: "d:\\a.png".to_owned(),
        };
        let encoded = serde_json::to_value(&action).unwrap();
        let decoded: FolderTreeAction = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, action);
    }

    #[test]
    fn export_busy_disables_reset_workspace_and_defaults_false_in_json() {
        let mut ws = Workspace::new();
        ws.import_batch(vec![ImportDocumentInput::from_path(
            r"D:\a.jpg",
            DocumentKind::Image,
        )]);

        let idle = FolderTreeSurfaceState::from_workspace_with_export_busy(&ws, false);
        assert!(!idle.export_busy);
        assert!(idle.can_reset());

        let busy = FolderTreeSurfaceState::from_workspace_with_export_busy(&ws, true);
        assert!(busy.export_busy);
        assert!(
            !busy.can_reset(),
            "Reset Workspace MUST be visibly disabled while global export lock is held"
        );

        let encoded = serde_json::to_value(&busy).unwrap();
        let decoded: FolderTreeSurfaceState = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, busy);
    }
}
