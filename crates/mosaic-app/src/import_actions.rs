//! Native `rfd::AsyncFileDialog` file/folder pickers, async scan helper, window drag-and-drop
//! overlay guard, opaque drop overlay banner, and import toast notification model (`#4`).

use std::any::Any;
use std::path::{Path, PathBuf};

use gpui_kit::{
    AnyElement, App, Div, ExternalPaths, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Role, Stateful, StatefulInteractiveElement as _, Styled as _, Task, div,
    px, relative, rems,
};
use mosaic_core::{
    import_scanner::{
        ALL_SUPPORTED_EXTENSIONS, IMAGE_EXTENSIONS, ImportScanFilter, ImportScanResult,
        PDF_EXTENSIONS, format_import_toast, scan_import_paths,
    },
    overlay::OverlayStack,
    theme::{
        META_LINE_HEIGHT, META_REM, RADIUS_CARD, SPACE_SM, TITLE_LINE_HEIGHT, TITLE_REM,
        ThemeTokens,
    },
    workspace::ImportBatchOutcome,
};

use crate::theme_bridge::to_gpui_hsla;

/// Supported raster image extensions (`JPG`/`JPEG`/`PNG`/`WebP`/`BMP`).
pub const IMAGE_PICKER_EXTENSIONS: &[&str] = IMAGE_EXTENSIONS;

/// All supported Mosaic document extensions (`JPG`/`JPEG`/`PNG`/`WebP`/`BMP`/`PDF`, `#8` AC6).
pub const DOCUMENT_PICKER_EXTENSIONS: &[&str] = ALL_SUPPORTED_EXTENSIONS;

/// Element ID for the window drag-and-drop overlay banner shown when documents are open.
pub const DROP_OVERLAY_BANNER_ID: &str = "mosaic-drop-overlay-banner";

#[cfg(test)]
fn finish_import_element(el: Stateful<Div>) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    el.test_support().into_any_element()
}

#[cfg(not(test))]
fn finish_import_element(el: Stateful<Div>) -> AnyElement {
    el.into_any_element()
}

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

