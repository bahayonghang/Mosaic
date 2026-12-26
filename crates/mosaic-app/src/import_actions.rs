//! Native `rfd::AsyncFileDialog` file/folder pickers, async scan helper, window drag-and-drop
//! overlay guard, opaque drop overlay banner, and import toast notification model (`#4`).

#![allow(dead_code)]

use std::any::Any;
use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, ExternalPaths, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Task, div, px,
};
use mosaic_core::{
    import_scanner::{
        ALL_SUPPORTED_EXTENSIONS, IMAGE_EXTENSIONS, ImportScanFilter, ImportScanResult,
        PDF_EXTENSIONS, format_import_toast, scan_import_paths,
    },
    overlay::OverlayStack,
    theme::{BODY_PX, META_PX, RADIUS_CARD, SPACE_SM, TITLE_PX, ThemeTokens},
    workspace::ImportBatchOutcome,
};

use crate::theme_bridge::to_gpui_hsla;

/// Supported raster image extensions (`JPG`/`JPEG`/`PNG`/`WebP`/`BMP`).
pub const IMAGE_PICKER_EXTENSIONS: &[&str] = IMAGE_EXTENSIONS;

/// All supported Mosaic document extensions (`JPG`/`JPEG`/`PNG`/`WebP`/`BMP`/`PDF`, `#8` AC6).
pub const DOCUMENT_PICKER_EXTENSIONS: &[&str] = ALL_SUPPORTED_EXTENSIONS;

/// Element ID for the window drag-and-drop overlay banner shown when documents are open.
pub const DROP_OVERLAY_BANNER_ID: &str = "mosaic-drop-overlay-banner";

/// Element ID for the opaque import summary toast notification.
pub const IMPORT_TOAST_ID: &str = "mosaic-import-toast";

/// Builds a configured `rfd::AsyncFileDialog` for picking one or more supported images or PDFs.
pub fn build_image_file_dialog(initial_dir: Option<&Path>) -> rfd::AsyncFileDialog {
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("打开文件")
        .add_filter(
            "支持的文件 (JPG/PNG/WebP/BMP/PDF)",
            DOCUMENT_PICKER_EXTENSIONS,
        )
        .add_filter("图片 (JPG/PNG/WebP/BMP)", IMAGE_PICKER_EXTENSIONS)
        .add_filter("PDF 文档 (PDF)", PDF_EXTENSIONS);
    if let Some(dir) = initial_dir {
        dialog = dialog.set_directory(dir);
    }
    dialog
}

/// Builds a configured `rfd::AsyncFileDialog` for picking a folder to scan recursively.
pub fn build_folder_dialog(initial_dir: Option<&Path>) -> rfd::AsyncFileDialog {
    let mut dialog = rfd::AsyncFileDialog::new().set_title("打开文件夹");
    if let Some(dir) = initial_dir {
        dialog = dialog.set_directory(dir);
    }
    dialog
}

/// Opens the native multi-file picker for supported images (`JPG`/`JPEG`/`PNG`/`WebP`/`BMP`).
pub async fn pick_image_files(initial_dir: Option<PathBuf>) -> Option<Vec<PathBuf>> {
    let handles = build_image_file_dialog(initial_dir.as_deref())
        .pick_files()
        .await?;
    let paths: Vec<PathBuf> = handles
        .into_iter()
        .map(|handle| handle.path().to_path_buf())
        .collect();
    if paths.is_empty() { None } else { Some(paths) }
}

/// Opens the native folder picker for recursive scanning.
pub async fn pick_import_folder(initial_dir: Option<PathBuf>) -> Option<PathBuf> {
    let handle = build_folder_dialog(initial_dir.as_deref())
        .pick_folder()
        .await?;
    Some(handle.path().to_path_buf())
}

/// Spawns deterministic filesystem import scanning on GPUI's background executor so directory
/// walks never stall the UI thread.
pub fn spawn_import_scan(
    paths: Vec<PathBuf>,
    filter: ImportScanFilter,
    cx: &App,
) -> Task<ImportScanResult> {
    cx.background_executor()
        .spawn(async move { scan_import_paths(&paths, filter) })
}

/// Window drag-and-drop gate: returns `false` whenever any overlay (`Settings`, `About`,
/// `ConfirmDialog`) is active in the shared `OverlayStack`.
pub fn should_accept_drop(overlays: &OverlayStack) -> bool {
    !overlays.should_suppress_file_drops()
}

/// Predicate ready for GPUI `.can_drop(...)` checking both `ExternalPaths` and `OverlayStack`.
pub fn can_accept_external_paths(dragged: &dyn Any, overlays: &OverlayStack) -> bool {
    should_accept_drop(overlays) && dragged.is::<ExternalPaths>()
}

