//! Direct RGBA **Non-Overwriting Export**, collision-safe atomic file creation, and OS
//! file-identity overwrite protection (`#7`, reusable by `#8` PDF export).

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use image::codecs::bmp::BmpEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder as _, ImageError};

use crate::settings::{ExportSuffixError, validate_and_normalize_export_suffix};
use crate::workspace::canonical_path_key;

/// Default JPEG encoding quality for direct RGBA export (`#7` AC2).
pub const JPEG_EXPORT_QUALITY: u8 = 92;

/// Maximum collision counter tried before failing (`<stem><suffix>[_2.._9999].<ext>`).
pub const MAX_COLLISION_INDEX: u32 = 9999;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Supported raster image output formats for direct RGBA export (`#7` AC2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExportImageFormat {
    Jpg,
    Png,
    Webp,
    Bmp,
}

impl ExportImageFormat {
    /// Infers the export format from a file extension (case-insensitive, with or without leading dot).
    pub fn from_extension(ext: &str) -> Option<Self> {
        let normalized = ext.trim().trim_start_matches('.');
        if normalized.eq_ignore_ascii_case("jpg") || normalized.eq_ignore_ascii_case("jpeg") {
            Some(Self::Jpg)
        } else if normalized.eq_ignore_ascii_case("png") {
            Some(Self::Png)
        } else if normalized.eq_ignore_ascii_case("webp") {
            Some(Self::Webp)
        } else if normalized.eq_ignore_ascii_case("bmp") {
            Some(Self::Bmp)
        } else {
            None
        }
    }

    /// Infers the export format from `path`'s extension (case-insensitive).
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        Self::from_extension(ext)
    }

    /// Canonical lowercase default extension (without leading dot).
    pub const fn default_extension(self) -> &'static str {
        match self {
            Self::Jpg => "jpg",
            Self::Png => "png",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
        }
    }

    /// Native Save As dialog filter `(label, extensions)` for this format.
    pub const fn filter_spec(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Jpg => ("JPEG 图片", &["jpg", "jpeg"]),
            Self::Png => ("PNG 图片", &["png"]),
            Self::Webp => ("WebP 图片", &["webp"]),
            Self::Bmp => ("BMP 图片", &["bmp"]),
        }
    }

    /// All supported image formats in canonical order.
    pub const fn all() -> [Self; 4] {
        [Self::Jpg, Self::Png, Self::Webp, Self::Bmp]
    }
}

/// Errors produced by Non-Overwriting Export and direct RGBA encoding.
#[derive(Debug)]
pub enum ExportError {
    InvalidSuffix(ExportSuffixError),
    UnsupportedFormat {
        path: PathBuf,
    },
    InvalidDimensions {
        width: u32,
        height: u32,
        actual_len: usize,
    },
    SameAsSource {
        source: PathBuf,
        target: PathBuf,
    },
    CollisionLimitExceeded {
        base_path: PathBuf,
        max_attempts: u32,
    },
    MissingParentDir {
        path: PathBuf,
    },
    Encode(String),
    Io(std::io::Error),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSuffix(err) => f.write_str(&err.message_zh()),
            Self::UnsupportedFormat { path } => {
                write!(f, "不支持的导出图片格式：{}", path.display())
            }
            Self::InvalidDimensions {
                width,
                height,
                actual_len,
            } => {
                write!(
                    f,
                    "导出像素缓冲区无效（{width}×{height}，字节数 {actual_len}）"
                )
            }
            Self::SameAsSource { .. } => f.write_str("导出路径不能与源文件相同，已阻止覆盖原文件"),
            Self::CollisionLimitExceeded { max_attempts, .. } => {
                write!(f, "无法生成不重名的导出文件（已尝试 {max_attempts} 次）")
            }
            Self::MissingParentDir { path } => {
                write!(f, "无法确定导出目录：{}", path.display())
            }
            Self::Encode(msg) => write!(f, "图片编码失败：{msg}"),
            Self::Io(err) => write!(f, "写入导出文件失败：{err}"),
        }
    }
}

impl std::error::Error for ExportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::InvalidSuffix(err) => Some(err),
            Self::Io(err) => Some(err),
            Self::UnsupportedFormat { .. }
            | Self::InvalidDimensions { .. }
            | Self::SameAsSource { .. }
            | Self::CollisionLimitExceeded { .. }
            | Self::MissingParentDir { .. }
            | Self::Encode(_) => None,
        }
    }
}

fn validate_rgba_buffer(rgba: &[u8], width: u32, height: u32) -> Result<usize, ExportError> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(4));
    if width == 0 || height == 0 || expected != Some(rgba.len()) {
        return Err(ExportError::InvalidDimensions {
            width,
            height,
            actual_len: rgba.len(),
        });
    }
    Ok(rgba.len())
}

fn map_image_error(err: ImageError) -> ExportError {
    match err {
        ImageError::IoError(io_err) => ExportError::Io(io_err),
        other => ExportError::Encode(other.to_string()),
    }
}

