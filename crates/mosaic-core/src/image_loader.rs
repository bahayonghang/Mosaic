//! Authoritative pixel-cap and EXIF-aware image loader (`#5` AC1).

use std::fmt;
use std::io::{BufRead, Cursor, Seek};
use std::path::Path;
use std::sync::Arc;

use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageError, ImageReader, Limits};

use crate::mosaic_types::{MAX_DECODED_IMAGE_PIXELS, OVERSIZED_IMAGE_ERROR_ZH};

/// Immutable decoded RGBA source image (`1.0×` working memory baseline).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl SourceImage {
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, ImageLoadError> {
        let pixels = validate_decoded_dimensions(width, height)?;
        let expected =
            usize::try_from(pixels.saturating_mul(4)).map_err(|_| ImageLoadError::Oversized {
                width,
                height,
                pixels,
            })?;
        if rgba.len() != expected {
            return Err(ImageLoadError::InvalidBufferLength {
                expected,
                actual: rgba.len(),
            });
        }
        Ok(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn pixel_count(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    pub fn byte_len(&self) -> usize {
        self.rgba.len()
    }
}

/// Errors produced while validating or decoding raster images.
#[derive(Debug)]
pub enum ImageLoadError {
    /// Image area exceeds [`crate::mosaic_types::MAX_DECODED_IMAGE_PIXELS`].
    Oversized {
        width: u32,
        height: u32,
        pixels: u64,
    },
    /// Image width or height is zero.
    ZeroDimensions { width: u32, height: u32 },
    /// RGBA byte buffer length does not match `width * height * 4`.
    InvalidBufferLength { expected: usize, actual: usize },
    /// Filesystem or stream I/O error.
    Io(std::io::Error),
    /// Image codec or format decoding error.
    Decode(image::ImageError),
}

impl fmt::Display for ImageLoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Oversized { .. } => f.write_str(OVERSIZED_IMAGE_ERROR_ZH),
            Self::ZeroDimensions { width, height } => {
                write!(f, "图片尺寸无效（{width}×{height}）")
            }
            Self::InvalidBufferLength { expected, actual } => {
                write!(
                    f,
                    "图片像素缓冲区长度无效（期望 {expected}，实际 {actual}）"
                )
            }
            Self::Io(err) => write!(f, "读取图片失败：{err}"),
            Self::Decode(err) => write!(f, "解码图片失败：{err}"),
        }
    }
}

impl std::error::Error for ImageLoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Decode(err) => Some(err),
            Self::Oversized { .. }
            | Self::ZeroDimensions { .. }
            | Self::InvalidBufferLength { .. } => None,
        }
    }
}

/// Validates decoded image dimensions against zero-area and the authoritative
/// `MAX_DECODED_IMAGE_PIXELS` cap before allocating full pixel buffers.
pub fn validate_decoded_dimensions(width: u32, height: u32) -> Result<u64, ImageLoadError> {
    if width == 0 || height == 0 {
        return Err(ImageLoadError::ZeroDimensions { width, height });
    }
    let pixels = u64::from(width) * u64::from(height);
    if pixels > MAX_DECODED_IMAGE_PIXELS {
        return Err(ImageLoadError::Oversized {
            width,
            height,
            pixels,
        });
    }
    Ok(pixels)
}

