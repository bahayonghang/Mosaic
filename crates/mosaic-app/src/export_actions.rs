//! Native Save As dialog builder, Windows Explorer reveal (`explorer /select`), opaque export
//! completion toast with clickable `"打开文件夹"` action, progress formatter, and Window Close
//! Guard helper (`#7`).

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    div,
    prelude::FluentBuilder as _,
    px, relative, rems,
};
use mosaic_core::{
    export::{ExportImageFormat, build_default_export_path},
    overlay::{ConfirmDialogKind, OverlayStack},
    settings::{DEFAULT_EXPORT_SUFFIX, validate_and_normalize_export_suffix},
    theme::{BODY_LINE_HEIGHT, RADIUS_CARD, SPACE_MD, SPACE_SM, ThemeTokens},
    workspace::Workspace,
};

use crate::{
    import_actions::{ImportToast, ImportToastTone},
    theme_bridge::to_gpui_hsla,
};

/// Stable element ID for the opaque export / workspace toast notification card.
pub const EXPORT_TOAST_ID: &str = "mosaic-export-toast";

/// Stable element ID for the clickable `"打开文件夹"` toast action button.
pub const EXPORT_TOAST_OPEN_FOLDER_ID: &str = "mosaic-export-toast-open-folder";

/// Stable element ID for the toast dismiss button.
pub const EXPORT_TOAST_DISMISS_ID: &str = "mosaic-export-toast-dismiss";

/// Pure testable specification of a native Save As dialog (`#7` AC3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveAsDialogSpec {
    pub initial_dir: Option<PathBuf>,
    pub default_file_name: String,
    pub filters: Vec<(&'static str, &'static [&'static str])>,
}

/// Computes the Save As dialog directory, `<stem><suffix>.<ext>` default filename, and source-
/// format-prioritized filter list (`#7` AC3).
pub fn save_as_dialog_spec(source_path: &Path, export_suffix: &str) -> SaveAsDialogSpec {
    let suffix = validate_and_normalize_export_suffix(export_suffix)
        .unwrap_or_else(|_| DEFAULT_EXPORT_SUFFIX.to_owned());

    let default_file_name = build_default_export_path(source_path, &suffix, None)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| {
            let fallback = source_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "export.png".to_owned());
            format!("{fallback}{suffix}")
        });

    let initial_dir = source_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);

    let mut ordered_formats = Vec::with_capacity(ExportImageFormat::all().len());
    if let Some(primary) = ExportImageFormat::from_path(source_path) {
        ordered_formats.push(primary);
    }
    for fmt in ExportImageFormat::all() {
        if !ordered_formats.contains(&fmt) {
            ordered_formats.push(fmt);
        }
    }
    let filters = ordered_formats
        .into_iter()
        .map(ExportImageFormat::filter_spec)
        .collect();

    SaveAsDialogSpec {
        initial_dir,
        default_file_name,
        filters,
    }
}

/// Builds a configured `rfd::AsyncFileDialog` for Save As defaulting to `<stem><suffix>.<ext>`
/// in `source_path`'s directory with the source format filter prioritized first (`#7` AC3).
pub fn build_save_as_image_dialog(source_path: &Path, export_suffix: &str) -> rfd::AsyncFileDialog {
    let spec = save_as_dialog_spec(source_path, export_suffix);
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("另存为")
        .set_file_name(&spec.default_file_name);
    if let Some(dir) = spec.initial_dir.as_deref() {
        dialog = dialog.set_directory(dir);
    }
    for (label, exts) in spec.filters {
        dialog = dialog.add_filter(label, exts);
    }
    dialog
}

/// Computes the PDF Save As dialog directory, `<stem><suffix>.pdf` default filename, and strict
/// PDF-only filter (`#8` AC6).
pub fn save_as_pdf_dialog_spec(source_path: &Path, export_suffix: &str) -> SaveAsDialogSpec {
    let suffix = validate_and_normalize_export_suffix(export_suffix)
        .unwrap_or_else(|_| DEFAULT_EXPORT_SUFFIX.to_owned());

    let default_file_name = build_default_export_path(source_path, &suffix, Some("pdf"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| format!("export{suffix}.pdf"));

    let initial_dir = source_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf);

    SaveAsDialogSpec {
        initial_dir,
        default_file_name,
        filters: vec![("PDF 文档", &["pdf"])],
    }
}

