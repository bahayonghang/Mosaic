//! Deterministic file and recursive folder import scanner (`#4`, PDF-ready for `#8`).

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::workspace::{DocumentKind, ImportBatchOutcome, ImportDocumentInput, canonical_path_key};

/// Supported raster image extensions (`#4` runtime filter).
pub const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp"];

/// Supported PDF extension (`#8` runtime filter).
pub const PDF_EXTENSIONS: &[&str] = &["pdf"];

/// All recognized Mosaic document extensions.
pub const ALL_SUPPORTED_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "pdf"];

/// Controls which recognized document kinds are accepted during import scanning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportScanFilter {
    /// `#4` runtime scope: raster images only (`JPG`/`JPEG`/`PNG`/`WebP`/`BMP`).
    ImagesOnly,
    /// `#8` ready scope: raster images and `PDF`.
    ImagesAndPdf,
}

/// Output of scanning explicit file and folder inputs into deterministic `ImportDocumentInput`s.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportScanResult {
    pub documents: Vec<ImportDocumentInput>,
    /// Unsupported extensions and missing explicit paths.
    pub ignored_count: usize,
    /// Skipped hidden/system entries, symlinks, and unreadable entries/directories.
    pub skipped_count: usize,
}

/// Classifies a file extension into `DocumentKind` regardless of runtime filter.
pub fn classify_extension(path: &Path) -> Option<DocumentKind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
        Some(DocumentKind::Image)
    } else if PDF_EXTENSIONS.contains(&ext.as_str()) {
        Some(DocumentKind::Pdf)
    } else {
        None
    }
}

/// Classifies a file extension subject to the active `ImportScanFilter`.
pub fn classify_document_kind(path: &Path, filter: ImportScanFilter) -> Option<DocumentKind> {
    let kind = classify_extension(path)?;
    match (filter, kind) {
        (ImportScanFilter::ImagesOnly, DocumentKind::Pdf) => None,
        _ => Some(kind),
    }
}

fn is_hidden_or_system(path: &Path, meta: &Metadata) -> bool {
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with('.'))
    {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
        if meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0 {
            return true;
        }
    }
    let _ = meta;
    false
}

fn relative_dir_parts(file_path: &Path, root: &Path) -> Vec<String> {
    file_path
        .parent()
        .and_then(|parent| parent.strip_prefix(root).ok())
        .map(|rel| {
            rel.components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

struct Scanner {
    filter: ImportScanFilter,
    result: ImportScanResult,
    seen: HashSet<String>,
}

impl Scanner {
    fn new(filter: ImportScanFilter) -> Self {
        Self {
            filter,
            result: ImportScanResult::default(),
            seen: HashSet::new(),
        }
    }

    fn push_file(&mut self, path: &Path, file_size: u64, import_root: Option<&Path>) {
        let Some(kind) = classify_document_kind(path, self.filter) else {
            self.result.ignored_count += 1;
            return;
        };
        let canonical_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let key = canonical_path_key(&canonical_path);
        if !self.seen.insert(key) {
            return;
        }

        let display_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let relative_parts = import_root
            .map(|root| relative_dir_parts(path, root))
            .unwrap_or_default();

        self.result.documents.push(ImportDocumentInput {
            source_path: path.to_path_buf(),
            canonical_path,
            display_name,
            kind,
            import_root: import_root.map(Path::to_path_buf),
            relative_parts,
            file_size,
        });
    }

    fn walk_dir_recursive(&mut self, dir: &Path, out: &mut Vec<(PathBuf, u64)>) {
        let entries = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(_) => {
                self.result.skipped_count += 1;
                return;
            }
        };

        let mut paths = Vec::new();
        for entry in entries {
            match entry {
                Ok(e) => paths.push(e.path()),
                Err(_) => self.result.skipped_count += 1,
            }
        }
        paths.sort();

        for path in paths {
            let meta = match fs::symlink_metadata(&path) {
                Ok(m) => m,
                Err(_) => {
                    self.result.skipped_count += 1;
                    continue;
                }
            };
            if meta.file_type().is_symlink() || is_hidden_or_system(&path, &meta) {
                self.result.skipped_count += 1;
                continue;
            }
            if meta.file_type().is_dir() {
                self.walk_dir_recursive(&path, out);
            } else if meta.file_type().is_file() {
                out.push((path, meta.len()));
            }
        }
    }

    fn scan_folder(&mut self, root: &Path) {
        let mut found = Vec::new();
        self.walk_dir_recursive(root, &mut found);
        found.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, file_size) in found {
            self.push_file(&path, file_size, Some(root));
        }
    }
}

/// Scans explicit file and folder paths deterministically:
/// 1. Processes **explicit files** ahead of folder scans in given input order with `import_root: None`
///    (even when the explicit file also resides inside a scanned folder).
/// 2. Recursively walks folders sorted deterministically by path, skipping hidden/system entries
///    (`.` prefix + Windows `FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM`) and symlinks
///    (`symlink_metadata`), counting unsupported extensions in `ignored_count` and skipped/unreadable
///    entries in `skipped_count`.
/// 3. Deduplicates all accepted documents by canonical path.
pub fn scan_import_paths(inputs: &[PathBuf], filter: ImportScanFilter) -> ImportScanResult {
    let mut scanner = Scanner::new(filter);
    let mut explicit_files: Vec<(&Path, u64)> = Vec::new();
    let mut folders: Vec<&Path> = Vec::new();

    for path in inputs {
        match fs::symlink_metadata(path) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    scanner.result.skipped_count += 1;
                } else if meta.file_type().is_dir() {
                    folders.push(path.as_path());
                } else if meta.file_type().is_file() {
                    explicit_files.push((path.as_path(), meta.len()));
                } else {
                    scanner.result.skipped_count += 1;
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                scanner.result.ignored_count += 1;
            }
            Err(_) => {
                scanner.result.skipped_count += 1;
            }
        }
    }

    for (file_path, file_size) in explicit_files {
        scanner.push_file(file_path, file_size, None);
    }

    for folder_path in folders {
        scanner.scan_folder(folder_path);
    }

    scanner.result
}

