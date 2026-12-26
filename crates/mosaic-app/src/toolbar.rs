//! Adaptive `40px` editing toolbar with `900px`-safe tier degradation, crisp single-layer
//! high-contrast sliders, flat opaque overflow `Popover`, and Seam 3 layout regression tests
//! (`#5` AC4, AC5).

#![allow(dead_code)]

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::{
    Anchor, AnyElement, App, Bounds, Div, FocusHandle, FontWeight, InteractiveElement as _,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement as _, Pixels, Role, Stateful, StatefulInteractiveElement as _, Styled as _,
    Window, canvas,
    component::{
        Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        popover::Popover,
    },
    div, point,
    prelude::FluentBuilder as _,
    px, size,
};
use mosaic_core::{
    mosaic_types::{
        BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, BRUSH_RADIUS_MAX, BRUSH_RADIUS_MIN, MosaicTool,
        step_brush_radius,
    },
    theme::{META_PX, RADIUS_CARD, RADIUS_CONTROL, TOOLBAR_HEIGHT, ThemeTokens},
};

use crate::theme_bridge::to_gpui_hsla;

/// Stable element IDs for toolbar containers, controls, sliders, and overflow popover.
pub const TOOLBAR_CONTAINER_ID: &str = "mosaic-command-toolbar";
pub const TOOLBAR_CONTENT_ID: &str = "mosaic-command-toolbar-content";
pub const TOOLBAR_TOOL_RECT_ID: &str = "toolbar-tool-rect";
pub const TOOLBAR_TOOL_BRUSH_ID: &str = "toolbar-tool-brush";
pub const TOOLBAR_TOOL_HAND_ID: &str = "toolbar-tool-hand";
pub const TOOLBAR_BLOCK_DEC_ID: &str = "toolbar-slider-block-dec";
pub const TOOLBAR_BLOCK_TRACK_ID: &str = "toolbar-slider-block-track";
pub const TOOLBAR_BLOCK_INC_ID: &str = "toolbar-slider-block-inc";
pub const TOOLBAR_BRUSH_DEC_ID: &str = "toolbar-slider-brush-dec";
pub const TOOLBAR_BRUSH_TRACK_ID: &str = "toolbar-slider-brush-track";
pub const TOOLBAR_BRUSH_INC_ID: &str = "toolbar-slider-brush-inc";
pub const TOOLBAR_RESET_SIZES_ID: &str = "toolbar-reset-sizes";
pub const TOOLBAR_UNDO_ID: &str = "toolbar-undo";
pub const TOOLBAR_REDO_ID: &str = "toolbar-redo";
pub const TOOLBAR_ROTATE_CCW_ID: &str = "toolbar-rotate-ccw";
pub const TOOLBAR_ROTATE_CW_ID: &str = "toolbar-rotate-cw";
pub const TOOLBAR_EXPORT_ID: &str = "toolbar-export";
pub const TOOLBAR_SAVE_AS_ID: &str = "toolbar-save-as";
pub const TOOLBAR_EXPORT_ALL_ID: &str = "toolbar-export-all";
pub const TOOLBAR_OVERFLOW_POPOVER_ID: &str = "toolbar-overflow-popover";
pub const TOOLBAR_OVERFLOW_TRIGGER_ID: &str = "toolbar-overflow-trigger";
pub const TOOLBAR_OVERFLOW_PANEL_ID: &str = "toolbar-overflow-panel";

/// Responsive density tiers for Mosaic's `40px` command toolbar (`DESIGN.md` & `#5` AC5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarTier {
    /// Full descriptive labels + widest slider tracks + all actions inline.
    FullLabels,
    /// Compact short labels + medium slider tracks + all actions inline.
    CompactLabels,
    /// Icon-only buttons with tooltips/accessible labels + compact sliders + all actions inline.
    IconsOnly,
    /// Narrow-pane safe tier (`660px` at `900×600` with `240px` sidebar): core tools, sliders,
    /// Undo/Redo, and Export stay inline; secondary actions move into a flat opaque `Popover`.
    OverflowMenu,
}

/// Selects the widest non-overflowing [`ToolbarTier`] for the measured available pane width and
/// active redaction tool (Brush mode adds the Brush Radius slider so its thresholds are higher).
pub fn select_toolbar_tier(available_width: f32, tool: MosaicTool) -> ToolbarTier {
    let width = if available_width.is_finite() {
        available_width.max(0.0)
    } else {
        0.0
    };
    let (full_min, compact_min, icons_min) = match tool {
        MosaicTool::Brush => (1180.0, 960.0, 780.0),
        MosaicTool::Rect | MosaicTool::Hand => (980.0, 780.0, 620.0),
    };

    if width >= full_min {
        ToolbarTier::FullLabels
    } else if width >= compact_min {
        ToolbarTier::CompactLabels
    } else if width >= icons_min {
        ToolbarTier::IconsOnly
    } else {
        ToolbarTier::OverflowMenu
    }
}

/// Linearly maps a slider track local X coordinate into `[min, max]` with clean clamping.
pub fn slider_value_from_x(local_x: f32, track_width: f32, min: u32, max: u32) -> u32 {
    if max <= min || !track_width.is_finite() || track_width <= 0.0 || !local_x.is_finite() {
        return min;
    }
    let ratio = (local_x / track_width).clamp(0.0, 1.0);
    let span = (max - min) as f32;
    (min + (ratio * span).round() as u32).clamp(min, max)
}

/// Snapshot of document & editing state driving the `40px` adaptive toolbar.
pub struct ToolbarProps<'a> {
    pub available_width: f32,
    pub tool: MosaicTool,
    pub block_size: u32,
    pub brush_radius: u32,
    pub at_default_sizes: bool,
    pub has_active_doc: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    pub can_rotate: bool,
    pub can_export: bool,
    pub can_export_all: bool,
    pub export_in_progress: bool,
    pub tokens: &'a ThemeTokens,
}

/// Callback invoked when a toolbar command button is activated.
pub type ToolbarActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback invoked when the active redaction tool changes.
pub type ToolSelectCallback = Rc<dyn Fn(MosaicTool, &mut Window, &mut App)>;

/// Callback invoked when a per-document mosaic size slider value changes.
pub type SliderChangeCallback = Rc<dyn Fn(u32, &mut Window, &mut App)>;

