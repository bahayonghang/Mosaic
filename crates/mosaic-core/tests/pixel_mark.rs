//! Check the actual app icon inputs, independent of their renderer and the PE linker.
use image::RgbaImage;
use mosaic_core::theme::{RgbaColor, ThemeTokens};

fn check_mark(image: RgbaImage, size: u32) {
    assert_eq!(image.dimensions(), (size, size));
    let pitch = size / 4;
    for row in 0..4 {
        for col in 0..4 {
            let x = col * pitch + pitch / 2;
            let y = row * pitch + pitch / 2;
            let [r, g, b, a] = image.get_pixel(x, y).0;
            assert_eq!(a, 255, "{size}px tile {row},{col} missing");
            let terracotta = r > g.saturating_add(60) && g > b.saturating_add(20);
            assert_eq!(terracotta, (1..=2).contains(&row) && (1..=2).contains(&col));
            for theme in [ThemeTokens::light(), ThemeTokens::dark()] {
                let tile = RgbaColor { r, g, b, a: 1.0 };
                assert!(
                    tile.contrast_ratio(theme.window_bg) >= 3.0,
                    "{size}px tile {row},{col}"
                );
            }
            if col > 0 {
                assert!((x - pitch..x).any(|i| image.get_pixel(i, y)[3] == 0));
            }
            if row > 0 {
                assert!((y - pitch..y).any(|i| image.get_pixel(x, i)[3] == 0));
            }
        }
    }
}

#[test]
fn windows_artwork_keeps_sixteen_distinct_tiles_on_light_and_dark_taskbars() {
    let ico = include_bytes!("../../../assets/icons/icon.ico");
    let mut sizes = vec![];
    for index in 0..u16::from_le_bytes([ico[4], ico[5]]) as usize {
        let entry = &ico[6 + 16 * index..];
        let size = if entry[0] == 0 { 256 } else { entry[0] as u32 };
        let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        let image = image::load_from_memory(&ico[start..start + len]).unwrap();
        check_mark(image.into_rgba8(), size);
        sizes.push(size);
    }
    sizes.sort_unstable();
    assert_eq!(sizes, [16, 20, 24, 32, 40, 48, 64, 256]);
    let png = include_bytes!("../../../assets/icons/icon.png");
    check_mark(image::load_from_memory(png).unwrap().into_rgba8(), 512);
}