/// Formats a user-facing summary toast covering added, duplicate, ignored, and skipped counts.
pub fn format_import_toast(batch: &ImportBatchOutcome, scan: &ImportScanResult) -> String {
    let headline = if scan.documents.is_empty() {
        "没有找到支持的文件".to_owned()
    } else if batch.added_count > 0 {
        if batch.existing_count > 0 {
            format!(
                "已导入 {} 个文件（{} 个已在工作区中）",
                batch.added_count, batch.existing_count
            )
        } else {
            format!("已导入 {} 个文件", batch.added_count)
        }
    } else {
        "文件已在工作区中".to_owned()
    };

    let mut notes = Vec::new();
    if scan.ignored_count > 0 {
        notes.push(format!("已忽略 {} 个不支持的文件", scan.ignored_count));
    }
    if scan.skipped_count > 0 {
        notes.push(format!("已跳过 {} 个隐藏或不可读项目", scan.skipped_count));
    }

    if notes.is_empty() {
        headline
    } else {
        format!("{headline}；{}", notes.join("，"))
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use crate::workspace::{DocumentKind, Workspace};

    use super::{
        ImportScanFilter, classify_document_kind, classify_extension, format_import_toast,
        scan_import_paths,
    };

    fn names(result: &super::ImportScanResult) -> Vec<&str> {
        result
            .documents
            .iter()
            .map(|d| d.display_name.as_str())
            .collect()
    }

    #[test]
    fn classifies_supported_image_and_pdf_extensions_case_insensitively() {
        for ext in ["jpg", "JPG", "jpeg", "JPEG", "png", "PNG", "webp", "BMP"] {
            let p = Path::new("sample").with_extension(ext);
            assert_eq!(classify_extension(&p), Some(DocumentKind::Image));
            assert_eq!(
                classify_document_kind(&p, ImportScanFilter::ImagesOnly),
                Some(DocumentKind::Image)
            );
            assert_eq!(
                classify_document_kind(&p, ImportScanFilter::ImagesAndPdf),
                Some(DocumentKind::Image)
            );
        }

        let pdf = Path::new("contract.PDF");
        assert_eq!(classify_extension(pdf), Some(DocumentKind::Pdf));
        assert_eq!(
            classify_document_kind(pdf, ImportScanFilter::ImagesOnly),
            None
        );
        assert_eq!(
            classify_document_kind(pdf, ImportScanFilter::ImagesAndPdf),
            Some(DocumentKind::Pdf)
        );
        assert_eq!(classify_extension(Path::new("notes.txt")), None);
    }

    #[test]
    fn scans_directories_recursively_and_filters_by_mode() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.JPG"), b"x").unwrap();
        fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("b.png"), b"x").unwrap();
        fs::write(dir.path().join("sub").join("c.pdf"), b"x").unwrap();

        let all = scan_import_paths(&[dir.path().to_path_buf()], ImportScanFilter::ImagesAndPdf);
        assert_eq!(names(&all), vec!["a.JPG", "b.png", "c.pdf"]);
        assert_eq!(all.documents[0].kind, DocumentKind::Image);
        assert_eq!(all.documents[2].kind, DocumentKind::Pdf);
        assert_eq!(all.ignored_count, 1);

        let imgs = scan_import_paths(&[dir.path().to_path_buf()], ImportScanFilter::ImagesOnly);
        assert_eq!(names(&imgs), vec!["a.JPG", "b.png"]);
        assert_eq!(imgs.ignored_count, 2); // notes.txt + c.pdf
    }

    #[test]
    fn skips_dot_hidden_entries_and_counts_them_in_skipped() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(".cache")).unwrap();
        fs::write(dir.path().join(".cache").join("x.png"), b"x").unwrap();
        fs::write(dir.path().join(".hidden.png"), b"x").unwrap();
        fs::write(dir.path().join("visible.png"), b"x").unwrap();

        let res = scan_import_paths(&[dir.path().to_path_buf()], ImportScanFilter::ImagesOnly);
        assert_eq!(names(&res), vec!["visible.png"]);
        assert_eq!(res.skipped_count, 2);
    }

    #[cfg(windows)]
    #[test]
    fn skips_windows_hidden_and_system_attributes() {
        use std::os::windows::ffi::OsStrExt;

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetFileAttributesW(lp_file_name: *const u16, dw_file_attributes: u32) -> i32;
        }
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;

        let dir = tempfile::tempdir().unwrap();
        let hidden = dir.path().join("secret.png");
        let system = dir.path().join("sys.png");
        let normal = dir.path().join("ok.png");
        fs::write(&hidden, b"x").unwrap();
        fs::write(&system, b"x").unwrap();
        fs::write(&normal, b"x").unwrap();

        for (path, flag) in [
            (&hidden, FILE_ATTRIBUTE_HIDDEN),
            (&system, FILE_ATTRIBUTE_SYSTEM),
        ] {
            let wide: Vec<u16> = path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `wide` is null-terminated UTF-16 path.
            let ok = unsafe { SetFileAttributesW(wide.as_ptr(), flag) };
            assert_ne!(ok, 0, "SetFileAttributesW should apply test attribute");
        }

        let res = scan_import_paths(&[dir.path().to_path_buf()], ImportScanFilter::ImagesOnly);
        assert_eq!(names(&res), vec!["ok.png"]);
        assert_eq!(res.skipped_count, 2);
    }

    #[test]
    fn skips_symlinks_when_host_permits_creating_them() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real.png");
        let link = dir.path().join("link.png");
        fs::write(&target, b"x").unwrap();

        #[cfg(windows)]
        let link_res = std::os::windows::fs::symlink_file(&target, &link);
        #[cfg(unix)]
        let link_res = std::os::unix::fs::symlink(&target, &link);

        if link_res.is_err() {
            // Unprivileged Windows environments without Developer Mode cannot create file symlinks;
            // directory symlink / junction and symlink_metadata branches still execute safely.
            return;
        }

        let res = scan_import_paths(&[dir.path().to_path_buf()], ImportScanFilter::ImagesOnly);
        assert_eq!(names(&res), vec!["real.png"]);
        assert_eq!(res.skipped_count, 1);

        // Explicit symlink input is also skipped rather than followed.
        let explicit = scan_import_paths(&[link], ImportScanFilter::ImagesOnly);
        assert!(explicit.documents.is_empty());
        assert_eq!(explicit.skipped_count, 1);
    }

    #[test]
    fn deduplicates_and_keeps_explicit_files_ahead_of_folder_scans() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.webp");
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();

        let res = scan_import_paths(
            &[dir.path().to_path_buf(), b.clone(), a.clone(), a.clone()],
            ImportScanFilter::ImagesOnly,
        );
        assert_eq!(names(&res), vec!["b.webp", "a.png"]);
        assert_eq!(res.documents[0].import_root, None);
        assert_eq!(res.documents[1].import_root, None);
    }

    #[test]
    fn explicit_file_inside_scanned_folder_keeps_import_root_none() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        fs::write(&a, b"x").unwrap();
        fs::write(&b, b"x").unwrap();

        let res = scan_import_paths(&[dir.path().to_path_buf(), a], ImportScanFilter::ImagesOnly);
        assert_eq!(names(&res), vec!["a.png", "b.png"]);
        assert_eq!(res.documents[0].import_root, None);
        assert_eq!(res.documents[1].import_root, Some(dir.path().to_path_buf()));
    }

    #[test]
    fn folder_files_carry_root_and_relative_parts_including_trailing_separator() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("certs");
        fs::create_dir_all(root.join("2024").join("prov")).unwrap();
        fs::write(root.join("a.jpg"), b"x").unwrap();
        fs::write(root.join("2024").join("b.png"), b"x").unwrap();
        fs::write(root.join("2024").join("prov").join("c.pdf"), b"x").unwrap();
        let loose = dir.path().join("x.png");
        fs::write(&loose, b"x").unwrap();

        let root_with_sep = PathBuf::from(format!(
            "{}{}",
            root.to_string_lossy(),
            std::path::MAIN_SEPARATOR
        ));
        let res = scan_import_paths(&[root_with_sep, loose], ImportScanFilter::ImagesAndPdf);
        let by_name = |n: &str| res.documents.iter().find(|d| d.display_name == n).unwrap();
        assert_eq!(by_name("x.png").import_root, None);
        assert!(by_name("x.png").relative_parts.is_empty());
        assert!(by_name("a.jpg").import_root.is_some());
        assert!(by_name("a.jpg").relative_parts.is_empty());
        assert_eq!(by_name("b.png").relative_parts, vec!["2024"]);
        assert_eq!(by_name("c.pdf").relative_parts, vec!["2024", "prov"]);
    }

    #[test]
    fn mixed_existing_and_new_workspace_import_activates_already_open_first_item_and_formats_toast()
    {
        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("01_open.png");
        let second = dir.path().join("02_other.jpg");
        let third = dir.path().join("03_new.webp");
        let ignored = dir.path().join("readme.txt");
        let hidden = dir.path().join(".secret.png");
        fs::write(&first, b"x").unwrap();
        fs::write(&second, b"x").unwrap();
        fs::write(&third, b"x").unwrap();
        fs::write(&ignored, b"x").unwrap();
        fs::write(&hidden, b"x").unwrap();

        let mut ws = Workspace::new();
        let initial_scan = scan_import_paths(
            &[first.clone(), second.clone()],
            ImportScanFilter::ImagesOnly,
        );
        ws.import_batch(initial_scan.documents);

        // Select 02_other.jpg as active.
        let second_id = ws.documents()[1].id.clone();
        assert!(ws.select_document(&second_id));

        // Now import folder (01_open.png is first alphabetically and already open, 03_new.webp is new).
        let mixed_scan =
            scan_import_paths(&[dir.path().to_path_buf()], ImportScanFilter::ImagesOnly);
        let batch = ws.import_batch(mixed_scan.documents.clone());
        assert_eq!(batch.added_count, 1);
        assert_eq!(batch.existing_count, 2);
        assert!(batch.activated_was_existing);
        assert_eq!(
            ws.active_document().map(|d| d.display_name.as_str()),
            Some("01_open.png")
        );

        let toast = format_import_toast(&batch, &mixed_scan);
        assert!(
            toast.contains('1'),
            "toast should mention added count: {toast}"
        );
        assert!(
            toast.contains("忽略") && toast.contains("跳过"),
            "toast should mention ignored & skipped counts: {toast}"
        );
    }

    #[test]
    fn counts_missing_explicit_file_as_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.png");
        let res = scan_import_paths(&[missing], ImportScanFilter::ImagesOnly);
        assert!(res.documents.is_empty());
        assert_eq!(res.ignored_count, 1);
    }
}
