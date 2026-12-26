//! Shared value types for Mosaic redaction operations, tools, sizes, and dirty regions (`#5`, `#6`).
//!
//! All **Mosaic Operations** are stored in unrotated source raster pixel coordinates (`#1` / `#6`).

use serde::{Deserialize, Serialize};

/// Authoritative decoded-image pixel area cap (`16384 × 16384 = 268,435,456` pixels).
pub const MAX_DECODED_IMAGE_PIXELS: u64 = 268_435_456;

/// Exact user-facing Simplified Chinese error for oversized decoded images (`#5` AC1).
pub const OVERSIZED_IMAGE_ERROR_ZH: &str = "图片尺寸过大（上限约 2.68 亿像素）";

/// Mosaic block size slider bounds (`#5` AC4).
pub const BLOCK_SIZE_MIN: u32 = 4;
pub const BLOCK_SIZE_MAX: u32 = 96;

/// Brush radius slider bounds (`#5` AC4).
pub const BRUSH_RADIUS_MIN: u32 = 4;
pub const BRUSH_RADIUS_MAX: u32 = 400;

/// Minimum Rect drag extent in image or viewport pixels; smaller clicks are ignored (`#5` AC3).
pub const RECT_MIN_CLICK_PX: f32 = 3.0;

/// Viewport zoom bounds (`5%..=800%`, `#5` AC2).
pub const ZOOM_MIN: f32 = 0.05;
pub const ZOOM_MAX: f32 = 8.0;

/// Active interactive redaction tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MosaicTool {
    #[default]
    Rect,
    Brush,
    Hand,
}

/// Per-document mosaic block size and brush radius settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MosaicSizes {
    pub block_size: u32,
    pub brush_radius: u32,
}

impl MosaicSizes {
    pub fn clamped(block_size: u32, brush_radius: u32) -> Self {
        Self {
            block_size: block_size.clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX),
            brush_radius: brush_radius.clamp(BRUSH_RADIUS_MIN, BRUSH_RADIUS_MAX),
        }
    }
}

/// Computes dimension-proportional default `block_size` (`4..=96`) and `brush_radius`
/// (`4..=400`) for a document from its page pixel dimensions (`#5` AC4).
pub fn default_mosaic_sizes(width: u32, height: u32) -> MosaicSizes {
    let long_edge = width.max(height).max(1) as f32;
    let block_size = ((long_edge / 100.0).round() as u32).clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX);
    let brush_radius =
        ((long_edge / 50.0).round() as u32).clamp(BRUSH_RADIUS_MIN, BRUSH_RADIUS_MAX);
    MosaicSizes {
        block_size,
        brush_radius,
    }
}

/// Adjusts brush radius by `10%` (minimum `1px` step) clamped to `4..=400` (`[` / `]`, `#5` AC3).
pub fn step_brush_radius(current: u32, increase: bool) -> u32 {
    let clamped = current.clamp(BRUSH_RADIUS_MIN, BRUSH_RADIUS_MAX);
    let delta = ((clamped as f32) * 0.10).round().max(1.0) as u32;
    if increase {
        clamped.saturating_add(delta).min(BRUSH_RADIUS_MAX)
    } else {
        clamped.saturating_sub(delta).max(BRUSH_RADIUS_MIN)
    }
}

/// A point in unrotated source raster pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SourcePoint {
    pub x: f32,
    pub y: f32,
}

impl SourcePoint {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// An axis-aligned integer rectangle in unrotated source raster pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl DirtyRect {
    pub const fn new(x: u32, y: u32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub const fn right(&self) -> u32 {
        self.x.saturating_add(self.width)
    }

    pub const fn bottom(&self) -> u32 {
        self.y.saturating_add(self.height)
    }

    /// Snaps a floating-point region outward to the `(0, 0)`-anchored `block_size` grid and
    /// clamps strictly to `[0, img_width) × [0, img_height)`.
    pub fn snap_to_block_grid(
        min_x: f32,
        min_y: f32,
        max_x: f32,
        max_y: f32,
        block_size: u32,
        img_width: u32,
        img_height: u32,
    ) -> Option<Self> {
        if img_width == 0 || img_height == 0 {
            return None;
        }
        let bs = block_size.clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX);
        let x0_f = min_x.min(max_x).clamp(0.0, img_width as f32);
        let y0_f = min_y.min(max_y).clamp(0.0, img_height as f32);
        let x1_f = min_x.max(max_x).clamp(0.0, img_width as f32);
        let y1_f = min_y.max(max_y).clamp(0.0, img_height as f32);
        if x1_f <= x0_f || y1_f <= y0_f {
            return None;
        }
        let raw_x0 = x0_f.floor() as u32;
        let raw_y0 = y0_f.floor() as u32;
        let raw_x1 = (x1_f.ceil() as u32).min(img_width);
        let raw_y1 = (y1_f.ceil() as u32).min(img_height);
        if raw_x1 <= raw_x0 || raw_y1 <= raw_y0 {
            return None;
        }

        let aligned_x0 = (raw_x0 / bs) * bs;
        let aligned_y0 = (raw_y0 / bs) * bs;
        let aligned_x1 = raw_x1.div_ceil(bs).saturating_mul(bs).min(img_width);
        let aligned_y1 = raw_y1.div_ceil(bs).saturating_mul(bs).min(img_height);

        let width = aligned_x1.saturating_sub(aligned_x0);
        let height = aligned_y1.saturating_sub(aligned_y0);
        if width == 0 || height == 0 {
            None
        } else {
            Some(Self {
                x: aligned_x0,
                y: aligned_y0,
                width,
                height,
            })
        }
    }

