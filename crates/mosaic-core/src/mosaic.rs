//! Deterministic dirty-region parallel CPU mosaic engine (`#5` AC1, `#6` AC1).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::image_loader::SourceImage;
use crate::mosaic_types::{BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, DirtyRect, MosaicOp, SourcePoint};

/// Monotonic generation counter used to cancel superseded background mosaic renders (`#5` AC1).
#[derive(Debug, Clone, Default)]
pub struct RenderGeneration {
    current: Arc<AtomicU64>,
}

impl RenderGeneration {
    pub fn new() -> Self {
        Self {
            current: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn current(&self) -> u64 {
        self.current.load(Ordering::Acquire)
    }

    pub fn next_token(&self) -> RenderCancelToken {
        let expected = self.current.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        RenderCancelToken {
            expected,
            current: Arc::clone(&self.current),
        }
    }

    pub fn cancel_all(&self) -> u64 {
        self.current.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }
}

/// Cooperative cancellation token checked per block-row during parallel mosaic compositing.
#[derive(Debug, Clone)]
pub struct RenderCancelToken {
    expected: u64,
    current: Arc<AtomicU64>,
}

impl RenderCancelToken {
    pub fn new(expected: u64, current: Arc<AtomicU64>) -> Self {
        Self { expected, current }
    }

    pub fn generation(&self) -> u64 {
        self.expected
    }

    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.current.load(Ordering::Acquire) != self.expected
    }
}

#[inline]
fn is_cancelled(cancel: Option<&RenderCancelToken>) -> bool {
    cancel.is_some_and(RenderCancelToken::is_cancelled)
}

fn expected_rgba_len(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

fn rect_pixel_bounds(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    img_width: u32,
    img_height: u32,
) -> Option<(u32, u32, u32, u32)> {
    if !(x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite())
        || width <= 0.0
        || height <= 0.0
        || img_width == 0
        || img_height == 0
    {
        return None;
    }
    let x0 = x.clamp(0.0, img_width as f32).floor() as u32;
    let y0 = y.clamp(0.0, img_height as f32).floor() as u32;
    let x1 = ((x + width).clamp(0.0, img_width as f32).ceil() as u32).min(img_width);
    let y1 = ((y + height).clamp(0.0, img_height as f32).ceil() as u32).min(img_height);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

#[derive(Debug, Clone, Copy)]
struct CapsuleSegment {
    ax: f64,
    ay: f64,
    dx: f64,
    dy: f64,
    inv_len_sq: f64,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl CapsuleSegment {
    fn new(from: SourcePoint, to: SourcePoint, radius: f64) -> Option<Self> {
        if !(from.x.is_finite() && from.y.is_finite() && to.x.is_finite() && to.y.is_finite()) {
            return None;
        }
        let ax = f64::from(from.x);
        let ay = f64::from(from.y);
        let bx = f64::from(to.x);
        let by = f64::from(to.y);
        let dx = bx - ax;
        let dy = by - ay;
        let len_sq = dx * dx + dy * dy;
        let inv_len_sq = if len_sq > 0.0 { 1.0 / len_sq } else { 0.0 };
        Some(Self {
            ax,
            ay,
            dx,
            dy,
            inv_len_sq,
            min_x: ax.min(bx) - radius,
            min_y: ay.min(by) - radius,
            max_x: ax.max(bx) + radius,
            max_y: ay.max(by) + radius,
        })
    }

    #[inline]
    fn dist_sq_to(&self, px: f64, py: f64) -> f64 {
        let vx = px - self.ax;
        let vy = py - self.ay;
        let t = ((vx * self.dx + vy * self.dy) * self.inv_len_sq).clamp(0.0, 1.0);
        let cx = self.ax + t * self.dx;
        let cy = self.ay + t * self.dy;
        let ex = px - cx;
        let ey = py - cy;
        ex * ex + ey * ey
    }

    #[inline]
    fn overlaps_y(&self, y0: u32, y1: u32) -> bool {
        self.max_y >= f64::from(y0) && self.min_y <= f64::from(y1)
    }

    #[inline]
    fn overlaps_x(&self, x0: u32, x1: u32) -> bool {
        self.max_x >= f64::from(x0) && self.min_x <= f64::from(x1)
    }

    /// Because a capsule is convex, if all four extreme pixel centers of `[x0, x1) × [y0, y1)`
    /// lie strictly within `strict_r_sq`, every pixel in the rectangle is covered.
    #[inline]
    fn fully_covers_rect(&self, x0: u32, y0: u32, x1: u32, y1: u32, strict_r_sq: f64) -> bool {
        let lx = f64::from(x0) + 0.5;
        let rx = f64::from(x1 - 1) + 0.5;
        let ty = f64::from(y0) + 0.5;
        let by = f64::from(y1 - 1) + 0.5;
        self.dist_sq_to(lx, ty) < strict_r_sq
            && self.dist_sq_to(rx, ty) < strict_r_sq
            && self.dist_sq_to(lx, by) < strict_r_sq
            && self.dist_sq_to(rx, by) < strict_r_sq
    }
}

fn build_stroke_segments(points: &[SourcePoint], radius: f64) -> Vec<CapsuleSegment> {
    match points {
        [] => Vec::new(),
        [only] => CapsuleSegment::new(*only, *only, radius)
            .into_iter()
            .collect(),
        many => many
            .windows(2)
            .filter_map(|pair| CapsuleSegment::new(pair[0], pair[1], radius))
            .collect(),
    }
}

/// Computes the deterministic `(0, 0)`-anchored block mean RGBA for cell
/// `[bx, min(bx + block_size, width)) × [by, min(by + block_size, height))`
/// strictly from the immutable `source` RGBA buffer.
fn compute_block_mean(source: &SourceImage, bx: u32, by: u32, block_size: u32) -> [u8; 4] {
    let bx_end = bx.saturating_add(block_size).min(source.width);
    let by_end = by.saturating_add(block_size).min(source.height);
    if bx >= bx_end || by >= by_end {
        return [0, 0, 0, 0];
    }

    let row_stride = (source.width as usize) * 4;
    let x0_byte = (bx as usize) * 4;
    let x1_byte = (bx_end as usize) * 4;

    let mut sum_r = 0u32;
    let mut sum_g = 0u32;
    let mut sum_b = 0u32;
    let mut sum_a = 0u32;

    for y in by..by_end {
        let base = (y as usize) * row_stride;
        let (row_pixels, _) = source.rgba[base + x0_byte..base + x1_byte].as_chunks::<4>();
        for &[r, g, b, a] in row_pixels {
            sum_r += u32::from(r);
            sum_g += u32::from(g);
            sum_b += u32::from(b);
            sum_a += u32::from(a);
        }
    }

    let count = (bx_end - bx) * (by_end - by);
    let half = count / 2;
    [
        ((sum_r + half) / count) as u8,
        ((sum_g + half) / count) as u8,
        ((sum_b + half) / count) as u8,
        ((sum_a + half) / count) as u8,
    ]
}

fn split_block_row_bands(
    composite_rgba: &mut [u8],
    stride: usize,
    y0: u32,
    y1: u32,
    bs: u32,
) -> Vec<(u32, u32, u32, &mut [u8])> {
    let first_block_row = y0 / bs;
    let last_block_row = (y1 - 1) / bs;
    let mut bands = Vec::with_capacity((last_block_row - first_block_row + 1) as usize);
    let mut rest = &mut composite_rgba[(y0 as usize) * stride..(y1 as usize) * stride];
    let mut cur_y = y0;
    for block_row in first_block_row..=last_block_row {
        let by = block_row * bs;
        let write_y0 = cur_y;
        let write_y1 = by.saturating_add(bs).min(y1);
        let rows = (write_y1 - write_y0) as usize;
        let (band, tail) = rest.split_at_mut(rows * stride);
        bands.push((by, write_y0, write_y1, band));
        rest = tail;
        cur_y = write_y1;
    }
    bands
}

/// Authoritative reference implementation of deterministic `(0, 0)`-anchored block-mean redaction.
///
/// Always computes block means strictly from the immutable `source` RGBA pixels and applies
/// operations in order across the entire image without dirty-region or AABB optimizations.
pub fn render_full_reference(source: &SourceImage, ops: &[MosaicOp]) -> Vec<u8> {
    let mut out = source.rgba.clone();
    let Some(expected) = expected_rgba_len(source.width, source.height) else {
        return out;
    };
    if source.width == 0 || source.height == 0 || out.len() != expected {
        return out;
    }

    let stride = (source.width as usize) * 4;
    for op in ops {
        let bs = op.block_size();
        match op {
            MosaicOp::Rect {
                x,
                y,
                width,
                height,
                ..
            } => {
                let Some((rx0, ry0, rx1, ry1)) =
                    rect_pixel_bounds(*x, *y, *width, *height, source.width, source.height)
                else {
                    continue;
                };
                let mut by = 0u32;
                while by < source.height {
                    let by_end = by.saturating_add(bs).min(source.height);
                    let mut bx = 0u32;
                    while bx < source.width {
                        let bx_end = bx.saturating_add(bs).min(source.width);
                        let wx0 = bx.max(rx0);
                        let wx1 = bx_end.min(rx1);
                        let wy0 = by.max(ry0);
                        let wy1 = by_end.min(ry1);
                        if wx0 < wx1 && wy0 < wy1 {
                            let mean = compute_block_mean(source, bx, by, bs);
                            for py in wy0..wy1 {
                                let base = (py as usize) * stride;
                                for px in wx0..wx1 {
                                    let idx = base + (px as usize) * 4;
                                    out[idx..idx + 4].copy_from_slice(&mean);
                                }
                            }
                        }
                        bx = bx.saturating_add(bs);
                    }
                    by = by.saturating_add(bs);
                }
            }
            MosaicOp::Stroke { points, radius, .. } => {
                if !radius.is_finite() || *radius <= 0.0 || points.is_empty() {
                    continue;
                }
                let r = f64::from(*radius);
                let r_sq = r * r;
                let segments = build_stroke_segments(points, r);
                if segments.is_empty() {
                    continue;
                }

                let mut by = 0u32;
                while by < source.height {
                    let by_end = by.saturating_add(bs).min(source.height);
                    let mut bx = 0u32;
                    while bx < source.width {
                        let bx_end = bx.saturating_add(bs).min(source.width);
                        let mut mean_cache: Option<[u8; 4]> = None;
                        for py in by..by_end {
                            let cy = f64::from(py) + 0.5;
                            let base = (py as usize) * stride;
                            for px in bx..bx_end {
                                let cx = f64::from(px) + 0.5;
                                if segments.iter().any(|seg| seg.dist_sq_to(cx, cy) <= r_sq) {
                                    let mean = *mean_cache.get_or_insert_with(|| {
                                        compute_block_mean(source, bx, by, bs)
                                    });
                                    let idx = base + (px as usize) * 4;
                                    out[idx..idx + 4].copy_from_slice(&mean);
                                }
                            }
                        }
                        bx = bx.saturating_add(bs);
                    }
                    by = by.saturating_add(bs);
                }
            }
        }
    }

    out
}

/// Converts a full RGBA byte buffer to GPUI-compatible BGRA byte order (`R <-> B`).
pub fn rgba_to_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    let pixel_bytes = (rgba.len() / 4) * 4;
    if pixel_bytes >= 262_144 {
        out[..pixel_bytes]
            .par_chunks_exact_mut(4)
            .zip(rgba[..pixel_bytes].par_chunks_exact(4))
            .for_each(|(dst, src)| {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            });
    } else {
        let (dst_px, _) = out[..pixel_bytes].as_chunks_mut::<4>();
        let (src_px, _) = rgba[..pixel_bytes].as_chunks::<4>();
        for (dst, src) in dst_px.iter_mut().zip(src_px.iter()) {
            *dst = [src[2], src[1], src[0], src[3]];
        }
    }
    if pixel_bytes < rgba.len() {
        out[pixel_bytes..].copy_from_slice(&rgba[pixel_bytes..]);
    }
    out
}

/// Copies and swaps only pixels inside `dirty` from a full-image `source_rgba` buffer into a
/// matching full-image `dest_bgra` buffer.
pub fn copy_dirty_to_bgra(
    source_rgba: &[u8],
    img_width: u32,
    dirty: DirtyRect,
    dest_bgra: &mut [u8],
) {
    if img_width == 0 || dirty.is_empty() {
        return;
    }
    let Some(row_bytes) = (img_width as usize).checked_mul(4) else {
        return;
    };
    let max_rows = source_rgba.len().min(dest_bgra.len()) / row_bytes;
    if max_rows == 0 {
        return;
    }

    let x0 = dirty.x.min(img_width) as usize;
    let x1 = dirty.right().min(img_width) as usize;
    let y0 = (dirty.y as usize).min(max_rows);
    let y1 = (dirty.bottom() as usize).min(max_rows);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let x0_byte = x0 * 4;
    let x1_byte = x1 * 4;
    let dirty_pixels = (x1 - x0) * (y1 - y0);
    let swap_row = |dst_row: &mut [u8], src_row: &[u8]| {
        let (dst_px, _) = dst_row[x0_byte..x1_byte].as_chunks_mut::<4>();
        let (src_px, _) = src_row[x0_byte..x1_byte].as_chunks::<4>();
        for (dst, src) in dst_px.iter_mut().zip(src_px.iter()) {
            *dst = [src[2], src[1], src[0], src[3]];
        }
    };

    if dirty_pixels >= 65_536 {
        dest_bgra[y0 * row_bytes..y1 * row_bytes]
            .par_chunks_exact_mut(row_bytes)
            .zip(source_rgba[y0 * row_bytes..y1 * row_bytes].par_chunks_exact(row_bytes))
            .for_each(|(dst_row, src_row)| swap_row(dst_row, src_row));
    } else {
        for y in y0..y1 {
            let start = y * row_bytes;
            let end = start + row_bytes;
            swap_row(&mut dest_bgra[start..end], &source_rgba[start..end]);
        }
    }
}

/// Working redaction surface holding one immutable `Arc<SourceImage>` (`1.0×`) and one mutable
/// `composite_rgba` buffer (`1.0×`), totaling `2.0× <= 2.5×` working memory budget.
#[derive(Debug, Clone)]
pub struct MosaicSurfaceBuffer {
    source: Arc<SourceImage>,
    composite_rgba: Vec<u8>,
}

impl MosaicSurfaceBuffer {
    pub fn new(source: Arc<SourceImage>) -> Self {
        let composite_rgba = source.rgba.clone();
        Self {
            source,
            composite_rgba,
        }
    }

    fn has_valid_backing(&self) -> bool {
        self.source.width > 0
            && self.source.height > 0
            && expected_rgba_len(self.source.width, self.source.height).is_some_and(|len| {
                self.source.rgba.len() == len && self.composite_rgba.len() == len
            })
    }

    pub fn source(&self) -> &Arc<SourceImage> {
        &self.source
    }

    pub fn width(&self) -> u32 {
        self.source.width
    }

    pub fn height(&self) -> u32 {
        self.source.height
    }

    pub fn composite_rgba(&self) -> &[u8] {
        &self.composite_rgba
    }

    /// Total allocated RGBA working memory (`source.rgba.len() + composite_rgba.len()`).
    pub fn allocated_working_bytes(&self) -> usize {
        self.source.rgba.len() + self.composite_rgba.len()
    }

    /// Restores the entire composite buffer to the immutable source image.
    pub fn reset_to_source(&mut self) {
        self.composite_rgba.copy_from_slice(&self.source.rgba);
    }

    /// Incrementally applies a single **Mosaic Operation** strictly inside `op.dirty_rect()`.
    ///
    /// Returns `Some(dirty)` on completion, or `None` if `op` has an empty dirty region or was
    /// cancelled via `cancel`.
    pub fn apply_op(
        &mut self,
        op: &MosaicOp,
        cancel: Option<&RenderCancelToken>,
    ) -> Option<DirtyRect> {
        if is_cancelled(cancel) || !self.has_valid_backing() {
            return None;
        }
        let dirty = op.dirty_rect(self.width(), self.height())?;
        let completed =
            self.apply_op_clipped(op, dirty.x, dirty.y, dirty.right(), dirty.bottom(), cancel);
        if completed { Some(dirty) } else { None }
    }

    /// Incrementally composites one brush capsule segment `(from -> to)` during mouse drag
    /// without replaying the full page on mouse release.
    pub fn apply_brush_segment(
        &mut self,
        from: SourcePoint,
        to: SourcePoint,
        radius: f32,
        block_size: u32,
        cancel: Option<&RenderCancelToken>,
    ) -> Option<DirtyRect> {
        if is_cancelled(cancel)
            || !self.has_valid_backing()
            || !radius.is_finite()
            || radius <= 0.0
            || !(from.x.is_finite() && from.y.is_finite() && to.x.is_finite() && to.y.is_finite())
        {
            return None;
        }
        let bs = block_size.clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX);
        let dirty = DirtyRect::snap_to_block_grid(
            from.x.min(to.x) - radius,
            from.y.min(to.y) - radius,
            from.x.max(to.x) + radius,
            from.y.max(to.y) + radius,
            bs,
            self.width(),
            self.height(),
        )?;
        let r = f64::from(radius);
        let segment = CapsuleSegment::new(from, to, r)?;
        let completed = self.apply_segments_clipped(
            &[segment],
            r,
            dirty.x,
            dirty.y,
            dirty.right(),
            dirty.bottom(),
            bs,
            cancel,
        );
        if completed { Some(dirty) } else { None }
    }

    /// Restores `source` strictly inside `dirty` and replays only `active_ops` intersecting
    /// `dirty` clipped to `dirty`. Returns `false` if cancelled before completion.
    pub fn recompute_dirty_rect(
        &mut self,
        dirty: DirtyRect,
        active_ops: &[MosaicOp],
        cancel: Option<&RenderCancelToken>,
    ) -> bool {
        if is_cancelled(cancel) {
            return false;
        }
        if !self.has_valid_backing() || dirty.is_empty() {
            return true;
        }

        let img_w = self.width();
        let img_h = self.height();
        let cx0 = dirty.x.min(img_w);
        let cy0 = dirty.y.min(img_h);
        let cx1 = dirty.right().min(img_w);
        let cy1 = dirty.bottom().min(img_h);
        if cx0 >= cx1 || cy0 >= cy1 {
            return true;
        }

        let stride = (img_w as usize) * 4;
        let x0_byte = (cx0 as usize) * 4;
        let x1_byte = (cx1 as usize) * 4;
        for (idx, y) in (cy0..cy1).enumerate() {
            if idx % 16 == 0 && is_cancelled(cancel) {
                return false;
            }
            let base = (y as usize) * stride;
            self.composite_rgba[base + x0_byte..base + x1_byte]
                .copy_from_slice(&self.source.rgba[base + x0_byte..base + x1_byte]);
        }

        for op in active_ops {
            if is_cancelled(cancel) {
                return false;
            }
            let Some(op_dirty) = op.dirty_rect(img_w, img_h) else {
                continue;
            };
            let ix0 = op_dirty.x.max(cx0);
            let iy0 = op_dirty.y.max(cy0);
            let ix1 = op_dirty.right().min(cx1);
            let iy1 = op_dirty.bottom().min(cy1);
            if ix0 >= ix1 || iy0 >= iy1 {
                continue;
            }
            if !self.apply_op_clipped(op, ix0, iy0, ix1, iy1, cancel) {
                return false;
            }
        }

        true
    }

    /// Recomputes the full image from `active_ops`. Returns `false` if cancelled.
    pub fn recompute_full(
        &mut self,
        active_ops: &[MosaicOp],
        cancel: Option<&RenderCancelToken>,
    ) -> bool {
        self.recompute_dirty_rect(
            DirtyRect::new(0, 0, self.width(), self.height()),
            active_ops,
            cancel,
        )
    }

    fn apply_op_clipped(
        &mut self,
        op: &MosaicOp,
        clip_x0: u32,
        clip_y0: u32,
        clip_x1: u32,
        clip_y1: u32,
        cancel: Option<&RenderCancelToken>,
    ) -> bool {
        let bs = op.block_size();
        match op {
            MosaicOp::Rect {
                x,
                y,
                width,
                height,
                ..
            } => {
                let Some((rx0, ry0, rx1, ry1)) =
                    rect_pixel_bounds(*x, *y, *width, *height, self.width(), self.height())
                else {
                    return !is_cancelled(cancel);
                };
                let fx0 = rx0.max(clip_x0);
                let fy0 = ry0.max(clip_y0);
                let fx1 = rx1.min(clip_x1);
                let fy1 = ry1.min(clip_y1);
                self.apply_rect_clipped(fx0, fy0, fx1, fy1, bs, cancel)
            }
            MosaicOp::Stroke { points, radius, .. } => {
                if !radius.is_finite() || *radius <= 0.0 || points.is_empty() {
                    return !is_cancelled(cancel);
                }
                let r = f64::from(*radius);
                let segments = build_stroke_segments(points, r);
                self.apply_segments_clipped(
                    &segments, r, clip_x0, clip_y0, clip_x1, clip_y1, bs, cancel,
                )
            }
        }
    }

    fn apply_rect_clipped(
        &mut self,
        x0: u32,
        y0: u32,
        x1: u32,
        y1: u32,
        bs: u32,
        cancel: Option<&RenderCancelToken>,
    ) -> bool {
        if is_cancelled(cancel) {
            return false;
        }
        if x0 >= x1 || y0 >= y1 {
            return true;
        }

        let stride = (self.source.width as usize) * 4;
        let first_block_col = x0 / bs;
        let last_block_col = (x1 - 1) / bs;
        let source = &*self.source;
        let mut bands = split_block_row_bands(&mut self.composite_rgba, stride, y0, y1, bs);

        let result: Result<(), ()> =
            bands
                .par_iter_mut()
                .try_for_each(|(by, write_y0, write_y1, band)| {
                    if is_cancelled(cancel) {
                        return Err(());
                    }
                    let row_count = (*write_y1 - *write_y0) as usize;
                    for block_col in first_block_col..=last_block_col {
                        let bx = block_col * bs;
                        let write_x0 = bx.max(x0);
                        let write_x1 = bx.saturating_add(bs).min(x1);
                        let mean = compute_block_mean(source, bx, *by, bs);
                        let x0_byte = (write_x0 as usize) * 4;
                        let x1_byte = (write_x1 as usize) * 4;
                        for row_offset in 0..row_count {
                            let row_base = row_offset * stride;
                            let (pixels, _) =
                                band[row_base + x0_byte..row_base + x1_byte].as_chunks_mut::<4>();
                            pixels.fill(mean);
                        }
                    }
                    Ok(())
                });
        result.is_ok()
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_segments_clipped(
        &mut self,
        segments: &[CapsuleSegment],
        radius: f64,
        clip_x0: u32,
        clip_y0: u32,
        clip_x1: u32,
        clip_y1: u32,
        bs: u32,
        cancel: Option<&RenderCancelToken>,
    ) -> bool {
        if is_cancelled(cancel) {
            return false;
        }
        if segments.is_empty() || clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            return true;
        }

        let r_sq = radius * radius;
        let strict_r_sq = (r_sq * (1.0 - 1e-9)).min(r_sq - 1e-6).max(0.0);
        let stride = (self.source.width as usize) * 4;
        let first_block_col = clip_x0 / bs;
        let last_block_col = (clip_x1 - 1) / bs;
        let source = &*self.source;
        let mut bands =
            split_block_row_bands(&mut self.composite_rgba, stride, clip_y0, clip_y1, bs);

        let result: Result<(), ()> =
            bands
                .par_iter_mut()
                .try_for_each(|(by, write_y0, write_y1, band)| {
                    if is_cancelled(cancel) {
                        return Err(());
                    }
                    let row_segs: Vec<&CapsuleSegment> = segments
                        .iter()
                        .filter(|seg| seg.overlaps_y(*write_y0, *write_y1))
                        .collect();
                    if row_segs.is_empty() {
                        return Ok(());
                    }

                    let row_count = (*write_y1 - *write_y0) as usize;
                    let mut cell_segs: Vec<&CapsuleSegment> =
                        Vec::with_capacity(row_segs.len().min(8));

                    for block_col in first_block_col..=last_block_col {
                        let bx = block_col * bs;
                        let write_x0 = bx.max(clip_x0);
                        let write_x1 = bx.saturating_add(bs).min(clip_x1);

                        cell_segs.clear();
                        for seg in &row_segs {
                            if seg.overlaps_x(write_x0, write_x1) {
                                cell_segs.push(*seg);
                            }
                        }
                        if cell_segs.is_empty() {
                            continue;
                        }

                        let x0_byte = (write_x0 as usize) * 4;
                        let x1_byte = (write_x1 as usize) * 4;
                        let fully_covered = cell_segs.iter().any(|seg| {
                            seg.fully_covers_rect(
                                write_x0,
                                *write_y0,
                                write_x1,
                                *write_y1,
                                strict_r_sq,
                            )
                        });

                        if fully_covered {
                            let mean = compute_block_mean(source, bx, *by, bs);
                            for row_offset in 0..row_count {
                                let row_base = row_offset * stride;
                                let (pixels, _) = band[row_base + x0_byte..row_base + x1_byte]
                                    .as_chunks_mut::<4>();
                                pixels.fill(mean);
                            }
                        } else {
                            let mut mean_cache: Option<[u8; 4]> = None;
                            for row_offset in 0..row_count {
                                let py = *write_y0 + row_offset as u32;
                                let cy = f64::from(py) + 0.5;
                                let row_base = row_offset * stride;
                                let (pixels, _) = band[row_base + x0_byte..row_base + x1_byte]
                                    .as_chunks_mut::<4>();
                                for (dx_idx, dst_px) in pixels.iter_mut().enumerate() {
                                    let cx = f64::from(write_x0 + dx_idx as u32) + 0.5;
                                    if cell_segs.iter().any(|seg| seg.dist_sq_to(cx, cy) <= r_sq) {
                                        *dst_px = *mean_cache.get_or_insert_with(|| {
                                            compute_block_mean(source, bx, *by, bs)
                                        });
                                    }
                                }
                            }
                        }
                    }
                    Ok(())
                });
        result.is_ok()
    }
}

/// Per-page non-destructive redaction operation history supporting incremental Undo/Redo (`#6`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PageRedactionState {
    pub ops: Vec<MosaicOp>,
    pub redo_stack: Vec<MosaicOp>,
}

impl PageRedactionState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_op(&mut self, op: MosaicOp) {
        self.redo_stack.clear();
        self.ops.push(op);
    }