/// Extracts dropped paths only when the shared `overlay_active` guard permits drops and the
/// payload is non-empty.
pub fn accept_drop_paths(paths: &ExternalPaths, overlays: &OverlayStack) -> Option<Vec<PathBuf>> {
    if !should_accept_drop(overlays) {
        return None;
    }
    let slice = paths.paths();
    if slice.is_empty() {
        return None;
    }
    Some(slice.to_vec())
}

/// Renders the strictly opaque `.shadow_none()` drop overlay banner shown over open documents
/// while files or folders are dragged over the window (`DESIGN.md` & `#4` AC2).
///
/// Returns `None` when `has_open_documents` is `false` (empty state renders its own drag feedback).
pub fn render_drop_overlay_banner(
    tokens: &ThemeTokens,
    has_open_documents: bool,
) -> Option<AnyElement> {
    if !has_open_documents {
        return None;
    }

    Some(
        div()
            .id(DROP_OVERLAY_BANNER_ID)
            .role(Role::Status)
            .aria_label("松开以导入图片、PDF 或文件夹")
            .absolute()
            .inset_3()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(SPACE_SM))
            .rounded(px(RADIUS_CARD))
            .shadow_none()
            .bg(to_gpui_hsla(tokens.flyout_bg))
            .border_2()
            .border_color(to_gpui_hsla(tokens.accent))
            .child(
                div()
                    .text_size(px(TITLE_PX))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_gpui_hsla(tokens.ink))
                    .child("松开以导入图片、PDF 或文件夹"),
            )
            .child(
                div()
                    .text_size(px(META_PX))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(to_gpui_hsla(tokens.muted))
                    .child("支持 JPG、PNG、WebP、BMP、PDF"),
            )
            .into_any_element(),
    )
}

/// Visual severity tone of an import summary toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportToastTone {
    Success,
    Info,
    Warning,
    Error,
}

/// Structured toast notification model summarizing an **Import Batch** outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportToast {
    pub tone: ImportToastTone,
    pub message: String,
    pub added_count: usize,
    pub existing_count: usize,
    pub ignored_count: usize,
    pub skipped_count: usize,
}