/// Per-slider bounds, focus handle, and drag-state cache so continuous slider dragging and
/// keyboard focus (`Space` / arrow keys) survive `cx.notify()` re-renders without per-frame layout
/// queries.
#[derive(Clone, Debug)]
struct SliderInteractionCache {
    bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging: Rc<Cell<bool>>,
    focus_handle: Option<FocusHandle>,
}

impl Default for SliderInteractionCache {
    fn default() -> Self {
        Self {
            bounds: Rc::new(Cell::new(Bounds::new(
                point(px(0.0), px(0.0)),
                size(px(0.0), px(22.0)),
            ))),
            dragging: Rc::new(Cell::new(false)),
            focus_handle: None,
        }
    }
}

/// Persisted toolbar slider interaction cache shared across frames by `MosaicShell`.
#[derive(Clone, Debug, Default)]
pub struct ToolbarSessionCache {
    block: SliderInteractionCache,
    brush: SliderInteractionCache,
}

impl ToolbarSessionCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a session cache carrying dedicated keyboard focus handles for both slider tracks.
    pub fn with_focus_handles(block_focus: FocusHandle, brush_focus: FocusHandle) -> Self {
        Self {
            block: SliderInteractionCache {
                focus_handle: Some(block_focus),
                ..SliderInteractionCache::default()
            },
            brush: SliderInteractionCache {
                focus_handle: Some(brush_focus),
                ..SliderInteractionCache::default()
            },
        }
    }

    pub fn block_slider_focus(&self) -> Option<&FocusHandle> {
        self.block.focus_handle.as_ref()
    }

    pub fn brush_slider_focus(&self) -> Option<&FocusHandle> {
        self.brush.focus_handle.as_ref()
    }
}

/// Callback closures for toolbar tools, sliders, history, transform, and export actions.
#[derive(Default)]
pub struct ToolbarCallbacks {
    /// Persist this across frames on the owning view so continuous slider dragging survives re-renders.
    pub session_cache: ToolbarSessionCache,
    pub on_select_tool: Option<ToolSelectCallback>,
    pub on_change_block_size: Option<SliderChangeCallback>,
    pub on_change_brush_radius: Option<SliderChangeCallback>,
    pub on_reset_sizes: Option<ToolbarActionCallback>,
    pub on_undo: Option<ToolbarActionCallback>,
    pub on_redo: Option<ToolbarActionCallback>,
    pub on_rotate_ccw: Option<ToolbarActionCallback>,
    pub on_rotate_cw: Option<ToolbarActionCallback>,
    pub on_export: Option<ToolbarActionCallback>,
    pub on_save_as: Option<ToolbarActionCallback>,
    pub on_export_all: Option<ToolbarActionCallback>,
}

#[cfg(test)]
fn finish_toolbar_element(el: Stateful<Div>) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    el.test_support().into_any_element()
}

#[cfg(not(test))]
fn finish_toolbar_element(el: Stateful<Div>) -> AnyElement {
    el.into_any_element()
}

#[cfg(test)]
fn finish_focusable_toolbar_element(
    el: Stateful<Div>,
    focus_handle: Option<FocusHandle>,
    tab_stop: bool,
) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    let observed = el.test_support();
    match focus_handle {
        Some(fh) => observed
            .track_focus(&fh.tab_stop(tab_stop))
            .into_any_element(),
        None => observed.into_any_element(),
    }
}

#[cfg(not(test))]
fn finish_focusable_toolbar_element(
    el: Stateful<Div>,
    focus_handle: Option<FocusHandle>,
    tab_stop: bool,
) -> AnyElement {
    match focus_handle {
        Some(fh) => el.track_focus(&fh.tab_stop(tab_stop)).into_any_element(),
        None => el.into_any_element(),
    }
}

fn vertical_divider(tokens: &ThemeTokens) -> AnyElement {
    div()
        .w(px(1.0))
        .h(px(18.0))
        .mx(px(2.0))
        .flex_shrink_0()
        .bg(to_gpui_hsla(tokens.divider))
        .into_any_element()
}

struct SliderSpec<'a> {
    label: &'static str,
    aria_name: &'static str,
    dec_id: &'static str,
    track_id: &'static str,
    inc_id: &'static str,
    value: u32,
    min: u32,
    max: u32,
    track_width: f32,
    value_width: f32,
    disabled: bool,
    use_ten_percent_step: bool,
    tokens: &'a ThemeTokens,
}