fn decode_from_reader<R: BufRead + Seek>(
    reader: ImageReader<R>,
) -> Result<Arc<SourceImage>, ImageLoadError> {
    let mut reader = reader.with_guessed_format().map_err(ImageLoadError::Io)?;
    // Bypass `image`'s default 512 MiB cap during header parsing so our authoritative
    // `validate_decoded_dimensions` check runs first and returns `OVERSIZED_IMAGE_ERROR_ZH`
    // cleanly without prematurely rejecting valid large images under 268,435,456 pixels.
    reader.no_limits();
    let mut decoder = reader.into_decoder().map_err(ImageLoadError::Decode)?;
    let (raw_w, raw_h) = decoder.dimensions();
    let pixels = validate_decoded_dimensions(raw_w, raw_h)?;

    // Bound decoder scratch allocations tightly to the validated pixel area before pixel decode.
    let mut limits = Limits::no_limits();
    limits.max_image_width = Some(raw_w);
    limits.max_image_height = Some(raw_h);
    limits.max_alloc = Some(pixels.saturating_mul(16).saturating_add(64 * 1024 * 1024));
    if let Err(err) = decoder.set_limits(limits)
        && !matches!(err, ImageError::Unsupported(_))
    {
        return Err(ImageLoadError::Decode(err));
    }

    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut dynamic = DynamicImage::from_decoder(decoder).map_err(ImageLoadError::Decode)?;
    dynamic.apply_orientation(orientation);

    let rgba_image = dynamic.into_rgba8();
    let (width, height) = rgba_image.dimensions();
    validate_decoded_dimensions(width, height)?;

    Ok(Arc::new(SourceImage {
        width,
        height,
        rgba: rgba_image.into_raw(),
    }))
}

/// Loads and decodes an image from disk, validating pixel area before decode allocation
/// and normalizing EXIF orientation into an immutable `Arc<SourceImage>`.
pub fn load_image_from_path(path: impl AsRef<Path>) -> Result<Arc<SourceImage>, ImageLoadError> {
    let reader = ImageReader::open(path.as_ref()).map_err(ImageLoadError::Io)?;
    decode_from_reader(reader)
}