/// Window drag-and-drop gate: returns `false` whenever any overlay (`Settings`,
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

    Some(finish_import_element(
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
                    .text_size(rems(TITLE_REM))
                    .line_height(relative(TITLE_LINE_HEIGHT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_gpui_hsla(tokens.ink))
                    .child("松开以导入图片、PDF 或文件夹"),
            )
            .child(
                div()
                    .text_size(rems(META_REM))
                    .line_height(relative(META_LINE_HEIGHT))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(to_gpui_hsla(tokens.muted))
                    .child("支持 JPG、PNG、WebP、BMP、PDF"),
            ),
    ))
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
///
/// Rendered through `export_actions::render_shell_toast` via `ShellToast::from(ImportToast)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportToast {
    pub tone: ImportToastTone,
    pub message: String,
    #[cfg(test)]
    pub added_count: usize,
    #[cfg(test)]
    pub existing_count: usize,
    #[cfg(test)]
    pub ignored_count: usize,
    #[cfg(test)]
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
            #[cfg(test)]
            added_count: batch.added_count,
            #[cfg(test)]
            existing_count: batch.existing_count,
            #[cfg(test)]
            ignored_count: scan.ignored_count,
            #[cfg(test)]
            skipped_count: scan.skipped_count,
        }
    }

    #[cfg(test)]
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

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use gpui_kit::{
        AppContext as _, Context, ExternalPaths, FileDropEvent, InputEvent as _,
        InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, point, prelude::FluentBuilder as _, px, size,
        test::TestWindowExt as _,
    };
    use mosaic_core::{
        import_scanner::{ImportScanFilter, ImportScanResult},
        overlay::{ConfirmDialogKind, OverlayStack},
        theme::ThemeTokens,
        workspace::{DocumentKind, ImportBatchOutcome, ImportDocumentInput},
    };

    use crate::export_actions::{ShellToast, render_shell_toast};

    use super::{
        DROP_OVERLAY_BANNER_ID, ImportToast, ImportToastTone, accept_drop_paths,
        can_accept_external_paths, render_drop_overlay_banner, should_accept_drop,
        spawn_import_scan,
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

        overlays.open_confirm(ConfirmDialogKind::ResetWorkspace {
            total_count: 3,
            unexported_count: 1,
        });
        assert!(!should_accept_drop(&overlays));

        // Dismiss one by one until empty; drop remains blocked until last overlay closes.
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
        let shell_toast = ShellToast::from(warn);
        let _ = render_shell_toast(&shell_toast, &tokens, None, None);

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

    struct DragOverlayHarness {
        has_open_documents: bool,
        overlays: OverlayStack,
        dragging_external_files: bool,
        empty_state_drag_events: Vec<bool>,
        dropped_batches: Vec<Vec<PathBuf>>,
    }

    impl DragOverlayHarness {
        fn set_dragging_external_files(&mut self, active: bool, cx: &mut Context<Self>) {
            let effective = active && !self.overlays.is_active();
            if self.dragging_external_files == effective {
                return;
            }
            self.dragging_external_files = effective;
            self.empty_state_drag_events
                .push(effective && !self.has_open_documents);
            cx.notify();
        }
    }

    impl Render for DragOverlayHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            if self.dragging_external_files && (!cx.has_active_drag() || self.overlays.is_active())
            {
                self.dragging_external_files = false;
                self.empty_state_drag_events.push(false);
            }
            let overlays_for_can_drop = self.overlays.clone();
            let overlays_for_drop = self.overlays.clone();
            let banner = (!self.overlays.is_active() && self.dragging_external_files)
                .then(|| render_drop_overlay_banner(&tokens, self.has_open_documents))
                .flatten();

            div()
                .id("drag-overlay-harness-root")
                .relative()
                .size_full()
                .can_drop(move |dragged, _, _| {
                    can_accept_external_paths(dragged, &overlays_for_can_drop)
                })
                .on_drag_move::<ExternalPaths>(cx.listener(|this, _event, _window, cx| {
                    this.set_dragging_external_files(true, cx);
                }))
                .on_file_drop_exit(cx.listener(|this, _event, _window, cx| {
                    this.set_dragging_external_files(false, cx);
                }))
                .on_drop::<ExternalPaths>(cx.listener(move |this, paths, _window, cx| {
                    this.set_dragging_external_files(false, cx);
                    if let Some(accepted) = accept_drop_paths(paths, &overlays_for_drop) {
                        this.dropped_batches.push(accepted);
                        cx.notify();
                    }
                }))
                .when_some(banner, |this, el| this.child(el))
        }
    }

    /// Seam 3 Regression Test (`#4` AC2):
    /// Verifies external file drag-over mounts `DROP_OVERLAY_BANNER_ID` when documents are open,
    /// clears it cleanly on `FileDropEvent::Exited` and `FileDropEvent::Submit` (while still
    /// delivering dropped paths), emits empty-state drag events when workspace is empty, and
    /// suppresses both banner and drops whenever any overlay is active.
    #[gpui_kit::test]
    fn seam3_external_file_drag_mounts_drop_banner_and_emits_empty_state_feedback(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let handle = cx.open_window(size(px(900.0), px(600.0)), |_window, _cx| {
            DragOverlayHarness {
                has_open_documents: true,
                overlays: OverlayStack::new(),
                dragging_external_files: false,
                empty_state_drag_events: Vec::new(),
                dropped_batches: Vec::new(),
            }
        });
        let view = handle.root(cx).expect("drag overlay harness");

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find(DROP_OVERLAY_BANNER_ID).is_none());

            let pos = point(px(300.0), px(300.0));
            let paths = ExternalPaths(vec![PathBuf::from(r"D:\photo.png")].into());

            // 1. Open documents: Entered -> DROP_OVERLAY_BANNER_ID mounts; Exited -> unmounts.
            window.dispatch_event(
                FileDropEvent::Entered {
                    position: pos,
                    paths: paths.clone(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(
                window.find(DROP_OVERLAY_BANNER_ID).visible(),
                "drop overlay banner MUST mount while dragging external files over open documents"
            );

            window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
            window.render_frame(cx);
            assert!(
                window.try_find(DROP_OVERLAY_BANNER_ID).is_none(),
                "drop overlay banner MUST clear when external drag leaves the window"
            );

            // 2. Open documents: Entered + Submit -> accepts drop AND clears banner.
            window.dispatch_event(
                FileDropEvent::Entered {
                    position: pos,
                    paths: paths.clone(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(window.find(DROP_OVERLAY_BANNER_ID).visible());

            window.dispatch_event(
                FileDropEvent::Submit { position: pos }.to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
            window.render_frame(cx);
            assert!(window.try_find(DROP_OVERLAY_BANNER_ID).is_none());
            assert_eq!(view.read(cx).dropped_batches.len(), 1);

            // 3. Empty workspace: banner stays None, empty_state_drag receives true -> false.
            view.update(cx, |this, cx| {
                this.has_open_documents = false;
                this.empty_state_drag_events.clear();
                cx.notify();
            });
            window.render_frame(cx);

            window.dispatch_event(
                FileDropEvent::Entered {
                    position: pos,
                    paths: paths.clone(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(window.try_find(DROP_OVERLAY_BANNER_ID).is_none());
            assert_eq!(view.read(cx).empty_state_drag_events, vec![true]);

            window.dispatch_event(FileDropEvent::Exited.to_platform_input(), cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).empty_state_drag_events, vec![true, false]);

            // 4. Active overlay suppresses banner, empty-state drag, and drops.
            view.update(cx, |this, cx| {
                this.has_open_documents = true;
                this.overlays.open_settings();
                cx.notify();
            });
            window.render_frame(cx);

            window.dispatch_event(
                FileDropEvent::Entered {
                    position: pos,
                    paths,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(window.try_find(DROP_OVERLAY_BANNER_ID).is_none());

            window.dispatch_event(
                FileDropEvent::Submit { position: pos }.to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(FileDropEvent::Ended.to_platform_input(), cx);
            window.render_frame(cx);
            assert_eq!(view.read(cx).dropped_batches.len(), 1);
        })
        .unwrap();
    }
}
