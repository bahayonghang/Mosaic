//! PDFium zoom-aware multi-page rendering, canonical `200 DPI` coordinate transforms, bounded
//! per-document LRU bitmap cache, and **Redacted Page Replacement** export (`#8`, `ADR-0002`).

use std::collections::VecDeque;
use std::fmt;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use image::ExtendedColorType;
use image::ImageEncoder as _;
use image::codecs::jpeg::JpegEncoder;
use pdfium_render::prelude::*;

use crate::export::{
    ExportError, assert_distinct_from_source, flatten_rgba_to_rgb_white, write_collision_safe_with,
    write_save_as_with,
};
use crate::image_loader::SourceImage;
use crate::mosaic::render_full_reference;
use crate::mosaic_types::{
    BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, MosaicOp, MosaicSizes, SourcePoint, default_mosaic_sizes,
};
use crate::settings::validate_and_normalize_export_suffix;

/// Canonical per-page PDF rasterization DPI (`ADR-0002` & `#8` AC2/AC4).
pub const PDF_CANONICAL_DPI: f32 = 200.0;

/// Maximum rendered pixel length along either axis (`8192px` cap, `#8` AC2/AC4).
pub const PDF_MAX_RENDER_SIDE: u32 = 8192;

/// JPEG encoding quality for **Redacted Page Replacement** (`quality = 92`, `ADR-0002`).
pub const PDF_EXPORT_JPEG_QUALITY: u8 = 92;

/// Default maximum cached page bitmaps per PDF document.
pub const PDF_DEFAULT_CACHE_MAX_ENTRIES: usize = 8;

/// Default maximum cached RGBA bytes per PDF document (`128 MiB`).
pub const PDF_DEFAULT_CACHE_MAX_BYTES: usize = 128 * 1024 * 1024;

/// Exact user-facing error message for password-protected PDFs (`#8` AC1).
pub const PASSWORD_PROTECTED_PDF_ERROR_ZH: &str = "无法打开受密码保护的 PDF 文件";

#[cfg(target_arch = "aarch64")]
const HOST_PDFIUM_ARCH: &str = "arm64";
#[cfg(not(target_arch = "aarch64"))]
const HOST_PDFIUM_ARCH: &str = "x64";

const PDFIUM_DLL_NAME: &str = "pdfium.dll";

/// Process-wide serialized PDFium singleton.
///
/// Keeping one lazily bound `Pdfium` instance alive for the process lifetime guarantees
/// `FPDF_InitLibrary()` runs once, `FPDF_DestroyLibrary()` is never invoked while another thread
/// holds a document/page handle, and all C API calls remain serialized across background tasks and
/// parallel Cargo tests.
static PDFIUM_SINGLETON: Mutex<Option<Pdfium>> = Mutex::new(None);

/// Errors produced during PDFium binding, metadata open, page rendering, and PDF export.
#[derive(Debug)]
pub enum PdfError {
    /// Bundled `pdfium.dll` could not be located or bound (system `PATH` is never queried).
    LibraryMissing(String),
    /// Source PDF requires a password (`FPDF_ERR_PASSWORD`).
    PasswordProtected,
    /// Requested 0-based page index is out of bounds.
    InvalidPageIndex {
        page_index: usize,
        page_count: usize,
    },
    /// PDF metadata loading or page rendering failed.
    RenderFailed(String),
    /// PDF page replacement or serialization failed.
    ExportFailed(String),
    /// Shared non-overwriting / collision / OS identity export failure.
    Export(ExportError),
}

impl fmt::Display for PdfError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LibraryMissing(detail) => write!(f, "未找到 PDFium 运行库：{detail}"),
            Self::PasswordProtected => f.write_str(PASSWORD_PROTECTED_PDF_ERROR_ZH),
            Self::InvalidPageIndex {
                page_index,
                page_count,
            } => write!(
                f,
                "PDF 页码超出范围（请求第 {} 页，共 {} 页）",
                page_index + 1,
                page_count
            ),
            Self::RenderFailed(msg) => write!(f, "PDF 页面渲染失败：{msg}"),
            Self::ExportFailed(msg) => write!(f, "PDF 导出失败：{msg}"),
            Self::Export(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for PdfError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Export(err) => Some(err),
            _ => None,
        }
    }
}

impl From<ExportError> for PdfError {
    fn from(err: ExportError) -> Self {
        Self::Export(err)
    }
}

/// Lightweight PDF document metadata opened without sequentially decoding page rasters (`#8` AC1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfDocumentMeta {
    pub page_count: usize,
    /// Canonical `200 DPI` (capped at `8192px` longest side, post-`/Rotate`) `(width, height)` per page.
    pub page_dimensions: Vec<(u32, u32)>,
    /// Default mosaic `block_size` and `brush_radius` computed from page 1 canonical dimensions.
    pub default_sizes: MosaicSizes,
}

impl PdfDocumentMeta {
    pub fn page_size(&self, page_index: usize) -> Option<(u32, u32)> {
        self.page_dimensions.get(page_index).copied()
    }
}

/// Cache key identifying a rendered PDF page raster at a specific `(render_w, render_h)` target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PdfCacheKey {
    pub page_index: usize,
    pub render_w: u32,
    pub render_h: u32,
}

impl PdfCacheKey {
    pub const fn new(page_index: usize, render_w: u32, render_h: u32) -> Self {
        Self {
            page_index,
            render_w,
            render_h,
        }
    }
}

/// Bounded per-document LRU cache for rendered PDF page RGBA rasters (`#8` AC2).
///
/// Front is least-recently-used; back is most-recently-used. Eviction and `clear()` immediately
/// drop evicted `Arc<SourceImage>` entries so page memory is deterministically reclaimed.
#[derive(Debug, Clone)]
pub struct PdfPageCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    entries: VecDeque<(PdfCacheKey, Arc<SourceImage>)>,
}

impl Default for PdfPageCache {
    fn default() -> Self {
        Self::new(PDF_DEFAULT_CACHE_MAX_ENTRIES, PDF_DEFAULT_CACHE_MAX_BYTES)
    }
}