    pub fn undo(
        &mut self,
        img_width: u32,
        img_height: u32,
    ) -> Option<(MosaicOp, Option<DirtyRect>)> {
        let op = self.ops.pop()?;
        let dirty = op.dirty_rect(img_width, img_height);
        self.redo_stack.push(op.clone());
        Some((op, dirty))
    }

    pub fn redo(
        &mut self,
        img_width: u32,
        img_height: u32,
    ) -> Option<(MosaicOp, Option<DirtyRect>)> {
        let op = self.redo_stack.pop()?;
        let dirty = op.dirty_rect(img_width, img_height);
        self.ops.push(op.clone());
        Some((op, dirty))
    }

    pub fn clear_redo(&mut self) {
        self.redo_stack.clear();
    }

    pub fn has_ops(&self) -> bool {
        !self.ops.is_empty()
    }

    pub fn can_undo(&self) -> bool {
        self.has_ops()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn ops(&self) -> &[MosaicOp] {
        &self.ops
    }

    pub fn redo_stack(&self) -> &[MosaicOp] {
        &self.redo_stack
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Instant;

    use crate::image_loader::SourceImage;
    use crate::mosaic_types::{DirtyRect, MosaicOp, SourcePoint};

    use super::{
        MosaicSurfaceBuffer, PageRedactionState, RenderGeneration, copy_dirty_to_bgra,
        render_full_reference, rgba_to_bgra,
    };

    fn make_pattern_source(width: u32, height: u32) -> Arc<SourceImage> {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for y in 0..height {
            for x in 0..width {
                let r = ((x * 7 + y * 13) % 256) as u8;
                let g = ((x * 19 + y * 5 + 37) % 256) as u8;
                let b = ((x * 3 + y * 29 + 101) % 256) as u8;
                let a = if (x + y) % 17 == 0 { 220 } else { 255 };
                rgba.extend_from_slice(&[r, g, b, a]);
            }
        }
        Arc::new(SourceImage {
            width,
            height,
            rgba,
        })
    }

    #[test]
    fn reference_computes_deterministic_zero_anchored_block_mean_including_partial_edges() {
        // 10×10 image with block_size = 8:
        // Block (0..8, 0..8) has 64 pixels; partial right-bottom block (8..10, 8..10) has 4 pixels.
        let mut rgba = vec![0u8; 10 * 10 * 4];
        for y in 0..10u32 {
            for x in 0..10u32 {
                let idx = ((y * 10 + x) * 4) as usize;
                if x >= 8 && y >= 8 {
                    // 4 pixels in partial corner block: values 10, 20, 30, 40 -> exact mean 25
                    let v = match (x - 8, y - 8) {
                        (0, 0) => 10,
                        (1, 0) => 20,
                        (0, 1) => 30,
                        _ => 40,
                    };
                    rgba[idx..idx + 4].copy_from_slice(&[v, 100, 200, 255]);
                } else {
                    rgba[idx..idx + 4].copy_from_slice(&[80, 120, 160, 255]);
                }
            }
        }
        let source = SourceImage {
            width: 10,
            height: 10,
            rgba,
        };
        let op = MosaicOp::Rect {
            x: 8.0,
            y: 8.0,
            width: 2.0,
            height: 2.0,
            block_size: 8,
        };
        let out = render_full_reference(&source, &[op]);

        // Uncovered pixel (0, 0) remains unchanged.
        assert_eq!(&out[0..4], &[80, 120, 160, 255]);
        // Partial edge block (8..10, 8..10) averages ONLY its 4 in-bounds pixels -> [25, 100, 200, 255].
        for y in 8..10u32 {
            for x in 8..10u32 {
                let idx = ((y * 10 + x) * 4) as usize;
                assert_eq!(&out[idx..idx + 4], &[25, 100, 200, 255]);
            }
        }
    }

    #[test]
    fn incremental_apply_segments_and_undo_redo_match_full_reference_pixel_for_pixel() {
        let source = make_pattern_source(137, 113);
        let mut surface = MosaicSurfaceBuffer::new(Arc::clone(&source));
        let mut state = PageRedactionState::new();

        // 1. Overlapping rects with mixed block sizes (8, 16, 24) and edge clipping.
        let rect_a = MosaicOp::Rect {
            x: -6.0,
            y: 5.5,
            width: 52.0,
            height: 44.5,
            block_size: 24,
        };
        let rect_b = MosaicOp::Rect {
            x: 16.0,
            y: 16.0,
            width: 48.0,
            height: 40.0,
            block_size: 16,
        };
        let rect_c = MosaicOp::Rect {
            x: 100.0,
            y: 85.0,
            width: 60.0,
            height: 50.0,
            block_size: 8,
        };

        for op in [&rect_a, &rect_b, &rect_c] {
            let dirty = surface.apply_op(op, None).expect("non-empty rect dirty");
            assert!(!dirty.is_empty());
            state.push_op(op.clone());
            assert_eq!(
                surface.composite_rgba(),
                render_full_reference(&source, state.ops()).as_slice(),
                "mismatch after applying rect"
            );
        }

        // 2. Multi-point brush stroke applied incrementally segment-by-segment (no full-page replay!),
        //    including a single-point start, duplicate consecutive point, and edge-clipped endpoint.
        let stroke_points = vec![
            SourcePoint::new(12.2, 18.7),
            SourcePoint::new(45.5, 32.1),
            SourcePoint::new(45.5, 32.1), // duplicate point
            SourcePoint::new(92.0, 74.4),
            SourcePoint::new(134.0, 110.0), // clips against right/bottom edge
        ];
        let brush_radius = 15.5;
        let brush_bs = 16;

        // Apply start dot + each segment incrementally as during pointer drag.
        surface
            .apply_brush_segment(
                stroke_points[0],
                stroke_points[0],
                brush_radius,
                brush_bs,
                None,
            )
            .expect("start dot dirty");
        for pair in stroke_points.windows(2) {
            surface
                .apply_brush_segment(pair[0], pair[1], brush_radius, brush_bs, None)
                .expect("segment dirty");
        }
        let stroke_op = MosaicOp::Stroke {
            points: stroke_points,
            radius: brush_radius,
            block_size: brush_bs,
        };
        state.push_op(stroke_op);
        assert_eq!(
            surface.composite_rgba(),
            render_full_reference(&source, state.ops()).as_slice(),
            "incremental brush segments MUST match full reference Stroke pixel-for-pixel"
        );

        // 3. Another overlapping stroke with different block_size = 8 over rect_a (bs=24) & rect_b (bs=16).
        let dot_op = MosaicOp::Stroke {
            points: vec![SourcePoint::new(28.0, 28.0)],
            radius: 12.0,
            block_size: 8,
        };
        surface.apply_op(&dot_op, None).expect("dot op dirty");
        state.push_op(dot_op);
        assert_eq!(
            surface.composite_rgba(),
            render_full_reference(&source, state.ops()).as_slice(),
            "mismatch after single-point stroke"
        );

        // 4. Undo ALL operations one by one using O(dirty_area) `recompute_dirty_rect`!
        //    This specifically exercises unaligned dirty rects across mixed block sizes (8, 16, 24).
        let mut undone_count = 0usize;
        while let Some((_op, dirty)) = state.undo(source.width, source.height) {
            undone_count += 1;
            if let Some(d) = dirty {
                assert!(surface.recompute_dirty_rect(d, state.ops(), None));
            }
            assert_eq!(
                surface.composite_rgba(),
                render_full_reference(&source, state.ops()).as_slice(),
                "mismatch after undo #{undone_count}"
            );
        }
        assert_eq!(undone_count, 5);
        assert!(!state.has_ops());
        assert!(state.can_redo());
        assert_eq!(surface.composite_rgba(), source.rgba.as_slice());

        // 5. Redo 3 operations incrementally, then push a new op and confirm redo stack clears.
        for step in 1..=3 {
            let (op, _dirty) = state
                .redo(source.width, source.height)
                .expect("redo available");
            surface.apply_op(&op, None).expect("redo apply_op");
            assert_eq!(
                surface.composite_rgba(),
                render_full_reference(&source, state.ops()).as_slice(),
                "mismatch after redo #{step}"
            );
        }
        assert!(state.can_redo());

        let new_op = MosaicOp::Rect {
            x: 50.0,
            y: 10.0,
            width: 30.0,
            height: 25.0,
            block_size: 24,
        };
        surface.apply_op(&new_op, None).expect("new op after redo");
        state.push_op(new_op);
        assert!(!state.can_redo(), "push_op must clear redo_stack");
        assert_eq!(
            surface.composite_rgba(),
            render_full_reference(&source, state.ops()).as_slice()
        );
    }

    #[test]
    fn page_redaction_state_tracks_ops_redo_and_clear_redo() {
        let mut state = PageRedactionState::new();
        assert!(!state.has_ops());
        assert!(!state.can_undo());
        assert!(!state.can_redo());
        assert!(state.undo(100, 100).is_none());
        assert!(state.redo(100, 100).is_none());

        let op = MosaicOp::Rect {
            x: 10.0,
            y: 10.0,
            width: 20.0,
            height: 20.0,
            block_size: 8,
        };
        state.push_op(op.clone());
        assert!(state.has_ops());
        assert!(state.can_undo());

        let (undone, dirty) = state.undo(100, 100).expect("undo");
        assert_eq!(undone, op);
        assert_eq!(dirty, Some(DirtyRect::new(8, 8, 24, 24)));
        assert!(!state.has_ops());
        assert!(state.can_redo());

        state.clear_redo();
        assert!(!state.can_redo());
        assert!(state.redo(100, 100).is_none());
    }

    #[test]
    fn render_generation_cancellation_aborts_work_cleanly() {
        let source = make_pattern_source(256, 256);
        let mut surface = MosaicSurfaceBuffer::new(Arc::clone(&source));
        let generation = RenderGeneration::new();

        let stale_token = generation.next_token();
        let active_token = generation.next_token();
        assert!(stale_token.is_cancelled());
        assert!(!active_token.is_cancelled());

        let op = MosaicOp::Rect {
            x: 0.0,
            y: 0.0,
            width: 256.0,
            height: 256.0,
            block_size: 16,
        };

        assert!(surface.apply_op(&op, Some(&stale_token)).is_none());
        assert!(
            surface
                .apply_brush_segment(
                    SourcePoint::new(20.0, 20.0),
                    SourcePoint::new(100.0, 100.0),
                    16.0,
                    16,
                    Some(&stale_token),
                )
                .is_none()
        );
        assert!(!surface.recompute_dirty_rect(
            DirtyRect::new(0, 0, 256, 256),
            std::slice::from_ref(&op),
            Some(&stale_token),
        ));
        // Stale cancelled operations must not have modified the composite buffer.
        assert_eq!(surface.composite_rgba(), source.rgba.as_slice());

        // Active token completes normally.
        assert!(surface.apply_op(&op, Some(&active_token)).is_some());
        assert_eq!(
            surface.composite_rgba(),
            render_full_reference(&source, std::slice::from_ref(&op)).as_slice()
        );

        // Explicit cancel_all cancels the active token too.
        generation.cancel_all();
        assert!(active_token.is_cancelled());
        assert!(!surface.recompute_full(&[], Some(&active_token)));
    }

    #[test]
    fn bgra_conversion_helpers_swap_red_and_blue_within_dirty_region_only() {
        // 4×4 image
        let mut src = Vec::with_capacity(4 * 4 * 4);
        for i in 0..16u8 {
            src.extend_from_slice(&[10 + i, 50 + i, 100 + i, 200 + i]);
        }

        let full_bgra = rgba_to_bgra(&src);
        assert_eq!(full_bgra.len(), src.len());
        let (src_px, _) = src.as_chunks::<4>();
        let (bgra_px, _) = full_bgra.as_chunks::<4>();
        for (rgba, bgra) in src_px.iter().zip(bgra_px.iter()) {
            assert_eq!(bgra, &[rgba[2], rgba[1], rgba[0], rgba[3]]);
        }

        let mut partial_bgra = vec![0xAA; src.len()];
        let dirty = DirtyRect::new(1, 1, 2, 2);
        copy_dirty_to_bgra(&src, 4, dirty, &mut partial_bgra);

        for y in 0..4u32 {
            for x in 0..4u32 {
                let idx = ((y * 4 + x) * 4) as usize;
                let inside = (1..3).contains(&x) && (1..3).contains(&y);
                if inside {
                    assert_eq!(
                        &partial_bgra[idx..idx + 4],
                        &[src[idx + 2], src[idx + 1], src[idx], src[idx + 3]]
                    );
                } else {
                    assert_eq!(&partial_bgra[idx..idx + 4], &[0xAA, 0xAA, 0xAA, 0xAA]);
                }
            }
        }

        // Also exercise the parallel (>= 65_536 dirty pixels / >= 262_144 bytes) BGRA paths.
        let large_src = make_pattern_source(400, 300);
        let large_full_bgra = rgba_to_bgra(&large_src.rgba);
        assert_eq!(large_full_bgra.len(), large_src.rgba.len());
        let mut large_partial = vec![0x55; large_src.rgba.len()];
        let large_dirty = DirtyRect::new(40, 20, 300, 250);
        copy_dirty_to_bgra(&large_src.rgba, 400, large_dirty, &mut large_partial);
        for y in [0u32, 19, 20, 150, 269, 270, 299] {
            for x in [0u32, 39, 40, 200, 339, 340, 399] {
                let idx = ((y * 400 + x) * 4) as usize;
                let inside = (40..340).contains(&x) && (20..270).contains(&y);
                if inside {
                    assert_eq!(&large_partial[idx..idx + 4], &large_full_bgra[idx..idx + 4]);
                } else {
                    assert_eq!(&large_partial[idx..idx + 4], &[0x55; 4]);
                }
            }
        }
    }

    #[test]
    fn unaligned_dirty_rect_straddling_four_blocks_recomputes_exact_zero_anchored_means() {
        let source = make_pattern_source(72, 72);
        let ops = vec![
            MosaicOp::Rect {
                x: 0.0,
                y: 0.0,
                width: 72.0,
                height: 72.0,
                block_size: 24,
            },
            MosaicOp::Stroke {
                points: vec![SourcePoint::new(24.0, 24.0), SourcePoint::new(40.0, 30.0)],
                radius: 10.0,
                block_size: 16,
            },
        ];
        let mut surface = MosaicSurfaceBuffer::new(Arc::clone(&source));
        assert!(surface.recompute_full(&ops, None));
        let expected = render_full_reference(&source, &ops);
        assert_eq!(surface.composite_rgba(), expected.as_slice());

        // Corrupt a tiny unaligned 2×2 patch right across the (24, 24) four-block corner,
        // then recompute ONLY that unaligned 2×2 dirty rect.
        let unaligned_dirty = DirtyRect::new(23, 23, 2, 2);
        surface.reset_to_source();
        assert!(surface.recompute_full(&ops, None));
        assert!(surface.recompute_dirty_rect(unaligned_dirty, &ops, None));
        assert_eq!(surface.composite_rgba(), expected.as_slice());

        // Corrupt the whole image, recompute ONLY the 2×2 dirty rect, and verify the 2×2 pixels
        // match `expected` while outside pixels remain at source.
        surface.reset_to_source();
        assert!(surface.recompute_dirty_rect(unaligned_dirty, &ops, None));
        for y in 23..25u32 {
            for x in 23..25u32 {
                let idx = ((y * 72 + x) * 4) as usize;
                assert_eq!(
                    &surface.composite_rgba()[idx..idx + 4],
                    &expected[idx..idx + 4]
                );
            }
        }
        assert_eq!(&surface.composite_rgba()[0..4], &source.rgba[0..4]);
    }

    #[test]
    fn benchmark_24mp_memory_budget_and_incremental_latency_under_33ms() {
        const W: u32 = 6000;
        const H: u32 = 4000;
        const SOURCE_BYTES: usize = (W as usize) * (H as usize) * 4; // 96,000,000 bytes (96 MB)

        // Build synthetic 24 MP RGBA image quickly by tiling one varied row.
        let mut row = Vec::with_capacity((W as usize) * 4);
        for x in 0..W {
            row.extend_from_slice(&[
                ((x * 13) % 256) as u8,
                ((x * 29 + 41) % 256) as u8,
                ((x * 7 + 173) % 256) as u8,
                255,
            ]);
        }
        let mut rgba = Vec::with_capacity(SOURCE_BYTES);
        for _ in 0..H {
            rgba.extend_from_slice(&row);
        }
        let source = Arc::new(SourceImage {
            width: W,
            height: H,
            rgba,
        });
        let mut surface = MosaicSurfaceBuffer::new(Arc::clone(&source));

        let working_bytes = surface.allocated_working_bytes();
        let max_budget_bytes = (SOURCE_BYTES * 5) / 2; // 2.5× source RGBA
        assert_eq!(working_bytes, SOURCE_BYTES * 2);
        assert!(
            working_bytes <= max_budget_bytes,
            "working memory {working_bytes} exceeded 2.5× budget {max_budget_bytes}"
        );

        let rect_op = MosaicOp::Rect {
            x: 1500.0,
            y: 1200.0,
            width: 300.0,
            height: 200.0,
            block_size: 16,
        };
        let t_rect = Instant::now();
        let rect_dirty = surface
            .apply_op(&rect_op, None)
            .expect("24MP rect dirty rect");
        let rect_elapsed = t_rect.elapsed();

        let t_brush = Instant::now();
        let brush_dirty = surface
            .apply_brush_segment(
                SourcePoint::new(2400.0, 1800.0),
                SourcePoint::new(2520.0, 1860.0),
                48.0,
                16,
                None,
            )
            .expect("24MP brush segment dirty rect");
        let brush_elapsed = t_brush.elapsed();

        let t_undo = Instant::now();
        let undo_ok = surface.recompute_dirty_rect(rect_dirty, &[], None);
        let undo_elapsed = t_undo.elapsed();
        assert!(undo_ok);

        eprintln!(
            "[24MP 6000x4000 benchmark] working_bytes={} ({:.2}x of {}B) | rect(300x200)={:.2}ms (dirty {:?}) | brush_seg(r=48)={:.2}ms (dirty {:?}) | undo_recompute={:.2}ms",
            working_bytes,
            working_bytes as f64 / SOURCE_BYTES as f64,
            SOURCE_BYTES,
            rect_elapsed.as_secs_f64() * 1000.0,
            rect_dirty,
            brush_elapsed.as_secs_f64() * 1000.0,
            brush_dirty,
            undo_elapsed.as_secs_f64() * 1000.0,
        );

        assert!(
            rect_elapsed.as_secs_f64() * 1000.0 < 33.0,
            "24MP incremental rect update took {:.2}ms (>= 33ms budget)",
            rect_elapsed.as_secs_f64() * 1000.0
        );
        assert!(
            brush_elapsed.as_secs_f64() * 1000.0 < 33.0,
            "24MP incremental brush segment update took {:.2}ms (>= 33ms budget)",
            brush_elapsed.as_secs_f64() * 1000.0
        );
        assert!(
            undo_elapsed.as_secs_f64() * 1000.0 < 33.0,
            "24MP incremental undo dirty recompute took {:.2}ms (>= 33ms budget)",
            undo_elapsed.as_secs_f64() * 1000.0
        );
    }
}