/// Builds a configured `rfd::AsyncFileDialog` for PDF Save As with a PDF-only filter (`#8` AC6).
pub fn build_save_as_pdf_dialog(source_path: &Path, export_suffix: &str) -> rfd::AsyncFileDialog {
    let spec = save_as_pdf_dialog_spec(source_path, export_suffix);
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("另存为 PDF")
        .set_file_name(&spec.default_file_name);
    if let Some(dir) = spec.initial_dir.as_deref() {
        dialog = dialog.set_directory(dir);
    }
    for (label, exts) in spec.filters {
        dialog = dialog.add_filter(label, exts);
    }
    dialog
}

/// Opens the native Save As dialog for a PDF document and returns the chosen path, if any.
pub async fn pick_save_as_pdf_path(source_path: PathBuf, export_suffix: String) -> Option<PathBuf> {
    let handle = build_save_as_pdf_dialog(&source_path, &export_suffix)
        .save_file()
        .await?;
    Some(handle.path().to_path_buf())
}

/// Opens the native Save As dialog for an image document and returns the chosen path, if any.
pub async fn pick_save_as_image_path(
    source_path: PathBuf,
    export_suffix: String,
) -> Option<PathBuf> {
    let handle = build_save_as_image_dialog(&source_path, &export_suffix)
        .save_file()
        .await?;
    Some(handle.path().to_path_buf())
}

/// Formats the Windows `explorer.exe` `/select,"<path>"` argument, stripping `\\?\` verbatim
/// prefixes so Windows Explorer highlights the exported file reliably (`#7` AC4).
pub fn format_explorer_select_arg(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let cleaned = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        raw.into_owned()
    };
    let normalized = cleaned.replace('/', "\\");
    format!(r#"/select,"{normalized}""#)
}

/// Reveals `path` in Windows File Explorer (`explorer /select,<path>`) on a detached process
/// without ever blocking the UI thread (`#7` AC4).
pub fn reveal_in_explorer(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let arg = format_explorer_select_arg(path);
        std::process::Command::new("explorer")
            .raw_arg(arg)
            .spawn()?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let target = path.parent().unwrap_or(path);
        open::that(target)
    }
}

/// Formats sequential Export All live progress copy (`"正在导出 {current}/{total}…"`).
pub fn format_export_progress(current: usize, total: usize) -> String {
    format!("正在导出 {current}/{total}…")
}

/// Formats per-page PDF export progress for both single-document export and mixed batch
/// `Export All` (`"正在导出 2/3（第 4/10 页）…"` / `"正在导出（第 4/10 页）…"`).
pub fn format_export_pdf_page_progress(
    doc_current: usize,
    doc_total: usize,
    page_current: usize,
    page_total: usize,
) -> String {
    if doc_total > 1 {
        format!("正在导出 {doc_current}/{doc_total}（第 {page_current}/{page_total} 页）…")
    } else {
        format!("正在导出（第 {page_current}/{page_total} 页）…")
    }
}

/// Unified Host Shell toast model supporting import summaries, export completions with clickable
/// `"打开文件夹"` reveal targets, and error reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellToast {
    pub tone: ImportToastTone,
    pub message: String,
    pub reveal_path: Option<PathBuf>,
}

impl From<ImportToast> for ShellToast {
    fn from(toast: ImportToast) -> Self {
        Self {
            tone: toast.tone,
            message: toast.message,
            reveal_path: None,
        }
    }
}