impl PdfPageCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            max_bytes: max_bytes.max(1),
            total_bytes: 0,
            entries: VecDeque::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn contains(&self, key: PdfCacheKey) -> bool {
        self.entries.iter().any(|(k, _)| *k == key)
    }

    /// Looks up `key` and promotes it to MRU on hit.
    pub fn get(&mut self, key: PdfCacheKey) -> Option<Arc<SourceImage>> {
        let pos = self.entries.iter().position(|(k, _)| *k == key)?;
        let entry = self.entries.remove(pos)?;
        let img = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(img)
    }

    /// Returns the most-recently-used cached resolution for `page_index`, if any, without
    /// modifying LRU order (useful as an immediate placeholder while a zoomed render runs).
    pub fn get_latest_for_page(
        &self,
        page_index: usize,
    ) -> Option<(PdfCacheKey, Arc<SourceImage>)> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| k.page_index == page_index)
            .map(|(k, img)| (*k, Arc::clone(img)))
    }

    /// Inserts `(key, image)` as MRU and evicts LRU entries exceeding `max_entries` or `max_bytes`,
    /// deterministically dropping evicted `Arc<SourceImage>` references and returning their keys.
    pub fn insert(&mut self, key: PdfCacheKey, image: Arc<SourceImage>) -> Vec<PdfCacheKey> {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key)
            && let Some((_, old_img)) = self.entries.remove(pos)
        {
            self.total_bytes = self.total_bytes.saturating_sub(old_img.byte_len());
            drop(old_img);
        }

        self.total_bytes = self.total_bytes.saturating_add(image.byte_len());
        self.entries.push_back((key, image));

        let mut evicted = Vec::new();
        while self.entries.len() > self.max_entries
            || (self.entries.len() > 1 && self.total_bytes > self.max_bytes)
        {
            let Some((old_key, old_img)) = self.entries.pop_front() else {
                break;
            };
            self.total_bytes = self.total_bytes.saturating_sub(old_img.byte_len());
            drop(old_img);
            evicted.push(old_key);
        }
        evicted
    }

    /// Deterministically drops every cached page bitmap.
    pub fn clear(&mut self) {
        while let Some((_, img)) = self.entries.pop_front() {
            drop(img);
        }
        self.total_bytes = 0;
    }
}

/// Pure testable resolver backing [`resolve_pdfium_dll_path`].
///
/// Search order (NEVER falls back to system `PATH`):
/// 1. `<exe_dir>/pdfium.dll`
/// 2. `<exe_dir>/../pdfium.dll`
/// 3. If `dev_target_root` is provided (`debug`/`test` builds only):
///    - `<dev_target_root>/pdfium/win-<arch>/pdfium.dll`
///    - `<dev_target_root>/debug/pdfium.dll`
pub fn resolve_pdfium_dll_path_from(
    exe_dir: Option<&Path>,
    dev_target_root: Option<&Path>,
    arch: &str,
) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let beside_exe = dir.join(PDFIUM_DLL_NAME);
        if beside_exe.is_file() {
            return Some(beside_exe);
        }
        if let Some(parent) = dir.parent() {
            let in_parent = parent.join(PDFIUM_DLL_NAME);
            if in_parent.is_file() {
                return Some(in_parent);
            }
        }
    }

    if let Some(target_root) = dev_target_root {
        let staged = target_root
            .join("pdfium")
            .join(format!("win-{arch}"))
            .join(PDFIUM_DLL_NAME);
        if staged.is_file() {
            return Some(staged);
        }
        let debug_copy = target_root.join("debug").join(PDFIUM_DLL_NAME);
        if debug_copy.is_file() {
            return Some(debug_copy);
        }
    }

    None
}

/// Resolves the pinned `pdfium.dll` path strictly beside the executable (or gitignored `target/`
/// in `debug`/`test` builds), NEVER falling back to system `PATH` (`#8` AC1).
pub fn resolve_pdfium_dll_path() -> Result<PathBuf, PdfError> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));

    #[cfg(any(test, debug_assertions))]
    let dev_target_root = Some(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target"),
    );
    #[cfg(not(any(test, debug_assertions)))]
    let dev_target_root: Option<PathBuf> = None;

    resolve_pdfium_dll_path_from(
        exe_dir.as_deref(),
        dev_target_root.as_deref(),
        HOST_PDFIUM_ARCH,
    )
    .ok_or_else(|| {
        PdfError::LibraryMissing(
            "未在程序目录找到 pdfium.dll（开发环境请运行 `just fetch-pdfium`）".to_owned(),
        )
    })
}

fn with_pdfium<T, F>(f: F) -> Result<T, PdfError>
where
    F: FnOnce(&Pdfium) -> Result<T, PdfError>,
{
    let mut guard = PDFIUM_SINGLETON
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.is_none() {
        let dll_path = resolve_pdfium_dll_path()?;
        let bindings = Pdfium::bind_to_library(&dll_path)
            .map_err(|err| PdfError::LibraryMissing(format!("加载 pdfium.dll 失败：{err}")))?;
        *guard = Some(Pdfium::new(bindings));
    }
    let pdfium = guard.as_ref().expect("PDFium singleton initialized above");
    f(pdfium)
}

fn map_load_error(err: PdfiumError) -> PdfError {
    match err {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            PdfError::PasswordProtected
        }
        other => PdfError::RenderFailed(other.to_string()),
    }
}

/// Converts effective post-`/Rotate` page points `(width_pts, height_pts)` into canonical `200 DPI`
/// integer pixel dimensions capped at `8192px` longest side (`min 1×1`, preserving aspect ratio).
pub fn canonical_page_dimensions(width_pts: f32, height_pts: f32) -> (u32, u32) {
    if !width_pts.is_finite() || !height_pts.is_finite() || width_pts <= 0.0 || height_pts <= 0.0 {
        return (1, 1);
    }
    let raw_w = width_pts * (PDF_CANONICAL_DPI / 72.0);
    let raw_h = height_pts * (PDF_CANONICAL_DPI / 72.0);
    let max_side = raw_w.max(raw_h);
    let scale = if max_side > PDF_MAX_RENDER_SIDE as f32 {
        PDF_MAX_RENDER_SIDE as f32 / max_side
    } else {
        1.0
    };
    let w = (raw_w * scale)
        .round()
        .clamp(1.0, PDF_MAX_RENDER_SIDE as f32) as u32;
    let h = (raw_h * scale)
        .round()
        .clamp(1.0, PDF_MAX_RENDER_SIDE as f32) as u32;
    (w, h)
}

/// Computes zoom-appropriate render pixel dimensions from canonical page dimensions within the
/// `8192px` longest-side cap (`#8` AC2).
pub fn zoom_render_dimensions(canonical_w: u32, canonical_h: u32, zoom: f32) -> (u32, u32) {
    if canonical_w == 0 || canonical_h == 0 {
        return (1, 1);
    }
    let effective_zoom = if zoom.is_finite() {
        zoom.max(0.25)
    } else {
        1.0
    };
    let raw_w = (canonical_w as f32) * effective_zoom;
    let raw_h = (canonical_h as f32) * effective_zoom;
    let max_side = raw_w.max(raw_h);
    let cap_scale = if max_side > PDF_MAX_RENDER_SIDE as f32 {
        PDF_MAX_RENDER_SIDE as f32 / max_side
    } else {
        1.0
    };
    let w = (raw_w * cap_scale)
        .round()
        .clamp(1.0, PDF_MAX_RENDER_SIDE as f32) as u32;
    let h = (raw_h * cap_scale)
        .round()
        .clamp(1.0, PDF_MAX_RENDER_SIDE as f32) as u32;
    (w, h)
}

