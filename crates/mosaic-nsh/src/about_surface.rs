//! Embedded NSH About surface (`#3` AC6).
//!
//! Consumes exclusively `crate::ui::*` narrow wrapper primitives (zero direct `nsh_base` imports,
//! zero raw colour literals): displays runtime app version, selectable non-overwriting redaction
//! summary with clean CJK line wrapping, external repository link with `Cursor::Pointer` (and zero
//! unsolicited auto-focus), and a calm secondary Close button.

use mosaic_core::theme::{SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};

use crate::ui::{
    UiButtonSize, UiButtonVariant, UiTextRole, ui_button, ui_card, ui_divider, ui_external_link,
    ui_pixel_mark_lg, ui_selectable_text, ui_surface_canvas, ui_text,
};

/// Host-to-NSH event carrying runtime About panel state.
pub const ABOUT_STATE_EVENT: &str = "about_state";

/// NSH-to-host channel emitting repository open and close actions.
pub const ABOUT_ACTION_CHANNEL: &str = "about_action";

/// Public Mosaic repository URL opened via the host's default browser.
pub const MOSAIC_REPOSITORY_URL: &str = "https://github.com/bahayonghang/Mosaic";

/// State payload sent from the Host Shell to [`AboutSurface`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AboutSurfaceState {
    pub app_version: String,
    pub repository_url: String,
}

impl Default for AboutSurfaceState {
    fn default() -> Self {
        Self {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            repository_url: MOSAIC_REPOSITORY_URL.to_owned(),
        }
    }
}

/// Actions emitted by [`AboutSurface`] to the Host Shell via `host_post`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AboutSurfaceAction {
    OpenRepository { url: String },
    Close,
}

/// Authoritative Simplified Chinese non-overwriting redaction summary shown in About.
pub const fn about_summary_copy() -> &'static str {
    "用于快速给图片和 PDF 打马赛克的 Windows 桌面工具。所有打码结果均导出到新文件，绝不覆盖原文件。"
}

fn post_about_action(action: &AboutSurfaceAction) {
    if let Ok(payload) = serde_json::to_value(action) {
        host_post(ABOUT_ACTION_CHANNEL, payload);
    }
}

/// Pure-Rust Embedded NSH About panel rendered inside Mosaic's Host Shell.
#[component]
pub fn AboutSurface() -> impl IntoElement {
    let state = signal(AboutSurfaceState::default());

    on_host_event(ABOUT_STATE_EVENT, move |payload| {
        if let Ok(incoming) = serde_json::from_value::<AboutSurfaceState>(payload.clone()) {
            state.set(incoming);
        }
    });

    let close_panel = move || {
        post_about_action(&AboutSurfaceAction::Close);
    };

    on_key("escape", move |_| close_panel());

    ui_surface_canvas().child(
        ui_card()
            .w(px(460.0))
            .max_w_full()
            .gap(px(SPACE_LG))
            .child(
                view()
                    .w_full()
                    .flex_row()
                    .items_center()
                    .gap(px(SPACE_LG))
                    .child(ui_pixel_mark_lg())
                    .child(
                        view()
                            .flex_1()
                            .flex_col()
                            .gap(px(SPACE_XS))
                            .child(ui_selectable_text("Mosaic", UiTextRole::Display))
                            .child(ui_selectable_text(
                                move || {
                                    SharedString::from(format!("版本 v{}", state.get().app_version))
                                },
                                UiTextRole::Meta,
                            )),
                    ),
            )
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .gap(px(SPACE_SM))
                    .child(ui_selectable_text(about_summary_copy(), UiTextRole::Body).w_full())
                    .child(
                        ui_selectable_text(
                            "支持格式：JPG、JPEG、PNG、WebP、BMP、PDF",
                            UiTextRole::Meta,
                        )
                        .w_full(),
                    ),
            )
            .child(ui_divider())
            .child(
                view()
                    .w_full()
                    .flex_col()
                    .gap(px(SPACE_XS))
                    .child(ui_text("项目地址", UiTextRole::Meta))
                    .child(view().flex_row().items_center().child(ui_external_link(
                        move || SharedString::from(state.get().repository_url),
                        move || Some(SharedString::from(state.get().repository_url)),
                        move |href: &SharedString| {
                            post_about_action(&AboutSurfaceAction::OpenRepository {
                                url: href.to_string(),
                            });
                        },
                    ))),
            )
            .child(
                // Calm secondary Close action aligned right (never full-width primary fill).
                view()
                    .w_full()
                    .pt(px(SPACE_MD))
                    .flex_row()
                    .justify_end()
                    .child(ui_button(
                        "关闭",
                        UiButtonVariant::Secondary,
                        UiButtonSize::Md,
                        close_panel,
                    )),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::{AboutSurfaceAction, AboutSurfaceState, MOSAIC_REPOSITORY_URL, about_summary_copy};

    #[test]
    fn default_about_state_exposes_runtime_version_and_repository_url() {
        let state = AboutSurfaceState::default();
        assert_eq!(state.app_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(state.repository_url, MOSAIC_REPOSITORY_URL);
        assert!(state.repository_url.starts_with("https://github.com/"));
    }

    #[test]
    fn about_summary_describes_non_overwriting_redaction_for_images_and_pdfs() {
        let summary = about_summary_copy();
        assert!(summary.contains("图片"));
        assert!(summary.contains("PDF"));
        assert!(summary.contains("新文件"));
        assert!(summary.contains("覆盖"));
    }

    #[test]
    fn about_state_and_actions_round_trip_json() {
        let state = AboutSurfaceState {
            app_version: "0.3.0-alpha.1".to_owned(),
            repository_url: MOSAIC_REPOSITORY_URL.to_owned(),
        };
        let encoded_state = serde_json::to_value(&state).expect("serialize state");
        let decoded_state: AboutSurfaceState =
            serde_json::from_value(encoded_state).expect("deserialize state");
        assert_eq!(decoded_state, state);

        for action in [
            AboutSurfaceAction::OpenRepository {
                url: MOSAIC_REPOSITORY_URL.to_owned(),
            },
            AboutSurfaceAction::Close,
        ] {
            let encoded = serde_json::to_value(&action).expect("serialize action");
            let decoded: AboutSurfaceAction =
                serde_json::from_value(encoded).expect("deserialize action");
            assert_eq!(decoded, action);
        }
    }
}