impl ShellToast {
    pub fn export_success(exported_path: PathBuf) -> Self {
        let name = exported_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| exported_path.to_string_lossy().into_owned());
        Self {
            tone: ImportToastTone::Success,
            message: format!("已导出：{name}"),
            reveal_path: Some(exported_path),
        }
    }

    pub fn export_error(message: impl Into<String>) -> Self {
        Self {
            tone: ImportToastTone::Error,
            message: message.into(),
            reveal_path: None,
        }
    }

    pub fn from_export_all(
        total: usize,
        succeeded: usize,
        errors: &[String],
        last_succeeded: Option<PathBuf>,
    ) -> Self {
        if errors.is_empty() {
            return Self {
                tone: ImportToastTone::Success,
                message: format!("已全部导出 {succeeded} 个文件"),
                reveal_path: last_succeeded,
            };
        }

        let summary = if errors.len() <= 2 {
            errors.join("；")
        } else {
            format!("{}；等 {} 项错误", errors[0], errors.len())
        };

        if succeeded > 0 {
            Self {
                tone: ImportToastTone::Warning,
                message: format!(
                    "已导出 {succeeded}/{total} 个文件，{} 个失败：{summary}",
                    errors.len()
                ),
                reveal_path: last_succeeded,
            }
        } else {
            Self {
                tone: ImportToastTone::Error,
                message: format!("全部导出失败（{}/{total}）：{summary}", errors.len()),
                reveal_path: None,
            }
        }
    }
}

/// Callback invoked when the user clicks `"打开文件夹"` inside an export completion toast.
pub type ToastRevealCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

/// Callback invoked when the user dismisses the active toast notification.
pub type ToastDismissCallback = Rc<dyn Fn(&mut Window, &mut App)>;

#[cfg(test)]
fn finish_toast_element(el: Stateful<Div>) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    el.test_support().into_any_element()
}

#[cfg(not(test))]
fn finish_toast_element(el: Stateful<Div>) -> AnyElement {
    el.into_any_element()
}

/// Renders a strictly opaque `.shadow_none()` toast notification bar with optional clickable
/// `"打开文件夹"` action button (`DESIGN.md` & `#7` AC4).
pub fn render_shell_toast(
    toast: &ShellToast,
    tokens: &ThemeTokens,
    on_reveal: Option<ToastRevealCallback>,
    on_dismiss: Option<ToastDismissCallback>,
) -> AnyElement {
    let indicator_color = match toast.tone {
        ImportToastTone::Success | ImportToastTone::Warning => to_gpui_hsla(tokens.accent),
        ImportToastTone::Info => to_gpui_hsla(tokens.muted),
        ImportToastTone::Error => to_gpui_hsla(tokens.danger),
    };

    let reveal_path = toast.reveal_path.clone();

    finish_toast_element(
        div()
            .id(EXPORT_TOAST_ID)
            // The message scrolls over the editor; neither a wheel event nor
            // pressing its actions may reach the zoom or brush underneath.
            .occlude()
            .role(Role::Status)
            .aria_label(toast.message.clone())
            .max_w(px(560.0))
            .text_size(rems(1.0))
            .line_height(relative(BODY_LINE_HEIGHT))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(SPACE_SM))
            .px(px(SPACE_MD))
            .py(px(SPACE_SM))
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
                    .flex_1()
                    .min_w_0()
                    .id("mosaic-toast-message")
                    .max_h(px(160.0))
                    .overflow_y_scroll()
                    .whitespace_normal()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(to_gpui_hsla(tokens.ink))
                    .child(toast.message.clone()),
            )
            .when_some(reveal_path, |this, path| {
                let on_reveal = on_reveal.clone();
                this.child(
                    Button::new(EXPORT_TOAST_OPEN_FOLDER_ID)
                        .ghost()
                        .with_size(px(22.0))
                        .h(rems(BODY_LINE_HEIGHT + 0.5))
                        .flex_shrink_0()
                        .icon(Icon::new(IconName::FolderOpen).xsmall())
                        .child(
                            div()
                                .text_size(rems(1.0))
                                .line_height(relative(BODY_LINE_HEIGHT))
                                .whitespace_nowrap()
                                .flex_shrink_0()
                                .child("打开文件夹"),
                        )
                        .accessibility_label("打开导出文件所在文件夹")
                        .text_color(to_gpui_hsla(tokens.accent_text))
                        .font_weight(FontWeight::SEMIBOLD)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            if let Some(ref cb) = on_reveal {
                                cb(path.clone(), window, cx);
                            }
                        }),
                )
            })
            .child(
                Button::new(EXPORT_TOAST_DISMISS_ID)
                    .ghost()
                    .with_size(px(28.0))
                    .flex_shrink_0()
                    .icon(Icon::new(IconName::WindowClose).xsmall())
                    .accessibility_label("关闭提示")
                    .text_color(to_gpui_hsla(tokens.muted))
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        if let Some(ref cb) = on_dismiss {
                            cb(window, cx);
                        }
                    }),
            ),
    )
}