/// Applies `0° / 90° / 180° / 270°` clockwise rotation directly on RGBA8 bytes.
pub fn rotate_rgba_cw(
    rgba: &[u8],
    width: u32,
    height: u32,
    quarter_turns: u8,
) -> Result<(Vec<u8>, u32, u32), ExportError> {
    let byte_len = validate_rgba_buffer(rgba, width, height)?;
    let rot = quarter_turns % 4;
    if rot == 0 {
        return Ok((rgba.to_vec(), width, height));
    }

    let w = width as usize;
    let h = height as usize;
    let (dw, dh) = if rot == 1 || rot == 3 { (h, w) } else { (w, h) };
    let mut rotated = vec![0u8; byte_len];

    for sy in 0..h {
        let src_row = sy * w;
        for sx in 0..w {
            let (dx, dy) = match rot {
                1 => (h - 1 - sy, sx),
                2 => (w - 1 - sx, h - 1 - sy),
                _ => (sy, w - 1 - sx),
            };
            let src_idx = (src_row + sx) * 4;
            let dst_idx = (dy * dw + dx) * 4;
            rotated[dst_idx..dst_idx + 4].copy_from_slice(&rgba[src_idx..src_idx + 4]);
        }
    }

    Ok((rotated, dw as u32, dh as u32))
}

/// Alpha-flattens straight RGBA8 pixels over opaque white into tightly packed RGB8 bytes.
pub fn flatten_rgba_to_rgb_white(rgba: &[u8]) -> Vec<u8> {
    let pixel_count = rgba.len() / 4;
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    let (pixels, _) = rgba.as_chunks::<4>();
    for &[r, g, b, a] in pixels {
        if a == 255 {
            rgb.extend_from_slice(&[r, g, b]);
        } else if a == 0 {
            rgb.extend_from_slice(&[255, 255, 255]);
        } else {
            let alpha = u16::from(a);
            let inv_alpha = 255u16 - alpha;
            let white_term = 255u16 * inv_alpha + 127u16;
            rgb.push(((u16::from(r) * alpha + white_term) / 255u16) as u8);
            rgb.push(((u16::from(g) * alpha + white_term) / 255u16) as u8);
            rgb.push(((u16::from(b) * alpha + white_term) / 255u16) as u8);
        }
    }
    rgb
}

/// Directly encodes RGBA8 bytes into the requested output format with zero intermediate PNG
/// round-trips and zero source metadata.
pub fn encode_rgba_to_writer<W: Write>(
    mut writer: W,
    rgba: &[u8],
    width: u32,
    height: u32,
    format: ExportImageFormat,
) -> Result<(), ExportError> {
    validate_rgba_buffer(rgba, width, height)?;

    match format {
        ExportImageFormat::Jpg => {
            let rgb = flatten_rgba_to_rgb_white(rgba);
            let encoder = JpegEncoder::new_with_quality(&mut writer, JPEG_EXPORT_QUALITY);
            encoder
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(map_image_error)?;
        }
        ExportImageFormat::Png => {
            let encoder = PngEncoder::new(&mut writer);
            encoder
                .write_image(rgba, width, height, ExtendedColorType::Rgba8)
                .map_err(map_image_error)?;
        }
        ExportImageFormat::Webp => {
            let encoder = WebPEncoder::new_lossless(&mut writer);
            encoder
                .write_image(rgba, width, height, ExtendedColorType::Rgba8)
                .map_err(map_image_error)?;
        }
        ExportImageFormat::Bmp => {
            let rgb = flatten_rgba_to_rgb_white(rgba);
            let mut encoder = BmpEncoder::new(&mut writer);
            encoder
                .encode(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(map_image_error)?;
        }
    }

    writer.flush().map_err(ExportError::Io)
}

fn normalized_path_key_for_comparison(path: &Path) -> String {
    if let Ok(canonical) = fs::canonicalize(path) {
        return canonical_path_key(&canonical);
    }

    if let Some(file_name) = path.file_name() {
        let parent = match path.parent() {
            Some(p) if !p.as_os_str().is_empty() => p,
            _ => Path::new("."),
        };
        if let Ok(canon_parent) = fs::canonicalize(parent) {
            return canonical_path_key(&canon_parent.join(file_name));
        }
    }

    if path.is_relative()
        && let Ok(cwd) = std::env::current_dir()
    {
        return canonical_path_key(&cwd.join(path));
    }

    canonical_path_key(path)
}

/// Verifies `dest` does not refer to the same file as `source`, checking BOTH canonical/normalized
/// path equality (case-insensitive on Windows) AND OS file identity (`same_file::is_same_file`)
/// BEFORE any destructive open/create (`#7` AC3).
pub fn assert_distinct_from_source(source: &Path, dest: &Path) -> Result<(), ExportError> {
    if normalized_path_key_for_comparison(source) == normalized_path_key_for_comparison(dest) {
        return Err(ExportError::SameAsSource {
            source: source.to_path_buf(),
            target: dest.to_path_buf(),
        });
    }

    match same_file::is_same_file(source, dest) {
        Ok(true) => Err(ExportError::SameAsSource {
            source: source.to_path_buf(),
            target: dest.to_path_buf(),
        }),
        Ok(false) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(ExportError::Io(err)),
    }
}

fn resolve_parent_dir(path: &Path) -> Result<&Path, ExportError> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => Ok(parent),
        Some(_) => Ok(Path::new(".")),
        None => Err(ExportError::MissingParentDir {
            path: path.to_path_buf(),
        }),
    }
}

fn resolve_file_stem(path: &Path) -> Result<&OsStr, ExportError> {
    path.file_stem()
        .or_else(|| path.file_name())
        .ok_or_else(|| ExportError::MissingParentDir {
            path: path.to_path_buf(),
        })
}

