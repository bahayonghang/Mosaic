//! Pure-Rust Embedded NSH Empty State surface (`#4`), consuming exclusively `crate::ui::*`.

use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiTextRole, ui_badge, ui_button, ui_card, ui_pixel_mark_lg,
    ui_surface_canvas, ui_text,
};

/// Host channel emitted by `EmptyStateSurface` when the user invokes a workspace import action.
pub const WORKSPACE_ACTION_CHANNEL: &str = "workspace_action";

/// Host event notifying the empty state surface whether external files are hovering over the window.
pub const EMPTY_STATE_DRAG_EVENT: &str = "empty_state_drag";

/// Typed action emitted over `host_post("workspace_action", ...)` by `EmptyStateSurface`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EmptyStateAction {
    OpenFiles,
    OpenFolder,
}

/// Encodes an `EmptyStateAction` into the JSON payload sent over `host_post`.
pub fn encode_workspace_action(action: &EmptyStateAction) -> nsh_core::JsonValue {
    serde_json::to_value(action).unwrap_or(nsh_core::JsonValue::Null)
}

/// Decodes a `workspace_action` payload received by the Host Shell.
pub fn decode_workspace_action(value: &nsh_core::JsonValue) -> Option<EmptyStateAction> {
    serde_json::from_value(value.clone()).ok()
}

/// Root pure-Rust Embedded NSH Empty State surface shown when the `Workspace` has zero open
/// documents (`#4` AC1).
///
/// Consumes exclusively `crate::ui::*` primitives (zero direct `nsh_base` imports), presents
/// `PixelMark`, drag-and-drop guidance, Open Files (`Ctrl+O`), and Open Folder without duplicating
/// editing toolbar controls or rendering a disabled tool wall.
#[component]
pub fn EmptyStateSurface() -> impl IntoElement {
    let dragging = signal(false);

    on_host_event(EMPTY_STATE_DRAG_EVENT, move |payload| {
        if let Some(active) = payload.as_bool() {
            dragging.set(active);
        } else if let Some(active) = payload.get("dragging").and_then(|v| v.as_bool()) {
            dragging.set(active);
        }
    });

    let on_open_files = move || {
        host_post(
            WORKSPACE_ACTION_CHANNEL,
            encode_workspace_action(&EmptyStateAction::OpenFiles),
        );
    };
    let on_open_folder = move || {
        host_post(
            WORKSPACE_ACTION_CHANNEL,
            encode_workspace_action(&EmptyStateAction::OpenFolder),
        );
    };

    ui_surface_canvas().child(
        ui_card()
            .w(px(460.0))
            .max_w_full()
            .items_center()
            .gap_4()
            .child(ui_pixel_mark_lg())
            .child(
                view()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(ui_text(
                        move || {
                            if dragging.get() {
                                SharedString::from("松开以导入图片、PDF 或文件夹")
                            } else {
                                SharedString::from("拖入图片、PDF 或文件夹")
                            }
                        },
                        UiTextRole::Title,
                    ))
                    .child(ui_text("支持 JPG、PNG、WebP、BMP、PDF", UiTextRole::Meta))
                    .child(ui_text("导出到新文件，不覆盖原文件", UiTextRole::Body)),
            )
            .child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child(ui_button(
                        "打开文件",
                        UiButtonVariant::Primary,
                        UiButtonSize::Md,
                        on_open_files,
                    ))
                    .child(ui_button(
                        "打开文件夹",
                        UiButtonVariant::Secondary,
                        UiButtonSize::Md,
                        on_open_folder,
                    )),
            )
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(ui_badge("Ctrl+O"))
                    .child(ui_text("打开文件", UiTextRole::Meta)),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::{
        EMPTY_STATE_DRAG_EVENT, EmptyStateAction, WORKSPACE_ACTION_CHANNEL,
        decode_workspace_action, encode_workspace_action,
    };

    #[test]
    fn workspace_action_channel_and_payloads_round_trip_cleanly() {
        assert_eq!(WORKSPACE_ACTION_CHANNEL, "workspace_action");
        assert_eq!(EMPTY_STATE_DRAG_EVENT, "empty_state_drag");

        for (action, expected_tag) in [
            (EmptyStateAction::OpenFiles, "open_files"),
            (EmptyStateAction::OpenFolder, "open_folder"),
        ] {
            let json = encode_workspace_action(&action);
            assert_eq!(json["action"].as_str(), Some(expected_tag));
            assert_eq!(decode_workspace_action(&json), Some(action));
        }
    }
}