/// Evaluates the Window Close Guard (`#7` AC5):
/// - Returns `true` (permit close) when `allow_confirmed_close` is set or zero documents are in
///   **Unexported State**.
/// - Returns `false` (block close) and opens `ConfirmDialogKind::CloseWindow { unexported_count }`
///   when at least one document is unexported.
pub fn evaluate_window_close_guard(
    allow_confirmed_close: bool,
    workspace: &Workspace,
    overlays: &mut OverlayStack,
) -> bool {
    if allow_confirmed_close {
        return true;
    }
    let unexported_count = workspace.unexported_count();
    if unexported_count == 0 {
        return true;
    }
    overlays.open_confirm(ConfirmDialogKind::CloseWindow { unexported_count });
    false
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, VisualTestContext, Window, base::Root, div, px, size,
        test::TestWindowExt as _,
    };
    use mosaic_core::{
        overlay::{ConfirmDialogKind, OverlayStack},
        settings::DEFAULT_EXPORT_SUFFIX,
        theme::ThemeTokens,
        workspace::{DocumentKind, ImportDocumentInput, Workspace},
    };
    use mosaic_nsh::confirm_dialog::ConfirmDialogCopy;

    use crate::import_actions::ImportToastTone;

    use super::{
        EXPORT_TOAST_DISMISS_ID, EXPORT_TOAST_ID, EXPORT_TOAST_OPEN_FOLDER_ID, ShellToast,
        evaluate_window_close_guard, format_explorer_select_arg, format_export_pdf_page_progress,
        format_export_progress, render_shell_toast, save_as_dialog_spec, save_as_pdf_dialog_spec,
    };

    #[test]
    fn save_as_pdf_dialog_spec_enforces_pdf_only_filter_and_default_name() {
        let spec = save_as_pdf_dialog_spec(Path::new(r"D:\docs\合同.PDF"), "  _打码版  ");
        assert_eq!(spec.initial_dir, Some(PathBuf::from(r"D:\docs")));
        assert_eq!(spec.default_file_name, "合同_打码版.pdf");
        assert_eq!(spec.filters.len(), 1);
        assert_eq!(spec.filters[0].1, &["pdf"]);

        assert_eq!(
            format_export_pdf_page_progress(2, 3, 4, 10),
            "正在导出 2/3（第 4/10 页）…"
        );
        assert_eq!(
            format_export_pdf_page_progress(1, 1, 2, 5),
            "正在导出（第 2/5 页）…"
        );
    }

    #[test]
    fn save_as_dialog_spec_prioritizes_source_format_and_builds_default_name() {
        let png_spec = save_as_dialog_spec(Path::new(r"D:\photos\证书.png"), "  _打码版  ");
        assert_eq!(png_spec.initial_dir, Some(PathBuf::from(r"D:\photos")));
        assert_eq!(png_spec.default_file_name, "证书_打码版.png");
        assert_eq!(png_spec.filters.len(), 4);
        assert_eq!(png_spec.filters[0].1, &["png"]);

        let jpg_spec = save_as_dialog_spec(Path::new(r"D:\photos\scan.JPEG"), "_脱敏");
        assert_eq!(jpg_spec.default_file_name, "scan_脱敏.JPEG");
        assert_eq!(jpg_spec.filters[0].1, &["jpg", "jpeg"]);

        let webp_spec = save_as_dialog_spec(Path::new(r"D:\photos\pic.webp"), "   ");
        assert_eq!(
            webp_spec.default_file_name,
            format!("pic{DEFAULT_EXPORT_SUFFIX}.webp")
        );
        assert_eq!(webp_spec.filters[0].1, &["webp"]);

        let bmp_spec = save_as_dialog_spec(Path::new(r"D:\photos\raw.BMP"), "_out");
        assert_eq!(bmp_spec.default_file_name, "raw_out.BMP");
        assert_eq!(bmp_spec.filters[0].1, &["bmp"]);
    }

    #[test]
    fn format_explorer_select_arg_strips_verbatim_prefix_and_quotes_paths() {
        assert_eq!(
            format_explorer_select_arg(Path::new(r"\\?\D:\My Folder\证书, 1_打码版.png")),
            r#"/select,"D:\My Folder\证书, 1_打码版.png""#
        );
        assert_eq!(
            format_explorer_select_arg(Path::new(r"\\?\UNC\fileserver\share\a.jpg")),
            r#"/select,"\\fileserver\share\a.jpg""#
        );
        assert_eq!(
            format_explorer_select_arg(Path::new(r"D:\clean\out.webp")),
            r#"/select,"D:\clean\out.webp""#
        );
    }

    #[test]
    fn export_all_toast_and_progress_summarize_all_outcomes() {
        assert_eq!(format_export_progress(2, 5), "正在导出 2/5…");

        let ok_path = PathBuf::from(r"D:\out\a_打码版.png");
        let ok = ShellToast::from_export_all(3, 3, &[], Some(ok_path.clone()));
        assert_eq!(ok.tone, ImportToastTone::Success);
        assert!(ok.message.contains('3'));
        assert_eq!(ok.reveal_path, Some(ok_path.clone()));

        let partial = ShellToast::from_export_all(
            3,
            2,
            &["c.pdf：PDF 导出将在工单 #8 接入".to_owned()],
            Some(ok_path.clone()),
        );
        assert_eq!(partial.tone, ImportToastTone::Warning);
        assert!(partial.message.contains("2/3"));
        assert!(partial.message.contains("1"));
        assert_eq!(partial.reveal_path, Some(ok_path));

        let failed = ShellToast::from_export_all(
            2,
            0,
            &[
                "a.png：磁盘空间不足".to_owned(),
                "b.jpg：权限不足".to_owned(),
            ],
            None,
        );
        assert_eq!(failed.tone, ImportToastTone::Error);
        assert!(failed.message.contains("2/2"));
        assert_eq!(failed.reveal_path, None);
    }

    struct ToastHarness {
        toast: ShellToast,
        revealed: Rc<RefCell<Option<PathBuf>>>,
        dismissed: Rc<Cell<usize>>,
    }

    impl Render for ToastHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let revealed = self.revealed.clone();
            let dismissed = self.dismissed.clone();

            div()
                .id("toast-harness-root")
                .size_full()
                .flex()
                .items_end()
                .justify_end()
                .p_4()
                .child(render_shell_toast(
                    &self.toast,
                    &tokens,
                    Some(Rc::new(move |path, _, _| {
                        *revealed.borrow_mut() = Some(path);
                    })),
                    Some(Rc::new(move |_, _| {
                        dismissed.set(dismissed.get() + 1);
                    })),
                ))
        }
    }

    #[gpui_kit::test]
    fn seam3_export_toast_open_folder_button_invokes_reveal_and_dismiss(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let revealed = Rc::new(RefCell::new(None));
        let dismissed = Rc::new(Cell::new(0usize));
        let target = PathBuf::from(r"D:\exports\receipt_打码版.png");

        let rev = revealed.clone();
        let dis = dismissed.clone();
        let target_clone = target.clone();
        let handle = cx.open_window(size(px(900.0), px(600.0)), |window, cx| {
            let view = cx.new(|_| ToastHarness {
                toast: ShellToast::export_success(target_clone),
                revealed: rev,
                dismissed: dis,
            });
            Root::new(view, window, cx)
        });

        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(EXPORT_TOAST_ID).visible());
            assert!(window.find(EXPORT_TOAST_OPEN_FOLDER_ID).visible());

            window.click(EXPORT_TOAST_OPEN_FOLDER_ID, cx);
            assert_eq!(*revealed.borrow(), Some(target));
            assert_eq!(
                dismissed.get(),
                0,
                "clicking 打开文件夹 must not accidentally dismiss the toast"
            );

            window.click(EXPORT_TOAST_DISMISS_ID, cx);
            assert_eq!(dismissed.get(), 1);
        })
        .unwrap();
    }

    struct CloseGuardHarness {
        workspace: Workspace,
        overlays: OverlayStack,
        allow_confirmed_close: bool,
    }

    impl CloseGuardHarness {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let weak = cx.weak_entity();
            window.on_window_should_close(cx, move |_window, cx| {
                weak.update(cx, |this, cx| {
                    let allow = evaluate_window_close_guard(
                        this.allow_confirmed_close,
                        &this.workspace,
                        &mut this.overlays,
                    );
                    if !allow {
                        cx.notify();
                    }
                    allow
                })
                .unwrap_or(true)
            });

            Self {
                workspace: Workspace::new(),
                overlays: OverlayStack::new(),
                allow_confirmed_close: false,
            }
        }
    }

    impl Render for CloseGuardHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().id("close-guard-harness").size_full()
        }
    }

    #[gpui_kit::test]
    fn seam3_window_close_guard_blocks_unexported_opens_exact_count_and_allows_after_confirm_or_export(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let mut entity = None;
        let window_handle = cx.open_window(size(px(900.0), px(600.0)), |window, cx| {
            let view = cx.new(|cx| CloseGuardHarness::new(window, cx));
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = entity.expect("close guard harness mounted");
        let mut vcx = VisualTestContext::from_window(window_handle.into(), cx);

        // 1. Clean empty workspace -> close permitted immediately.
        assert!(vcx.simulate_close());

        // 2. Import 2 images and edit both -> close blocked with CloseWindow { unexported_count: 2 }.
        let (id_a, id_b) = vcx.update(|_window, cx| {
            harness.update(cx, |this, _| {
                this.workspace.import_batch(vec![
                    ImportDocumentInput::from_path(r"D:\a.png", DocumentKind::Image),
                    ImportDocumentInput::from_path(r"D:\b.jpg", DocumentKind::Image),
                ]);
                let a = this.workspace.documents()[0].id.clone();
                let b = this.workspace.documents()[1].id.clone();
                this.workspace.document_mut(&a).unwrap().record_edit();
                this.workspace.document_mut(&b).unwrap().record_edit();
                (a, b)
            })
        });

        assert!(
            !vcx.simulate_close(),
            "close guard MUST block closing when unexported documents exist"
        );
        vcx.update(|_window, cx| {
            let dialog = harness.read(cx).overlays.confirm_dialog().cloned();
            assert_eq!(
                dialog,
                Some(ConfirmDialogKind::CloseWindow {
                    unexported_count: 2
                })
            );
            let copy = ConfirmDialogCopy::from_kind(dialog.as_ref().unwrap());
            assert_eq!(copy.unexported_count, Some(2));
        });

        // 3. Cancel dialog and export 1 doc -> next close attempt blocks with count == 1.
        vcx.update(|_window, cx| {
            harness.update(cx, |this, _| {
                this.overlays.close_confirm();
                let va = this.workspace.document(&id_a).unwrap().version;
                this.workspace.mark_exported_version(&id_a, va);
            });
        });
        assert!(!vcx.simulate_close());
        vcx.update(|_window, cx| {
            assert_eq!(
                harness.read(cx).overlays.confirm_dialog(),
                Some(&ConfirmDialogKind::CloseWindow {
                    unexported_count: 1
                })
            );
        });

        // 4. Confirming CloseWindow sets allow_confirmed_close = true -> close succeeds!
        vcx.update(|_window, cx| {
            harness.update(cx, |this, _| {
                this.overlays.close_confirm();
                this.allow_confirmed_close = true;
            });
        });
        assert!(
            vcx.simulate_close(),
            "confirmed close MUST be permitted through window close guard"
        );

        // 5. Resetting confirmation flag and exporting remaining doc -> 0 unexported permits close cleanly.
        vcx.update(|_window, cx| {
            harness.update(cx, |this, _| {
                this.allow_confirmed_close = false;
                let vb = this.workspace.document(&id_b).unwrap().version;
                this.workspace.mark_exported_version(&id_b, vb);
            });
        });
        assert!(
            vcx.simulate_close(),
            "clean workspace with 0 unexported documents MUST permit close immediately"
        );
    }
}