fn render_size_slider(
    spec: SliderSpec<'_>,
    cache: SliderInteractionCache,
    on_change: Option<SliderChangeCallback>,
) -> AnyElement {
    let tokens = *spec.tokens;
    let clamped = spec.value.clamp(spec.min, spec.max);
    let span = (spec.max.saturating_sub(spec.min)).max(1) as f32;
    let ratio = ((clamped - spec.min) as f32 / span).clamp(0.0, 1.0);
    let fill_w = (ratio * spec.track_width).clamp(0.0, spec.track_width);
    let thumb_size = 12.0f32;
    let thumb_left =
        (fill_w - thumb_size * 0.5).clamp(0.0, (spec.track_width - thumb_size).max(0.0));

    let active_fill = if spec.disabled {
        to_gpui_hsla(tokens.muted)
    } else {
        to_gpui_hsla(tokens.accent)
    };
    let track_bg = to_gpui_hsla(tokens.control_edge);
    let thumb_border = to_gpui_hsla(tokens.on_accent);
    let label_color = to_gpui_hsla(tokens.muted);
    let value_color = if spec.disabled {
        to_gpui_hsla(tokens.muted)
    } else {
        to_gpui_hsla(tokens.ink)
    };

    let dec_val = if spec.use_ten_percent_step {
        step_brush_radius(clamped, false)
    } else {
        clamped.saturating_sub(1).max(spec.min)
    };
    let inc_val = if spec.use_ten_percent_step {
        step_brush_radius(clamped, true)
    } else {
        clamped.saturating_add(1).min(spec.max)
    };

    let cb_dec = on_change.clone();
    let cb_inc = on_change.clone();
    let cb_down = on_change.clone();
    let cb_move = on_change.clone();
    let cb_key = on_change;

    let bounds_cell = cache.bounds;
    if f32::from(bounds_cell.get().size.width) <= 0.0 {
        bounds_cell.set(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(spec.track_width), px(22.0)),
        ));
    }
    let dragging = cache.dragging;
    let focus_track = cache.focus_handle.clone();
    let focus_down = cache.focus_handle;

    let bounds_canvas = bounds_cell.clone();
    let bounds_down = bounds_cell.clone();
    let bounds_move = bounds_cell;
    let drag_down = dragging.clone();
    let drag_move = dragging.clone();
    let drag_up = dragging;

    let min = spec.min;
    let max = spec.max;
    let disabled = spec.disabled;
    let fallback_w = spec.track_width;

    let track_el = finish_focusable_toolbar_element(
        div()
            .id(spec.track_id)
            .role(Role::Slider)
            .aria_label(spec.aria_name)
            .relative()
            .w(px(spec.track_width))
            .h(px(22.0))
            .flex()
            .flex_shrink_0()
            .items_center()
            .cursor_default()
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if disabled || event.keystroke.modifiers.modified() {
                    return;
                }
                let next = match event.keystroke.key.as_str() {
                    "left" | "down" => Some(dec_val),
                    "right" | "up" => Some(inc_val),
                    "space" | "enter" => Some(if clamped < max { inc_val } else { dec_val }),
                    _ => None,
                };
                if let Some(val) = next {
                    cx.stop_propagation();
                    if let Some(ref cb) = cb_key {
                        cb(val, window, cx);
                    }
                }
            })
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    if disabled {
                        return;
                    }
                    if let Some(ref fh) = focus_down {
                        fh.focus(window, cx);
                    }
                    drag_down.set(true);
                    let b = bounds_down.get();
                    let w = f32::from(b.size.width).max(fallback_w);
                    let local_x = f32::from(event.position.x - b.origin.x);
                    let next = slider_value_from_x(local_x, w, min, max);
                    if let Some(ref cb) = cb_down {
                        cb(next, window, cx);
                    }
                },
            )
            .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                if disabled || !drag_move.get() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    drag_move.set(false);
                    return;
                }
                let b = bounds_move.get();
                let w = f32::from(b.size.width).max(fallback_w);
                let local_x = f32::from(event.position.x - b.origin.x);
                let next = slider_value_from_x(local_x, w, min, max);
                if let Some(ref cb) = cb_move {
                    cb(next, window, cx);
                }
            })
            .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, _, _| {
                drag_up.set(false);
            })
            .child(
                canvas(
                    move |bounds, _, _| {
                        bounds_canvas.set(bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            // Single-layer crisp track (`tokens.control_edge`, zero compounded opacity)
            .child(
                div()
                    .w_full()
                    .h(px(6.0))
                    .rounded_full()
                    .bg(track_bg)
                    .child(div().h_full().w(px(fill_w)).rounded_full().bg(active_fill)),
            )
            .child(
                div()
                    .absolute()
                    .left(px(thumb_left))
                    .w(px(thumb_size))
                    .h(px(thumb_size))
                    .rounded_full()
                    .shadow_none()
                    .bg(active_fill)
                    .border_1()
                    .border_color(thumb_border),
            ),
        focus_track,
        !disabled,
    );

    let dec_btn = Button::new(spec.dec_id)
        .ghost()
        .xsmall()
        .compact()
        .icon(Icon::new(IconName::Minus).xsmall())
        .accessibility_label(format!("减小{}", spec.aria_name))
        .tooltip(format!("减小{}", spec.aria_name))
        .disabled(disabled || clamped <= min)
        .on_click(move |_, window, cx| {
            if let Some(ref cb) = cb_dec {
                cb(dec_val, window, cx);
            }
        });

    let inc_btn = Button::new(spec.inc_id)
        .ghost()
        .xsmall()
        .compact()
        .icon(Icon::new(IconName::Plus).xsmall())
        .accessibility_label(format!("增大{}", spec.aria_name))
        .tooltip(format!("增大{}", spec.aria_name))
        .disabled(disabled || clamped >= max)
        .on_click(move |_, window, cx| {
            if let Some(ref cb) = cb_inc {
                cb(inc_val, window, cx);
            }
        });

    div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(3.0))
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(META_PX))
                .font_weight(FontWeight::NORMAL)
                .text_color(label_color)
                .child(spec.label),
        )
        .child(dec_btn)
        .child(track_el)
        .child(inc_btn)
        .child(
            div()
                .w(px(spec.value_width))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .text_size(px(META_PX))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(clamped.to_string()),
        )
        .into_any_element()
}

struct ToolButtonSpec<'a> {
    id: &'static str,
    icon: IconName,
    label: &'static str,
    tooltip: &'static str,
    show_label: bool,
    selected: bool,
    disabled: bool,
    tokens: &'a ThemeTokens,
    tool: MosaicTool,
}

fn tool_button(spec: ToolButtonSpec<'_>, on_select: Option<ToolSelectCallback>) -> AnyElement {
    let selected_bg = to_gpui_hsla(
        spec.tokens
            .selection
            .over(spec.tokens.bar_bg.over(spec.tokens.window_bg)),
    );
    let accent_text = to_gpui_hsla(spec.tokens.accent_text);
    let ink = to_gpui_hsla(spec.tokens.ink);
    let tool = spec.tool;

    Button::new(spec.id)
        .ghost()
        .xsmall()
        .compact()
        .icon(Icon::new(spec.icon).xsmall())
        .when(spec.show_label, |btn| btn.label(spec.label))
        .accessibility_label(spec.tooltip)
        .tooltip(spec.tooltip)
        .selected(spec.selected)
        .disabled(spec.disabled)
        .text_color(if spec.selected { accent_text } else { ink })
        .when(spec.selected, |btn| {
            btn.bg(selected_bg).font_weight(FontWeight::SEMIBOLD)
        })
        .on_click(move |_, window, cx| {
            if let Some(ref cb) = on_select {
                cb(tool, window, cx);
            }
        })
        .into_any_element()
}

struct ActionButtonSpec<'a> {
    id: &'static str,
    icon: IconName,
    label: Option<&'static str>,
    tooltip: &'static str,
    disabled: bool,
    primary: bool,
    tokens: &'a ThemeTokens,
}

fn action_button(
    spec: ActionButtonSpec<'_>,
    on_click: Option<ToolbarActionCallback>,
) -> AnyElement {
    let mut btn = Button::new(spec.id)
        .xsmall()
        .compact()
        .icon(Icon::new(spec.icon).xsmall())
        .accessibility_label(spec.tooltip)
        .tooltip(spec.tooltip)
        .disabled(spec.disabled);

    if spec.primary {
        btn = btn
            .primary()
            .text_color(to_gpui_hsla(spec.tokens.on_accent))
            .font_weight(FontWeight::SEMIBOLD);
    } else {
        btn = btn.ghost().text_color(to_gpui_hsla(spec.tokens.ink));
    }

    if let Some(text) = spec.label {
        btn = btn.label(text);
    }

    btn.on_click(move |_, window, cx| {
        if let Some(ref cb) = on_click {
            cb(window, cx);
        }
    })
    .into_any_element()
}

