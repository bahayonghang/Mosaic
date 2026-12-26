//! Regenerate Windows assets: cargo run -p mosaic-core --example pixel_mark
use std::{fs::File, path::Path};

use image::{
    ExtendedColorType, ImageResult, Rgba, RgbaImage,
    codecs::ico::{IcoEncoder, IcoFrame},
};
use mosaic_core::theme::{PIXEL_MARK_TILES, RgbaColor, ThemeTokens};

fn render(size: u32) -> RgbaImage {
    let light = ThemeTokens::light();
    let dark = ThemeTokens::dark();
    let mut image = RgbaImage::new(size, size);
    // Snap each tile independently. Downsampling the full mark smears the 1px gutters.
    let gap = ((size + 8) / 16).max(1);
    let edge = |i: usize| (size * i as u32 + 2) / 4 + gap / 2;
    for (row, tiles) in PIXEL_MARK_TILES.iter().enumerate() {
        for (col, tile) in tiles.iter().enumerate() {
            // A static shell icon needs opaque midtones legible on *both* taskbar polarities.
            let color = match tile {
                Some(alpha) => RgbaColor {
                    a: 0.47 + 0.24 * alpha,
                    ..light.ink
                }
                .over(dark.ink),
                None => RgbaColor {
                    a: 0.67,
                    ..light.accent
                }
                .over(dark.accent),
            };
            let (left, right) = (edge(col), edge(col + 1) - gap);
            let (top, bottom) = (edge(row), edge(row + 1) - gap);
            let radius = size as f32 / 32.0;
            for y in top..bottom {
                for x in left..right {
                    let dx = (radius - x.abs_diff(left).min(right - 1 - x) as f32 - 0.5).max(0.0);
                    let dy = (radius - y.abs_diff(top).min(bottom - 1 - y) as f32 - 0.5).max(0.0);
                    let coverage = (radius + 0.5 - dx.hypot(dy)).clamp(0.0, 1.0);
                    let pixel = Rgba([color.r, color.g, color.b, (255.0 * coverage).round() as u8]);
                    image.put_pixel(x, y, pixel);
                }
            }
        }
    }
    image
}

fn main() -> ImageResult<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons");
    let frames = [16, 20, 24, 32, 40, 48, 64, 256]
        .into_iter()
        .map(|size| IcoFrame::as_png(&render(size), size, size, ExtendedColorType::Rgba8))
        .collect::<ImageResult<Vec<_>>>()?;
    IcoEncoder::new(File::create(dir.join("icon.ico"))?).encode_images(&frames)?;
    for (name, size) in [
        ("icon", 512),
        ("32x32", 32),
        ("64x64", 64),
        ("128x128", 128),
        ("128x128@2x", 256),
        ("StoreLogo", 50),
    ] {
        render(size).save(dir.join(format!("{name}.png")))?;
    }
    for size in [30, 44, 71, 89, 107, 142, 150, 284, 310] {
        render(size).save(dir.join(format!("Square{size}x{size}Logo.png")))?;
    }
    Ok(())
}
