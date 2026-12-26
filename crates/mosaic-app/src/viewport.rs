//! Native GPUI opaque redaction viewport, pan/zoom, Rect & Brush tools (`#5` AC2, AC3).
//!
//! Renders the composited document raster through GPUI's `RenderImage` (BGRA pixel order) on a
//! strictly opaque `.shadow_none()` `canvas_bg` backdrop with cursor-anchored wheel zoom
//! (`5%..=800%`), Hand / middle-mouse / `Space` + left-drag panning, auto-fit on document switch
//! and resize while fitted, block-grid-snapped dashed Rect preview, and a dual-contrast circular
//! Brush cursor (`2 × radius × zoom`).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, Bounds, Corners, CursorStyle, Div, FocusHandle, InteractiveElement as _,
    IntoElement, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, RenderImage, ScrollDelta, ScrollEvent, Stateful, Styled as _,
    Window, canvas, div, point, prelude::FluentBuilder as _, px, size,
};
use mosaic_core::{
    mosaic_types::{DirtyRect, MosaicTool, RECT_MIN_CLICK_PX, SourcePoint, ZOOM_MAX, ZOOM_MIN},
    theme::ThemeTokens,
};
use smallvec::SmallVec;

use crate::theme_bridge::to_gpui_hsla;

/// Stable element ID for the opaque redaction viewport container.
pub const VIEWPORT_CONTAINER_ID: &str = "mosaic-redaction-viewport";

/// Stable element ID for the block-grid-snapped dashed Rect preview overlay.
pub const VIEWPORT_RECT_PREVIEW_ID: &str = "mosaic-viewport-rect-preview";

/// Stable element ID for the dual-contrast circular Brush cursor overlay.
pub const VIEWPORT_BRUSH_CURSOR_ID: &str = "mosaic-viewport-brush-cursor";

/// Comfortable margin around a fitted image inside the viewport (logical px).
const FIT_PADDING_PX: f32 = 32.0;

/// Multiplicative zoom step for Status Bar / keyboard Zoom In (`1.25×`).
const ZOOM_STEP_IN: f32 = 1.25;

/// Multiplicative zoom step for Status Bar / keyboard Zoom Out (`0.8×`).
const ZOOM_STEP_OUT: f32 = 0.8;

/// Exponential wheel-zoom sensitivity (pixels -> zoom factor).
const WHEEL_ZOOM_SENSITIVITY: f32 = 0.0025;

/// Pure geometry and camera transform state for the native GPUI redaction viewport (`#5` AC2).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewportState {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub is_fitted: bool,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub image_width: u32,
    pub image_height: u32,
    pub rotation_quarter_turns: u8,
}

impl Default for ViewportState {
    fn default() -> Self {
        Self::new(0, 0)
    }
}

