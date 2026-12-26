//! Responsive editing groups and keyboard-accessible export commands.

pub(crate) mod command;
use command::{HintedButton, label, text_width};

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
    px, relative, size,
};
use mosaic_core::{
    mosaic_types::{
        BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, BRUSH_RADIUS_MAX, BRUSH_RADIUS_MIN, MosaicTool,
        step_brush_radius,
    },
    theme::{
        BODY_LINE_HEIGHT, META_LINE_HEIGHT, META_REM, RADIUS_CARD, RADIUS_CONTROL,
        SIDEBAR_MIN_WIDTH, SIDEBAR_SPLITTER_WIDTH, SPACE_MD, SPACE_SM, SPACE_XS, TITLEBAR_HEIGHT,
        TOOLBAR_HEIGHT, ThemeTokens,
    },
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
pub const TOOLBAR_EXPORT_MENU_ID: &str = "toolbar-export-menu-trigger";
pub const TOOLBAR_SAVE_AS_ID: &str = "toolbar-save-as";
pub const TOOLBAR_EXPORT_ALL_ID: &str = "toolbar-export-all";
pub const TOOLBAR_OVERFLOW_POPOVER_ID: &str = "toolbar-overflow-popover";
pub const TOOLBAR_OVERFLOW_TRIGGER_ID: &str = "toolbar-overflow-trigger";
pub const TOOLBAR_OVERFLOW_PANEL_ID: &str = "toolbar-overflow-panel";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolbarTier {
    FullLabels,
    CompactLabels,
    IconsOnly,
    OverflowMenu,
}

const STEPPER_WIDTH: f32 = 24.0;
const ICON_BUTTON_WIDTH: f32 = 32.0;
const DIVIDER_WIDTH: f32 = 1.0 + 2.0 * SPACE_XS;
// Three tools, overflow, undo/redo, export and its menu, two dividers and a spacer.
pub(crate) const MIN_TOOLBAR_WIDTH: f32 =
    2.0 * SPACE_SM + 8.0 * ICON_BUTTON_WIDTH + 2.0 * DIVIDER_WIDTH + 10.0 * SPACE_XS;

const ROTATIONS: [(&str, IconName, &str); 2] = [
    (TOOLBAR_ROTATE_CCW_ID, IconName::Undo, "向左旋转 90°"),
    (TOOLBAR_ROTATE_CW_ID, IconName::RotateCw, "向右旋转 90°"),
];

struct ToolbarLayout {
    tier: ToolbarTier,
    show_more_label: bool,
    show_export_label: bool,
}

impl ToolbarTier {
    fn track_width(self) -> f32 {
        match self {
            Self::FullLabels | Self::OverflowMenu => 80.0,
            Self::CompactLabels => 60.0,
            Self::IconsOnly => 48.0,
        }
    }
}

// A Size(22) Kit button paints a 16.5px icon and uses a half-rem gap before its
// label. Budget those separately: rem changes but the icon and padding do not.
fn select_toolbar_tier(
    window: &Window,
    props: &ToolbarProps<'_>,
    meta: f32,
    readouts: [f32; 2],
) -> ToolbarLayout {
    let em = f32::from(window.rem_size());
    let command = |text, weight| {
        2.0 * SPACE_SM + 17.0 + (em / 2.0).ceil() + text_width(window, text, em, weight)
    };
    let normal = FontWeight::NORMAL;
    let sliders = match props.tool {
        MosaicTool::Rect => 1,
        MosaicTool::Brush => 2,
        MosaicTool::Hand => 0,
    };
    // Outer padding, history divider, export + caret and eight gaps (including the spacer).
    let base = 2.0 * SPACE_SM
        + DIVIDER_WIDTH
        + command("导出", FontWeight::SEMIBOLD)
        + ICON_BUTTON_WIDTH
        + 8.0 * SPACE_XS;
    let rotation = if props.can_rotate {
        DIVIDER_WIDTH + 2.0 * ICON_BUTTON_WIDTH + 3.0 * SPACE_XS
    } else {
        0.0
    };
    let tools = [
        ("矩形", MosaicTool::Rect),
        ("画笔", MosaicTool::Brush),
        ("抓手", MosaicTool::Hand),
    ];
    let labeled_tools = tools
        .into_iter()
        .map(|(text, tool)| {
            command(
                text,
                if props.tool == tool {
                    FontWeight::SEMIBOLD
                } else {
                    normal
                },
            )
        })
        .sum::<f32>();
    for tier in [
        ToolbarTier::FullLabels,
        ToolbarTier::CompactLabels,
        ToolbarTier::IconsOnly,
    ] {
        let full = tier == ToolbarTier::FullLabels;
        let icons = tier == ToolbarTier::IconsOnly;
        let mut width = base
            + rotation
            + if icons {
                3.0 * ICON_BUTTON_WIDTH
            } else {
                labeled_tools
            };
        width += if full {
            command("撤销", normal) + command("重做", normal)
        } else {
            2.0 * ICON_BUTTON_WIDTH
        };
        if sliders > 0 {
            // Divider, sizes, reset, and the gaps introduced by those three children.
            width += DIVIDER_WIDTH
                + 3.0 * SPACE_XS
                + if icons {
                    ICON_BUTTON_WIDTH
                } else {
                    command(if full { "重置大小" } else { "重置" }, normal)
                };
            let names = if full {
                ["颗粒大小", "笔刷半径"]
            } else {
                ["颗粒", "半径"]
            };
            for i in 0..sliders {
                width += text_width(window, names[i], meta, normal)
                    + readouts[i]
                    + 2.0 * STEPPER_WIDTH
                    + 4.0 * SPACE_XS
                    + tier.track_width();
            }
            if sliders == 2 {
                width += SPACE_SM;
            }
        }
        if width <= props.available_width {
            return ToolbarLayout {
                tier,
                show_more_label: false,
                show_export_label: true,
            };
        }
    }
    let mut width = base + 5.0 * ICON_BUTTON_WIDTH;
    if sliders > 0 || props.can_rotate {
        width += DIVIDER_WIDTH + 2.0 * SPACE_XS + ICON_BUTTON_WIDTH;
    }
    ToolbarLayout {
        tier: ToolbarTier::OverflowMenu,
        show_more_label: sliders > 0
            && width - ICON_BUTTON_WIDTH + command("大小", normal) <= props.available_width,
        show_export_label: width <= props.available_width,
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

/// Document and editing state for the adaptive toolbar, measured in the editor column.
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
    #[cfg(test)]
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

    #[cfg(test)]
    pub fn block_slider_focus(&self) -> Option<&FocusHandle> {
        self.block.focus_handle.as_ref()
    }
}

// Keep the same control identities in the strip and the popup, including when
// neither copy is mounted because the popup is closed.
struct OverflowFocus {
    toggle: FocusHandle,
    block_steps: [FocusHandle; 2],
    brush_steps: [FocusHandle; 2],
    reset: FocusHandle,
    rotation: [FocusHandle; 2],
    overflow: Cell<bool>,
    restore: Cell<Option<usize>>,
}

impl OverflowFocus {
    fn reflow(
        &self,
        overflow: bool,
        props: &ToolbarProps<'_>,
        cache: &ToolbarSessionCache,
        window: &Window,
    ) -> Option<FocusHandle> {
        // Restore only while the trigger is holding focus for a hidden control.
        // Opening the popup or tabbing elsewhere starts a new focus sequence.
        if self.restore.get().is_some() && !self.toggle.is_focused(window) {
            self.restore.set(None);
        }
        if self.overflow.replace(overflow) == overflow || !props.has_active_doc {
            return None;
        }

        let sizes = props.tool != MosaicTool::Hand;
        let brush = props.tool == MosaicTool::Brush;
        let controls = [
            (cache.block.focus_handle.as_ref(), sizes),
            (
                Some(&self.block_steps[0]),
                sizes && props.block_size > BLOCK_SIZE_MIN,
            ),
            (
                Some(&self.block_steps[1]),
                sizes && props.block_size < BLOCK_SIZE_MAX,
            ),
            (cache.brush.focus_handle.as_ref(), brush),
            (
                Some(&self.brush_steps[0]),
                brush && props.brush_radius > BRUSH_RADIUS_MIN,
            ),
            (
                Some(&self.brush_steps[1]),
                brush && props.brush_radius < BRUSH_RADIUS_MAX,
            ),
            (Some(&self.reset), sizes && !props.at_default_sizes),
            (Some(&self.rotation[0]), props.can_rotate),
            (Some(&self.rotation[1]), props.can_rotate),
        ];
        if overflow {
            let index = controls
                .iter()
                .position(|(handle, _)| handle.is_some_and(|h| h.is_focused(window)));
            self.restore.set(index);
            index.map(|_| self.toggle.clone())
        } else if self.toggle.is_focused(window) {
            // Edits or a tool change may have disabled the original control.
            let enabled = controls.map(|(handle, enabled)| handle.filter(|_| enabled));
            self.restore
                .take()
                .and_then(|index| enabled[index])
                .or_else(|| enabled.into_iter().flatten().next())
                .cloned()
        } else {
            None
        }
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
        .h(px(20.0))
        .mx(px(SPACE_XS))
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
    meta: f32,
    disabled: bool,
    use_ten_percent_step: bool,
    tokens: &'a ThemeTokens,
}

fn render_size_slider(
    spec: SliderSpec<'_>,
    cache: SliderInteractionCache,
    steps: &[FocusHandle; 2],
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
            .aria_label(format!("{}：{}", spec.aria_name, clamped))
            .focus(|s| s.border_1().border_color(to_gpui_hsla(tokens.accent)))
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
        .with_size(px(STEPPER_WIDTH))
        .icon(Icon::new(IconName::Minus).xsmall())
        .disabled(disabled || clamped <= min)
        .on_click(move |_, window, cx| {
            if let Some(ref cb) = cb_dec {
                cb(dec_val, window, cx);
            }
        });

    let inc_btn = Button::new(spec.inc_id)
        .ghost()
        .with_size(px(STEPPER_WIDTH))
        .icon(Icon::new(IconName::Plus).xsmall())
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
        .gap(px(SPACE_XS))
        .child(
            div()
                .flex_shrink_0()
                .whitespace_nowrap()
                .text_size(px(spec.meta))
                .line_height(relative(META_LINE_HEIGHT))
                .font_weight(FontWeight::NORMAL)
                .text_color(label_color)
                .child(spec.label),
        )
        .child(
            HintedButton::new(
                spec.dec_id,
                dec_btn,
                format!("减小{}", spec.aria_name),
                &tokens,
            )
            .track_focus(&steps[0]),
        )
        .child(track_el)
        .child(
            HintedButton::new(
                spec.inc_id,
                inc_btn,
                format!("增大{}", spec.aria_name),
                &tokens,
            )
            .track_focus(&steps[1]),
        )
        .child(
            div()
                .w(px(spec.value_width))
                .flex_shrink_0()
                .text_right()
                .whitespace_nowrap()
                .text_size(px(spec.meta))
                .line_height(relative(META_LINE_HEIGHT))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(value_color)
                .child(clamped.to_string()),
        )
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
    em: f32,
    height: f32,
) -> HintedButton {
    let button = Button::new(spec.id)
        .with_size(px(22.0))
        .icon(Icon::new(spec.icon))
        .h(px(height))
        .px(px(SPACE_SM))
        .when(spec.label.is_none(), |b| b.w(px(ICON_BUTTON_WIDTH)).px_0())
        .when_some(spec.label, |b, text| b.child(label(text, em)))
        .when(spec.primary, |b| {
            b.primary().font_weight(FontWeight::SEMIBOLD)
        })
        .when(!spec.primary, |b| b.ghost())
        .disabled(spec.disabled)
        .tab_stop(!spec.disabled)
        .on_click(move |_, window, cx| {
            if let Some(callback) = &on_click {
                callback(window, cx);
            }
        });
    HintedButton::new(spec.id, button, spec.tooltip, spec.tokens)
}

fn popup(id: &'static str, width: f32, tokens: &ThemeTokens) -> Popover {
    Popover::new(id)
        .anchor(Anchor::TopRight)
        .offset(px(SPACE_XS))
        .shadow_none()
        .bg(to_gpui_hsla(tokens.flyout_bg))
        .border_1()
        .border_color(to_gpui_hsla(tokens.flyout_border))
        .rounded(px(RADIUS_CARD))
        .p(px(SPACE_SM))
        .w(px(width))
}

fn menu_row(
    id: &'static str,
    icon: IconName,
    text: &'static str,
    em: f32,
    disabled: bool,
) -> Button {
    Button::new(id)
        .ghost()
        .with_size(px(22.0))
        .icon(Icon::new(icon))
        .child(label(text, em))
        .accessibility_label(text)
        .disabled(disabled)
        .tab_stop(!disabled)
        .w_full()
        .h(px(control_height(em)))
        .rounded(px(RADIUS_CONTROL))
}

fn control_height(em: f32) -> f32 {
    ICON_BUTTON_WIDTH.max(((em * BODY_LINE_HEIGHT + 2.0 * SPACE_XS) / SPACE_XS).ceil() * SPACE_XS)
}

fn row_height(control: f32) -> f32 {
    TOOLBAR_HEIGHT.max(control + SPACE_MD)
}

// Restoring focus to the launcher must not put its tooltip on top of Export.
pub(crate) fn caption_hint_top(window: &Window) -> f32 {
    let mut height = row_height(control_height(window.rem_size().into()));
    if f32::from(window.viewport_size().width)
        < MIN_TOOLBAR_WIDTH + SIDEBAR_MIN_WIDTH + SIDEBAR_SPLITTER_WIDTH
    {
        // At the 320px work-area floor the editor still fits three icons per row.
        // Reserve three rows including gaps, padding and bottom border, even while
        // the rail slides or collapses. A title hint must never intercept a command.
        height = height.max(3.0 * ICON_BUTTON_WIDTH + 4.0 * SPACE_XS + 1.0);
    }
    TITLEBAR_HEIGHT + height + SPACE_XS
}

fn export_menu(
    props: &ToolbarProps<'_>,
    save_as: Option<ToolbarActionCallback>,
    export_all: Option<ToolbarActionCallback>,
    height: f32,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let tokens = *props.tokens;
    let em = f32::from(window.rem_size());
    let save_disabled = !props.has_active_doc || !props.can_export || props.export_in_progress;
    let all_disabled = !props.can_export_all || props.export_in_progress;
    let disabled = save_disabled && all_disabled;
    let trigger = Button::new(TOOLBAR_EXPORT_MENU_ID)
        .ghost()
        .with_size(px(22.0))
        .w(px(ICON_BUTTON_WIDTH))
        .h(px(height))
        .icon(Icon::new(IconName::ChevronDown))
        .disabled(disabled)
        .tab_stop(!disabled);
    // Keep the dismissed trigger's identity while Save As holds the lock. Releasing
    // the lock must not focus it again if the user moved elsewhere in the meantime.
    let handles = window.use_keyed_state("export-focus", cx, |_, cx| {
        [cx.focus_handle(), cx.focus_handle(), cx.focus_handle()]
    });
    let [toggle, save, all] = handles.read(cx);
    let trigger = HintedButton::new(TOOLBAR_EXPORT_MENU_ID, trigger, "更多导出选项", &tokens)
        .track_focus(toggle);
    // Popover handles mouse-down on its outer container even with a disabled button.
    if disabled {
        return trigger.into_any_element();
    }
    let (toggle, save, all) = (toggle.clone(), save.clone(), all.clone());
    popup(
        "toolbar-export-popover",
        (text_width(window, "全部导出", em, FontWeight::NORMAL).max(text_width(
            window,
            "另存为…",
            em,
            FontWeight::NORMAL,
        )) + em / 2.0
            + 56.0)
            .max(180.0),
        &tokens,
    )
    .trigger(trigger)
    .track_focus(if save_disabled { &all } else { &save })
    .on_open_change(move |open, window, cx| {
        if !open {
            toggle.focus(window, cx);
        }
    })
    .content(move |_, _, cx| {
        let mut menu = div().flex().flex_col().gap(px(SPACE_XS));
        for (id, icon, text, disabled, callback, focus) in [
            (
                TOOLBAR_SAVE_AS_ID,
                IconName::File,
                "另存为…",
                save_disabled,
                save_as.clone(),
                &save,
            ),
            (
                TOOLBAR_EXPORT_ALL_ID,
                IconName::FolderOpen,
                "全部导出",
                all_disabled,
                export_all.clone(),
                &all,
            ),
        ] {
            let popup = cx.entity();
            menu = menu.child(
                menu_row(id, icon, text, em, disabled)
                    .track_focus(focus)
                    .on_click(move |_, window, cx| {
                        popup.update(cx, |st, cx| st.dismiss(window, cx));
                        if let Some(cb) = &callback {
                            cb(window, cx);
                        }
                    }),
            );
        }
        let (save, all) = (save.clone(), all.clone());
        menu.on_key_down(move |event: &KeyDownEvent, window, cx| {
            if !event.keystroke.modifiers.modified()
                && matches!(event.keystroke.key.as_str(), "up" | "down")
            {
                cx.stop_propagation();
                if !save_disabled && !all_disabled {
                    if save.is_focused(window) {
                        all.focus(window, cx);
                    } else {
                        save.focus(window, cx);
                    }
                }
            }
        })
    })
    .into_any_element()
}

/// Build the command strip for the editor, not the full client. Keep the same real slider
/// controls, values, focus handles and callbacks when they need to move into the popup.
pub fn render_toolbar(
    props: ToolbarProps<'_>,
    callbacks: ToolbarCallbacks,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let tokens = *props.tokens;
    let em = f32::from(window.rem_size());
    let meta = em * META_REM;
    let wrap = props.available_width < MIN_TOOLBAR_WIDTH;
    let height = if wrap {
        ICON_BUTTON_WIDTH
    } else {
        control_height(em)
    };
    let readouts = ["88", "888"].map(|text| text_width(window, text, meta, FontWeight::SEMIBOLD));
    let ToolbarLayout {
        tier,
        show_more_label,
        show_export_label,
    } = select_toolbar_tier(window, &props, meta, readouts);
    let disabled = !props.has_active_doc;
    let show_labels = matches!(tier, ToolbarTier::FullLabels | ToolbarTier::CompactLabels);
    let full = tier == ToolbarTier::FullLabels;
    let overflow = tier == ToolbarTier::OverflowMenu;
    let show_sizes = props.tool != MosaicTool::Hand;
    let mut content = div()
        .id(TOOLBAR_CONTENT_ID)
        .w_full()
        .when(wrap, |row| row.flex_wrap().py(px(SPACE_XS)))
        .px(px(SPACE_SM))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_XS));
    for (id, icon, text, tooltip, tool) in [
        (
            TOOLBAR_TOOL_RECT_ID,
            IconName::Square,
            "矩形",
            "矩形打码 (R)",
            MosaicTool::Rect,
        ),
        (
            TOOLBAR_TOOL_BRUSH_ID,
            IconName::Palette,
            "画笔",
            "画笔打码 (B)",
            MosaicTool::Brush,
        ),
        (
            TOOLBAR_TOOL_HAND_ID,
            IconName::Frame,
            "抓手",
            "抓手平移 (H)",
            MosaicTool::Hand,
        ),
    ] {
        let selected = tool == props.tool;
        let select = callbacks.on_select_tool.clone();
        let button = Button::new(id)
            .ghost()
            .with_size(px(22.0))
            .icon(Icon::new(icon))
            .h(px(height))
            .selected(selected)
            .toggled(selected)
            .disabled(disabled)
            .tab_stop(!disabled)
            .when(show_labels, |b| b.px(px(SPACE_SM)).child(label(text, em)))
            .when(!show_labels, |b| b.w(px(ICON_BUTTON_WIDTH)))
            .when(selected, |b| {
                b.bg(to_gpui_hsla(
                    tokens.selection.over(tokens.bar_bg.over(tokens.window_bg)),
                ))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(to_gpui_hsla(tokens.accent_text))
            })
            .on_click(move |_, window, cx| {
                if let Some(cb) = &select {
                    cb(tool, window, cx);
                }
            });
        content = content.child(
            div()
                .relative()
                .flex()
                .flex_shrink_0()
                .items_center()
                .child(HintedButton::new(id, button, tooltip, &tokens))
                .when(selected, |slot| {
                    slot.child(
                        div()
                            .absolute()
                            .left_0()
                            .w(px(3.0))
                            .h(px(16.0))
                            .rounded_full()
                            .bg(to_gpui_hsla(tokens.accent)),
                    )
                }),
        );
    }
    let more_state = window.use_keyed_state("more-focus", cx, |_, cx| OverflowFocus {
        toggle: cx.focus_handle(),
        block_steps: [cx.focus_handle(), cx.focus_handle()],
        brush_steps: [cx.focus_handle(), cx.focus_handle()],
        reset: cx.focus_handle(),
        rotation: [cx.focus_handle(), cx.focus_handle()],
        overflow: Cell::new(overflow),
        restore: Cell::new(None),
    });
    if let Some(target) =
        more_state
            .read(cx)
            .reflow(overflow, &props, &callbacks.session_cache, window)
    {
        target.focus(window, cx);
    }
    let focus = more_state.read(cx);
    let overflow_focus = callbacks
        .session_cache
        .block
        .focus_handle
        .as_ref()
        .filter(|_| overflow && show_sizes && !disabled)
        .cloned();
    let size_controls = move |focus: &OverflowFocus| {
        let track_width = tier.track_width();
        let detailed = full || overflow;
        let mut sizes = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(px(SPACE_SM))
            .when(overflow, |s| s.flex_col())
            .when(!overflow, |s| s.flex_row());
        let block = render_size_slider(
            SliderSpec {
                label: if detailed { "颗粒大小" } else { "颗粒" },
                aria_name: "颗粒大小",
                dec_id: TOOLBAR_BLOCK_DEC_ID,
                track_id: TOOLBAR_BLOCK_TRACK_ID,
                inc_id: TOOLBAR_BLOCK_INC_ID,
                value: props.block_size,
                min: BLOCK_SIZE_MIN,
                max: BLOCK_SIZE_MAX,
                track_width,
                value_width: readouts[0],
                meta,
                disabled,
                use_ten_percent_step: false,
                tokens: &tokens,
            },
            callbacks.session_cache.block.clone(),
            &focus.block_steps,
            callbacks.on_change_block_size.clone(),
        );
        sizes = sizes.child(block);
        if props.tool == MosaicTool::Brush {
            sizes = sizes.child(render_size_slider(
                SliderSpec {
                    label: if detailed { "笔刷半径" } else { "半径" },
                    aria_name: "笔刷半径",
                    dec_id: TOOLBAR_BRUSH_DEC_ID,
                    track_id: TOOLBAR_BRUSH_TRACK_ID,
                    inc_id: TOOLBAR_BRUSH_INC_ID,
                    value: props.brush_radius,
                    min: BRUSH_RADIUS_MIN,
                    max: BRUSH_RADIUS_MAX,
                    track_width,
                    value_width: readouts[1],
                    meta,
                    disabled,
                    use_ten_percent_step: true,
                    tokens: &tokens,
                },
                callbacks.session_cache.brush.clone(),
                &focus.brush_steps,
                callbacks.on_change_brush_radius.clone(),
            ));
        }
        sizes.into_any_element()
    };
    let reset_disabled = disabled || props.at_default_sizes;
    if !overflow && show_sizes {
        content = content
            .child(vertical_divider(&tokens))
            .child(size_controls(focus))
            .child(
                action_button(
                    ActionButtonSpec {
                        id: TOOLBAR_RESET_SIZES_ID,
                        icon: IconName::RefreshCw,
                        label: show_labels.then_some(if full { "重置大小" } else { "重置" }),
                        tooltip: "重置大小",
                        disabled: reset_disabled,
                        primary: false,
                        tokens: &tokens,
                    },
                    callbacks.on_reset_sizes,
                    em,
                    height,
                )
                .track_focus(&focus.reset),
            );
    } else if overflow && (show_sizes || props.can_rotate) {
        let toggle = focus.toggle.clone();
        let popup_state = more_state.clone();
        let overflow_focus = if show_sizes {
            overflow_focus.as_ref()
        } else {
            (!disabled).then_some(&focus.rotation[0])
        };
        let reset = callbacks.on_reset_sizes;
        let ccw = callbacks.on_rotate_ccw.clone();
        let cw = callbacks.on_rotate_cw.clone();
        let can_rotate = props.can_rotate;
        let trigger = Button::new(TOOLBAR_OVERFLOW_TRIGGER_ID)
            .ghost()
            .with_size(px(22.0))
            .icon(Icon::new(IconName::Ellipsis))
            .h(px(height))
            .px(px(SPACE_SM))
            .when(show_more_label, |b| b.child(label("大小", em)))
            .when(!show_more_label, |b| b.w(px(ICON_BUTTON_WIDTH)).px_0());
        let more = popup(
            TOOLBAR_OVERFLOW_POPOVER_ID,
            (em * 7.0 + 192.0).max(300.0),
            &tokens,
        )
        .anchor(Anchor::TopLeft)
        .when_some(overflow_focus, |popup, focus| popup.track_focus(focus))
        .trigger(
            HintedButton::new(
                TOOLBAR_OVERFLOW_TRIGGER_ID,
                trigger,
                "更多编辑操作",
                &tokens,
            )
            .track_focus(&toggle),
        )
        .on_open_change(move |open, window, cx| {
            if !open {
                toggle.focus(window, cx);
            }
        })
        .content(move |_, _, cx| {
            let focus = popup_state.read(cx);
            let mut panel = div()
                .id(TOOLBAR_OVERFLOW_PANEL_ID)
                .flex()
                .flex_col()
                .gap(px(SPACE_XS))
                .when(show_sizes, |menu| menu.child(size_controls(focus)));
            let reset = show_sizes.then(|| {
                (
                    (TOOLBAR_RESET_SIZES_ID, IconName::RefreshCw, "重置大小"),
                    reset.clone(),
                    &focus.reset,
                    reset_disabled,
                )
            });
            let rotations = ROTATIONS
                .into_iter()
                .zip([&ccw, &cw])
                .zip(&focus.rotation)
                .filter(|_| can_rotate)
                .map(|((command, cb), handle)| (command, cb.clone(), handle, disabled));
            for ((id, icon, text), cb, handle, disabled) in reset.into_iter().chain(rotations) {
                let popup = cx.entity();
                panel = panel.child(
                    menu_row(id, icon, text, em, disabled)
                        .track_focus(handle)
                        .on_click(move |_, window, cx| {
                            popup.update(cx, |st, cx| st.dismiss(window, cx));
                            if let Some(cb) = &cb {
                                cb(window, cx);
                            }
                        }),
                );
            }
            finish_toolbar_element(panel)
        });
        content = content.child(vertical_divider(&tokens)).child(more);
    }
    content = content.child(vertical_divider(&tokens));
    for (id, icon, text, tooltip, enabled, callback) in [
        (
            TOOLBAR_UNDO_ID,
            IconName::Undo2,
            "撤销",
            "撤销 (Ctrl+Z)",
            props.can_undo,
            callbacks.on_undo,
        ),
        (
            TOOLBAR_REDO_ID,
            IconName::Redo2,
            "重做",
            "重做 (Ctrl+Shift+Z)",
            props.can_redo,
            callbacks.on_redo,
        ),
    ] {
        content = content.child(action_button(
            ActionButtonSpec {
                id,
                icon,
                label: full.then_some(text),
                tooltip,
                disabled: disabled || !enabled,
                primary: false,
                tokens: &tokens,
            },
            callback,
            em,
            height,
        ));
    }
    if !overflow && props.can_rotate {
        content = content.child(vertical_divider(&tokens));
        for (((id, icon, tooltip), callback), handle) in ROTATIONS
            .into_iter()
            .zip([callbacks.on_rotate_ccw, callbacks.on_rotate_cw])
            .zip(&focus.rotation)
        {
            content = content.child(
                action_button(
                    ActionButtonSpec {
                        id,
                        icon,
                        label: None,
                        tooltip,
                        disabled,
                        primary: false,
                        tokens: &tokens,
                    },
                    callback,
                    em,
                    height,
                )
                .track_focus(handle),
            );
        }
    }
    let export = div()
        .flex()
        .flex_shrink_0()
        .gap(px(SPACE_XS))
        .child(action_button(
            ActionButtonSpec {
                id: TOOLBAR_EXPORT_ID,
                icon: IconName::ExternalLink,
                label: show_export_label.then_some("导出"),
                tooltip: "导出 (Ctrl+S)",
                disabled: disabled || !props.can_export || props.export_in_progress,
                primary: true,
                tokens: &tokens,
            },
            callbacks.on_export,
            em,
            height,
        ))
        .child(export_menu(
            &props,
            callbacks.on_save_as,
            callbacks.on_export_all,
            height,
            window,
            cx,
        ));
    content = content.child(div().flex_1().min_w_0()).child(export);
    finish_toolbar_element(
        div()
            .id(TOOLBAR_CONTAINER_ID)
            .role(Role::Toolbar)
            .aria_label("打码工具栏")
            .w_full()
            .min_h(px(row_height(height)))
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
        div, point,
        prelude::FluentBuilder as _,
        px, size,
        test::{TestSupportExt as _, TestWindowExt as _},
    };
    use mosaic_core::{
        mosaic_types::{
            BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, BRUSH_RADIUS_MAX, BRUSH_RADIUS_MIN, MosaicTool,
        },
        theme::{SIDEBAR_DEFAULT_WIDTH, ThemeTokens},
    };

    use super::{
        TOOLBAR_BLOCK_DEC_ID, TOOLBAR_BLOCK_INC_ID, TOOLBAR_BLOCK_TRACK_ID, TOOLBAR_BRUSH_TRACK_ID,
        TOOLBAR_CONTAINER_ID, TOOLBAR_CONTENT_ID, TOOLBAR_EXPORT_ALL_ID, TOOLBAR_EXPORT_ID,
        TOOLBAR_OVERFLOW_PANEL_ID, TOOLBAR_OVERFLOW_TRIGGER_ID, TOOLBAR_REDO_ID,
        TOOLBAR_RESET_SIZES_ID, TOOLBAR_ROTATE_CCW_ID, TOOLBAR_ROTATE_CW_ID, TOOLBAR_SAVE_AS_ID,
        TOOLBAR_TOOL_BRUSH_ID, TOOLBAR_TOOL_HAND_ID, TOOLBAR_TOOL_RECT_ID, TOOLBAR_UNDO_ID,
        ToolbarCallbacks, ToolbarProps, ToolbarSessionCache, render_toolbar, slider_value_from_x,
    };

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
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let weak_tool = cx.weak_entity();
            let weak_block = cx.weak_entity();
            let weak_brush = cx.weak_entity();
            let reset_hits = self.reset_hits.clone();
            let undo_hits = self.undo_hits.clone();
            let rotate_ccw_hits = self.rotate_ccw_hits.clone();
            let export_hits = self.export_hits.clone();
            let save_as_hits = self.save_as_hits.clone();
            let dialog = cx.weak_entity();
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
                on_save_as: Some(Rc::new(move |_, cx| {
                    save_as_hits.set(save_as_hits.get() + 1);
                    dialog
                        .update(cx, |this, cx| {
                            this.export_in_progress = true;
                            cx.notify();
                        })
                        .unwrap();
                })),
                on_export_all: Some(Rc::new(move |_, _| {
                    export_all_hits.set(export_all_hits.get() + 1);
                })),
                ..ToolbarCallbacks::default()
            };

            use crate::sidebar_host::{
                SidebarHostState, render_sidebar_container, render_sidebar_resize_handle,
            };
            let mut sidebar = SidebarHostState::new();
            if self.sidebar_width == 0.0 {
                sidebar.collapse();
            } else {
                sidebar.set_width(self.sidebar_width);
            }
            let sidebar = sidebar.for_window(window.viewport_size().width.into());
            div()
                .id("toolbar-harness-root")
                .size_full()
                .flex()
                .flex_row()
                .child(render_sidebar_container(
                    &sidebar,
                    &tokens,
                    div().into_any_element(),
                ))
                .when(!sidebar.is_collapsed(), |row| {
                    row.child(render_sidebar_resize_handle(&tokens))
                })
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
                                available_width: sidebar
                                    .editor_width(f32::from(window.viewport_size().width)),
                                tool: self.tool,
                                block_size: self.block_size,
                                brush_radius: self.brush_radius,
                                at_default_sizes: false,
                                has_active_doc: true,
                                can_undo: true,
                                can_redo: true,
                                can_rotate: true,
                                can_export: !self.export_in_progress,
                                can_export_all: !self.export_in_progress,
                                export_in_progress: self.export_in_progress,
                                tokens: &tokens,
                            },
                            callbacks,
                            window,
                            cx,
                        )),
                )
        }
    }

    fn assert_toolbar_layout_for_scenario(
        cx: &mut TestAppContext,
        win_w: f32,
        win_h: f32,
        sidebar_w: f32,
        em: f32,
    ) {
        let requested_pane = win_w - sidebar_w - if sidebar_w > 0.0 { 4.0 } else { 0.0 };

        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::update(cx, |theme| theme.font_size = px(em));
        });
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

        let mut harness = None;
        let window_handle = cx.open_window(size(px(win_w), px(win_h)), |window, cx| {
            let view = cx.new(|cx| ToolbarHarness {
                sidebar_width: sidebar_w,
                tool: MosaicTool::Brush,
                block_size: 96,
                brush_radius: 400,
                export_in_progress: false,
                session_cache: ToolbarSessionCache::with_focus_handles(
                    cx.focus_handle(),
                    cx.focus_handle(),
                ),
                reset_hits: r_hits,
                undo_hits: u_hits,
                rotate_ccw_hits: rot_hits,
                export_hits: e_hits,
                save_as_hits: s_hits,
                export_all_hits: ea_hits,
            });
            harness = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness.unwrap();

        cx.update_window(window_handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let pane_bounds = window.find("harness-pane").bounds();
            let bar_bounds = window.find(TOOLBAR_CONTAINER_ID).bounds();
            let content_bounds = window.find(TOOLBAR_CONTENT_ID).bounds();

            assert_eq!(window.rem_size(), px(em));
            assert_eq!(
                window.find(TOOLBAR_EXPORT_ID).label(),
                Some("导出 (Ctrl+S)")
            );
            if em > 15. {
                assert!(bar_bounds.size.height > px(48.));
            } else {
                assert_eq!(bar_bounds.size.height, px(48.0));
            }
            let pane_w = f32::from(pane_bounds.size.width);
            if win_w >= 800. {
                assert_eq!(pane_w, requested_pane);
            } else {
                assert!(pane_bounds.left() >= px(184.) && pane_bounds.right() <= px(win_w));
            }
            assert_eq!(bar_bounds.size.width, px(pane_w));
            assert!(
                content_bounds.right() <= pane_bounds.right() + px(0.5),
                "pane={pane_w}: toolbar content right {:?} overflowed pane right {:?}",
                content_bounds.right(),
                pane_bounds.right()
            );
            assert!(
                content_bounds.size.width <= pane_bounds.size.width + px(0.5),
                "pane={pane_w}: content width {:?} exceeded pane width {:?}",
                content_bounds.size.width,
                pane_bounds.size.width
            );

            let menu = super::TOOLBAR_EXPORT_MENU_ID;
            let mut right = pane_bounds.left();
            let mut bottom = bar_bounds.top();
            for id in [
                TOOLBAR_TOOL_RECT_ID,
                TOOLBAR_TOOL_BRUSH_ID,
                TOOLBAR_TOOL_HAND_ID,
                TOOLBAR_UNDO_ID,
                TOOLBAR_REDO_ID,
                TOOLBAR_EXPORT_ID,
                menu,
            ] {
                let el = window.find(id);
                let b = el.bounds();
                let new_row = pane_w < super::MIN_TOOLBAR_WIDTH && b.top() >= bottom;
                assert!(
                    el.visible()
                        && b.left() >= pane_bounds.left()
                        && b.right() <= pane_bounds.right()
                        && (b.left() >= right || new_row),
                    "{pane_w} {id}: {b:?}, previous right {right:?}"
                );
                assert!(b.top() >= bar_bounds.top() && b.bottom() <= bar_bounds.bottom());
                right = b.right();
                bottom = b.bottom();
            }
            assert!(window.try_find(TOOLBAR_SAVE_AS_ID).is_none());
            assert!(window.try_find(TOOLBAR_EXPORT_ALL_ID).is_none());
            window.click(TOOLBAR_EXPORT_ID, cx);
            assert_eq!(export_hits.get(), 1);
            window.click(menu, cx);
            assert_eq!(export_hits.get(), 1);
            assert_eq!(window.find(TOOLBAR_SAVE_AS_ID).focused(), Some(true));
            window.press("escape", cx);
            assert_eq!(window.find(menu).focused(), Some(true));
            window.press("enter", cx);
            assert_eq!(window.find(TOOLBAR_SAVE_AS_ID).focused(), Some(true));
            window.press("enter", cx);
            window.render_frame(cx);
            assert_eq!(window.find(menu).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));
            window.press("space", cx);
            assert!(window.try_find(TOOLBAR_SAVE_AS_ID).is_none());
            assert_eq!(
                (export_hits.get(), save_as_hits.get(), export_all_hits.get()),
                (1, 1, 0)
            );

            // Cancelling the native Save As dialog only releases the shell lock.
            harness.update(cx, |this, cx| {
                this.export_in_progress = false;
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find(menu).focused(), Some(true));
            window.press("space", cx);
            window.press("down", cx);
            assert_eq!(window.find(TOOLBAR_EXPORT_ALL_ID).focused(), Some(true));
            window.press("space", cx);
            assert_eq!(
                (export_hits.get(), save_as_hits.get(), export_all_hits.get()),
                (1, 1, 1)
            );
            assert!(window.try_find(TOOLBAR_SAVE_AS_ID).is_none());

            window.press("enter", cx);
            window.press("enter", cx);
            assert_eq!(window.find(menu).disabled(), Some(true));
            window.focus_next(cx);
            window.render_frame(cx);
            assert_ne!(window.find(menu).focused(), Some(true));
            let moved = window.focused(cx).unwrap();
            harness.update(cx, |this, cx| {
                this.export_in_progress = false;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(moved.is_focused(window));
            assert_eq!(
                (export_hits.get(), save_as_hits.get(), export_all_hits.get()),
                (1, 2, 1)
            );
            if window.try_find(TOOLBAR_OVERFLOW_TRIGGER_ID).is_some() {
                window.click(TOOLBAR_OVERFLOW_TRIGGER_ID, cx);
                assert!(window.find(TOOLBAR_OVERFLOW_PANEL_ID).visible());
            }
            for id in [
                TOOLBAR_BLOCK_TRACK_ID,
                TOOLBAR_BRUSH_TRACK_ID,
                TOOLBAR_RESET_SIZES_ID,
                TOOLBAR_ROTATE_CCW_ID,
                TOOLBAR_ROTATE_CW_ID,
            ] {
                let el = window.find(id);
                assert!(
                    el.visible() && el.bounds().right() <= pane_bounds.right(),
                    "{id} at {pane_w}"
                );
            }
            window.click(TOOLBAR_RESET_SIZES_ID, cx);
            assert_eq!(reset_hits.get(), 1);
            if window.try_find(TOOLBAR_OVERFLOW_TRIGGER_ID).is_some() {
                window.click(TOOLBAR_OVERFLOW_TRIGGER_ID, cx);
            }
            window.click(TOOLBAR_ROTATE_CCW_ID, cx);
            assert_eq!(rotate_ccw_hits.get(), 1);
            window.click(TOOLBAR_UNDO_ID, cx);
            assert_eq!(undo_hits.get(), 1);
        })
        .unwrap();
    }

    #[gpui_kit::test]
    fn seam3_toolbar_zero_overflow_at_1280x800_and_900x600_brush_mode(cx: &mut TestAppContext) {
        for (width, height) in [(900., 600.), (1280., 800.)] {
            for sidebar in [0., SIDEBAR_DEFAULT_WIDTH, 420.] {
                assert_toolbar_layout_for_scenario(cx, width, height, sidebar, 15.);
            }
        }
        assert_toolbar_layout_for_scenario(cx, 800., 540., 420., 45.);
        assert_toolbar_layout_for_scenario(cx, 640., 540., 420., 15.);
        assert_toolbar_layout_for_scenario(cx, 400., 540., 420., 20.);
    }

    #[gpui_kit::test]
    fn seam3_toolbar_sliders_and_brush_only_visibility(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut harness_entity = None;
        let window_handle = cx.open_window(size(px(900.), px(600.)), |window, cx| {
            let view = cx.new(|cx| ToolbarHarness {
                sidebar_width: 0.0,
                tool: MosaicTool::Brush,
                block_size: 20,
                brush_radius: 60,
                export_in_progress: false,
                session_cache: ToolbarSessionCache::with_focus_handles(
                    cx.focus_handle(),
                    cx.focus_handle(),
                ),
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

            let resize = |width, window: &mut Window, cx: &mut gpui_kit::App| {
                harness.update(cx, |this, cx| {
                    this.sidebar_width = width;
                    cx.notify();
                });
                window.render_frame(cx);
            };
            for (id, expected_block, expected_brush) in [
                (TOOLBAR_BLOCK_DEC_ID, 19, 60),
                (TOOLBAR_BLOCK_TRACK_ID, 20, 60),
                (TOOLBAR_BLOCK_INC_ID, 21, 60),
                (super::TOOLBAR_BRUSH_DEC_ID, 21, 54),
                (TOOLBAR_BRUSH_TRACK_ID, 21, 59),
                (super::TOOLBAR_BRUSH_INC_ID, 21, 65),
                (TOOLBAR_RESET_SIZES_ID, 21, 65),
                (TOOLBAR_ROTATE_CCW_ID, 21, 65),
                (TOOLBAR_ROTATE_CW_ID, 21, 65),
            ] {
                for _ in 0..20 {
                    window.focus_next(cx);
                    window.render_frame(cx);
                    if window.find(id).focused() == Some(true) {
                        break;
                    }
                }
                assert_eq!(window.find(id).focused(), Some(true), "Tab to {id}");
                for (width, target) in [(420., TOOLBAR_OVERFLOW_TRIGGER_ID), (0., id)] {
                    resize(width, window, cx);
                    assert_eq!(
                        window.find(target).focused(),
                        Some(true),
                        "{id} with {width}px sidebar"
                    );
                }
                window.press("space", cx);
                let state = harness.read(cx);
                assert_eq!(state.block_size, expected_block, "{id}");
                assert_eq!(state.brush_radius, expected_brush, "{id}");
            }
            assert_eq!(harness.read(cx).reset_hits.get(), 1);
            assert_eq!(harness.read(cx).rotate_ccw_hits.get(), 1);

            // Using the popup ends the return trip to the previously focused control.
            resize(420., window, cx);
            window.press("enter", cx);
            assert_eq!(window.find(TOOLBAR_BLOCK_TRACK_ID).focused(), Some(true));
            window.press("escape", cx);
            resize(0., window, cx);
            assert_eq!(window.find(TOOLBAR_BLOCK_TRACK_ID).focused(), Some(true));

            window.click(TOOLBAR_BLOCK_DEC_ID, cx);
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
        for (win_w, sidebar_w) in [(1280.0, 0.0), (900.0, SIDEBAR_DEFAULT_WIDTH)] {
            let export_hits = Rc::new(Cell::new(0usize));
            let save_as_hits = Rc::new(Cell::new(0usize));
            let export_all_hits = Rc::new(Cell::new(0usize));
            let e_hits = export_hits.clone();
            let s_hits = save_as_hits.clone();
            let ea_hits = export_all_hits.clone();

            let handle = cx.open_window(size(px(win_w), px(600.0)), |window, cx| {
                let view = cx.new(|_| ToolbarHarness {
                    sidebar_width: sidebar_w,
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
                let menu = "toolbar-export-menu-trigger";
                assert_eq!(window.find(menu).disabled(), Some(true));
                window.hover(menu, cx);
                window.render_frame(cx);
                let hint = window.find((menu, 1usize));
                assert!(hint.visible());
                assert_eq!(hint.label(), Some("更多导出选项"));
                window.click(menu, cx);
                assert!(window.try_find(TOOLBAR_SAVE_AS_ID).is_none());
                assert!(window.try_find(TOOLBAR_EXPORT_ALL_ID).is_none());

                assert_eq!(export_hits.get(), 0);
                assert_eq!(save_as_hits.get(), 0);
                assert_eq!(export_all_hits.get(), 0);
            })
            .unwrap();
        }
    }
}