impl ImportToast {
    pub fn from_import(batch: &ImportBatchOutcome, scan: &ImportScanResult) -> Self {
        let tone = if scan.documents.is_empty() {
            ImportToastTone::Warning
        } else if batch.added_count > 0 {
            ImportToastTone::Success
        } else {
            ImportToastTone::Info
        };

        Self {
            tone,
            message: format_import_toast(batch, scan),
            added_count: batch.added_count,
            existing_count: batch.existing_count,
            ignored_count: scan.ignored_count,
            skipped_count: scan.skipped_count,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        Self {
            tone: ImportToastTone::Error,
            message: message.into(),
            added_count: 0,
            existing_count: 0,
            ignored_count: 0,
            skipped_count: 0,
        }
    }
}

/// Renders a strictly opaque `.shadow_none()` toast notification bar for import feedback.
pub fn render_import_toast(toast: &ImportToast, tokens: &ThemeTokens) -> AnyElement {
    let indicator_color = match toast.tone {
        ImportToastTone::Success | ImportToastTone::Warning => to_gpui_hsla(tokens.accent),
        ImportToastTone::Info => to_gpui_hsla(tokens.muted),
        ImportToastTone::Error => to_gpui_hsla(tokens.danger),
    };

    div()
        .id(IMPORT_TOAST_ID)
        .role(Role::Status)
        .aria_label(toast.message.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_SM))
        .px_3()
        .py_2()
        .rounded(px(RADIUS_CARD))
        .shadow_none()
        .bg(to_gpui_hsla(tokens.flyout_bg))
        .border_1()
        .border_color(to_gpui_hsla(tokens.flyout_border))
        .child(
            div()
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .flex_shrink_0()
                .bg(indicator_color),
        )
        .child(
            div()
                .text_size(px(BODY_PX))
                .font_weight(FontWeight::NORMAL)
                .text_color(to_gpui_hsla(tokens.ink))
                .child(toast.message.clone()),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use gpui_kit::{ExternalPaths, TestAppContext};
    use mosaic_core::{
        import_scanner::{ImportScanFilter, ImportScanResult},
        overlay::{ConfirmDialogKind, OverlayStack},
        theme::ThemeTokens,
        workspace::{DocumentKind, ImportBatchOutcome, ImportDocumentInput},
    };

    use super::{
        ImportToast, ImportToastTone, accept_drop_paths, can_accept_external_paths,
        render_drop_overlay_banner, render_import_toast, should_accept_drop, spawn_import_scan,
    };

    #[test]
    fn drag_and_drop_gate_rejects_drops_whenever_any_overlay_is_open() {
        let mut overlays = OverlayStack::new();
        let sample = ExternalPaths(vec![PathBuf::from(r"D:\photo.png")].into());

        assert!(should_accept_drop(&overlays));
        assert!(can_accept_external_paths(&sample, &overlays));
        assert_eq!(
            accept_drop_paths(&sample, &overlays),
            Some(vec![PathBuf::from(r"D:\photo.png")])
        );

        overlays.open_settings();
        assert!(!should_accept_drop(&overlays));
        assert!(!can_accept_external_paths(&sample, &overlays));
        assert_eq!(accept_drop_paths(&sample, &overlays), None);

        overlays.open_about();
        assert!(!should_accept_drop(&overlays));

        overlays.open_confirm(ConfirmDialogKind::ResetWorkspace {
            total_count: 3,
            unexported_count: 1,
        });
        assert!(!should_accept_drop(&overlays));

        // Dismiss one by one until empty; drop remains blocked until last overlay closes.
        overlays.dismiss_top();
        assert!(!should_accept_drop(&overlays));
        overlays.dismiss_top();
        assert!(!should_accept_drop(&overlays));
        overlays.dismiss_top();
        assert!(should_accept_drop(&overlays));
    }

    #[test]
    fn drop_overlay_banner_shows_only_when_documents_are_open() {
        let tokens = ThemeTokens::light();
        assert!(render_drop_overlay_banner(&tokens, false).is_none());
        assert!(render_drop_overlay_banner(&tokens, true).is_some());
    }

    #[test]
    fn import_toast_maps_tones_and_counts_accurately() {
        let tokens = ThemeTokens::dark();
        let empty_scan = ImportScanResult {
            documents: vec![],
            ignored_count: 2,
            skipped_count: 1,
        };
        let warn = ImportToast::from_import(&ImportBatchOutcome::default(), &empty_scan);
        assert_eq!(warn.tone, ImportToastTone::Warning);
        assert_eq!(warn.ignored_count, 2);
        assert_eq!(warn.skipped_count, 1);
        assert!(warn.message.contains("忽略"));
        let _ = render_import_toast(&warn, &tokens);

        let added_scan = ImportScanResult {
            documents: vec![ImportDocumentInput::from_path(
                r"D:\a.png",
                DocumentKind::Image,
            )],
            ignored_count: 1,
            skipped_count: 0,
        };
        let added_batch = ImportBatchOutcome {
            added_count: 1,
            existing_count: 0,
            activated_doc_id: Some("d:\\a.png".to_owned()),
            activated_was_existing: false,
            auto_expanded_folders: vec![],
        };
        let ok = ImportToast::from_import(&added_batch, &added_scan);
        assert_eq!(ok.tone, ImportToastTone::Success);
        assert_eq!(ok.added_count, 1);
        assert!(ok.message.contains("已导入 1"));

        let dup_batch = ImportBatchOutcome {
            added_count: 0,
            existing_count: 1,
            activated_doc_id: Some("d:\\a.png".to_owned()),
            activated_was_existing: true,
            auto_expanded_folders: vec![],
        };
        let info = ImportToast::from_import(&dup_batch, &added_scan);
        assert_eq!(info.tone, ImportToastTone::Info);
        assert!(info.message.contains("已在工作区"));

        let err = ImportToast::error("扫描失败");
        assert_eq!(err.tone, ImportToastTone::Error);
    }

    #[gpui_kit::test]
    async fn async_import_scan_runs_on_background_executor(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("scan.png");
        let pdf = dir.path().join("contract.pdf");
        fs::write(&img, b"x").unwrap();
        fs::write(&pdf, b"x").unwrap();

        assert!(super::DOCUMENT_PICKER_EXTENSIONS.contains(&"pdf"));
        assert!(super::DOCUMENT_PICKER_EXTENSIONS.contains(&"jpg"));

        let task = cx.update(|cx| {
            spawn_import_scan(
                vec![dir.path().to_path_buf()],
                ImportScanFilter::ImagesAndPdf,
                cx,
            )
        });
        let result = task.await;
        assert_eq!(result.documents.len(), 2);
        assert_eq!(result.documents[0].display_name, "contract.pdf");
        assert_eq!(result.documents[0].kind, DocumentKind::Pdf);
        assert_eq!(result.documents[1].display_name, "scan.png");
        assert_eq!(result.documents[1].kind, DocumentKind::Image);
    }
}