impl ViewportState {
    /// Creates a fresh viewport state fitted by default for an image of `(image_width, image_height)`.
    pub fn new(image_width: u32, image_height: u32) -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            is_fitted: true,
            viewport_width: 0.0,
            viewport_height: 0.0,
            image_width,
            image_height,
            rotation_quarter_turns: 0,
        }
    }

    /// Switches to a new document / page dimensions and auto-fits to the current viewport size.
    pub fn set_document(
        &mut self,
        image_width: u32,
        image_height: u32,
        rotation_quarter_turns: u8,
    ) {
        self.image_width = image_width;
        self.image_height = image_height;
        self.rotation_quarter_turns = rotation_quarter_turns % 4;
        self.is_fitted = true;
        if self.viewport_width > 0.0 && self.viewport_height > 0.0 {
            self.fit_to_viewport(self.viewport_width, self.viewport_height);
        }
    }

    /// Sets clockwise 90° quarter turns normalized into `0..4`, re-fitting immediately when in
    /// fitted mode so rotated `W × H` dimensions stay centered inside the viewport.
    pub fn set_rotation_quarter_turns(&mut self, turns: u8) {
        self.rotation_quarter_turns = turns % 4;
        if self.is_fitted && self.viewport_width > 0.0 && self.viewport_height > 0.0 {
            self.fit_to_viewport(self.viewport_width, self.viewport_height);
        }
    }

    /// Display dimensions after applying clockwise `rotation_quarter_turns` (`90°`/`270°` swap W/H).
    pub fn display_dimensions(&self) -> (u32, u32) {
        if self.rotation_quarter_turns % 4 == 1 || self.rotation_quarter_turns % 4 == 3 {
            (self.image_height, self.image_width)
        } else {
            (self.image_width, self.image_height)
        }
    }

    /// Update the layout bounds without changing the document transform or fit mode.
    pub(crate) fn update_extents(&mut self, vp_w: f32, vp_h: f32) {
        self.viewport_width = if vp_w.is_finite() { vp_w.max(0.0) } else { 0.0 };
        self.viewport_height = if vp_h.is_finite() { vp_h.max(0.0) } else { 0.0 };
    }

    /// Fits and centers the image cleanly inside `(vp_w, vp_h)` without upscaling past `100%`.
    pub fn fit_to_viewport(&mut self, vp_w: f32, vp_h: f32) {
        self.update_extents(vp_w, vp_h);
        self.is_fitted = true;

        let (dw, dh) = self.display_dimensions();
        if dw == 0 || dh == 0 || self.viewport_width <= 0.0 || self.viewport_height <= 0.0 {
            self.zoom = 1.0;
            self.pan_x = 0.0;
            self.pan_y = 0.0;
            return;
        }

        let pad = FIT_PADDING_PX
            .min(self.viewport_width * 0.25)
            .min(self.viewport_height * 0.25);
        let avail_w = (self.viewport_width - 2.0 * pad).max(1.0);
        let avail_h = (self.viewport_height - 2.0 * pad).max(1.0);
        let scale = (avail_w / dw as f32)
            .min(avail_h / dh as f32)
            .min(1.0)
            .clamp(ZOOM_MIN, ZOOM_MAX);

        self.zoom = scale;
        self.pan_x = (self.viewport_width - dw as f32 * scale) * 0.5;
        self.pan_y = (self.viewport_height - dh as f32 * scale) * 0.5;
    }

    /// Updates viewport dimensions; automatically re-fits while `is_fitted == true` and preserves
    /// manual zoom/pan otherwise.
    pub fn on_viewport_resize(&mut self, vp_w: f32, vp_h: f32) {
        if self.is_fitted {
            self.fit_to_viewport(vp_w, vp_h);
        } else {
            self.update_extents(vp_w, vp_h);
        }
    }

    /// Zooms to `new_zoom` (clamped to `5%..=800%`) while keeping the image pixel under viewport
    /// cursor `(cursor_x, cursor_y)` stationary.
    pub fn zoom_at_cursor(&mut self, new_zoom: f32, cursor_x: f32, cursor_y: f32) {
        if !new_zoom.is_finite() {
            return;
        }
        let old_zoom = self.zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let clamped = new_zoom.clamp(ZOOM_MIN, ZOOM_MAX);
        let ratio = clamped / old_zoom;
        self.pan_x = cursor_x - (cursor_x - self.pan_x) * ratio;
        self.pan_y = cursor_y - (cursor_y - self.pan_y) * ratio;
        self.zoom = clamped;
        self.is_fitted = false;
    }

    /// Zooms in one discrete step (`1.25×`) anchored at the viewport center.
    pub fn zoom_in_step(&mut self) {
        self.zoom_at_cursor(
            self.zoom * ZOOM_STEP_IN,
            self.viewport_width * 0.5,
            self.viewport_height * 0.5,
        );
    }

    /// Zooms out one discrete step (`0.8×`) anchored at the viewport center.
    pub fn zoom_out_step(&mut self) {
        self.zoom_at_cursor(
            self.zoom * ZOOM_STEP_OUT,
            self.viewport_width * 0.5,
            self.viewport_height * 0.5,
        );
    }

    /// Translates the viewport camera by `(dx, dy)` in viewport pixels and exits fit mode.
    pub fn pan_by(&mut self, dx: f32, dy: f32) {
        if dx.is_finite() {
            self.pan_x += dx;
        }
        if dy.is_finite() {
            self.pan_y += dy;
        }
        self.is_fitted = false;
    }

    /// Maps a viewport-local point `(vx, vy)` into unrotated source raster pixel coordinates across
    /// all 4 clockwise quarter-turn rotations (`0°` / `90°` / `180°` / `270°`).
    pub fn viewport_to_source(&self, vx: f32, vy: f32) -> SourcePoint {
        let zoom = self.zoom.max(ZOOM_MIN);
        let qx = (vx - self.pan_x) / zoom;
        let qy = (vy - self.pan_y) / zoom;
        let w = self.image_width as f32;
        let h = self.image_height as f32;

        let (sx, sy) = match self.rotation_quarter_turns % 4 {
            0 => (qx, qy),
            1 => (qy, h - qx),
            2 => (w - qx, h - qy),
            _ => (w - qy, qx),
        };
        SourcePoint::new(sx, sy)
    }

    /// Maps an unrotated source raster point `(sx, sy)` into viewport-local coordinates across
    /// all 4 clockwise quarter-turn rotations (`0°` / `90°` / `180°` / `270°`).
    pub fn source_to_viewport(&self, sx: f32, sy: f32) -> (f32, f32) {
        let w = self.image_width as f32;
        let h = self.image_height as f32;

        let (qx, qy) = match self.rotation_quarter_turns % 4 {
            0 => (sx, sy),
            1 => (h - sy, sx),
            2 => (w - sx, h - sy),
            _ => (sy, w - sx),
        };
        (self.pan_x + qx * self.zoom, self.pan_y + qy * self.zoom)
    }

    /// Projects an unrotated source `DirtyRect` into viewport-local `(left, top, width, height)`.
    pub fn source_rect_to_viewport(&self, rect: DirtyRect) -> (f32, f32, f32, f32) {
        let (x0, y0) = self.source_to_viewport(rect.x as f32, rect.y as f32);
        let (x1, y1) = self.source_to_viewport(rect.right() as f32, rect.bottom() as f32);
        let left = x0.min(x1);
        let top = y0.min(y1);
        (left, top, (x1 - x0).abs(), (y1 - y0).abs())
    }

    /// Returns `true` when zoomed to `>= 100%` so mosaic blocks stay razor-sharp.
    #[cfg(test)]
    pub fn should_use_nearest_neighbor(&self) -> bool {
        self.zoom >= 1.0
    }

    /// Computes the `(0, 0)`-anchored block-grid-snapped Rect preview in unrotated source
    /// coordinates from two viewport points, ignoring `< 3px` clicks (`RECT_MIN_CLICK_PX`) and
    /// clipping strictly to image bounds.
    pub fn rect_preview_source(
        &self,
        start_vp: (f32, f32),
        end_vp: (f32, f32),
        block_size: u32,
    ) -> Option<DirtyRect> {
        let drag_x = (end_vp.0 - start_vp.0).abs();
        let drag_y = (end_vp.1 - start_vp.1).abs();
        if drag_x.max(drag_y) < RECT_MIN_CLICK_PX {
            return None;
        }
        let p0 = self.viewport_to_source(start_vp.0, start_vp.1);
        let p1 = self.viewport_to_source(end_vp.0, end_vp.1);
        DirtyRect::snap_to_block_grid(
            p0.x,
            p0.y,
            p1.x,
            p1.y,
            block_size,
            self.image_width,
            self.image_height,
        )
    }

    /// Computes the rendered screen diameter (`2 × radius × zoom`) of the circular Brush cursor.
    pub fn brush_cursor_diameter_px(&self, brush_radius: u32) -> f32 {
        2.0 * (brush_radius as f32) * self.zoom
    }
}