fn overflow_menu_row(
    id: &'static str,
    icon: IconName,
    label: &'static str,
    disabled: bool,
    tokens: &ThemeTokens,
    on_select: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(Icon::new(icon).xsmall())
        .label(label)
        .accessibility_label(label)
        .disabled(disabled)
        .w_full()
        .h(px(28.0))
        .px_2()
        .rounded(px(RADIUS_CONTROL))
        .justify_start()
        .text_size(px(META_PX))
        .text_color(to_gpui_hsla(tokens.ink))
        .on_click(move |_, window, cx| on_select(window, cx))
        .into_any_element()
}

/// Renders Mosaic's `40px` adaptive editing toolbar (`DESIGN.md` & `#5` AC4, AC5).
///
/// Guarantees zero horizontal clipping or overflow down to `900×600` (including Brush mode with
/// the `240px` sidebar open = `660px` available pane width) by progressively degrading through
/// `FullLabels -> CompactLabels -> IconsOnly -> OverflowMenu`.
pub fn render_toolbar(props: ToolbarProps<'_>, callbacks: ToolbarCallbacks) -> AnyElement {
    let tokens = *props.tokens;
    let tier = select_toolbar_tier(props.available_width, props.tool);
    let disabled = !props.has_active_doc;

    let show_tool_labels = matches!(tier, ToolbarTier::FullLabels | ToolbarTier::CompactLabels);
    let (block_label, brush_label, track_w) = match tier {
        ToolbarTier::FullLabels => ("颗粒大小", "笔刷大小", 68.0),
        ToolbarTier::CompactLabels => ("颗粒", "笔刷", 56.0),
        ToolbarTier::IconsOnly => ("颗粒", "笔刷", 52.0),
        ToolbarTier::OverflowMenu => ("颗粒", "笔刷", 44.0),
    };

    let tool_group = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .child(tool_button(
            ToolButtonSpec {
                id: TOOLBAR_TOOL_RECT_ID,
                icon: IconName::Square,
                label: "矩形",
                tooltip: "矩形打码 (R)",
                show_label: show_tool_labels,
                selected: props.tool == MosaicTool::Rect,
                disabled,
                tokens: &tokens,
                tool: MosaicTool::Rect,
            },
            callbacks.on_select_tool.clone(),
        ))
        .child(tool_button(
            ToolButtonSpec {
                id: TOOLBAR_TOOL_BRUSH_ID,
                icon: IconName::Palette,
                label: "画笔",
                tooltip: "画笔打码 (B)",
                show_label: show_tool_labels,
                selected: props.tool == MosaicTool::Brush,
                disabled,
                tokens: &tokens,
                tool: MosaicTool::Brush,
            },
            callbacks.on_select_tool.clone(),
        ))
        .child(tool_button(
            ToolButtonSpec {
                id: TOOLBAR_TOOL_HAND_ID,
                icon: IconName::Frame,
                label: "抓手",
                tooltip: "抓手平移 (H)",
                show_label: show_tool_labels,
                selected: props.tool == MosaicTool::Hand,
                disabled,
                tokens: &tokens,
                tool: MosaicTool::Hand,
            },
            callbacks.on_select_tool,
        ));

    let block_slider = render_size_slider(
        SliderSpec {
            label: block_label,
            aria_name: "颗粒大小",
            dec_id: TOOLBAR_BLOCK_DEC_ID,
            track_id: TOOLBAR_BLOCK_TRACK_ID,
            inc_id: TOOLBAR_BLOCK_INC_ID,
            value: props.block_size,
            min: BLOCK_SIZE_MIN,
            max: BLOCK_SIZE_MAX,
            track_width: track_w,
            value_width: 20.0,
            disabled,
            use_ten_percent_step: false,
            tokens: &tokens,
        },
        callbacks.session_cache.block.clone(),
        callbacks.on_change_block_size,
    );

    let brush_slider = (props.tool == MosaicTool::Brush).then(|| {
        render_size_slider(
            SliderSpec {
                label: brush_label,
                aria_name: "笔刷半径",
                dec_id: TOOLBAR_BRUSH_DEC_ID,
                track_id: TOOLBAR_BRUSH_TRACK_ID,
                inc_id: TOOLBAR_BRUSH_INC_ID,
                value: props.brush_radius,
                min: BRUSH_RADIUS_MIN,
                max: BRUSH_RADIUS_MAX,
                track_width: track_w,
                value_width: 26.0,
                disabled,
                use_ten_percent_step: true,
                tokens: &tokens,
            },
            callbacks.session_cache.brush.clone(),
            callbacks.on_change_brush_radius,
        )
    });

    let reset_disabled = disabled || props.at_default_sizes;
    let undo_disabled = disabled || !props.can_undo;
    let redo_disabled = disabled || !props.can_redo;
    let rotate_disabled = disabled || !props.can_rotate;
    let export_disabled = disabled || !props.can_export || props.export_in_progress;
    let export_all_disabled = !props.can_export_all || props.export_in_progress;

    let reset_label = match tier {
        ToolbarTier::FullLabels => Some("重置大小"),
        ToolbarTier::CompactLabels => Some("重置"),
        ToolbarTier::IconsOnly | ToolbarTier::OverflowMenu => None,
    };
    let undo_label = matches!(tier, ToolbarTier::FullLabels).then_some("撤销");
    let redo_label = matches!(tier, ToolbarTier::FullLabels).then_some("重做");
    let export_label = match tier {
        ToolbarTier::FullLabels | ToolbarTier::CompactLabels | ToolbarTier::IconsOnly => {
            Some("导出")
        }
        ToolbarTier::OverflowMenu => None,
    };
    let save_as_label = match tier {
        ToolbarTier::FullLabels | ToolbarTier::CompactLabels => Some("另存为"),
        ToolbarTier::IconsOnly | ToolbarTier::OverflowMenu => None,
    };
    let export_all_label = match tier {
        ToolbarTier::FullLabels => Some("全部导出"),
        ToolbarTier::CompactLabels => Some("全部"),
        ToolbarTier::IconsOnly | ToolbarTier::OverflowMenu => None,
    };

    let mut content = div()
        .id(TOOLBAR_CONTENT_ID)
        .min_w_full()
        .h_full()
        .px_2()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .child(tool_group)
        .child(vertical_divider(&tokens))
        .child(block_slider)
        .when_some(brush_slider, |this, slider| this.child(slider));

    if tier != ToolbarTier::OverflowMenu {
        content = content
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_RESET_SIZES_ID,
                    icon: IconName::RefreshCw,
                    label: reset_label,
                    tooltip: "重置大小",
                    disabled: reset_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_reset_sizes,
            ))
            .child(vertical_divider(&tokens))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_UNDO_ID,
                    icon: IconName::Undo2,
                    label: undo_label,
                    tooltip: "撤销 (Ctrl+Z)",
                    disabled: undo_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_undo,
            ))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_REDO_ID,
                    icon: IconName::Redo2,
                    label: redo_label,
                    tooltip: "重做 (Ctrl+Shift+Z)",
                    disabled: redo_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_redo,
            ))
            .child(vertical_divider(&tokens))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_ROTATE_CCW_ID,
                    icon: IconName::Undo,
                    label: None,
                    tooltip: "向左旋转 90°",
                    disabled: rotate_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_rotate_ccw,
            ))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_ROTATE_CW_ID,
                    icon: IconName::RotateCw,
                    label: None,
                    tooltip: "向右旋转 90°",
                    disabled: rotate_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_rotate_cw,
            ))
            .child(div().flex_1().min_w(px(2.0)))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_EXPORT_ID,
                    icon: IconName::ExternalLink,
                    label: export_label,
                    tooltip: "导出 (Ctrl+S)",
                    disabled: export_disabled,
                    primary: true,
                    tokens: &tokens,
                },
                callbacks.on_export,
            ))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_SAVE_AS_ID,
                    icon: IconName::File,
                    label: save_as_label,
                    tooltip: "另存为…",
                    disabled: export_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_save_as,
            ))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_EXPORT_ALL_ID,
                    icon: IconName::FolderOpen,
                    label: export_all_label,
                    tooltip: "全部导出",
                    disabled: export_all_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_export_all,
            ));
    } else {
        let on_reset = callbacks.on_reset_sizes;
        let on_rot_ccw = callbacks.on_rotate_ccw;
        let on_rot_cw = callbacks.on_rotate_cw;
        let on_save_as = callbacks.on_save_as;
        let on_export_all = callbacks.on_export_all;

        let overflow_popover = Popover::new(TOOLBAR_OVERFLOW_POPOVER_ID)
            .anchor(Anchor::TopRight)
            .offset(px(4.0))
            .shadow_none()
            .bg(to_gpui_hsla(tokens.flyout_bg))
            .border_1()
            .border_color(to_gpui_hsla(tokens.flyout_border))
            .rounded(px(RADIUS_CARD))
            .p_2()
            .w(px(208.0))
            .trigger(
                Button::new(TOOLBAR_OVERFLOW_TRIGGER_ID)
                    .ghost()
                    .xsmall()
                    .compact()
                    .icon(Icon::new(IconName::Ellipsis).xsmall())
                    .accessibility_label("更多操作")
                    .tooltip("更多操作")
                    .text_color(to_gpui_hsla(tokens.ink)),
            )
            .content(move |_popover_state, _window, cx| {
                let st_reset = cx.entity();
                let st_ccw = cx.entity();
                let st_cw = cx.entity();
                let st_save = cx.entity();
                let st_all = cx.entity();

                let cb_reset = on_reset.clone();
                let cb_ccw = on_rot_ccw.clone();
                let cb_cw = on_rot_cw.clone();
                let cb_save = on_save_as.clone();
                let cb_all = on_export_all.clone();

                finish_toolbar_element(
                    div()
                        .id(TOOLBAR_OVERFLOW_PANEL_ID)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .text_color(to_gpui_hsla(tokens.ink))
                        .child(overflow_menu_row(
                            TOOLBAR_RESET_SIZES_ID,
                            IconName::RefreshCw,
                            "重置大小",
                            reset_disabled,
                            &tokens,
                            move |window, cx| {
                                if let Some(ref cb) = cb_reset {
                                    cb(window, cx);
                                }
                                st_reset.update(cx, |st, cx| st.dismiss(window, cx));
                            },
                        ))
                        .child(overflow_menu_row(
                            TOOLBAR_ROTATE_CCW_ID,
                            IconName::Undo,
                            "向左旋转 90°",
                            rotate_disabled,
                            &tokens,
                            move |window, cx| {
                                if let Some(ref cb) = cb_ccw {
                                    cb(window, cx);
                                }
                                st_ccw.update(cx, |st, cx| st.dismiss(window, cx));
                            },
                        ))
                        .child(overflow_menu_row(
                            TOOLBAR_ROTATE_CW_ID,
                            IconName::RotateCw,
                            "向右旋转 90°",
                            rotate_disabled,
                            &tokens,
                            move |window, cx| {
                                if let Some(ref cb) = cb_cw {
                                    cb(window, cx);
                                }
                                st_cw.update(cx, |st, cx| st.dismiss(window, cx));
                            },
                        ))
                        .child(div().w_full().h(px(1.0)).bg(to_gpui_hsla(tokens.divider)))
                        .child(overflow_menu_row(
                            TOOLBAR_SAVE_AS_ID,
                            IconName::File,
                            "另存为…",
                            export_disabled,
                            &tokens,
                            move |window, cx| {
                                if let Some(ref cb) = cb_save {
                                    cb(window, cx);
                                }
                                st_save.update(cx, |st, cx| st.dismiss(window, cx));
                            },
                        ))
                        .child(overflow_menu_row(
                            TOOLBAR_EXPORT_ALL_ID,
                            IconName::FolderOpen,
                            "全部导出",
                            export_all_disabled,
                            &tokens,
                            move |window, cx| {
                                if let Some(ref cb) = cb_all {
                                    cb(window, cx);
                                }
                                st_all.update(cx, |st, cx| st.dismiss(window, cx));
                            },
                        )),
                )
            });

        content = content
            .child(vertical_divider(&tokens))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_UNDO_ID,
                    icon: IconName::Undo2,
                    label: undo_label,
                    tooltip: "撤销 (Ctrl+Z)",
                    disabled: undo_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_undo,
            ))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_REDO_ID,
                    icon: IconName::Redo2,
                    label: redo_label,
                    tooltip: "重做 (Ctrl+Shift+Z)",
                    disabled: redo_disabled,
                    primary: false,
                    tokens: &tokens,
                },
                callbacks.on_redo,
            ))
            .child(div().flex_1().min_w(px(2.0)))
            .child(action_button(
                ActionButtonSpec {
                    id: TOOLBAR_EXPORT_ID,
                    icon: IconName::ExternalLink,
                    label: export_label,
                    tooltip: "导出 (Ctrl+S)",
                    disabled: export_disabled,
                    primary: true,
                    tokens: &tokens,
                },
                callbacks.on_export,
            ))
            .child(overflow_popover);
    }

    finish_toolbar_element(
        div()
            .id(TOOLBAR_CONTAINER_ID)
            .role(Role::Toolbar)
            .aria_label("打码工具栏")
            .w_full()
            .h(px(TOOLBAR_HEIGHT))
            .flex()
            .flex_shrink_0()
            .flex_row()
            .items_center()
            .bg(to_gpui_hsla(tokens.bar_bg))
            .border_b_1()
            .border_color(to_gpui_hsla(tokens.divider))
            .text_color(to_gpui_hsla(tokens.ink))
            .child(finish_toolbar_element(content)),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window,
        base::Root,
        div, point, px, size,
        test::{TestSupportExt as _, TestWindowExt as _},
    };
    use mosaic_core::{
        mosaic_types::{
            BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, BRUSH_RADIUS_MAX, BRUSH_RADIUS_MIN, MosaicTool,
        },
        theme::{SIDEBAR_DEFAULT_WIDTH, TOOLBAR_HEIGHT, ThemeTokens},
    };

    use super::{
        TOOLBAR_BLOCK_DEC_ID, TOOLBAR_BLOCK_INC_ID, TOOLBAR_BLOCK_TRACK_ID, TOOLBAR_BRUSH_TRACK_ID,
        TOOLBAR_CONTAINER_ID, TOOLBAR_CONTENT_ID, TOOLBAR_EXPORT_ALL_ID, TOOLBAR_EXPORT_ID,
        TOOLBAR_OVERFLOW_PANEL_ID, TOOLBAR_OVERFLOW_TRIGGER_ID, TOOLBAR_REDO_ID,
        TOOLBAR_RESET_SIZES_ID, TOOLBAR_ROTATE_CCW_ID, TOOLBAR_ROTATE_CW_ID, TOOLBAR_SAVE_AS_ID,
        TOOLBAR_TOOL_BRUSH_ID, TOOLBAR_TOOL_HAND_ID, TOOLBAR_TOOL_RECT_ID, TOOLBAR_UNDO_ID,
        ToolbarCallbacks, ToolbarProps, ToolbarSessionCache, ToolbarTier, render_toolbar,
        select_toolbar_tier, slider_value_from_x,
    };

    #[test]
    fn select_toolbar_tier_adapts_by_available_width_and_tool() {
        // Brush mode (widest: both block & brush sliders visible)
        assert_eq!(
            select_toolbar_tier(1280.0, MosaicTool::Brush),
            ToolbarTier::FullLabels
        );
        assert_eq!(
            select_toolbar_tier(1040.0, MosaicTool::Brush),
            ToolbarTier::CompactLabels
        );
        assert_eq!(
            select_toolbar_tier(900.0, MosaicTool::Brush),
            ToolbarTier::IconsOnly
        );
        assert_eq!(
            select_toolbar_tier(660.0, MosaicTool::Brush),
            ToolbarTier::OverflowMenu
        );

        // Rect / Hand mode (brush slider hidden -> narrower footprint)
        assert_eq!(
            select_toolbar_tier(1040.0, MosaicTool::Rect),
            ToolbarTier::FullLabels
        );
        assert_eq!(
            select_toolbar_tier(900.0, MosaicTool::Rect),
            ToolbarTier::CompactLabels
        );
        assert_eq!(
            select_toolbar_tier(660.0, MosaicTool::Hand),
            ToolbarTier::IconsOnly
        );
        assert_eq!(
            select_toolbar_tier(500.0, MosaicTool::Rect),
            ToolbarTier::OverflowMenu
        );
    }

    #[test]
    fn slider_value_from_x_clamps_and_maps_linearly() {
        assert_eq!(
            slider_value_from_x(0.0, 100.0, BLOCK_SIZE_MIN, BLOCK_SIZE_MAX),
            BLOCK_SIZE_MIN
        );
        assert_eq!(
            slider_value_from_x(-20.0, 100.0, BLOCK_SIZE_MIN, BLOCK_SIZE_MAX),
            BLOCK_SIZE_MIN
        );
        assert_eq!(
            slider_value_from_x(100.0, 100.0, BLOCK_SIZE_MIN, BLOCK_SIZE_MAX),
            BLOCK_SIZE_MAX
        );
        assert_eq!(
            slider_value_from_x(150.0, 100.0, BLOCK_SIZE_MIN, BLOCK_SIZE_MAX),
            BLOCK_SIZE_MAX
        );
        assert_eq!(
            slider_value_from_x(50.0, 100.0, BLOCK_SIZE_MIN, BLOCK_SIZE_MAX),
            50
        );
        assert_eq!(
            slider_value_from_x(50.0, 100.0, BRUSH_RADIUS_MIN, BRUSH_RADIUS_MAX),
            202
        );
    }

    struct ToolbarHarness {
        sidebar_width: f32,
        pane_width: f32,
        tool: MosaicTool,
        block_size: u32,
        brush_radius: u32,
        export_in_progress: bool,
        session_cache: ToolbarSessionCache,
        reset_hits: Rc<Cell<usize>>,
        undo_hits: Rc<Cell<usize>>,
        rotate_ccw_hits: Rc<Cell<usize>>,
        export_hits: Rc<Cell<usize>>,
        save_as_hits: Rc<Cell<usize>>,
        export_all_hits: Rc<Cell<usize>>,
    }

    impl Render for ToolbarHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let weak_tool = cx.weak_entity();
            let weak_block = cx.weak_entity();
            let weak_brush = cx.weak_entity();
            let reset_hits = self.reset_hits.clone();
            let undo_hits = self.undo_hits.clone();
            let rotate_ccw_hits = self.rotate_ccw_hits.clone();
            let export_hits = self.export_hits.clone();
            let save_as_hits = self.save_as_hits.clone();
            let export_all_hits = self.export_all_hits.clone();

            let callbacks = ToolbarCallbacks {
                session_cache: self.session_cache.clone(),
                on_select_tool: Some(Rc::new(move |tool, _, cx| {
                    let _ = weak_tool.update(cx, |this, cx| {
                        this.tool = tool;
                        cx.notify();
                    });
                })),
                on_change_block_size: Some(Rc::new(move |val, _, cx| {
                    let _ = weak_block.update(cx, |this, cx| {
                        this.block_size = val;
                        cx.notify();
                    });
                })),
                on_change_brush_radius: Some(Rc::new(move |val, _, cx| {
                    let _ = weak_brush.update(cx, |this, cx| {
                        this.brush_radius = val;
                        cx.notify();
                    });
                })),
                on_reset_sizes: Some(Rc::new(move |_, _| {
                    reset_hits.set(reset_hits.get() + 1);
                })),
                on_undo: Some(Rc::new(move |_, _| {
                    undo_hits.set(undo_hits.get() + 1);
                })),
                on_rotate_ccw: Some(Rc::new(move |_, _| {
                    rotate_ccw_hits.set(rotate_ccw_hits.get() + 1);
                })),
                on_export: Some(Rc::new(move |_, _| {
                    export_hits.set(export_hits.get() + 1);
                })),
                on_save_as: Some(Rc::new(move |_, _| {
                    save_as_hits.set(save_as_hits.get() + 1);
                })),
                on_export_all: Some(Rc::new(move |_, _| {
                    export_all_hits.set(export_all_hits.get() + 1);
                })),
                ..ToolbarCallbacks::default()
            };

            div()
                .id("toolbar-harness-root")
                .size_full()
                .flex()
                .flex_row()
                .child(
                    div()
                        .id("harness-sidebar")
                        .w(px(self.sidebar_width))
                        .h_full()
                        .flex_shrink_0(),
                )
                .child(
                    div()
                        .id("harness-pane")
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(render_toolbar(
                            ToolbarProps {
                                available_width: self.pane_width,
                                tool: self.tool,
                                block_size: self.block_size,
                                brush_radius: self.brush_radius,
                                at_default_sizes: false,
                                has_active_doc: true,
                                can_undo: true,
                                can_redo: true,
                                can_rotate: true,
                                can_export: true,
                                can_export_all: true,
                                export_in_progress: self.export_in_progress,
                                tokens: &tokens,
                            },
                            callbacks,
                        )),
                )
        }
    }

    fn assert_toolbar_layout_for_scenario(
        cx: &mut TestAppContext,
        win_w: f32,
        win_h: f32,
        sidebar_w: f32,
        expected_tier: ToolbarTier,
    ) {
        let pane_w = win_w - sidebar_w;
        assert_eq!(
            select_toolbar_tier(pane_w, MosaicTool::Brush),
            expected_tier
        );

        cx.update(gpui_kit::init);
        let reset_hits = Rc::new(Cell::new(0usize));
        let undo_hits = Rc::new(Cell::new(0usize));
        let rotate_ccw_hits = Rc::new(Cell::new(0usize));
        let export_hits = Rc::new(Cell::new(0usize));
        let save_as_hits = Rc::new(Cell::new(0usize));
        let export_all_hits = Rc::new(Cell::new(0usize));

        let r_hits = reset_hits.clone();
        let u_hits = undo_hits.clone();
        let rot_hits = rotate_ccw_hits.clone();
        let e_hits = export_hits.clone();
        let s_hits = save_as_hits.clone();
        let ea_hits = export_all_hits.clone();

        let window_handle = cx.open_window(size(px(win_w), px(win_h)), |window, cx| {
            let view = cx.new(|_| ToolbarHarness {
                sidebar_width: sidebar_w,
                pane_width: pane_w,
                tool: MosaicTool::Brush,
                block_size: 24,
                brush_radius: 80,
                export_in_progress: false,
                session_cache: ToolbarSessionCache::new(),
                reset_hits: r_hits,
                undo_hits: u_hits,
                rotate_ccw_hits: rot_hits,
                export_hits: e_hits,
                save_as_hits: s_hits,
                export_all_hits: ea_hits,
            });
            Root::new(view, window, cx)
        });

        cx.update_window(window_handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let pane_bounds = window.find("harness-pane").bounds();
            let bar_bounds = window.find(TOOLBAR_CONTAINER_ID).bounds();
            let content_bounds = window.find(TOOLBAR_CONTENT_ID).bounds();

            assert_eq!(bar_bounds.size.height, px(TOOLBAR_HEIGHT));
            assert!(
                content_bounds.right() <= pane_bounds.right() + px(0.5),
                "tier={expected_tier:?} pane={pane_w}: toolbar content right {:?} overflowed pane right {:?}",
                content_bounds.right(),
                pane_bounds.right()
            );
            assert!(
                content_bounds.size.width <= pane_bounds.size.width + px(0.5),
                "tier={expected_tier:?} pane={pane_w}: content width {:?} exceeded pane width {:?}",
                content_bounds.size.width,
                pane_bounds.size.width
            );

            for id in [
                TOOLBAR_TOOL_RECT_ID,
                TOOLBAR_TOOL_BRUSH_ID,
                TOOLBAR_TOOL_HAND_ID,
                TOOLBAR_BLOCK_TRACK_ID,
                TOOLBAR_BRUSH_TRACK_ID,
                TOOLBAR_UNDO_ID,
                TOOLBAR_REDO_ID,
                TOOLBAR_EXPORT_ID,
            ] {
                let el = window.find(id);
                assert!(el.visible(), "expected `{id}` visible at pane_w={pane_w}");
                assert!(
                    el.bounds().right() <= pane_bounds.right() + px(0.5),
                    "`{id}` right {:?} clipped past pane right {:?} at pane_w={pane_w}",
                    el.bounds().right(),
                    pane_bounds.right()
                );
            }

            if expected_tier == ToolbarTier::OverflowMenu {
                let trigger = window.find(TOOLBAR_OVERFLOW_TRIGGER_ID);
                assert!(trigger.visible());
                assert!(trigger.bounds().right() <= pane_bounds.right() + px(0.5));

                // Open flat opaque overflow Popover -> every collapsed action is reachable
                window.click(TOOLBAR_OVERFLOW_TRIGGER_ID, cx);
                assert!(window.find(TOOLBAR_OVERFLOW_PANEL_ID).visible());
                for overflow_id in [
                    TOOLBAR_RESET_SIZES_ID,
                    TOOLBAR_ROTATE_CCW_ID,
                    TOOLBAR_ROTATE_CW_ID,
                    TOOLBAR_SAVE_AS_ID,
                    TOOLBAR_EXPORT_ALL_ID,
                ] {
                    assert!(
                        window.find(overflow_id).visible(),
                        "expected `{overflow_id}` reachable inside overflow popover"
                    );
                }
                window.click(TOOLBAR_RESET_SIZES_ID, cx);
                assert_eq!(reset_hits.get(), 1);
            } else {
                for inline_id in [
                    TOOLBAR_RESET_SIZES_ID,
                    TOOLBAR_ROTATE_CCW_ID,
                    TOOLBAR_ROTATE_CW_ID,
                    TOOLBAR_SAVE_AS_ID,
                    TOOLBAR_EXPORT_ALL_ID,
                ] {
                    let el = window.find(inline_id);
                    assert!(
                        el.visible(),
                        "expected `{inline_id}` inline at tier={expected_tier:?}"
                    );
                    assert!(
                        el.bounds().right() <= pane_bounds.right() + px(0.5),
                        "`{inline_id}` right {:?} clipped past pane right {:?} at pane_w={pane_w}",
                        el.bounds().right(),
                        pane_bounds.right()
                    );
                }
            }
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn seam3_toolbar_zero_overflow_at_1280x800_and_900x600_brush_mode(cx: &mut TestAppContext) {
        assert_toolbar_layout_for_scenario(cx, 1280.0, 800.0, 0.0, ToolbarTier::FullLabels);
        assert_toolbar_layout_for_scenario(
            cx,
            1280.0,
            800.0,
            SIDEBAR_DEFAULT_WIDTH,
            ToolbarTier::CompactLabels,
        );
        assert_toolbar_layout_for_scenario(cx, 900.0, 600.0, 0.0, ToolbarTier::IconsOnly);
        assert_toolbar_layout_for_scenario(
            cx,
            900.0,
            600.0,
            SIDEBAR_DEFAULT_WIDTH,
            ToolbarTier::OverflowMenu,
        );
    }

    #[gpui_kit::test]
    fn seam3_toolbar_sliders_and_brush_only_visibility(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut harness_entity = None;
        let window_handle = cx.open_window(size(px(1280.0), px(800.0)), |window, cx| {
            let view = cx.new(|_| ToolbarHarness {
                sidebar_width: 0.0,
                pane_width: 1280.0,
                tool: MosaicTool::Brush,
                block_size: 20,
                brush_radius: 60,
                export_in_progress: false,
                session_cache: ToolbarSessionCache::new(),
                reset_hits: Rc::new(Cell::new(0)),
                undo_hits: Rc::new(Cell::new(0)),
                rotate_ccw_hits: Rc::new(Cell::new(0)),
                export_hits: Rc::new(Cell::new(0)),
                save_as_hits: Rc::new(Cell::new(0)),
                export_all_hits: Rc::new(Cell::new(0)),
            });
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("harness mounted");

        cx.update_window(window_handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(TOOLBAR_BRUSH_TRACK_ID).visible());

            window.click(TOOLBAR_BLOCK_INC_ID, cx);
            assert_eq!(harness.read(cx).block_size, 21);
            window.click(TOOLBAR_BLOCK_DEC_ID, cx);
            assert_eq!(harness.read(cx).block_size, 20);

            let track_bounds = window.find(TOOLBAR_BLOCK_TRACK_ID).bounds();
            window.click_at(
                TOOLBAR_BLOCK_TRACK_ID,
                point(
                    track_bounds.size.width * 0.5,
                    track_bounds.size.height * 0.5,
                ),
                cx,
            );
            assert!((harness.read(cx).block_size as i32 - 50).abs() <= 2);

            // Drag continuously from near left edge to near right edge across re-render frames
            let drag_y = track_bounds.origin.y + track_bounds.size.height * 0.5;
            window.drag(
                point(track_bounds.origin.x + px(2.0), drag_y),
                point(track_bounds.right() - px(1.0), drag_y),
                cx,
            );
            assert!(
                harness.read(cx).block_size >= 90,
                "expected continuous drag near right edge >= 90, got {}",
                harness.read(cx).block_size
            );

            window.click(TOOLBAR_TOOL_RECT_ID, cx);
            assert_eq!(harness.read(cx).tool, MosaicTool::Rect);
            assert!(window.try_find(TOOLBAR_BRUSH_TRACK_ID).is_none());
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn seam3_toolbar_export_lock_visibly_disables_export_save_as_and_export_all(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        for (win_w, sidebar_w, is_overflow) in
            [(1280.0, 0.0, false), (900.0, SIDEBAR_DEFAULT_WIDTH, true)]
        {
            let export_hits = Rc::new(Cell::new(0usize));
            let save_as_hits = Rc::new(Cell::new(0usize));
            let export_all_hits = Rc::new(Cell::new(0usize));
            let e_hits = export_hits.clone();
            let s_hits = save_as_hits.clone();
            let ea_hits = export_all_hits.clone();

            let handle = cx.open_window(size(px(win_w), px(600.0)), |window, cx| {
                let view = cx.new(|_| ToolbarHarness {
                    sidebar_width: sidebar_w,
                    pane_width: win_w - sidebar_w,
                    tool: MosaicTool::Brush,
                    block_size: 20,
                    brush_radius: 60,
                    export_in_progress: true,
                    session_cache: ToolbarSessionCache::new(),
                    reset_hits: Rc::new(Cell::new(0)),
                    undo_hits: Rc::new(Cell::new(0)),
                    rotate_ccw_hits: Rc::new(Cell::new(0)),
                    export_hits: e_hits,
                    save_as_hits: s_hits,
                    export_all_hits: ea_hits,
                });
                Root::new(view, window, cx)
            });

            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));
                window.click(TOOLBAR_EXPORT_ID, cx);

                if is_overflow {
                    window.click(TOOLBAR_OVERFLOW_TRIGGER_ID, cx);
                    assert!(window.find(TOOLBAR_OVERFLOW_PANEL_ID).visible());
                }
                assert_eq!(window.find(TOOLBAR_SAVE_AS_ID).disabled(), Some(true));
                assert_eq!(window.find(TOOLBAR_EXPORT_ALL_ID).disabled(), Some(true));
                window.click(TOOLBAR_SAVE_AS_ID, cx);
                window.click(TOOLBAR_EXPORT_ALL_ID, cx);

                assert_eq!(export_hits.get(), 0);
                assert_eq!(save_as_hits.get(), 0);
                assert_eq!(export_all_hits.get(), 0);
            })
            .unwrap();
        }
    }
}