/// Builds a deterministic collision candidate path for 1-based `index` (`1` omits numeric suffix;
/// `2..=9999` appends `_{index}`).
pub fn build_collision_candidate_path(
    parent: &Path,
    stem: &OsStr,
    normalized_suffix: &str,
    ext: Option<&OsStr>,
    index: u32,
) -> PathBuf {
    let mut name = OsString::from(stem);
    name.push(normalized_suffix);
    if index >= 2 {
        name.push(format!("_{index}"));
    }
    if let Some(ext) = ext
        && !ext.is_empty()
    {
        name.push(".");
        name.push(ext);
    }
    parent.join(name)
}

/// Builds the default `<stem><normalized_suffix>.<ext>` path beside `source`.
pub fn build_default_export_path(
    source: &Path,
    raw_suffix: &str,
    ext_override: Option<&str>,
) -> Result<PathBuf, ExportError> {
    let suffix =
        validate_and_normalize_export_suffix(raw_suffix).map_err(ExportError::InvalidSuffix)?;
    let parent = resolve_parent_dir(source)?;
    let stem = resolve_file_stem(source)?;
    let ext = ext_override
        .map(|s| OsStr::new(s.trim_start_matches('.')))
        .or_else(|| source.extension());
    Ok(build_collision_candidate_path(
        parent, stem, &suffix, ext, 1,
    ))
}

/// Atomically creates a collision-safe output file `<stem><suffix>[_2.._9999].<ext>` beside
/// `source` via `OpenOptions::new().write(true).create_new(true)`.
pub fn create_collision_safe_file(
    source: &Path,
    raw_suffix: &str,
    ext_override: Option<&str>,
) -> Result<(PathBuf, File), ExportError> {
    create_collision_safe_file_with_limit(source, raw_suffix, ext_override, MAX_COLLISION_INDEX)
}

fn create_collision_safe_file_with_limit(
    source: &Path,
    raw_suffix: &str,
    ext_override: Option<&str>,
    max_attempts: u32,
) -> Result<(PathBuf, File), ExportError> {
    let suffix =
        validate_and_normalize_export_suffix(raw_suffix).map_err(ExportError::InvalidSuffix)?;
    let parent = resolve_parent_dir(source)?;
    let stem = resolve_file_stem(source)?;
    let ext = ext_override
        .map(|s| OsStr::new(s.trim_start_matches('.')))
        .or_else(|| source.extension());
    let base_path = build_collision_candidate_path(parent, stem, &suffix, ext, 1);

    for index in 1..=max_attempts {
        let candidate = build_collision_candidate_path(parent, stem, &suffix, ext, index);
        match assert_distinct_from_source(source, &candidate) {
            Ok(()) => {}
            Err(ExportError::SameAsSource { .. }) => continue,
            Err(err) => return Err(err),
        }
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(ExportError::Io(err)),
        }
    }

    Err(ExportError::CollisionLimitExceeded {
        base_path,
        max_attempts,
    })
}

/// Atomically creates a collision-safe file beside `source`, invokes `write_fn`, flushes, and
/// removes the partial file cleanly on any failure (reusable by `#8` PDF export).
pub fn write_collision_safe_with<F>(
    source: &Path,
    raw_suffix: &str,
    ext_override: Option<&str>,
    write_fn: F,
) -> Result<PathBuf, ExportError>
where
    F: FnOnce(&mut File) -> Result<(), ExportError>,
{
    let (dest_path, mut file) = create_collision_safe_file(source, raw_suffix, ext_override)?;
    let write_result = write_fn(&mut file).and_then(|()| file.flush().map_err(ExportError::Io));
    // Always close handle before potential cleanup so Windows permits deleting the partial file.
    drop(file);

    if let Err(err) = write_result {
        let _ = fs::remove_file(&dest_path);
        return Err(err);
    }
    Ok(dest_path)
}

fn create_save_as_temp_file(parent: &Path) -> Result<(PathBuf, File), ExportError> {
    let pid = std::process::id();
    for _ in 0..1024 {
        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = parent.join(format!(".mosaic_export_{pid}_{seq}.tmp"));
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(ExportError::Io(err)),
        }
    }
    Err(ExportError::Io(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "unable to allocate unique temporary export file",
    )))
}

/// Performs OS file-identity overwrite protection BEFORE writing via a unique temp file in
/// `target_path`'s directory, renaming into place on success and removing any partial temp file
/// on failure (reusable by `#8` PDF Save As).
pub fn write_save_as_with<F>(
    source_path: &Path,
    target_path: &Path,
    write_fn: F,
) -> Result<PathBuf, ExportError>
where
    F: FnOnce(&mut File) -> Result<(), ExportError>,
{
    assert_distinct_from_source(source_path, target_path)?;
    let parent = resolve_parent_dir(target_path)?;
    let (tmp_path, mut file) = create_save_as_temp_file(parent)?;

    let write_result = write_fn(&mut file).and_then(|()| file.flush().map_err(ExportError::Io));
    // Close temp file handle before rename/cleanup on Windows.
    drop(file);

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = assert_distinct_from_source(source_path, target_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, target_path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(ExportError::Io(err));
    }

    Ok(target_path.to_path_buf())
}

