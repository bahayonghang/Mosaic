//! Mosaic's 4×4 `PixelMark` visual identity rendered in GPUI using single-source `ThemeTokens`.

use gpui_kit::{Div, ParentElement, Styled, div, px};
use mosaic_core::theme::{PIXEL_MARK_TILES, ThemeTokens};

use crate::theme_bridge::to_gpui_hsla;

/// Compact 16×16 `PixelMark` for the 32px custom title bar (`PixelMark.tsx` Keep-list fidelity).
pub fn pixel_mark_sm(tokens: &ThemeTokens) -> Div {
    let accent = to_gpui_hsla(tokens.accent);
    let ink = to_gpui_hsla(tokens.ink);

    let mut grid = div().flex().flex_col().gap(px(1.0));
    for row_tiles in PIXEL_MARK_TILES {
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