#[inline]
fn render_scale_axes(
    canonical_w: u32,
    canonical_h: u32,
    render_w: u32,
    render_h: u32,
) -> (f32, f32, f32) {
    let sx = (render_w.max(1) as f32) / (canonical_w.max(1) as f32);
    let sy = (render_h.max(1) as f32) / (canonical_h.max(1) as f32);
    let s_uniform = ((sx + sy) * 0.5).max(1e-4);
    (sx, sy, s_uniform)
}

/// Maps a single point from canonical `200 DPI` page space into render pixel space.
pub fn scale_point_to_render_space(
    pt: SourcePoint,
    canonical_w: u32,
    canonical_h: u32,
    render_w: u32,
    render_h: u32,
) -> SourcePoint {
    if canonical_w == render_w && canonical_h == render_h {
        return pt;
    }
    let (sx, sy, _) = render_scale_axes(canonical_w, canonical_h, render_w, render_h);
    SourcePoint::new(pt.x * sx, pt.y * sy)
}

/// Scales a canonical `block_size` into render pixel space, clamped to `BLOCK_SIZE_MIN..=BLOCK_SIZE_MAX`.
pub fn scale_block_size_to_render_space(
    block_size: u32,
    canonical_w: u32,
    canonical_h: u32,
    render_w: u32,
    render_h: u32,
) -> u32 {
    if canonical_w == render_w && canonical_h == render_h {
        return block_size.clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX);
    }
    let (_, _, s) = render_scale_axes(canonical_w, canonical_h, render_w, render_h);
    ((block_size as f32) * s)
        .round()
        .clamp(BLOCK_SIZE_MIN as f32, BLOCK_SIZE_MAX as f32) as u32
}

/// Scales a canonical brush `radius` into render pixel space (`>= 1.0`).
pub fn scale_radius_to_render_space(
    radius: f32,
    canonical_w: u32,
    canonical_h: u32,
    render_w: u32,
    render_h: u32,
) -> f32 {
    if canonical_w == render_w && canonical_h == render_h {
        return radius.max(1.0);
    }
    let (_, _, s) = render_scale_axes(canonical_w, canonical_h, render_w, render_h);
    (radius * s).max(1.0)
}

/// Scales a canonical-space **Mosaic Operation** (coordinates, `block_size`, and brush `radius`)
/// into the active `(render_w, render_h)` bitmap space via explicit `render_px / canonical_px`
/// transforms (`#8` AC2).
pub fn scale_op_to_render_space(
    op: &MosaicOp,
    canonical_w: u32,
    canonical_h: u32,
    render_w: u32,
    render_h: u32,
) -> MosaicOp {
    if canonical_w == render_w && canonical_h == render_h {
        return op.clone();
    }
    let (sx, sy, _) = render_scale_axes(canonical_w, canonical_h, render_w, render_h);
    match op {
        MosaicOp::Rect {
            x,
            y,
            width,
            height,
            block_size,
        } => MosaicOp::Rect {
            x: *x * sx,
            y: *y * sy,
            width: *width * sx,
            height: *height * sy,
            block_size: scale_block_size_to_render_space(
                *block_size,
                canonical_w,
                canonical_h,
                render_w,
                render_h,
            ),
        },
        MosaicOp::Stroke {
            points,
            radius,
            block_size,
        } => MosaicOp::Stroke {
            points: points
                .iter()
                .map(|p| SourcePoint::new(p.x * sx, p.y * sy))
                .collect(),
            radius: scale_radius_to_render_space(
                *radius,
                canonical_w,
                canonical_h,
                render_w,
                render_h,
            ),
            block_size: scale_block_size_to_render_space(
                *block_size,
                canonical_w,
                canonical_h,
                render_w,
                render_h,
            ),
        },
    }
}

/// Opens a PDF document to extract page count, post-`/Rotate` canonical page dimensions, and
/// page-1 default mosaic sizes without decoding page rasters upfront (`#8` AC1).
pub fn open_pdf_metadata(path: &Path) -> Result<PdfDocumentMeta, PdfError> {
    with_pdfium(|pdfium| {
        let doc = pdfium
            .load_pdf_from_file(path, None)
            .map_err(map_load_error)?;
        let pages = doc.pages();
        let page_count = usize::try_from(pages.len()).unwrap_or(0);
        if page_count == 0 {
            return Err(PdfError::RenderFailed("PDF 不包含任何页面".to_owned()));
        }

        let mut page_dimensions = Vec::with_capacity(page_count);
        for idx in 0..page_count {
            let page_idx = i32::try_from(idx).map_err(|_| PdfError::InvalidPageIndex {
                page_index: idx,
                page_count,
            })?;
            let page = pages
                .get(page_idx)
                .map_err(|err| PdfError::RenderFailed(err.to_string()))?;
            let dims = canonical_page_dimensions(page.width().value, page.height().value);
            page_dimensions.push(dims);
        }

        let (p0_w, p0_h) = page_dimensions[0];
        let default_sizes = default_mosaic_sizes(p0_w, p0_h);

        Ok(PdfDocumentMeta {
            page_count,
            page_dimensions,
            default_sizes,
        })
    })
}

fn render_page_to_source_image(
    page: &PdfPage<'_>,
    target_w: u32,
    target_h: u32,
) -> Result<SourceImage, PdfError> {
    let w = target_w.clamp(1, PDF_MAX_RENDER_SIDE);
    let h = target_h.clamp(1, PDF_MAX_RENDER_SIDE);
    let config = PdfRenderConfig::new()
        .set_fixed_width(w as i32)
        .set_fixed_height(h as i32)
        .set_clear_color(PdfColor::WHITE);

    let bitmap = page
        .render_with_config(&config)
        .map_err(|err| PdfError::RenderFailed(err.to_string()))?;
    let rgba_image = bitmap
        .as_image()
        .map_err(|err| PdfError::RenderFailed(err.to_string()))?
        .into_rgba8();
    let (actual_w, actual_h) = rgba_image.dimensions();
    SourceImage::new(actual_w, actual_h, rgba_image.into_raw())
        .map_err(|err| PdfError::RenderFailed(err.to_string()))
}