/// Decodes an image from an in-memory byte slice, validating pixel area before decode
/// allocation and normalizing EXIF orientation into an immutable `Arc<SourceImage>`.
pub fn load_image_from_bytes(bytes: &[u8]) -> Result<Arc<SourceImage>, ImageLoadError> {
    let reader = ImageReader::new(Cursor::new(bytes));
    decode_from_reader(reader)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Cursor;

    use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};

    use crate::mosaic_types::{MAX_DECODED_IMAGE_PIXELS, OVERSIZED_IMAGE_ERROR_ZH};

    use super::{
        ImageLoadError, SourceImage, load_image_from_bytes, load_image_from_path,
        validate_decoded_dimensions,
    };

    fn encode_image(img: &DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, format)
            .expect("encode test raster image");
        buf.into_inner()
    }

    /// Builds a minimal valid 54-byte 24-bit BMP header declaring arbitrary `(width, height)`
    /// without allocating pixel payload, proving header-level pixel-cap rejection avoids OOM.
    fn synthetic_bmp_header(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; 54];
        bytes[0..2].copy_from_slice(b"BM");
        bytes[2..6].copy_from_slice(&58u32.to_le_bytes()); // file size
        bytes[10..14].copy_from_slice(&54u32.to_le_bytes()); // pixel data offset
        bytes[14..18].copy_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER size
        bytes[18..22].copy_from_slice(&(width as i32).to_le_bytes());
        bytes[22..26].copy_from_slice(&(height as i32).to_le_bytes());
        bytes[26..28].copy_from_slice(&1u16.to_le_bytes()); // planes
        bytes[28..30].copy_from_slice(&24u16.to_le_bytes()); // bpp
        bytes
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

    /// Builds a minimal valid PNG header with arbitrary IHDR `(width, height)` (< 80 bytes total).
    fn synthetic_png_header(width: u32, height: u32) -> Vec<u8> {
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.push(8); // bit depth
        ihdr.push(6); // RGBA
        ihdr.push(0); // compression
        ihdr.push(0); // filter
        ihdr.push(0); // interlace
        out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
        // Minimal 2-byte zlib header in IDAT so `png`'s `read_info` stops at the first IDAT
        // without decompressing image data.
        out.extend_from_slice(&png_chunk(b"IDAT", &[0x78, 0x01]));
        out.extend_from_slice(&png_chunk(b"IEND", &[]));
        out
    }

    /// Injects an EXIF APP1 segment with the given TIFF orientation tag right after JPEG SOI.
    fn inject_jpeg_exif_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        assert!(jpeg.len() >= 2 && jpeg[0] == 0xFF && jpeg[1] == 0xD8);
        let mut app1 = Vec::new();
        app1.extend_from_slice(&[0xFF, 0xE1]);
        // Length = 2 (len field) + 6 (Exif\0\0) + 8 (TIFF hdr) + 2 (count) + 12 (entry) + 4 (next IFD) = 34
        app1.extend_from_slice(&34u16.to_be_bytes());
        app1.extend_from_slice(b"Exif\0\0");
        // Little-endian TIFF header
        app1.extend_from_slice(b"II");
        app1.extend_from_slice(&42u16.to_le_bytes());
        app1.extend_from_slice(&8u32.to_le_bytes());
        // IFD0: 1 entry -> tag 0x0112 (Orientation), SHORT (3), count 1, value = orientation
        app1.extend_from_slice(&1u16.to_le_bytes());
        app1.extend_from_slice(&0x0112u16.to_le_bytes());
        app1.extend_from_slice(&3u16.to_le_bytes());
        app1.extend_from_slice(&1u32.to_le_bytes());
        app1.extend_from_slice(&orientation.to_le_bytes());
        app1.extend_from_slice(&0u16.to_le_bytes());
        // Next IFD offset = 0
        app1.extend_from_slice(&0u32.to_le_bytes());

        let mut out = Vec::with_capacity(jpeg.len() + app1.len());
        out.extend_from_slice(&jpeg[..2]);
        out.extend_from_slice(&app1);
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    #[test]
    fn dimension_validation_enforces_exact_pixel_cap_and_zero_bounds() {
        assert_eq!(
            validate_decoded_dimensions(16_384, 16_384).expect("exact cap passes"),
            MAX_DECODED_IMAGE_PIXELS
        );
        assert_eq!(
            validate_decoded_dimensions(268_435_456, 1).expect("exact 1D cap passes"),
            MAX_DECODED_IMAGE_PIXELS
        );

        for (w, h) in [
            (16_384, 16_385),
            (16_385, 16_384),
            (268_435_457, 1),
            (u32::MAX, u32::MAX),
        ] {
            let err = validate_decoded_dimensions(w, h).expect_err("oversized must fail");
            assert!(matches!(err, ImageLoadError::Oversized { .. }));
            assert_eq!(err.to_string(), OVERSIZED_IMAGE_ERROR_ZH);
        }

        for (w, h) in [(0, 0), (0, 100), (100, 0)] {
            let err = validate_decoded_dimensions(w, h).expect_err("zero dims must fail");
            assert!(matches!(err, ImageLoadError::ZeroDimensions { .. }));
        }
    }

    #[test]
    fn oversized_headers_reject_before_pixel_allocation_with_exact_zh_message() {
        let oversized_cases = [
            ("png-tall", synthetic_png_header(16_384, 16_385)),
            ("png-wide", synthetic_png_header(16_385, 16_384)),
            ("bmp-tall", synthetic_bmp_header(16_384, 16_385)),
            ("bmp-wide", synthetic_bmp_header(16_385, 16_384)),
        ];

        let dir = tempfile::tempdir().expect("tempdir");
        for (name, payload) in oversized_cases {
            let err = load_image_from_bytes(&payload)
                .expect_err(&format!("{name} bytes must reject oversized"));
            assert!(
                matches!(err, ImageLoadError::Oversized { .. }),
                "{name}: expected Oversized, got {err:?}"
            );
            assert_eq!(err.to_string(), OVERSIZED_IMAGE_ERROR_ZH);

            let file_path = dir.path().join(format!("{name}.bin"));
            fs::write(&file_path, &payload).expect("write oversized header");
            let path_err = load_image_from_path(&file_path)
                .expect_err(&format!("{name} path must reject oversized"));
            assert!(matches!(path_err, ImageLoadError::Oversized { .. }));
            assert_eq!(path_err.to_string(), OVERSIZED_IMAGE_ERROR_ZH);
        }
    }

    #[test]
    fn decodes_png_jpeg_bmp_and_webp_from_bytes_and_path() {
        let mut rgba = RgbaImage::new(12, 8);
        for (x, y, px) in rgba.enumerate_pixels_mut() {
            *px = Rgba([(x * 20) as u8, (y * 30) as u8, 128, 255]);
        }
        let dynamic = DynamicImage::ImageRgba8(rgba);
        let dir = tempfile::tempdir().expect("tempdir");

        for (ext, format) in [
            ("png", ImageFormat::Png),
            ("jpg", ImageFormat::Jpeg),
            ("bmp", ImageFormat::Bmp),
            ("webp", ImageFormat::WebP),
        ] {
            let encoded = encode_image(&dynamic, format);
            let from_bytes = load_image_from_bytes(&encoded)
                .unwrap_or_else(|e| panic!("decode {ext} from bytes failed: {e}"));
            assert_eq!(from_bytes.width, 12);
            assert_eq!(from_bytes.height, 8);
            assert_eq!(from_bytes.rgba.len(), 12 * 8 * 4);

            let path = dir.path().join(format!("sample.{ext}"));
            fs::write(&path, &encoded).expect("write sample image");
            let from_path = load_image_from_path(&path)
                .unwrap_or_else(|e| panic!("decode {ext} from path failed: {e}"));
            assert_eq!(*from_bytes, *from_path);
        }
    }

    #[test]
    fn synthetic_exif_orientation_6_swaps_dimensions_and_rotates_90_cw() {
        // 16×8 image where left half (x < 8) is solid bright red and right half is solid blue.
        let mut img = RgbaImage::new(16, 8);
        for (x, _y, px) in img.enumerate_pixels_mut() {
            *px = if x < 8 {
                Rgba([240, 20, 20, 255])
            } else {
                Rgba([20, 20, 240, 255])
            };
        }
        let raw_jpeg = encode_image(&DynamicImage::ImageRgba8(img), ImageFormat::Jpeg);
        let oriented_jpeg = inject_jpeg_exif_orientation(&raw_jpeg, 6);

        let loaded = load_image_from_bytes(&oriented_jpeg).expect("decode EXIF-6 JPEG");
        assert_eq!(
            (loaded.width, loaded.height),
            (8, 16),
            "EXIF Orientation 6 (90° CW) must swap 16×8 -> 8×16"
        );

        // After 90° CW rotation, the old left half (x < 8, red) moves to the NEW top half (y < 8),
        // and the old right half (x >= 8, blue) moves to the NEW bottom half (y >= 8).
        let top_idx = ((2 * loaded.width + 4) * 4) as usize;
        let bottom_idx = ((13 * loaded.width + 4) * 4) as usize;
        assert!(
            loaded.rgba[top_idx] > 180 && loaded.rgba[top_idx + 2] < 80,
            "top pixel should be red after 90° CW: {:?}",
            &loaded.rgba[top_idx..top_idx + 4]
        );
        assert!(
            loaded.rgba[bottom_idx + 2] > 180 && loaded.rgba[bottom_idx] < 80,
            "bottom pixel should be blue after 90° CW: {:?}",
            &loaded.rgba[bottom_idx..bottom_idx + 4]
        );
    }

    #[test]
    fn source_image_constructor_validates_buffer_length() {
        let ok = SourceImage::new(2, 2, vec![0; 16]).expect("valid 2x2 RGBA");
        assert_eq!(ok.pixel_count(), 4);
        assert_eq!(ok.byte_len(), 16);

        let bad = SourceImage::new(2, 2, vec![0; 12]).expect_err("wrong length must fail");
        assert!(matches!(
            bad,
            ImageLoadError::InvalidBufferLength {
                expected: 16,
                actual: 12
            }
        ));
    }

    #[test]
    fn missing_file_and_corrupt_bytes_return_expected_error_variants() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("does_not_exist.png");
        let io_err = load_image_from_path(&missing).expect_err("missing path must fail");
        assert!(matches!(io_err, ImageLoadError::Io(_)));

        let corrupt_err =
            load_image_from_bytes(b"not-a-valid-image-payload").expect_err("corrupt bytes fail");
        assert!(matches!(corrupt_err, ImageLoadError::Decode(_)));
    }
}
