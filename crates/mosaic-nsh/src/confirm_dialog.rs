//! Pure-Rust Embedded NSH confirmation dialog surface for unexported edits (`#4`).

use mosaic_core::{
    overlay::ConfirmDialogKind,
    theme::{SPACE_MD, SPACE_SM},
};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{UiButtonSize, UiButtonVariant, UiTextRole, ui_button, ui_card, ui_text};

/// Host event carrying serialized `ConfirmDialogState` into `ConfirmDialogSurface`.
pub const CONFIRM_DIALOG_STATE_EVENT: &str = "confirm_dialog_state";

/// Host channel carrying serialized `ConfirmDialogAction` decisions back to the Host Shell.
pub const CONFIRM_DIALOG_ACTION_CHANNEL: &str = "confirm_dialog_action";

/// State projected from `OverlayStack::confirm_dialog()` into `ConfirmDialogSurface`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfirmDialogState {
    pub dialog: Option<ConfirmDialogKind>,
}

/// User decision emitted over `host_post("confirm_dialog_action", ...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ConfirmDialogAction {
    Confirm,
    Cancel,
}

/// Structured copy and exact numeric counts (`tabular-nums`) for rendering `ConfirmDialogKind`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmDialogCopy {
    pub title: String,
    pub total_count: Option<usize>,
    pub unexported_count: Option<usize>,
    pub summary_text: String,
    pub cancel_label: &'static str,
    pub confirm_label: &'static str,
}

impl ConfirmDialogCopy {
    pub fn from_kind(kind: &ConfirmDialogKind) -> Self {
        match kind {
            ConfirmDialogKind::RemoveDocument { file_name, .. } => Self {
                title: "移除已编辑的文件？".to_owned(),
                total_count: None,
                unexported_count: Some(1),
                summary_text: format!(
                    "「{file_name}」的编辑尚未导出，移除后这些编辑内容将会丢失，原文件不会被修改。"
                ),
                cancel_label: "取消",
                confirm_label: "移除",
            },
            ConfirmDialogKind::ResetWorkspace {
                total_count,
                unexported_count,
            } => Self {
                title: "重置工作区？".to_owned(),
                total_count: Some(*total_count),
                unexported_count: Some(*unexported_count),
                summary_text: format!(
                    "将关闭全部 {total_count} 个文档并回到初始界面，其中 {unexported_count} 个文档的编辑尚未导出，重置后将会丢失。原文件不会被修改。"
                ),
                cancel_label: "取消",
                confirm_label: "重置工作区",
            },
            ConfirmDialogKind::CloseWindow { unexported_count } => Self {
                title: "退出 Mosaic？".to_owned(),
                total_count: None,
                unexported_count: Some(*unexported_count),
                summary_text: format!(
                    "当前有 {unexported_count} 个文档的编辑尚未导出，退出后这些编辑内容将会丢失。"
                ),
                cancel_label: "取消",
                confirm_label: "仍然退出",
            },
        }
    }
}

fn post_confirm_action(action: ConfirmDialogAction) {
    let payload = serde_json::to_value(action).unwrap_or(nsh_core::JsonValue::Null);
    host_post(CONFIRM_DIALOG_ACTION_CHANNEL, payload);
}

fn render_tabular_metric(label: &'static str, value: usize) -> View {
    view()
        .flex_row()
        .items_center()
        .gap(px(SPACE_SM))
        .child(ui_text(label, UiTextRole::Meta))
        .child(
            ui_text(SharedString::from(value.to_string()), UiTextRole::Meta)
                .font_weight(FontWeight::SEMIBOLD),
        )
}