/// Converts RGBA pixel bytes into a GPUI `RenderImage` (swapping R↔B into BGRA as required by
/// `gpui-fast`'s sprite atlas).
pub fn build_gpui_render_image(width: u32, height: u32, rgba: &[u8]) -> Option<Arc<RenderImage>> {
    let expected_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width == 0 || height == 0 || rgba.len() != expected_len {
        return None;
    }
    let mut bgra = rgba.to_vec();
    for pixel in bgra.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    build_gpui_render_image_from_bgra(width, height, bgra)
}

/// Zero-extra-swap fast path building a GPUI `RenderImage` directly from an owned BGRA buffer.
pub fn build_gpui_render_image_from_bgra(
    width: u32,
    height: u32,
    bgra: Vec<u8>,
) -> Option<Arc<RenderImage>> {
    let expected_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width == 0 || height == 0 || bgra.len() != expected_len {
        return None;
    }
    let buffer = image::RgbaImage::from_raw(width, height, bgra)?;
    let frame = image::Frame::new(buffer);
    Some(Arc::new(RenderImage::new(SmallVec::from_elem(frame, 1))))
}

/// Single-pass RGBA -> display-rotated BGRA `RenderImage` builder for `0°`/`90°`/`180°`/`270°` CW.
pub fn build_gpui_render_image_rotated(
    width: u32,
    height: u32,
    rgba: &[u8],
    rotation_quarter_turns: u8,
) -> Option<Arc<RenderImage>> {
    #[cfg(feature = "brush-bench")]
    let start = crate::shell::brush_bench::now_ns();
    let rot = rotation_quarter_turns % 4;
    if rot == 0 {
        let result = build_gpui_render_image(width, height, rgba);
        #[cfg(feature = "brush-bench")]
        crate::shell::brush_bench::prepared(start, result.as_deref());
        return result;
    }
    let expected_len = (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)?;
    if width == 0 || height == 0 || rgba.len() != expected_len {
        return None;
    }
    let w = width as usize;
    let h = height as usize;
    let (dw, dh) = if rot == 1 || rot == 3 { (h, w) } else { (w, h) };
    let mut bgra = vec![0u8; expected_len];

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
            bgra[dst_idx] = rgba[src_idx + 2];
            bgra[dst_idx + 1] = rgba[src_idx + 1];
            bgra[dst_idx + 2] = rgba[src_idx];
            bgra[dst_idx + 3] = rgba[src_idx + 3];
        }
    }

    let result = build_gpui_render_image_from_bgra(dw as u32, dh as u32, bgra);
    #[cfg(feature = "brush-bench")]
    crate::shell::brush_bench::prepared(start, result.as_deref());
    result
}

/// Returns `true` when pointer-down should start viewport panning:
/// middle-mouse button, Hand tool + left-click, or `Space` + left-click.
pub fn should_start_pan(button: MouseButton, tool: MosaicTool, space_pressed: bool) -> bool {
    button == MouseButton::Middle
        || (button == MouseButton::Left && (tool == MosaicTool::Hand || space_pressed))
}

/// Converts a GPUI `ScrollDelta` into a multiplicative wheel-zoom factor (`> 1.0` zooms in,
/// `< 1.0` zooms out, `None` when vertical delta is zero).
pub fn wheel_zoom_factor(delta: &ScrollDelta) -> Option<f32> {
    let pixel_delta = delta.pixel_delta(px(16.0));
    let dy = f32::from(pixel_delta.y);
    if !dy.is_finite() || dy.abs() < f32::EPSILON {
        return None;
    }
    Some((dy * WHEEL_ZOOM_SENSITIVITY).exp())
}

/// Snapshot of state needed to paint the native GPUI opaque redaction viewport.
pub struct ViewportRenderProps<'a> {
    pub state: &'a ViewportState,
    pub image: Option<Arc<RenderImage>>,
    pub tool: MosaicTool,
    pub brush_radius: u32,
    pub space_pressed: bool,
    pub is_panning: bool,
    pub pointer_vp: Option<(f32, f32)>,
    pub rect_preview: Option<DirtyRect>,
    pub tokens: &'a ThemeTokens,
    pub overlay_active: bool,
}

/// Lightweight per-viewport interior-mutable cache shared across frames so continuous pointer
/// panning and viewport-local coordinate translation survive `cx.notify()` re-renders with zero
/// per-frame layout queries.
#[derive(Clone, Debug)]
pub struct ViewportSessionCache {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    pan_last_pos: Rc<Cell<Option<(f32, f32)>>>,
}

impl Default for ViewportSessionCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ViewportSessionCache {
    pub fn new() -> Self {
        Self {
            bounds: Rc::new(Cell::new(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(0.0), px(0.0)),
            ))),
            pan_last_pos: Rc::new(Cell::new(None)),
        }
    }

    #[cfg(feature = "brush-bench")]
    pub(crate) fn measured_bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    /// Resets any active drag-pan anchor (e.g. when switching documents or opening an overlay).
    pub fn reset_pan(&self) {
        self.pan_last_pos.set(None);
    }
}