/// Exports an RGBA8 composite to a new collision-safe file beside `source_path` with zero
/// intermediate PNG round-trips, stripping all source metadata and applying CW rotation (`#7` AC1/2).
pub fn export_image_non_overwriting(
    source_path: &Path,
    rgba: &[u8],
    width: u32,
    height: u32,
    rotation_quarter_turns: u8,
    raw_suffix: &str,
) -> Result<PathBuf, ExportError> {
    let format = ExportImageFormat::from_path(source_path).ok_or_else(|| {
        ExportError::UnsupportedFormat {
            path: source_path.to_path_buf(),
        }
    })?;
    let (rotated, rot_w, rot_h) = rotate_rgba_cw(rgba, width, height, rotation_quarter_turns)?;

    write_collision_safe_with(source_path, raw_suffix, None, |file| {
        let mut writer = BufWriter::new(file);
        encode_rgba_to_writer(&mut writer, &rotated, rot_w, rot_h, format)?;
        writer.flush().map_err(ExportError::Io)
    })
}

/// Exports an RGBA8 composite to an explicit user-chosen `target_path`, rejecting source-path and
/// hard-link overwrites BEFORE any destructive open/create and supporting format conversion by
/// target extension (`#7` AC2/3).
pub fn export_image_save_as(
    source_path: &Path,
    target_path: &Path,
    rgba: &[u8],
    width: u32,
    height: u32,
    rotation_quarter_turns: u8,
) -> Result<PathBuf, ExportError> {
    assert_distinct_from_source(source_path, target_path)?;
    let format = ExportImageFormat::from_path(target_path).ok_or_else(|| {
        ExportError::UnsupportedFormat {
            path: target_path.to_path_buf(),
        }
    })?;
    let (rotated, rot_w, rot_h) = rotate_rgba_cw(rgba, width, height, rotation_quarter_turns)?;

    write_save_as_with(source_path, target_path, |file| {
        let mut writer = BufWriter::new(file);
        encode_rgba_to_writer(&mut writer, &rotated, rot_w, rot_h, format)?;
        writer.flush().map_err(ExportError::Io)
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs;
    use std::io::{Cursor, Write};
    use std::path::Path;

    use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Rgba, RgbaImage};
    use tempfile::tempdir;

    use crate::image_loader::load_image_from_path;
    use crate::settings::{DEFAULT_EXPORT_SUFFIX, ExportSuffixError};
    use crate::workspace::{DocumentKind, ImportDocumentInput, Workspace};

    use super::{
        ExportError, ExportImageFormat, MAX_COLLISION_INDEX, assert_distinct_from_source,
        build_collision_candidate_path, create_collision_safe_file,
        create_collision_safe_file_with_limit, encode_rgba_to_writer, export_image_non_overwriting,
        export_image_save_as, flatten_rgba_to_rgb_white, rotate_rgba_cw, write_collision_safe_with,
        write_save_as_with,
    };

    fn sample_rgba_2x2() -> Vec<u8> {
        // (0,0) red opaque, (1,0) green 50% alpha, (0,1) blue transparent, (1,1) dark gray opaque
        vec![
            240, 20, 20, 255, // (0,0)
            0, 200, 0, 128, // (1,0)
            10, 20, 250, 0, // (0,1)
            40, 50, 60, 255, // (1,1)
        ]
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            }
        }
        !crc
    }

    fn png_chunk(chunk_type: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + payload.len());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(chunk_type);
        out.extend_from_slice(payload);
        let mut crc_input = Vec::with_capacity(4 + payload.len());
        crc_input.extend_from_slice(chunk_type);
        crc_input.extend_from_slice(payload);
        out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
        out
    }

    fn inject_jpeg_exif_secret(jpeg: &[u8], secret: &[u8]) -> Vec<u8> {
        assert!(jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8);
        let mut payload = Vec::new();
        payload.extend_from_slice(b"Exif\0\0");
        payload.extend_from_slice(b"II");
        payload.extend_from_slice(&42u16.to_le_bytes());
        payload.extend_from_slice(&8u32.to_le_bytes());
        payload.extend_from_slice(&0u16.to_le_bytes());
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(secret);

        let segment_len = (payload.len() + 2) as u16;
        let mut out = Vec::with_capacity(jpeg.len() + payload.len() + 4);
        out.extend_from_slice(&jpeg[..2]);
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&segment_len.to_be_bytes());
        out.extend_from_slice(&payload);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    fn inject_png_text_chunk(png: &[u8], keyword: &str, value: &str) -> Vec<u8> {
        // Insert a tEXt chunk right before the final 12-byte IEND chunk.
        let iend_offset = png.len() - 12;
        assert_eq!(&png[iend_offset + 4..iend_offset + 8], b"IEND");
        let mut payload = Vec::new();
        payload.extend_from_slice(keyword.as_bytes());
        payload.push(0);
        payload.extend_from_slice(value.as_bytes());
        let chunk = png_chunk(b"tEXt", &payload);

        let mut out = Vec::with_capacity(png.len() + chunk.len());
        out.extend_from_slice(&png[..iend_offset]);
        out.extend_from_slice(&chunk);
        out.extend_from_slice(&png[iend_offset..]);
        out
    }

    #[test]
    fn format_inference_and_suffix_validation_enforce_core_contracts() {
        assert_eq!(
            ExportImageFormat::from_path(Path::new("a.JPG")),
            Some(ExportImageFormat::Jpg)
        );
        assert_eq!(
            ExportImageFormat::from_path(Path::new("a.jpeg")),
            Some(ExportImageFormat::Jpg)
        );
        assert_eq!(
            ExportImageFormat::from_path(Path::new("a.Png")),
            Some(ExportImageFormat::Png)
        );
        assert_eq!(
            ExportImageFormat::from_path(Path::new("a.webp")),
            Some(ExportImageFormat::Webp)
        );
        assert_eq!(
            ExportImageFormat::from_path(Path::new("a.BMP")),
            Some(ExportImageFormat::Bmp)
        );
        assert_eq!(ExportImageFormat::from_path(Path::new("a.gif")), None);
        assert_eq!(ExportImageFormat::from_path(Path::new("no_ext")), None);

        let dir = tempdir().unwrap();
        let src = dir.path().join("photo.png");
        fs::write(&src, b"stub").unwrap();
        let rgba = sample_rgba_2x2();

        // Rejects empty, U+007F DEL, C1 control, reserved path char, and >32 scalar values
        for bad in [
            "   ",
            "_bad\u{007F}",
            "_bad\u{0085}",
            "_bad/slash",
            &"码".repeat(33),
        ] {
            let err = export_image_non_overwriting(&src, &rgba, 2, 2, 0, bad)
                .expect_err("invalid suffix must fail");
            assert!(matches!(err, ExportError::InvalidSuffix(_)));
        }
        let del_err = create_collision_safe_file(&src, "_x\u{007F}", None).unwrap_err();
        assert!(matches!(
            del_err,
            ExportError::InvalidSuffix(ExportSuffixError::ControlChar('\u{007F}'))
        ));
    }

    #[test]
    fn collision_avoidance_increments_atomically_and_reports_limit_exhaustion() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("证书.png");
        fs::write(&src, b"original").unwrap();

        let (p1, f1) = create_collision_safe_file(&src, "  _打码版  ", None).unwrap();
        drop(f1);
        assert_eq!(p1.file_name().unwrap(), OsStr::new("证书_打码版.png"));

        let (p2, f2) = create_collision_safe_file(&src, DEFAULT_EXPORT_SUFFIX, None).unwrap();
        drop(f2);
        assert_eq!(p2.file_name().unwrap(), OsStr::new("证书_打码版_2.png"));

        let (p3, f3) = create_collision_safe_file(&src, DEFAULT_EXPORT_SUFFIX, None).unwrap();
        drop(f3);
        assert_eq!(p3.file_name().unwrap(), OsStr::new("证书_打码版_3.png"));

        // Exhaustion error when every candidate up to the limit already exists
        let err = create_collision_safe_file_with_limit(&src, DEFAULT_EXPORT_SUFFIX, None, 3)
            .expect_err("exhausted collision slots must return error");
        assert!(matches!(
            err,
            ExportError::CollisionLimitExceeded {
                max_attempts: 3,
                ..
            }
        ));

        // Verify upper bound contract `_9999`
        assert_eq!(MAX_COLLISION_INDEX, 9999);
        let p9999 = build_collision_candidate_path(
            dir.path(),
            OsStr::new("证书"),
            DEFAULT_EXPORT_SUFFIX,
            Some(OsStr::new("png")),
            MAX_COLLISION_INDEX,
        );
        assert_eq!(
            p9999.file_name().unwrap(),
            OsStr::new("证书_打码版_9999.png")
        );
    }

    #[test]
    fn partial_file_is_removed_cleanly_on_simulated_write_or_encode_failure() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("scan.png");
        fs::write(&src, b"original-source").unwrap();

        let err = write_collision_safe_with(&src, DEFAULT_EXPORT_SUFFIX, None, |file| {
            file.write_all(b"half-written-corrupt-bytes")
                .map_err(ExportError::Io)?;
            file.flush().map_err(ExportError::Io)?;
            Err(ExportError::Encode(
                "simulated mid-stream failure".to_owned(),
            ))
        })
        .expect_err("simulated encode error must propagate");
        assert!(matches!(err, ExportError::Encode(_)));

        // Zero leftover partial files in directory; only the original source remains
        let expected_partial = dir.path().join("scan_打码版.png");
        assert!(
            !expected_partial.exists(),
            "partial file must be deleted on write/encode failure"
        );
        let remaining: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(remaining, vec![OsStr::new("scan.png")]);

        // Save As failure leaves existing non-source target untouched and cleans temp file
        let other = dir.path().join("existing_other.png");
        fs::write(&other, b"keep-me-intact").unwrap();
        let save_err = write_save_as_with(&src, &other, |file| {
            file.write_all(b"partial-temp").map_err(ExportError::Io)?;
            Err(ExportError::Encode("simulated save-as failure".to_owned()))
        })
        .expect_err("simulated save-as failure must propagate");
        assert!(matches!(save_err, ExportError::Encode(_)));
        assert_eq!(fs::read(&other).unwrap(), b"keep-me-intact");
        let after_save: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(after_save.len(), 2, "no temp file should remain on disk");
    }

    #[test]
    fn pre_export_version_snapshot_keeps_mid_export_edits_marked_unexported() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("contract.png");
        let rgba = sample_rgba_2x2();
        let mut init_png = Vec::new();
        encode_rgba_to_writer(&mut init_png, &rgba, 2, 2, ExportImageFormat::Png).unwrap();
        fs::write(&src, &init_png).unwrap();

        let mut ws = Workspace::new();
        ws.import_batch(vec![ImportDocumentInput::from_path(
            &src,
            DocumentKind::Image,
        )]);
        let doc_id = ws.documents()[0].id.clone();

        ws.document_mut(&doc_id).unwrap().record_edit();
        let pre_export_version = ws.document(&doc_id).unwrap().version;

        // Simulate user editing again while export is running on a background thread
        ws.document_mut(&doc_id).unwrap().record_edit();

        let exported =
            export_image_non_overwriting(&src, &rgba, 2, 2, 0, DEFAULT_EXPORT_SUFFIX).unwrap();
        assert!(exported.exists());
        assert!(ws.mark_exported_version(&doc_id, pre_export_version));

        let doc = ws.document(&doc_id).unwrap();
        assert_eq!(doc.exported_version, Some(pre_export_version));
        assert!(
            doc.is_unexported(),
            "document edited mid-export must remain in Unexported State"
        );
    }

    #[test]
    fn direct_rgba_encoding_round_trips_jpg_png_webp_and_bmp_with_alpha_handling() {
        let rgba = sample_rgba_2x2();

        // White flattening helper exact math check
        let rgb = flatten_rgba_to_rgb_white(&rgba);
        assert_eq!(
            rgb,
            vec![
                240, 20, 20, // opaque red preserved
                127, 227,
                127, // 50% green over white -> (0*128+255*127+127)/255=127, (200*128+255*127+127)/255=227
                255, 255, 255, // fully transparent -> pure white
                40, 50, 60, // opaque dark gray preserved
            ]
        );

        // PNG: preserves RGBA8 alpha verbatim
        let mut png_bytes = Vec::new();
        encode_rgba_to_writer(&mut png_bytes, &rgba, 2, 2, ExportImageFormat::Png).unwrap();
        let png_decoded = image::load_from_memory_with_format(&png_bytes, ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(png_decoded.dimensions(), (2, 2));
        assert_eq!(png_decoded.as_raw(), &rgba);

        // WebP: lossless RGBA8 exact bit-for-bit pixel match
        let mut webp_bytes = Vec::new();
        encode_rgba_to_writer(&mut webp_bytes, &rgba, 2, 2, ExportImageFormat::Webp).unwrap();
        let webp_decoded = image::load_from_memory_with_format(&webp_bytes, ImageFormat::WebP)
            .unwrap()
            .into_rgba8();
        assert_eq!(webp_decoded.dimensions(), (2, 2));
        assert_eq!(webp_decoded.as_raw(), &rgba);

        // BMP: white-flattened RGB8 exact pixel match (opaque alpha=255 on decode)
        let mut bmp_bytes = Vec::new();
        encode_rgba_to_writer(&mut bmp_bytes, &rgba, 2, 2, ExportImageFormat::Bmp).unwrap();
        let bmp_decoded = image::load_from_memory_with_format(&bmp_bytes, ImageFormat::Bmp)
            .unwrap()
            .into_rgba8();
        assert_eq!(bmp_decoded.dimensions(), (2, 2));
        assert_eq!(bmp_decoded.get_pixel(0, 0).0, [240, 20, 20, 255]);
        assert_eq!(bmp_decoded.get_pixel(1, 0).0, [127, 227, 127, 255]);
        assert_eq!(bmp_decoded.get_pixel(0, 1).0, [255, 255, 255, 255]);
        assert_eq!(bmp_decoded.get_pixel(1, 1).0, [40, 50, 60, 255]);

        // JPG: white-flattened RGB8 at quality 92 (test on 16x16 uniform quadrant blocks so
        // 8x8 DCT preserves colors tightly)
        let mut jpg_src = vec![0u8; 16 * 16 * 4];
        for y in 0..16usize {
            for x in 0..16usize {
                let px = if x < 8 && y < 8 {
                    [230, 30, 30, 255] // opaque red
                } else if x >= 8 && y < 8 {
                    [0, 0, 200, 0] // fully transparent -> must flatten to white
                } else if x < 8 && y >= 8 {
                    [0, 0, 0, 128] // 50% black over white -> mid gray ~127
                } else {
                    [30, 180, 40, 255] // opaque green
                };
                let idx = (y * 16 + x) * 4;
                jpg_src[idx..idx + 4].copy_from_slice(&px);
            }
        }
        let mut jpg_bytes = Vec::new();
        encode_rgba_to_writer(&mut jpg_bytes, &jpg_src, 16, 16, ExportImageFormat::Jpg).unwrap();
        let jpg_decoded = image::load_from_memory_with_format(&jpg_bytes, ImageFormat::Jpeg)
            .unwrap()
            .into_rgba8();
        assert_eq!(jpg_decoded.dimensions(), (16, 16));
        let top_right = jpg_decoded.get_pixel(12, 4).0;
        assert!(
            top_right[0] >= 250 && top_right[1] >= 250 && top_right[2] >= 250,
            "transparent quadrant in JPEG must flatten to white, got {top_right:?}"
        );
        let bottom_left = jpg_decoded.get_pixel(4, 12).0;
        assert!(
            (118..=136).contains(&bottom_left[0])
                && (118..=136).contains(&bottom_left[1])
                && (118..=136).contains(&bottom_left[2]),
            "50% alpha black over white must flatten near 127 gray, got {bottom_left:?}"
        );
    }

    #[test]
    fn rotated_export_applies_90_180_270_cw_accurately() {
        // 3x2 asymmetric RGBA image with 6 distinct corner/edge colors:
        // Row 0: (0,0)=R, (1,0)=G, (2,0)=B
        // Row 1: (0,1)=Y, (1,1)=C, (2,1)=M
        let r = [255, 0, 0, 255];
        let g = [0, 255, 0, 255];
        let b = [0, 0, 255, 255];
        let y = [255, 255, 0, 255];
        let c = [0, 255, 255, 255];
        let m = [255, 0, 255, 255];
        let mut rgba = Vec::new();
        for px in [r, g, b, y, c, m] {
            rgba.extend_from_slice(&px);
        }

        // 90° CW -> 2x3:
        // Row 0: Y, R
        // Row 1: C, G
        // Row 2: M, B
        let (rot90, w90, h90) = rotate_rgba_cw(&rgba, 3, 2, 1).unwrap();
        assert_eq!((w90, h90), (2, 3));
        assert_eq!(&rot90[0..4], &y);
        assert_eq!(&rot90[4..8], &r);
        assert_eq!(&rot90[8..12], &c);
        assert_eq!(&rot90[12..16], &g);
        assert_eq!(&rot90[16..20], &m);
        assert_eq!(&rot90[20..24], &b);

        // 180° CW -> 3x2:
        // Row 0: M, C, Y
        // Row 1: B, G, R
        let (rot180, w180, h180) = rotate_rgba_cw(&rgba, 3, 2, 2).unwrap();
        assert_eq!((w180, h180), (3, 2));
        assert_eq!(&rot180[0..4], &m);
        assert_eq!(&rot180[8..12], &y);
        assert_eq!(&rot180[20..24], &r);

        // 270° CW (90° CCW) -> 2x3:
        // Row 0: B, M
        // Row 1: G, C
        // Row 2: R, Y
        let (rot270, w270, h270) = rotate_rgba_cw(&rgba, 3, 2, 3).unwrap();
        assert_eq!((w270, h270), (2, 3));
        assert_eq!(&rot270[0..4], &b);
        assert_eq!(&rot270[4..8], &m);
        assert_eq!(&rot270[16..20], &r);
        assert_eq!(&rot270[20..24], &y);

        // End-to-end exported file check for 90° CW PNG
        let dir = tempdir().unwrap();
        let src = dir.path().join("rect.png");
        fs::write(&src, b"placeholder").unwrap();
        let out =
            export_image_non_overwriting(&src, &rgba, 3, 2, 1, DEFAULT_EXPORT_SUFFIX).unwrap();
        let decoded = image::open(&out).unwrap().into_rgba8();
        assert_eq!(decoded.dimensions(), (2, 3));
        assert_eq!(decoded.get_pixel(0, 0).0, y);
        assert_eq!(decoded.get_pixel(1, 0).0, r);
        assert_eq!(decoded.get_pixel(1, 2).0, b);
    }

    #[test]
    fn exported_images_strip_all_source_exif_and_png_text_metadata() {
        let dir = tempdir().unwrap();

        // 1. Source JPEG with embedded EXIF APP1 secret payload
        let mut raw_jpg = Cursor::new(Vec::new());
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(8, 8, Rgba([120, 80, 40, 255])));
        img.write_to(&mut raw_jpg, ImageFormat::Jpeg).unwrap();
        let exif_secret = b"SECRET_GPS_CAMERA_EXIF_PAYLOAD_999";
        let jpg_with_exif = inject_jpeg_exif_secret(&raw_jpg.into_inner(), exif_secret);
        assert!(
            jpg_with_exif
                .windows(exif_secret.len())
                .any(|w| w == exif_secret)
        );

        let src_jpg = dir.path().join("camera.jpg");
        fs::write(&src_jpg, &jpg_with_exif).unwrap();
        let loaded_jpg = load_image_from_path(&src_jpg).unwrap();
        let out_jpg = export_image_non_overwriting(
            &src_jpg,
            &loaded_jpg.rgba,
            loaded_jpg.width,
            loaded_jpg.height,
            0,
            DEFAULT_EXPORT_SUFFIX,
        )
        .unwrap();
        let out_jpg_bytes = fs::read(&out_jpg).unwrap();
        assert!(
            !out_jpg_bytes
                .windows(exif_secret.len())
                .any(|w| w == exif_secret),
            "exported JPEG must strip source EXIF secret payload"
        );
        assert!(
            !out_jpg_bytes.windows(6).any(|w| w == b"Exif\0\0"),
            "exported JPEG must not contain Exif header"
        );
        let mut dec = ImageReader::new(Cursor::new(&out_jpg_bytes))
            .with_guessed_format()
            .unwrap()
            .into_decoder()
            .unwrap();
        assert_eq!(dec.exif_metadata().unwrap(), None);

        // 2. Source PNG with injected tEXt metadata chunk
        let mut raw_png = Cursor::new(Vec::new());
        img.write_to(&mut raw_png, ImageFormat::Png).unwrap();
        let png_secret = "SECRET_PNG_TEXT_METADATA_999";
        let png_with_meta = inject_png_text_chunk(&raw_png.into_inner(), "Comment", png_secret);
        let src_png = dir.path().join("meta.png");
        fs::write(&src_png, &png_with_meta).unwrap();

        let loaded_png = load_image_from_path(&src_png).unwrap();
        let out_png = export_image_non_overwriting(
            &src_png,
            &loaded_png.rgba,
            loaded_png.width,
            loaded_png.height,
            0,
            DEFAULT_EXPORT_SUFFIX,
        )
        .unwrap();
        let out_png_bytes = fs::read(&out_png).unwrap();
        assert!(
            !out_png_bytes
                .windows(png_secret.len())
                .any(|w| w == png_secret.as_bytes()),
            "exported PNG must strip source tEXt metadata"
        );
        assert!(
            !out_png_bytes.windows(4).any(|w| w == b"tEXt"),
            "exported PNG must not contain tEXt chunk"
        );
    }

    #[test]
    fn save_as_rejects_hard_link_and_case_variant_overwrites_leaving_source_untouched() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("OriginalPhoto.png");
        let sentinel_bytes = b"ORIGINAL-SENTINEL-BYTES-MUST-NEVER-BE-TRUNCATED".to_vec();
        fs::write(&src, &sentinel_bytes).unwrap();

        let hard_link_alias = dir.path().join("completely_different_name.png");
        fs::hard_link(&src, &hard_link_alias).expect("create NTFS/OS hard link in tempdir");

        let rgba = sample_rgba_2x2();

        // 1. Hard-link alias MUST be rejected BEFORE any open/create/truncate
        let hl_err = export_image_save_as(&src, &hard_link_alias, &rgba, 2, 2, 0)
            .expect_err("Save As to hard-link alias MUST be rejected");
        assert!(
            matches!(hl_err, ExportError::SameAsSource { .. }),
            "expected SameAsSource for hard-link alias, got {hl_err:?}"
        );
        assert_eq!(
            fs::read(&src).unwrap(),
            sentinel_bytes,
            "original source bytes MUST remain 100% untouched after hard-link Save As rejection"
        );
        assert_eq!(
            fs::read(&hard_link_alias).unwrap(),
            sentinel_bytes,
            "hard-link alias bytes MUST remain untouched too"
        );

        // 2. Exact source path MUST be rejected
        let same_err = export_image_save_as(&src, &src, &rgba, 2, 2, 0)
            .expect_err("Save As to exact source MUST be rejected");
        assert!(matches!(same_err, ExportError::SameAsSource { .. }));
        assert_eq!(fs::read(&src).unwrap(), sentinel_bytes);

        // 3. Case-variant path on Windows MUST be rejected
        #[cfg(windows)]
        {
            let case_variant = dir.path().join("originalphoto.PNG");
            assert!(matches!(
                assert_distinct_from_source(&src, &case_variant),
                Err(ExportError::SameAsSource { .. })
            ));
            let cv_err = export_image_save_as(&src, &case_variant, &rgba, 2, 2, 0)
                .expect_err("Save As to Windows case-variant path MUST be rejected");
            assert!(matches!(cv_err, ExportError::SameAsSource { .. }));
            assert_eq!(fs::read(&src).unwrap(), sentinel_bytes);
        }

        // 4. Format conversion via Save As target extension succeeds cleanly without touching source
        let converted_webp = dir.path().join("converted_output.webp");
        let saved = export_image_save_as(&src, &converted_webp, &rgba, 2, 2, 0).unwrap();
        assert_eq!(saved, converted_webp);
        let decoded = image::open(&converted_webp).unwrap().into_rgba8();
        assert_eq!(decoded.as_raw(), &rgba);
        assert_eq!(fs::read(&src).unwrap(), sentinel_bytes);

        // 5. Save As overwriting a DISTINCT existing non-source file succeeds cleanly on Windows
        let distinct_existing = dir.path().join("previous_export.bmp");
        fs::write(&distinct_existing, b"old-distinct-export").unwrap();
        let overwritten = export_image_save_as(&src, &distinct_existing, &rgba, 2, 2, 0).unwrap();
        assert_eq!(overwritten, distinct_existing);
        let bmp_decoded = image::open(&distinct_existing).unwrap().into_rgba8();
        assert_eq!(bmp_decoded.dimensions(), (2, 2));
        assert_eq!(fs::read(&src).unwrap(), sentinel_bytes);
    }

    #[test]
    fn collision_helper_skips_hard_link_at_default_slot_and_supports_ext_override() {
        let dir = tempdir().unwrap();
        let src = dir.path().join("report.jpg");
        let sentinel = b"SOURCE-BYTES-INTACT".to_vec();
        fs::write(&src, &sentinel).unwrap();

        // Pre-create a hard link sitting right at the default export slot
        let default_slot = dir.path().join("report_打码版.jpg");
        fs::hard_link(&src, &default_slot).unwrap();

        let rgba = sample_rgba_2x2();
        let out =
            export_image_non_overwriting(&src, &rgba, 2, 2, 0, DEFAULT_EXPORT_SUFFIX).unwrap();
        assert_eq!(out.file_name().unwrap(), OsStr::new("report_打码版_2.jpg"));
        assert_eq!(fs::read(&src).unwrap(), sentinel);

        // Reusable ext_override for #8 PDF export
        let pdf_src = dir.path().join("contract.pdf");
        fs::write(&pdf_src, b"%PDF-1.4").unwrap();
        let pdf_out =
            write_collision_safe_with(&pdf_src, DEFAULT_EXPORT_SUFFIX, Some("pdf"), |f| {
                f.write_all(b"%PDF-1.7-redacted").map_err(ExportError::Io)
            })
            .unwrap();
        assert_eq!(
            pdf_out.file_name().unwrap(),
            OsStr::new("contract_打码版.pdf")
        );
        assert_eq!(fs::read(&pdf_out).unwrap(), b"%PDF-1.7-redacted");
    }
}
