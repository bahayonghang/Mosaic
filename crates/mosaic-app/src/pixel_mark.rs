//! Mosaic's 4×4 `PixelMark` visual identity rendered in GPUI using single-source `ThemeTokens`.

use gpui_kit::{Div, ParentElement, Styled, div, px};
use mosaic_core::theme::ThemeTokens;

use crate::theme_bridge::to_gpui_hsla;

/// Compact 16×16 `PixelMark` for the 32px custom title bar (`PixelMark.tsx` Keep-list fidelity).
pub fn pixel_mark_sm(tokens: &ThemeTokens) -> Div {
    const TILES: [[Option<f32>; 4]; 4] = [
        [Some(0.18), Some(0.32), Some(0.12), Some(0.26)],
        [Some(0.40), None, None, Some(0.20)],
        [Some(0.14), None, None, Some(0.36)],
        [Some(0.30), Some(0.10), Some(0.24), Some(0.16)],
    ];

    let accent = to_gpui_hsla(tokens.accent);
    let ink = to_gpui_hsla(tokens.ink);

    let mut grid = div().flex().flex_col().gap(px(1.0));
    for row_tiles in TILES {
        let mut row = div().flex().flex_row().gap(px(1.0));
        for tile in row_tiles {
            let color = match tile {
                None => accent,
                Some(alpha) => ink.opacity(alpha),
            };
            row = row.child(div().w(px(3.0)).h(px(3.0)).rounded(px(0.5)).bg(color));
        }
        grid = grid.child(row);
    }
    grid
}