/// Callback invoked when viewport dimensions change during layout.
pub type ViewportResizeCallback = Rc<dyn Fn(f32, f32, &mut Window, &mut App)>;

/// Callback invoked on wheel zoom with `(zoom_factor, cursor_vx, cursor_vy)`.
pub type ViewportWheelZoomCallback = Rc<dyn Fn(f32, f32, f32, &mut Window, &mut App)>;

/// Callback invoked on Hand / middle-mouse / `Space`+left-drag panning with `(dx, dy)`.
pub type ViewportPanCallback = Rc<dyn Fn(f32, f32, &mut Window, &mut App)>;

/// Callback invoked on pointer press inside the viewport.
pub type ViewportPointerDownCallback =
    Rc<dyn Fn(MouseButton, (f32, f32), Modifiers, &mut Window, &mut App)>;

/// Callback invoked on pointer movement inside the viewport.
pub type ViewportPointerMoveCallback =
    Rc<dyn Fn((f32, f32), Option<MouseButton>, Modifiers, &mut Window, &mut App)>;

/// Callback invoked on pointer release inside the viewport.
pub type ViewportPointerUpCallback = Rc<dyn Fn(MouseButton, (f32, f32), &mut Window, &mut App)>;

/// Callback hooks wired by `MosaicShell` (or test harnesses) for viewport gestures.
#[derive(Default)]
pub struct ViewportCallbacks {
    /// Persist this across frames on the owning view so continuous panning and bounds stay intact.
    pub session_cache: ViewportSessionCache,
    /// Optional keyboard focus handle for the redaction canvas (`Space` pan focus isolation).
    pub focus_handle: Option<FocusHandle>,
    pub on_resize: Option<ViewportResizeCallback>,
    pub on_wheel_zoom: Option<ViewportWheelZoomCallback>,
    pub on_pan_delta: Option<ViewportPanCallback>,
    pub on_pointer_down: Option<ViewportPointerDownCallback>,
    pub on_pointer_move: Option<ViewportPointerMoveCallback>,
    pub on_pointer_up: Option<ViewportPointerUpCallback>,
}

#[cfg(test)]
fn finish_viewport_element(el: Stateful<Div>) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    el.test_support().into_any_element()
}

#[cfg(not(test))]
fn finish_viewport_element(el: Stateful<Div>) -> AnyElement {
    el.into_any_element()
}

fn viewport_cursor(tool: MosaicTool, space_pressed: bool, is_panning: bool) -> CursorStyle {
    if is_panning {
        CursorStyle::ClosedHand
    } else if space_pressed || tool == MosaicTool::Hand {
        CursorStyle::OpenHand
    } else {
        CursorStyle::Crosshair
    }
}