/// Renders a single PDF page upright (applying `/Rotate`) over opaque white at `(target_w, target_h)`
/// into an immutable RGBA `Arc<SourceImage>`.
pub fn render_pdf_page_rgba(
    path: &Path,
    page_index: usize,
    target_w: u32,
    target_h: u32,
) -> Result<Arc<SourceImage>, PdfError> {
    with_pdfium(|pdfium| {
        let doc = pdfium
            .load_pdf_from_file(path, None)
            .map_err(map_load_error)?;
        let page_count = usize::try_from(doc.pages().len()).unwrap_or(0);
        if page_index >= page_count {
            return Err(PdfError::InvalidPageIndex {
                page_index,
                page_count,
            });
        }
        let page_idx = i32::try_from(page_index).map_err(|_| PdfError::InvalidPageIndex {
            page_index,
            page_count,
        })?;
        let page = doc
            .pages()
            .get(page_idx)
            .map_err(|err| PdfError::RenderFailed(err.to_string()))?;
        let source = render_page_to_source_image(&page, target_w, target_h)?;
        Ok(Arc::new(source))
    })
}

fn encode_jpeg_q92(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, PdfError> {
    let rgb = flatten_rgba_to_rgb_white(rgba);
    let mut out = Vec::with_capacity((width as usize).saturating_mul(height as usize) / 4);
    let encoder = JpegEncoder::new_with_quality(&mut out, PDF_EXPORT_JPEG_QUALITY);
    encoder
        .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
        .map_err(|err| PdfError::ExportFailed(format!("JPEG 编码失败：{err}")))?;
    Ok(out)
}

fn replace_redacted_pages_in_document<F>(
    doc: &mut PdfDocument<'_>,
    page_ops: &[Vec<MosaicOp>],
    mut on_page_progress: F,
) -> Result<(), PdfError>
where
    F: FnMut(usize, usize),
{
    let page_count = usize::try_from(doc.pages().len()).unwrap_or(0);
    for page_index in 0..page_count {
        on_page_progress(page_index + 1, page_count);
        let ops = page_ops.get(page_index).map(Vec::as_slice).unwrap_or(&[]);
        if ops.is_empty() {
            // Untouched page: leave 100% original vectors, selectable text, links, and bookmarks intact.
            continue;
        }

        let page_idx = i32::try_from(page_index).map_err(|_| PdfError::InvalidPageIndex {
            page_index,
            page_count,
        })?;
        let mut page = doc
            .pages()
            .get(page_idx)
            .map_err(|err| PdfError::ExportFailed(err.to_string()))?;

        // Capture upright post-/Rotate dimensions and original boundary metadata before mutation.
        let w_pts = page.width();
        let h_pts = page.height();
        let rotation = page
            .rotation()
            .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
        let had_rotation = rotation != PdfPageRenderRotation::None;
        let had_crop = page.boundaries().crop().is_ok();
        let original_origin = page
            .boundaries()
            .crop()
            .or_else(|_| page.boundaries().media())
            .map(|b| (b.bounds.left(), b.bounds.bottom()))
            .unwrap_or((PdfPoints::ZERO, PdfPoints::ZERO));

        // 1. Render upright page at canonical 200 DPI (capped at 8192px) over opaque white.
        let (cw, ch) = canonical_page_dimensions(w_pts.value, h_pts.value);
        let source = render_page_to_source_image(&page, cw, ch)?;

        // 2. Apply deterministic pixel mosaic redaction and encode white-flattened RGB8 JPEG q=92.
        let redacted_rgba = render_full_reference(&source, ops);
        let jpeg_bytes = encode_jpeg_q92(&redacted_rgba, source.width, source.height)?;

        // 3. Clear ALL existing page objects and annotations in place so ZERO underlying text or
        //    vector primitives remain extractable while preserving document bookmarks pointing here.
        while !page.objects().is_empty() {
            page.objects_mut()
                .remove_object_at_index(0)
                .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
        }
        {
            let annotations = page.annotations_mut();
            while !annotations.is_empty() {
                let annot = annotations
                    .get(0)
                    .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
                annotations
                    .delete_annotation(annot)
                    .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
            }
        }

        // 4. Normalize /Rotate pages so the upright JPEG is neither double-rotated nor clipped.
        let (origin_x, origin_y) = if had_rotation {
            page.set_rotation(PdfPageRenderRotation::None);
            let normalized_box = PdfRect::new(PdfPoints::ZERO, PdfPoints::ZERO, h_pts, w_pts);
            page.boundaries_mut()
                .set_media(normalized_box)
                .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
            if had_crop {
                page.boundaries_mut()
                    .set_crop(normalized_box)
                    .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
            }
            (PdfPoints::ZERO, PdfPoints::ZERO)
        } else {
            original_origin
        };

        // 5. Insert full-bleed JPEG image object and regenerate page content stream.
        let mut image_obj = PdfPageImageObject::new_from_jpeg_reader(doc, Cursor::new(jpeg_bytes))
            .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
        image_obj
            .scale(w_pts.value, h_pts.value)
            .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
        if origin_x.value.abs() > f32::EPSILON || origin_y.value.abs() > f32::EPSILON {
            image_obj
                .translate(origin_x, origin_y)
                .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
        }
        page.objects_mut()
            .add_image_object(image_obj)
            .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
        page.regenerate_content()
            .map_err(|err| PdfError::ExportFailed(err.to_string()))?;
    }

    Ok(())
}

/// Exports a PDF using **Redacted Page Replacement** to a collision-safe non-overwriting file
/// beside `source_path` (`#8` AC4, `ADR-0002`).
pub fn export_pdf_non_overwriting<F>(
    source_path: &Path,
    page_ops: &[Vec<MosaicOp>],
    raw_suffix: &str,
    on_page_progress: F,
) -> Result<PathBuf, PdfError>
where
    F: FnMut(usize, usize),
{
    let suffix =
        validate_and_normalize_export_suffix(raw_suffix).map_err(ExportError::InvalidSuffix)?;

    with_pdfium(|pdfium| {
        let mut doc = pdfium
            .load_pdf_from_file(source_path, None)
            .map_err(map_load_error)?;
        replace_redacted_pages_in_document(&mut doc, page_ops, on_page_progress)?;

        let dest = write_collision_safe_with(source_path, &suffix, Some("pdf"), |file| {
            doc.save_to_writer(file)
                .map_err(|err| ExportError::Encode(err.to_string()))
        })?;
        Ok(dest)
    })
}

/// Exports a PDF using **Redacted Page Replacement** to an explicit user-chosen `target_path`,
/// rejecting source and hard-link overwrites before writing (`#8` AC4/AC6).
pub fn export_pdf_save_as<F>(
    source_path: &Path,
    target_path: &Path,
    page_ops: &[Vec<MosaicOp>],
    on_page_progress: F,
) -> Result<PathBuf, PdfError>
where
    F: FnMut(usize, usize),
{
    // Enforce OS file-identity overwrite protection BEFORE opening/modifying anything.
    assert_distinct_from_source(source_path, target_path)?;

    with_pdfium(|pdfium| {
        let mut doc = pdfium
            .load_pdf_from_file(source_path, None)
            .map_err(map_load_error)?;
        replace_redacted_pages_in_document(&mut doc, page_ops, on_page_progress)?;

        let dest = write_save_as_with(source_path, target_path, |file| {
            doc.save_to_writer(file)
                .map_err(|err| ExportError::Encode(err.to_string()))
        })?;
        Ok(dest)
    })
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    use lopdf::{
        Document, EncryptionState, EncryptionVersion, Object, Permissions, Stream, StringFormat,
        content::{Content, Operation},
        dictionary,
    };
    use pdfium_render::prelude::*;
    use tempfile::tempdir;

    use crate::export::ExportError;
    use crate::image_loader::SourceImage;
    use crate::mosaic::render_full_reference;
    use crate::mosaic_types::{
        BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, MosaicOp, SourcePoint, default_mosaic_sizes,
    };
    use crate::settings::DEFAULT_EXPORT_SUFFIX;

    use super::{
        PASSWORD_PROTECTED_PDF_ERROR_ZH, PDF_MAX_RENDER_SIDE, PdfCacheKey, PdfError, PdfPageCache,
        canonical_page_dimensions, export_pdf_non_overwriting, export_pdf_save_as,
        open_pdf_metadata, render_pdf_page_rgba, resolve_pdfium_dll_path,
        resolve_pdfium_dll_path_from, scale_op_to_render_space, with_pdfium,
        zoom_render_dimensions,
    };

    /// Builds a deterministic 3-page PDF fixture using `lopdf`:
    /// - Page 0 (`612×792` pt): `"SECRET-ALPHA-12345"` + high-contrast red/blue stripes in top-left + text annotation
    /// - Page 1 (`612×792` pt): `"PUBLIC-VECTOR-67890"` (left untouched during export)
    /// - Page 2 (`612×792` MediaBox + `/Rotate 90` => effective `792×612` landscape): `"ROTATED-SECRET-999"` + high-contrast stripes
    /// - Outlines/Bookmarks pointing to Page 0, Page 1, and Page 2
    fn write_multipage_fixture_pdf(path: &Path) {
        let mut doc = Document::with_version("1.4");
        let pages_id = doc.new_object_id();

        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! {
                "F1" => font_id,
            },
        });

        // Page 0: portrait 612x792 pt.
        let page0_content = Content {
            operations: vec![
                // Red band x=72..108, y=576..720
                Operation::new("rg", vec![0.95.into(), 0.05.into(), 0.05.into()]),
                Operation::new("re", vec![72.into(), 576.into(), 36.into(), 144.into()]),
                Operation::new("f", vec![]),
                // Blue band x=108..144, y=576..720
                Operation::new("rg", vec![0.05.into(), 0.05.into(), 0.95.into()]),
                Operation::new("re", vec![108.into(), 576.into(), 36.into(), 144.into()]),
                Operation::new("f", vec![]),
                // Green control marker bottom-right (unredacted region): x=450..540, y=72..162
                Operation::new("rg", vec![0.10.into(), 0.80.into(), 0.15.into()]),
                Operation::new("re", vec![450.into(), 72.into(), 90.into(), 90.into()]),
                Operation::new("f", vec![]),
                // Secret text
                Operation::new("rg", vec![0.0.into(), 0.0.into(), 0.0.into()]),
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 24.into()]),
                Operation::new("Td", vec![72.into(), 650.into()]),
                Operation::new("Tj", vec![Object::string_literal("SECRET-ALPHA-12345")]),
                Operation::new("ET", vec![]),
            ],
        };
        let page0_stream_id =
            doc.add_object(Stream::new(dictionary! {}, page0_content.encode().unwrap()));
        let annot0_id = doc.add_object(dictionary! {
            "Type" => "Annot",
            "Subtype" => "Text",
            "Rect" => vec![72.into(), 640.into(), 140.into(), 700.into()],
            "Contents" => Object::string_literal("SECRET-ANNOTATION-NOTE"),
        });
        let page0_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => resources_id,
            "Contents" => page0_stream_id,
            "Annots" => vec![annot0_id.into()],
        });

        // Page 1: portrait 612x792 pt, unedited vector text.
        let page1_content = Content {
            operations: vec![
                Operation::new("rg", vec![0.0.into(), 0.0.into(), 0.0.into()]),
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 20.into()]),
                Operation::new("Td", vec![72.into(), 700.into()]),
                Operation::new("Tj", vec![Object::string_literal("PUBLIC-VECTOR-67890")]),
                Operation::new("ET", vec![]),
            ],
        };
        let page1_stream_id =
            doc.add_object(Stream::new(dictionary! {}, page1_content.encode().unwrap()));
        let page1_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => resources_id,
            "Contents" => page1_stream_id,
        });

        // Page 2: MediaBox 612x792 with /Rotate 90 => effective display is 792x612 landscape!
        let page2_content = Content {
            operations: vec![
                Operation::new("rg", vec![0.95.into(), 0.05.into(), 0.05.into()]),
                Operation::new("re", vec![220.into(), 260.into(), 80.into(), 200.into()]),
                Operation::new("f", vec![]),
                Operation::new("rg", vec![0.05.into(), 0.05.into(), 0.95.into()]),
                Operation::new("re", vec![300.into(), 260.into(), 80.into(), 200.into()]),
                Operation::new("f", vec![]),
                Operation::new("rg", vec![0.0.into(), 0.0.into(), 0.0.into()]),
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 24.into()]),
                Operation::new("Td", vec![100.into(), 400.into()]),
                Operation::new("Tj", vec![Object::string_literal("ROTATED-SECRET-999")]),
                Operation::new("ET", vec![]),
            ],
        };
        let page2_stream_id =
            doc.add_object(Stream::new(dictionary! {}, page2_content.encode().unwrap()));
        let page2_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Rotate" => 90,
            "Resources" => resources_id,
            "Contents" => page2_stream_id,
        });

        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page0_id.into(), page1_id.into(), page2_id.into()],
                "Count" => 3,
            }),
        );

        // Outlines (Bookmarks) pointing to all 3 pages.
        let outlines_id = doc.new_object_id();
        let bm0_id = doc.new_object_id();
        let bm1_id = doc.new_object_id();
        let bm2_id = doc.new_object_id();

        doc.objects.insert(
            bm0_id,
            Object::Dictionary(dictionary! {
                "Title" => Object::string_literal("Chapter 1 Secret"),
                "Parent" => outlines_id,
                "Next" => bm1_id,
                "Dest" => vec![page0_id.into(), "Fit".into()],
            }),
        );
        doc.objects.insert(
            bm1_id,
            Object::Dictionary(dictionary! {
                "Title" => Object::string_literal("Chapter 2 Public"),
                "Parent" => outlines_id,
                "Prev" => bm0_id,
                "Next" => bm2_id,
                "Dest" => vec![page1_id.into(), "Fit".into()],
            }),
        );
        doc.objects.insert(
            bm2_id,
            Object::Dictionary(dictionary! {
                "Title" => Object::string_literal("Chapter 3 Rotated"),
                "Parent" => outlines_id,
                "Prev" => bm1_id,
                "Dest" => vec![page2_id.into(), "Fit".into()],
            }),
        );
        doc.objects.insert(
            outlines_id,
            Object::Dictionary(dictionary! {
                "Type" => "Outlines",
                "First" => bm0_id,
                "Last" => bm2_id,
                "Count" => 3,
            }),
        );

        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
            "Outlines" => outlines_id,
        });
        doc.trailer.set("Root", catalog_id);
        doc.compress();
        doc.save(path).expect("save multipage fixture PDF");
    }

    fn write_password_protected_fixture_pdf(path: &Path) {
        let mut doc = Document::with_version("1.4");
        let pages_id = doc.new_object_id();
        let font_id = doc.add_object(dictionary! {
            "Type" => "Font",
            "Subtype" => "Type1",
            "BaseFont" => "Helvetica",
        });
        let resources_id = doc.add_object(dictionary! {
            "Font" => dictionary! { "F1" => font_id },
        });
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 18.into()]),
                Operation::new("Td", vec![72.into(), 700.into()]),
                Operation::new("Tj", vec![Object::string_literal("LOCKED-PDF")]),
                Operation::new("ET", vec![]),
            ],
        };
        let stream_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
            "Resources" => resources_id,
            "Contents" => stream_id,
        });
        doc.objects.insert(
            pages_id,
            Object::Dictionary(dictionary! {
                "Type" => "Pages",
                "Kids" => vec![page_id.into()],
                "Count" => 1,
            }),
        );
        let catalog_id = doc.add_object(dictionary! {
            "Type" => "Catalog",
            "Pages" => pages_id,
        });
        doc.trailer.set("Root", catalog_id);
        let file_id = Object::String(b"0123456789abcdef".to_vec(), StringFormat::Hexadecimal);
        doc.trailer
            .set("ID", Object::Array(vec![file_id.clone(), file_id]));

        let enc_state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &doc,
            owner_password: "owner-secret-password",
            user_password: "user-secret-password",
            key_length: 128,
            permissions: Permissions::PRINTABLE,
        })
        .expect("build lopdf V2 encryption state");
        doc.encrypt(&enc_state).expect("encrypt fixture PDF");
        doc.save(path).expect("save encrypted fixture PDF");
    }

    #[test]
    fn canonical_and_zoom_dimensions_enforce_200dpi_and_8192_cap_preserving_aspect() {
        assert_eq!(canonical_page_dimensions(612.0, 792.0), (1700, 2200));
        assert_eq!(canonical_page_dimensions(792.0, 612.0), (2200, 1700));
        assert_eq!(
            canonical_page_dimensions(10_000.0, 5_000.0),
            (PDF_MAX_RENDER_SIDE, PDF_MAX_RENDER_SIDE / 2)
        );
        assert_eq!(canonical_page_dimensions(0.0, 100.0), (1, 1));
        assert_eq!(canonical_page_dimensions(f32::NAN, 100.0), (1, 1));

        assert_eq!(zoom_render_dimensions(1700, 2200, 0.5), (850, 1100));
        assert_eq!(zoom_render_dimensions(1700, 2200, 2.5), (4250, 5500));
        let (zw, zh) = zoom_render_dimensions(1700, 2200, 8.0);
        assert_eq!(zh, PDF_MAX_RENDER_SIDE);
        assert!((zw as f32 / zh as f32 - 1700.0 / 2200.0).abs() < 0.002);
        assert_eq!(zoom_render_dimensions(1700, 2200, 0.05), (425, 550));
    }

    #[test]
    fn scale_op_to_render_space_transforms_rect_and_stroke_and_is_identity_at_canonical() {
        let rect = MosaicOp::Rect {
            x: 100.0,
            y: 200.0,
            width: 300.0,
            height: 400.0,
            block_size: 20,
        };
        assert_eq!(
            scale_op_to_render_space(&rect, 1700, 2200, 1700, 2200),
            rect
        );

        let scaled_half = scale_op_to_render_space(&rect, 1700, 2200, 850, 1100);
        assert_eq!(
            scaled_half,
            MosaicOp::Rect {
                x: 50.0,
                y: 100.0,
                width: 150.0,
                height: 200.0,
                block_size: 10,
            }
        );

        let stroke = MosaicOp::Stroke {
            points: vec![
                SourcePoint::new(200.0, 300.0),
                SourcePoint::new(400.0, 500.0),
            ],
            radius: 30.0,
            block_size: 48,
        };
        let scaled_up = scale_op_to_render_space(&stroke, 1700, 2200, 4250, 5500);
        match scaled_up {
            MosaicOp::Stroke {
                points,
                radius,
                block_size,
            } => {
                assert_eq!(
                    points,
                    vec![
                        SourcePoint::new(500.0, 750.0),
                        SourcePoint::new(1000.0, 1250.0)
                    ]
                );
                assert!((radius - 75.0).abs() < 1e-3);
                assert_eq!(block_size, BLOCK_SIZE_MAX);
            }
            other => panic!("expected Stroke, got {other:?}"),
        }

        let tiny = MosaicOp::Rect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
            block_size: 4,
        };
        assert_eq!(
            scale_op_to_render_space(&tiny, 1000, 1000, 250, 250).block_size(),
            BLOCK_SIZE_MIN
        );
    }

    #[test]
    fn pdf_page_cache_evicts_lru_deterministically_by_entries_and_bytes_and_clears() {
        let img_a = Arc::new(SourceImage::new(10, 10, vec![1u8; 400]).unwrap());
        let img_b = Arc::new(SourceImage::new(10, 10, vec![2u8; 400]).unwrap());
        let img_c = Arc::new(SourceImage::new(10, 10, vec![3u8; 400]).unwrap());
        let k_a = PdfCacheKey::new(0, 10, 10);
        let k_b = PdfCacheKey::new(1, 10, 10);
        let k_c = PdfCacheKey::new(2, 10, 10);

        let mut cache = PdfPageCache::new(2, 1000);
        assert!(cache.insert(k_a, Arc::clone(&img_a)).is_empty());
        assert!(cache.insert(k_b, Arc::clone(&img_b)).is_empty());
        assert_eq!(Arc::strong_count(&img_a), 2);
        assert_eq!(Arc::strong_count(&img_b), 2);
        assert_eq!(cache.total_bytes(), 800);

        assert!(cache.get(k_a).is_some());
        let evicted = cache.insert(k_c, Arc::clone(&img_c));
        assert_eq!(evicted, vec![k_b]);
        assert!(!cache.contains(k_b));
        assert_eq!(
            Arc::strong_count(&img_b),
            1,
            "evicted bitmap Arc MUST be deterministically dropped"
        );
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 800);

        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
        assert_eq!(Arc::strong_count(&img_a), 1);
        assert_eq!(Arc::strong_count(&img_c), 1);
    }

    #[test]
    fn dll_resolver_checks_exe_dir_parent_and_dev_stage_without_system_path() {
        let dir = tempdir().unwrap();
        let exe_dir = dir.path().join("target").join("debug").join("deps");
        let debug_dir = dir.path().join("target").join("debug");
        let staged_dir = dir.path().join("target").join("pdfium").join("win-x64");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::create_dir_all(&staged_dir).unwrap();

        assert_eq!(
            resolve_pdfium_dll_path_from(Some(&exe_dir), Some(&dir.path().join("target")), "x64"),
            None
        );

        let staged_dll = staged_dir.join("pdfium.dll");
        fs::write(&staged_dll, b"stub").unwrap();
        assert_eq!(
            resolve_pdfium_dll_path_from(Some(&exe_dir), Some(&dir.path().join("target")), "x64"),
            Some(staged_dll)
        );

        let parent_dll = debug_dir.join("pdfium.dll");
        fs::write(&parent_dll, b"stub").unwrap();
        assert_eq!(
            resolve_pdfium_dll_path_from(Some(&exe_dir), Some(&dir.path().join("target")), "x64"),
            Some(parent_dll)
        );

        let exe_dll = exe_dir.join("pdfium.dll");
        fs::write(&exe_dll, b"stub").unwrap();
        assert_eq!(
            resolve_pdfium_dll_path_from(Some(&exe_dir), Some(&dir.path().join("target")), "x64"),
            Some(exe_dll)
        );

        let live_dll = resolve_pdfium_dll_path().expect("staged pdfium.dll must exist");
        assert!(live_dll.is_file());
    }

    #[test]
    fn password_protected_pdf_fails_cleanly_with_exact_zh_error() {
        let dir = tempdir().unwrap();
        let locked = dir.path().join("locked.pdf");
        write_password_protected_fixture_pdf(&locked);

        let meta_err =
            open_pdf_metadata(&locked).expect_err("encrypted PDF must fail metadata open");
        assert!(matches!(meta_err, PdfError::PasswordProtected));
        assert_eq!(meta_err.to_string(), PASSWORD_PROTECTED_PDF_ERROR_ZH);

        let render_err = render_pdf_page_rgba(&locked, 0, 800, 1000)
            .expect_err("encrypted PDF must fail render");
        assert!(matches!(render_err, PdfError::PasswordProtected));

        let export_err = export_pdf_non_overwriting(&locked, &[], DEFAULT_EXPORT_SUFFIX, |_, _| {})
            .expect_err("encrypted PDF must fail export");
        assert!(matches!(export_err, PdfError::PasswordProtected));
    }

    #[test]
    fn multipage_zoom_cache_eviction_and_redacted_page_replacement_export_verify_all_invariants() {
        let dir = tempdir().unwrap();
        let src_pdf = dir.path().join("report.pdf");
        write_multipage_fixture_pdf(&src_pdf);

        // 1. Metadata open: fast, post-/Rotate canonical dims, page-1 default sizes.
        let meta = open_pdf_metadata(&src_pdf).expect("open multipage PDF metadata");
        assert_eq!(meta.page_count, 3);
        assert_eq!(meta.page_dimensions[0], (1700, 2200));
        assert_eq!(meta.page_dimensions[1], (1700, 2200));
        assert_eq!(
            meta.page_dimensions[2],
            (2200, 1700),
            "Page 2 (/Rotate 90) MUST expose upright post-rotation canonical landscape dimensions"
        );
        assert_eq!(meta.default_sizes, default_mosaic_sizes(1700, 2200));

        // 2. Multi-zoom rendering (0.5x on Page 0, 2.5x on Page 2) + forced cache eviction & re-render.
        let (p0_w, p0_h) = meta.page_dimensions[0];
        let (p2_w, p2_h) = meta.page_dimensions[2];
        let (z0_w, z0_h) = zoom_render_dimensions(p0_w, p0_h, 0.5);
        let (z2_w, z2_h) = zoom_render_dimensions(p2_w, p2_h, 2.5);

        let page0_half =
            render_pdf_page_rgba(&src_pdf, 0, z0_w, z0_h).expect("render page 0 @ 0.5x");
        assert_eq!((page0_half.width, page0_half.height), (z0_w, z0_h));

        let page2_zoomed =
            render_pdf_page_rgba(&src_pdf, 2, z2_w, z2_h).expect("render page 2 @ 2.5x");
        assert_eq!((page2_zoomed.width, page2_zoomed.height), (z2_w, z2_h));

        let mut cache = PdfPageCache::new(1, 256 * 1024 * 1024);
        let key0 = PdfCacheKey::new(0, z0_w, z0_h);
        let key2 = PdfCacheKey::new(2, z2_w, z2_h);
        cache.insert(key0, Arc::clone(&page0_half));
        let evicted = cache.insert(key2, Arc::clone(&page2_zoomed));
        assert_eq!(evicted, vec![key0], "1-entry cache must evict Page 0");
        drop(page0_half);
        drop(page2_zoomed);

        let page0_canon = render_pdf_page_rgba(&src_pdf, 0, p0_w, p0_h).expect("page 0 @ 200 DPI");
        let page2_canon = render_pdf_page_rgba(&src_pdf, 2, p2_w, p2_h).expect("page 2 @ 200 DPI");

        let op_page0 = MosaicOp::Rect {
            x: 192.0,
            y: 192.0,
            width: 224.0,
            height: 416.0,
            block_size: 32,
        };
        let op_page0_stroke = MosaicOp::Stroke {
            points: vec![
                SourcePoint::new(220.0, 260.0),
                SourcePoint::new(360.0, 420.0),
            ],
            radius: 28.0,
            block_size: 32,
        };
        let op_page2 = MosaicOp::Rect {
            x: 704.0,
            y: 576.0,
            width: 608.0,
            height: 512.0,
            block_size: 32,
        };

        // Verify scaled ops apply cleanly on evicted/re-rendered zoomed bitmaps too.
        let p0_rerendered_zoom = render_pdf_page_rgba(&src_pdf, 0, z0_w, z0_h).unwrap();
        let scaled_p0_op = scale_op_to_render_space(&op_page0, p0_w, p0_h, z0_w, z0_h);
        let scaled_p0_rgba =
            render_full_reference(&p0_rerendered_zoom, std::slice::from_ref(&scaled_p0_op));
        assert_ne!(
            scaled_p0_rgba, p0_rerendered_zoom.rgba,
            "scaled canonical op must redact re-rendered 0.5x preview pixels"
        );

        let expected_p0 =
            render_full_reference(&page0_canon, &[op_page0.clone(), op_page0_stroke.clone()]);
        let expected_p2 = render_full_reference(&page2_canon, std::slice::from_ref(&op_page2));

        // 3. Export via Redacted Page Replacement (Page 0 edited, Page 1 untouched, Page 2 edited).
        let mut progress_log = Vec::new();
        let exported_path = export_pdf_non_overwriting(
            &src_pdf,
            &[vec![op_page0, op_page0_stroke], vec![], vec![op_page2]],
            DEFAULT_EXPORT_SUFFIX,
            |cur, tot| progress_log.push((cur, tot)),
        )
        .expect("export redacted PDF");
        assert_eq!(progress_log, vec![(1, 3), (2, 3), (3, 3)]);
        assert_eq!(
            exported_path.file_name().unwrap().to_str().unwrap(),
            "report_打码版.pdf"
        );

        // 4. Verify exported PDF metadata, dimensions, pixels, text extraction, annotations, and bookmarks.
        let exported_meta = open_pdf_metadata(&exported_path).expect("re-open exported PDF meta");
        assert_eq!(exported_meta.page_count, 3);
        assert_eq!(exported_meta.page_dimensions, meta.page_dimensions);

        let exported_p0 = render_pdf_page_rgba(&exported_path, 0, p0_w, p0_h).unwrap();
        let exported_p2 = render_pdf_page_rgba(&exported_path, 2, p2_w, p2_h).unwrap();

        for (label, exported_img, expected_rgba, sample_x, sample_y) in [
            ("Page 0", &exported_p0, &expected_p0, 300u32, 350u32),
            (
                "Page 2 (/Rotate 90)",
                &exported_p2,
                &expected_p2,
                1000u32,
                830u32,
            ),
        ] {
            let mut sum_abs_diff = 0u64;
            let mut samples = 0u64;
            for dy in 0..32u32 {
                for dx in 0..32u32 {
                    let px = sample_x + dx;
                    let py = sample_y + dy;
                    let idx = ((py * exported_img.width + px) * 4) as usize;
                    for ch in 0..3 {
                        sum_abs_diff += u64::from(
                            exported_img.rgba[idx + ch].abs_diff(expected_rgba[idx + ch]),
                        );
                    }
                    samples += 3;
                }
            }
            let mean_diff = sum_abs_diff as f64 / samples as f64;
            assert!(
                mean_diff < 8.0,
                "{label}: exported 200 DPI redacted block diverged from expected mosaic reference (mean channel diff = {mean_diff:.2})"
            );
        }

        // Verify unredacted bottom-right green marker on Page 0 remained green & intact.
        let green_idx = ((1880 * exported_p0.width + 1350) * 4) as usize;
        assert!(
            exported_p0.rgba[green_idx + 1] > 170 && exported_p0.rgba[green_idx] < 60,
            "unredacted Page 0 green region must remain intact: {:?}",
            &exported_p0.rgba[green_idx..green_idx + 4]
        );

        // Inspect text, annotations, rotation, and bookmarks through serialized PDFium singleton.
        with_pdfium(|pdfium| {
            let doc = pdfium.load_pdf_from_file(&exported_path, None).unwrap();

            let p0 = doc.pages().get(0).unwrap();
            assert!(
                p0.text().unwrap().all().trim().is_empty(),
                "edited Page 0 MUST have ZERO extractable underlying text, got: {:?}",
                p0.text().unwrap().all()
            );
            assert!(
                p0.annotations().is_empty(),
                "edited Page 0 MUST have ZERO remaining annotations"
            );

            let p1 = doc.pages().get(1).unwrap();
            let p1_text = p1.text().unwrap().all();
            assert!(
                p1_text.contains("PUBLIC-VECTOR-67890"),
                "unedited Page 1 MUST preserve exact extractable vector text, got: {p1_text:?}"
            );

            let p2 = doc.pages().get(2).unwrap();
            assert!(
                p2.text().unwrap().all().trim().is_empty(),
                "edited /Rotate 90 Page 2 MUST have ZERO extractable underlying text, got: {:?}",
                p2.text().unwrap().all()
            );
            assert_eq!(
                p2.rotation().unwrap(),
                PdfPageRenderRotation::None,
                "edited /Rotate 90 Page 2 MUST normalize rotation to None to avoid double-rotation"
            );

            let bookmarks: Vec<(String, Option<i32>)> = doc
                .bookmarks()
                .iter()
                .filter_map(|bm| {
                    bm.title()
                        .map(|title| (title, bm.destination().and_then(|d| d.page_index().ok())))
                })
                .collect();
            assert_eq!(
                bookmarks,
                vec![
                    ("Chapter 1 Secret".to_owned(), Some(0)),
                    ("Chapter 2 Public".to_owned(), Some(1)),
                    ("Chapter 3 Rotated".to_owned(), Some(2)),
                ],
                "document bookmarks and target page indices MUST be preserved intact after Redacted Page Replacement"
            );
            Ok(())
        })
        .unwrap();
    }

    #[test]
    fn pdf_save_as_rejects_source_and_hardlink_overwrites() {
        let dir = tempdir().unwrap();
        let src_pdf = dir.path().join("source.pdf");
        write_multipage_fixture_pdf(&src_pdf);
        let original_bytes = fs::read(&src_pdf).unwrap();

        let same_err = export_pdf_save_as(&src_pdf, &src_pdf, &[], |_, _| {})
            .expect_err("Save As targeting source PDF must be rejected");
        assert!(matches!(
            same_err,
            PdfError::Export(ExportError::SameAsSource { .. })
        ));
        assert_eq!(fs::read(&src_pdf).unwrap(), original_bytes);

        let alias_pdf = dir.path().join("hardlink_alias.pdf");
        if fs::hard_link(&src_pdf, &alias_pdf).is_ok() {
            let link_err = export_pdf_save_as(&src_pdf, &alias_pdf, &[], |_, _| {})
                .expect_err("Save As targeting hard-link alias of source PDF must be rejected");
            assert!(matches!(
                link_err,
                PdfError::Export(ExportError::SameAsSource { .. })
            ));
            assert_eq!(fs::read(&src_pdf).unwrap(), original_bytes);
        }

        let out_pdf = dir.path().join("custom_redacted.pdf");
        let saved = export_pdf_save_as(&src_pdf, &out_pdf, &[], |_, _| {})
            .expect("Save As to distinct path must succeed");
        assert_eq!(saved, out_pdf);
        assert!(out_pdf.is_file());
    }
}