fn render_dialog_card(kind: &ConfirmDialogKind) -> AnyElement {
    let copy = ConfirmDialogCopy::from_kind(kind);

    let mut metrics = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(SPACE_MD));
    if let Some(total) = copy.total_count {
        metrics = metrics.child(render_tabular_metric("打开文档总数", total));
    }
    if let Some(unexported) = copy.unexported_count {
        metrics = metrics.child(render_tabular_metric("未导出文档数", unexported));
    }

    ui_card()
        .w_full()
        .gap(px(SPACE_MD))
        .child(ui_text(SharedString::from(copy.title), UiTextRole::Title))
        .child(ui_text(
            SharedString::from(copy.summary_text),
            UiTextRole::Body,
        ))
        .child(metrics)
        .child(
            view()
                .w_full()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_end()
                .gap(px(SPACE_SM))
                .child(ui_button(
                    copy.cancel_label,
                    UiButtonVariant::Secondary,
                    UiButtonSize::Md,
                    || post_confirm_action(ConfirmDialogAction::Cancel),
                ))
                .child(ui_button(
                    copy.confirm_label,
                    UiButtonVariant::Primary,
                    UiButtonSize::Md,
                    || post_confirm_action(ConfirmDialogAction::Confirm),
                )),
        )
        .into_element()
}

/// Embedded NSH confirmation dialog surface displaying exact total and unexported counts
/// (`tabular-nums`), Secondary Cancel, and clear Confirm actions.
#[component]
pub fn ConfirmDialogSurface() -> impl IntoElement {
    let state = signal(ConfirmDialogState::default());

    on_host_event(CONFIRM_DIALOG_STATE_EVENT, move |payload| {
        if let Ok(next) = serde_json::from_value::<ConfirmDialogState>(payload.clone()) {
            state.set(next);
        }
    });

    scroll().flex_1().child(
        view()
            .w_full()
            .min_h(move || window().height)
            .p(px(20.0))
            .justify_center()
            .child(dynamic(move || match state.get().dialog {
                Some(kind) => vec![render_dialog_card(&kind)],
                None => Vec::new(),
            })),
    )
}

#[cfg(test)]
mod tests {
    use mosaic_core::overlay::ConfirmDialogKind;

    use super::{
        CONFIRM_DIALOG_ACTION_CHANNEL, CONFIRM_DIALOG_STATE_EVENT, ConfirmDialogAction,
        ConfirmDialogCopy, ConfirmDialogState,
    };

    #[test]
    fn builds_exact_copy_and_tabular_counts_for_all_confirm_dialog_kinds() {
        let remove = ConfirmDialogCopy::from_kind(&ConfirmDialogKind::RemoveDocument {
            doc_id: "d:\\a.png".to_owned(),
            file_name: "invoice.png".to_owned(),
        });
        assert!(remove.title.contains("移除"));
        assert!(remove.summary_text.contains("invoice.png"));
        assert_eq!(remove.cancel_label, "取消");
        assert_eq!(remove.confirm_label, "移除");

        let reset = ConfirmDialogCopy::from_kind(&ConfirmDialogKind::ResetWorkspace {
            total_count: 12,
            unexported_count: 3,
        });
        assert!(reset.title.contains("重置"));
        assert_eq!(reset.total_count, Some(12));
        assert_eq!(reset.unexported_count, Some(3));
        assert!(reset.summary_text.contains("12"));
        assert!(reset.summary_text.contains("3"));
        assert_eq!(reset.cancel_label, "取消");

        let close = ConfirmDialogCopy::from_kind(&ConfirmDialogKind::CloseWindow {
            unexported_count: 2,
        });
        assert!(close.title.contains("退出"));
        assert_eq!(close.unexported_count, Some(2));
        assert!(close.summary_text.contains('2'));
    }

    #[test]
    fn confirm_dialog_state_and_action_round_trip_json() {
        assert_eq!(CONFIRM_DIALOG_STATE_EVENT, "confirm_dialog_state");
        assert_eq!(CONFIRM_DIALOG_ACTION_CHANNEL, "confirm_dialog_action");

        let state = ConfirmDialogState {
            dialog: Some(ConfirmDialogKind::ResetWorkspace {
                total_count: 5,
                unexported_count: 2,
            }),
        };
        let encoded = serde_json::to_value(&state).unwrap();
        let decoded: ConfirmDialogState = serde_json::from_value(encoded).unwrap();
        assert_eq!(decoded, state);

        for action in [ConfirmDialogAction::Confirm, ConfirmDialogAction::Cancel] {
            let json = serde_json::to_value(action).unwrap();
            let round: ConfirmDialogAction = serde_json::from_value(json).unwrap();
            assert_eq!(round, action);
        }
    }
}