/// Renders the strictly opaque `.shadow_none()` GPUI redaction viewport (`#5` AC2, AC3).
///
/// Captures layout bounds directly from the normal `canvas` prepaint pass (zero extra layout
/// queries, zero blur shadows) to translate pointer/wheel events into viewport-local coordinates
/// and to paint the BGRA `RenderImage` cleanly inside the viewport bounds.
pub fn render_viewport(props: ViewportRenderProps<'_>, callbacks: ViewportCallbacks) -> AnyElement {
    let tokens = *props.tokens;
    let state_snapshot = props.state.clone();
    let image = props.image;
    let bounds_cell = callbacks.session_cache.bounds.clone();
    if f32::from(bounds_cell.get().size.width) <= 0.0 && state_snapshot.viewport_width > 0.0 {
        bounds_cell.set(Bounds::new(
            point(px(0.0), px(0.0)),
            size(
                px(state_snapshot.viewport_width),
                px(state_snapshot.viewport_height),
            ),
        ));
    }
    let last_pan_pos = callbacks.session_cache.pan_last_pos.clone();

    let bounds_for_canvas = bounds_cell.clone();
    let on_resize = callbacks.on_resize.clone();
    let prev_vp_w = state_snapshot.viewport_width;
    let prev_vp_h = state_snapshot.viewport_height;
    let (dw, dh) = state_snapshot.display_dimensions();
    let border_color = to_gpui_hsla(tokens.border.over(tokens.canvas_bg));

    let image_layer = canvas(
        move |bounds, window, cx| {
            bounds_for_canvas.set(bounds);
            let new_w = f32::from(bounds.size.width);
            let new_h = f32::from(bounds.size.height);
            if ((new_w - prev_vp_w).abs() > 0.5 || (new_h - prev_vp_h).abs() > 0.5)
                && let Some(ref cb) = on_resize
            {
                let cb = cb.clone();
                window.defer(cx, move |window, cx| cb(new_w, new_h, window, cx));
            }
            bounds
        },
        move |bounds, _, window, _cx| {
            let Some(ref render_image) = image else {
                return;
            };
            if dw == 0 || dh == 0 {
                return;
            }
            let image_bounds = Bounds::new(
                point(
                    bounds.origin.x + px(state_snapshot.pan_x),
                    bounds.origin.y + px(state_snapshot.pan_y),
                ),
                size(
                    px(dw as f32 * state_snapshot.zoom),
                    px(dh as f32 * state_snapshot.zoom),
                ),
            );
            #[cfg(feature = "brush-bench")]
            let start = crate::shell::brush_bench::now_ns();
            let _result = window.paint_image(
                bounds,
                image_bounds,
                Corners::all(px(0.0)),
                render_image.clone(),
                0,
                false,
            );
            #[cfg(feature = "brush-bench")]
            crate::shell::brush_bench::painted(
                start,
                bounds,
                window,
                render_image,
                _result.is_ok(),
            );
            // Crisp 1px decorative border around the image edges (zero drop shadow / blur halo).
            let visible_outline = bounds.intersect(&image_bounds);
            if visible_outline.size.width > Pixels::ZERO
                && visible_outline.size.height > Pixels::ZERO
            {
                window.paint_quad(gpui_kit::outline(
                    visible_outline,
                    border_color,
                    gpui_kit::BorderStyle::Solid,
                ));
            }
        },
    )
    .size_full();

    let rect_overlay = if !props.overlay_active {
        props.rect_preview.map(|dirty| {
            let (left, top, width, height) = props.state.source_rect_to_viewport(dirty);
            finish_viewport_element(
                div()
                    .id(VIEWPORT_RECT_PREVIEW_ID)
                    .absolute()
                    .left(px(left))
                    .top(px(top))
                    .w(px(width))
                    .h(px(height))
                    .shadow_none()
                    .border_2()
                    .border_dashed()
                    .border_color(to_gpui_hsla(tokens.accent))
                    .bg(to_gpui_hsla(tokens.selection)),
            )
        })
    } else {
        None
    };

    let brush_overlay = if !props.overlay_active
        && props.tool == MosaicTool::Brush
        && !props.space_pressed
        && !props.is_panning
    {
        props.pointer_vp.map(|(cx_px, cy_px)| {
            let diameter = props
                .state
                .brush_cursor_diameter_px(props.brush_radius)
                .max(4.0);
            let outer_d = diameter + 2.0;
            finish_viewport_element(
                div()
                    .id(VIEWPORT_BRUSH_CURSOR_ID)
                    .absolute()
                    .left(px(cx_px - outer_d * 0.5))
                    .top(px(cy_px - outer_d * 0.5))
                    .w(px(outer_d))
                    .h(px(outer_d))
                    .rounded_full()
                    .shadow_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .border_1()
                    .border_color(to_gpui_hsla(tokens.ink))
                    .child(
                        div()
                            .w(px(diameter))
                            .h(px(diameter))
                            .rounded_full()
                            .shadow_none()
                            .border_1()
                            .border_color(to_gpui_hsla(tokens.on_accent)),
                    ),
            )
        })
    } else {
        None
    };

    let focus_root = callbacks.focus_handle.clone();
    let focus_down_l = callbacks.focus_handle.clone();
    let focus_down_m = callbacks.focus_handle;

    let bounds_wheel = bounds_cell.clone();
    let on_wheel_zoom = callbacks.on_wheel_zoom.clone();

    let bounds_down_l = bounds_cell.clone();
    let on_down_l = callbacks.on_pointer_down.clone();
    let pan_pos_down_l = last_pan_pos.clone();
    let tool = props.tool;
    let space_pressed = props.space_pressed;

    let bounds_down_m = bounds_cell.clone();
    let on_down_m = callbacks.on_pointer_down.clone();
    let pan_pos_down_m = last_pan_pos.clone();

    let bounds_move = bounds_cell.clone();
    let on_move = callbacks.on_pointer_move.clone();
    let on_pan_delta = callbacks.on_pan_delta.clone();
    let pan_pos_move = last_pan_pos.clone();

    let bounds_up_l = bounds_cell.clone();
    let on_up_l = callbacks.on_pointer_up.clone();
    let pan_pos_up_l = last_pan_pos.clone();

    let bounds_up_m = bounds_cell;
    let on_up_m = callbacks.on_pointer_up.clone();
    let pan_pos_up_m = last_pan_pos;

    let cursor = viewport_cursor(props.tool, props.space_pressed, props.is_panning);

    let root = div()
        .id(VIEWPORT_CONTAINER_ID)
        .when_some(focus_root, |this, fh| this.track_focus(&fh))
        .relative()
        .size_full()
        .overflow_hidden()
        .shadow_none()
        .cursor(cursor)
        .bg(to_gpui_hsla(tokens.canvas_bg))
        .on_scroll(move |event: &ScrollEvent, window, cx| {
            if let Some(factor) = wheel_zoom_factor(&event.delta)
                && let Some(ref cb) = on_wheel_zoom
            {
                let origin = bounds_wheel.get().origin;
                let vx = f32::from(event.position.x - origin.x);
                let vy = f32::from(event.position.y - origin.y);
                cb(factor, vx, vy, window, cx);
            }
        })
        .on_mouse_down(
            MouseButton::Left,
            move |event: &MouseDownEvent, window, cx| {
                if let Some(ref fh) = focus_down_l {
                    fh.focus(window, cx);
                }
                let origin = bounds_down_l.get().origin;
                let pos = (
                    f32::from(event.position.x - origin.x),
                    f32::from(event.position.y - origin.y),
                );
                if should_start_pan(MouseButton::Left, tool, space_pressed) {
                    pan_pos_down_l.set(Some(pos));
                }
                if let Some(ref cb) = on_down_l {
                    cb(MouseButton::Left, pos, event.modifiers, window, cx);
                }
            },
        )
        .on_mouse_down(
            MouseButton::Middle,
            move |event: &MouseDownEvent, window, cx| {
                if let Some(ref fh) = focus_down_m {
                    fh.focus(window, cx);
                }
                let origin = bounds_down_m.get().origin;
                let pos = (
                    f32::from(event.position.x - origin.x),
                    f32::from(event.position.y - origin.y),
                );
                pan_pos_down_m.set(Some(pos));
                if let Some(ref cb) = on_down_m {
                    cb(MouseButton::Middle, pos, event.modifiers, window, cx);
                }
            },
        )
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            let origin = bounds_move.get().origin;
            let pos = (
                f32::from(event.position.x - origin.x),
                f32::from(event.position.y - origin.y),
            );
            if let Some(prev) = pan_pos_move.get() {
                if event.pressed_button.is_some() {
                    pan_pos_move.set(Some(pos));
                    if let Some(ref cb) = on_pan_delta {
                        cb(pos.0 - prev.0, pos.1 - prev.1, window, cx);
                    }
                } else {
                    pan_pos_move.set(None);
                }
            }
            if let Some(ref cb) = on_move {
                cb(pos, event.pressed_button, event.modifiers, window, cx);
            }
        })
        .on_mouse_up(
            MouseButton::Left,
            move |event: &MouseUpEvent, window, cx| {
                pan_pos_up_l.set(None);
                if let Some(ref cb) = on_up_l {
                    let origin = bounds_up_l.get().origin;
                    let pos = (
                        f32::from(event.position.x - origin.x),
                        f32::from(event.position.y - origin.y),
                    );
                    cb(MouseButton::Left, pos, window, cx);
                }
            },
        )
        .on_mouse_up(
            MouseButton::Middle,
            move |event: &MouseUpEvent, window, cx| {
                pan_pos_up_m.set(None);
                if let Some(ref cb) = on_up_m {
                    let origin = bounds_up_m.get().origin;
                    let pos = (
                        f32::from(event.position.x - origin.x),
                        f32::from(event.position.y - origin.y),
                    );
                    cb(MouseButton::Middle, pos, window, cx);
                }
            },
        )
        .child(image_layer)
        .when_some(rect_overlay, |this, overlay| this.child(overlay))
        .when_some(brush_overlay, |this, cursor_el| this.child(cursor_el));

    finish_viewport_element(root)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, MouseButton,
        ParentElement as _, Render, ScrollDelta, Styled as _, TestAppContext, Window, base::Root,
        div, point, px, size, test::TestWindowExt as _,
    };
    use mosaic_core::{
        mosaic_types::{DirtyRect, MosaicTool, SourcePoint, ZOOM_MAX, ZOOM_MIN},
        theme::ThemeTokens,
    };

    use super::{
        VIEWPORT_BRUSH_CURSOR_ID, VIEWPORT_CONTAINER_ID, VIEWPORT_RECT_PREVIEW_ID,
        ViewportCallbacks, ViewportRenderProps, ViewportSessionCache, ViewportState,
        build_gpui_render_image, build_gpui_render_image_from_bgra,
        build_gpui_render_image_rotated, render_viewport, should_start_pan, wheel_zoom_factor,
    };

    #[test]
    fn set_document_auto_fits_on_switch_and_respects_rotation() {
        let mut vp = ViewportState::new(1000, 500);
        vp.fit_to_viewport(800.0, 600.0);
        vp.zoom_at_cursor(3.0, 400.0, 300.0);
        assert!(!vp.is_fitted);

        // Switching document resets to fitted and computes new display dimensions
        vp.set_document(3000, 1500, 1);
        assert!(vp.is_fitted);
        assert_eq!(vp.display_dimensions(), (1500, 3000));
        assert!(vp.zoom < 1.0);
    }

    #[test]
    fn fit_to_viewport_and_resize_preserve_fitted_vs_manual_zoom() {
        let mut vp = ViewportState::new(2000, 1000);
        vp.fit_to_viewport(1000.0, 600.0);
        assert!(vp.is_fitted);
        assert!(vp.zoom >= ZOOM_MIN && vp.zoom <= 1.0);
        let fitted_zoom_1 = vp.zoom;
        let (dw, dh) = vp.display_dimensions();
        assert!((vp.pan_x - (1000.0 - dw as f32 * vp.zoom) * 0.5).abs() < 1e-3);
        assert!((vp.pan_y - (600.0 - dh as f32 * vp.zoom) * 0.5).abs() < 1e-3);

        // Resizing while fitted auto re-fits
        vp.on_viewport_resize(500.0, 300.0);
        assert!(vp.is_fitted);
        assert!(vp.zoom < fitted_zoom_1);

        // Manual pan/zoom disables is_fitted and resize preserves pan/zoom
        vp.zoom_at_cursor(2.0, 250.0, 150.0);
        assert!(!vp.is_fitted);
        vp.pan_by(24.0, -16.0);
        let saved = (vp.zoom, vp.pan_x, vp.pan_y);
        vp.on_viewport_resize(1200.0, 800.0);
        assert!(!vp.is_fitted);
        assert_eq!((vp.zoom, vp.pan_x, vp.pan_y), saved);
        assert_eq!((vp.viewport_width, vp.viewport_height), (1200.0, 800.0));
    }

    #[test]
    fn zoom_at_cursor_keeps_source_pixel_stationary_and_clamps_bounds() {
        let mut vp = ViewportState::new(1600, 1200);
        vp.fit_to_viewport(800.0, 600.0);
        let cursor = (312.5, 241.0);
        let before = vp.viewport_to_source(cursor.0, cursor.1);

        vp.zoom_at_cursor(2.5, cursor.0, cursor.1);
        let after = vp.viewport_to_source(cursor.0, cursor.1);
        assert!((before.x - after.x).abs() < 1e-3);
        assert!((before.y - after.y).abs() < 1e-3);
        assert!(!vp.is_fitted);

        vp.zoom_at_cursor(99.0, cursor.0, cursor.1);
        assert!((vp.zoom - ZOOM_MAX).abs() < 1e-6);
        vp.zoom_at_cursor(0.001, cursor.0, cursor.1);
        assert!((vp.zoom - ZOOM_MIN).abs() < 1e-6);

        vp.zoom_at_cursor(1.0, 400.0, 300.0);
        vp.zoom_in_step();
        assert!(vp.zoom > 1.0);
        let zoomed_in = vp.zoom;
        vp.zoom_out_step();
        assert!(vp.zoom < zoomed_in);
    }

    #[test]
    fn coordinate_transforms_invert_cleanly_across_all_four_rotations() {
        let samples = [
            SourcePoint::new(0.0, 0.0),
            SourcePoint::new(400.0, 200.0),
            SourcePoint::new(123.5, 78.25),
            SourcePoint::new(399.0, 1.5),
        ];

        for rot in 0..4u8 {
            let mut vp = ViewportState::new(400, 200);
            vp.set_rotation_quarter_turns(rot);
            let expected_dims = if rot % 2 == 1 { (200, 400) } else { (400, 200) };
            assert_eq!(vp.display_dimensions(), expected_dims);

            vp.fit_to_viewport(900.0, 700.0);
            vp.zoom_at_cursor(1.75, 410.0, 320.0);
            vp.pan_by(-35.0, 18.0);

            for src in samples {
                let (vx, vy) = vp.source_to_viewport(src.x, src.y);
                let roundtrip = vp.viewport_to_source(vx, vy);
                assert!(
                    (roundtrip.x - src.x).abs() < 1e-3 && (roundtrip.y - src.y).abs() < 1e-3,
                    "rotation {rot}: src={src:?} -> vp=({vx},{vy}) -> rt={roundtrip:?}"
                );
            }
        }
    }

    #[test]
    fn nearest_neighbor_and_brush_cursor_diameter_rules() {
        let mut vp = ViewportState::new(800, 600);
        vp.zoom = 0.99;
        assert!(!vp.should_use_nearest_neighbor());
        vp.zoom = 1.0;
        assert!(vp.should_use_nearest_neighbor());
        vp.zoom = 2.5;
        assert!(vp.should_use_nearest_neighbor());
        assert!((vp.brush_cursor_diameter_px(40) - 200.0).abs() < 1e-4);
    }

    #[test]
    fn rect_preview_ignores_tiny_clicks_snaps_to_block_grid_and_clips_bounds() {
        let mut vp = ViewportState::new(100, 100);
        vp.viewport_width = 500.0;
        vp.viewport_height = 500.0;
        vp.zoom = 2.0;
        vp.pan_x = 100.0;
        vp.pan_y = 100.0;

        // < 3px viewport drag ignored
        assert_eq!(
            vp.rect_preview_source((120.0, 120.0), (122.9, 122.0), 16),
            None
        );

        // >= 3px drag snaps outward to (0,0)-anchored 16px block grid
        let preview = vp
            .rect_preview_source((126.0, 134.0), (190.0, 200.0), 16)
            .expect("snapped preview");
        assert_eq!(preview, DirtyRect::new(0, 16, 48, 48));

        // Out-of-bounds drag clips strictly to image bounds [0, 100)
        let clipped = vp
            .rect_preview_source((260.0, 260.0), (420.0, 420.0), 16)
            .expect("clipped preview");
        assert_eq!(clipped, DirtyRect::new(80, 80, 20, 20));
        assert!(clipped.right() <= 100 && clipped.bottom() <= 100);

        // Completely outside image bounds returns None
        assert_eq!(vp.rect_preview_source((0.0, 0.0), (50.0, 50.0), 16), None);
    }

    #[test]
    fn build_gpui_render_image_swaps_rgba_to_bgra_and_supports_rotation() {
        assert!(build_gpui_render_image(0, 10, &[]).is_none());
        assert!(build_gpui_render_image(2, 2, &[0u8; 4]).is_none());
        assert!(build_gpui_render_image_from_bgra(2, 2, vec![0u8; 4]).is_none());

        let rgba = [
            10, 20, 30, 255, // (0, 0): R=10, G=20, B=30, A=255
            200, 150, 50, 128, // (1, 0): R=200, G=150, B=50, A=128
        ];
        let render_img = build_gpui_render_image(2, 1, &rgba).expect("valid RenderImage");
        let bytes = render_img.as_bytes(0).expect("frame 0 bytes");
        assert_eq!(bytes, &[30, 20, 10, 255, 50, 150, 200, 128]);

        let bgra = vec![30, 20, 10, 255, 50, 150, 200, 128];
        let fast_img = build_gpui_render_image_from_bgra(2, 1, bgra.clone()).expect("fast BGRA");
        assert_eq!(fast_img.as_bytes(0).expect("frame 0"), bgra.as_slice());

        // 90° CW rotation of 2x1 -> 1x2 BGRA
        let rot90 = build_gpui_render_image_rotated(2, 1, &rgba, 1).expect("rot90");
        assert_eq!(rot90.size(0).width.0, 1);
        assert_eq!(rot90.size(0).height.0, 2);
        assert_eq!(
            rot90.as_bytes(0).expect("rot90 bytes"),
            &[30, 20, 10, 255, 50, 150, 200, 128]
        );
    }

    #[test]
    fn pan_activation_and_wheel_zoom_helpers() {
        assert!(should_start_pan(
            MouseButton::Middle,
            MosaicTool::Rect,
            false
        ));
        assert!(should_start_pan(MouseButton::Left, MosaicTool::Hand, false));
        assert!(should_start_pan(MouseButton::Left, MosaicTool::Rect, true));
        assert!(!should_start_pan(
            MouseButton::Left,
            MosaicTool::Rect,
            false
        ));
        assert!(!should_start_pan(
            MouseButton::Left,
            MosaicTool::Brush,
            false
        ));

        assert!(wheel_zoom_factor(&ScrollDelta::Lines(point(0.0, 3.0))).unwrap() > 1.0);
        assert!(wheel_zoom_factor(&ScrollDelta::Lines(point(0.0, -3.0))).unwrap() < 1.0);
        assert!(wheel_zoom_factor(&ScrollDelta::Lines(point(0.0, 0.0))).is_none());
    }

    struct ViewportHarness {
        state: ViewportState,
        session_cache: ViewportSessionCache,
        tool: MosaicTool,
        brush_radius: u32,
        pointer_vp: Option<(f32, f32)>,
        rect_preview: Option<DirtyRect>,
        image: Option<std::sync::Arc<gpui_kit::RenderImage>>,
        wheel_hits: Rc<Cell<usize>>,
    }

    impl Render for ViewportHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let weak_zoom = cx.weak_entity();
            let weak_pan = cx.weak_entity();
            let wheel_hits = self.wheel_hits.clone();
            let callbacks = ViewportCallbacks {
                session_cache: self.session_cache.clone(),
                on_wheel_zoom: Some(Rc::new(move |factor, vx, vy, _window, cx| {
                    wheel_hits.set(wheel_hits.get() + 1);
                    let _ = weak_zoom.update(cx, |this, cx| {
                        this.state.zoom_at_cursor(this.state.zoom * factor, vx, vy);
                        cx.notify();
                    });
                })),
                on_pan_delta: Some(Rc::new(move |dx, dy, _window, cx| {
                    let _ = weak_pan.update(cx, |this, cx| {
                        this.state.pan_by(dx, dy);
                        cx.notify();
                    });
                })),
                ..ViewportCallbacks::default()
            };

            div()
                .id("viewport-harness-root")
                .size_full()
                .child(render_viewport(
                    ViewportRenderProps {
                        state: &self.state,
                        image: self.image.clone(),
                        tool: self.tool,
                        brush_radius: self.brush_radius,
                        space_pressed: false,
                        is_panning: false,
                        pointer_vp: self.pointer_vp,
                        rect_preview: self.rect_preview,
                        tokens: &tokens,
                        overlay_active: false,
                    },
                    callbacks,
                ))
        }
    }

    #[gpui_kit::test]
    fn seam3_viewport_renders_rect_preview_brush_cursor_and_wheel_zooms(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let rgba = vec![128u8; 64 * 64 * 4];
        let image = build_gpui_render_image(64, 64, &rgba);
        let wheel_hits = Rc::new(Cell::new(0usize));
        let hits_clone = wheel_hits.clone();
        let mut harness_entity = None;

        let window_handle = cx.open_window(size(px(800.0), px(600.0)), |window, cx| {
            let view = cx.new(|_| {
                let mut state = ViewportState::new(64, 64);
                state.fit_to_viewport(800.0, 600.0);
                ViewportHarness {
                    state,
                    session_cache: ViewportSessionCache::new(),
                    tool: MosaicTool::Rect,
                    brush_radius: 24,
                    pointer_vp: Some((400.0, 300.0)),
                    rect_preview: Some(DirtyRect::new(0, 0, 32, 32)),
                    image,
                    wheel_hits: hits_clone,
                }
            });
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("harness mounted");

        cx.update_window(window_handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(VIEWPORT_CONTAINER_ID).visible());
            assert!(window.find(VIEWPORT_RECT_PREVIEW_ID).visible());
            assert!(window.try_find(VIEWPORT_BRUSH_CURSOR_ID).is_none());

            harness.update(cx, |this, cx| {
                this.tool = MosaicTool::Brush;
                this.rect_preview = None;
                cx.notify();
            });
            window.render_frame(cx);
            let brush_bounds = window.find(VIEWPORT_BRUSH_CURSOR_ID).bounds();
            let expected_outer = harness.read(cx).state.brush_cursor_diameter_px(24) + 2.0;
            assert!((f32::from(brush_bounds.size.width) - expected_outer).abs() < 1.5);

            let zoom_before = harness.read(cx).state.zoom;
            window.scroll(
                VIEWPORT_CONTAINER_ID,
                ScrollDelta::Lines(point(0.0, 3.0)),
                cx,
            );
            assert_eq!(wheel_hits.get(), 1);
            assert!(harness.read(cx).state.zoom > zoom_before);

            // Hand-tool drag pans across multiple frames cleanly via persisted session_cache
            harness.update(cx, |this, cx| {
                this.tool = MosaicTool::Hand;
                cx.notify();
            });
            window.render_frame(cx);
            let pan_before = (harness.read(cx).state.pan_x, harness.read(cx).state.pan_y);
            window.drag(point(px(200.0), px(200.0)), point(px(260.0), px(240.0)), cx);
            let pan_after = (harness.read(cx).state.pan_x, harness.read(cx).state.pan_y);
            assert!(
                (pan_after.0 - pan_before.0 - 60.0).abs() < 2.0
                    && (pan_after.1 - pan_before.1 - 40.0).abs() < 2.0,
                "expected Hand drag pan delta (60, 40), got ({}, {})",
                pan_after.0 - pan_before.0,
                pan_after.1 - pan_before.1
            );
        })
        .unwrap();
    }
}