    /// Returns the union bounding box of two non-empty dirty rectangles.
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Self {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        }
    }

    pub fn intersects(&self, other: &Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }
}

/// Deterministic **Mosaic Operation** stored in unrotated source raster coordinates (`GLOSSARY.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MosaicOp {
    Rect {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        block_size: u32,
    },
    Stroke {
        points: Vec<SourcePoint>,
        radius: f32,
        block_size: u32,
    },
}

impl MosaicOp {
    pub fn block_size(&self) -> u32 {
        match self {
            Self::Rect { block_size, .. } | Self::Stroke { block_size, .. } => {
                (*block_size).clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX)
            }
        }
    }

    /// Computes the `(0, 0)`-anchored block-grid-aligned **Dirty Region** for this operation.
    pub fn dirty_rect(&self, img_width: u32, img_height: u32) -> Option<DirtyRect> {
        match self {
            Self::Rect {
                x,
                y,
                width,
                height,
                block_size,
            } => {
                if *width <= 0.0 || *height <= 0.0 {
                    return None;
                }
                DirtyRect::snap_to_block_grid(
                    *x,
                    *y,
                    *x + *width,
                    *y + *height,
                    *block_size,
                    img_width,
                    img_height,
                )
            }
            Self::Stroke {
                points,
                radius,
                block_size,
            } => {
                if points.is_empty() || *radius <= 0.0 {
                    return None;
                }
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for p in points {
                    min_x = min_x.min(p.x - *radius);
                    min_y = min_y.min(p.y - *radius);
                    max_x = max_x.max(p.x + *radius);
                    max_y = max_y.max(p.y + *radius);
                }
                DirtyRect::snap_to_block_grid(
                    min_x,
                    min_y,
                    max_x,
                    max_y,
                    *block_size,
                    img_width,
                    img_height,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, BRUSH_RADIUS_MAX, BRUSH_RADIUS_MIN, DirtyRect, MosaicOp,
        SourcePoint, default_mosaic_sizes, step_brush_radius,
    };

    #[test]
    fn default_mosaic_sizes_scale_proportionally_and_clamp() {
        let tiny = default_mosaic_sizes(100, 100);
        assert_eq!(tiny.block_size, BLOCK_SIZE_MIN);
        assert_eq!(tiny.brush_radius, BRUSH_RADIUS_MIN);

        let photo = default_mosaic_sizes(4000, 3000);
        assert_eq!(photo.block_size, 40);
        assert_eq!(photo.brush_radius, 80);

        let huge = default_mosaic_sizes(30000, 10000);
        assert_eq!(huge.block_size, BLOCK_SIZE_MAX);
        assert_eq!(huge.brush_radius, BRUSH_RADIUS_MAX);
    }

    #[test]
    fn step_brush_radius_adjusts_by_ten_percent_with_clamping() {
        assert_eq!(step_brush_radius(100, true), 110);
        assert_eq!(step_brush_radius(100, false), 90);
        assert_eq!(step_brush_radius(4, false), BRUSH_RADIUS_MIN);
        assert_eq!(step_brush_radius(400, true), BRUSH_RADIUS_MAX);
        assert_eq!(step_brush_radius(5, true), 6);
    }

    #[test]
    fn dirty_rect_snaps_outward_to_block_grid_and_clamps_to_bounds() {
        let rect = DirtyRect::snap_to_block_grid(13.0, 17.0, 45.0, 50.0, 16, 100, 100)
            .expect("valid dirty rect");
        assert_eq!(rect, DirtyRect::new(0, 16, 48, 48));

        let op = MosaicOp::Stroke {
            points: vec![SourcePoint::new(95.0, 95.0)],
            radius: 20.0,
            block_size: 16,
        };
        let snapped = op.dirty_rect(100, 100).expect("clamped stroke dirty rect");
        assert_eq!(snapped, DirtyRect::new(64, 64, 36, 36));
    }
}
