//! Shared app-owned narrow UI wrapper over `nsh/base` (`ADR-0001` / `DESIGN.md` / `TKR-06`).
//!
//! Feature views inside `mosaic-nsh` MUST consume these narrow semantic primitives rather than
//! styling raw `nsh_base` controls ad hoc or declaring colour literals. Every style binding uses
//! reactive closures (`move || theme().*`) per NSH's one-time execution signal model.

use mosaic_core::theme::{
    BODY_PX, DISPLAY_PX, META_PX, PIXEL_MARK_TILES, RADIUS_CARD, RADIUS_CHECK, RADIUS_CONTROL,
    RADIUS_PILL, SETTING_CARD_MIN_HEIGHT, SETTING_LABEL_WRAP_MIN_WIDTH, SETTINGS_RAIL_BREAKPOINT,
    SETTINGS_RAIL_COLLAPSED_WIDTH, SETTINGS_RAIL_WIDTH, SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS,
    TITLE_PX,
};
use nsh_base::{LinkOpenWith, button, input, link, switch, theme, tooltip};
use nsh_core::prelude::*;

/// Returns the NSH UI registries required by Mosaic's pure-Rust embedded surfaces.
pub fn ui_sets() -> Vec<nsh_core::element::Registry> {
    vec![nsh_base::registry()]
}

/// Semantic button emphasis tier (`F4`: at most one `Primary` filled action per view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiButtonVariant {
    Primary,
    Secondary,
    Ghost,
}

/// Semantic button size tier on the 4px spacing ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiButtonSize {
    Sm,
    Md,
}

/// Semantic interactive control state forwarded to `nsh_base` controls (`#2` AC2).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UiControlState {
    pub disabled: bool,
    pub selected: bool,
    pub busy: bool,
    pub expanded: Option<bool>,
}

/// Semantic typography role restricted to Windows DirectWrite `NORMAL (400)` and `SEMIBOLD (600)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTextRole {
    Display,
    Title,
    Body,
    Meta,
}

/// Opaque surface canvas wrapper binding `theme().background` so feature views never import `nsh_base::theme`.
pub fn ui_surface_canvas() -> View {
    view()
        .flex_1()
        .flex_col()
        .items_center()
        .justify_center()
        .bg(move || theme().background)
        .p_6()
}

/// Scrollable surface pane binding `theme().background` for detail columns such as Settings.
pub fn ui_scroll_canvas() -> Scroll {
    scroll().flex_1().bg(move || theme().background)
}

/// Left Settings navigation rail surface bound to `theme().sidebar` and `1px` right divider.
pub fn ui_nav_rail(width: impl IntoReactive<Points>) -> View {
    let width = width.into_reactive();
    view()
        .w(move || width.get())
        .flex_shrink_0()
        .flex_col()
        .gap(px(SPACE_XS))
        .p(px(SPACE_SM))
        .bg(move || theme().sidebar)
        .border_r_1()
        .border_color(move || theme().sidebar_border)
}

/// Explicit `<Text>` wrapper enforcing `DESIGN.md` scale and two-weight DirectWrite discipline.
pub fn ui_text(content: impl IntoReactive<SharedString>, role: UiTextRole) -> Text {
    let (size, weight, muted) = match role {
        UiTextRole::Display => (DISPLAY_PX, FontWeight::SEMIBOLD, false),
        UiTextRole::Title => (TITLE_PX, FontWeight::SEMIBOLD, false),
        UiTextRole::Body => (BODY_PX, FontWeight::NORMAL, false),
        UiTextRole::Meta => (META_PX, FontWeight::NORMAL, true),
    };
    text(content)
        .text_size(px(size))
        .font_weight(weight)
        .text_color(move || {
            if muted {
                theme().muted_foreground
            } else {
                theme().foreground
            }
        })
}

/// Selectable/copyable `<Text>` wrapper (`.select_text()`) for About copy, versions, and previews.
pub fn ui_selectable_text(content: impl IntoReactive<SharedString>, role: UiTextRole) -> Text {
    ui_text(content, role).select_text()
}

/// High-contrast semantic error/danger text (`theme().destructive`, WCAG AA `>= 4.5:1`).
pub fn ui_danger_text(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .text_size(px(META_PX))
        .font_weight(FontWeight::NORMAL)
        .text_color(move || theme().destructive)
}

/// `1px` horizontal hairline divider bound strictly to `theme().sidebar_border`.
pub fn ui_divider() -> View {
    view()
        .w_full()
        .h(px(1.0))
        .bg(move || theme().sidebar_border)
}

/// Grouped section heading (`SEMIBOLD`, `13px`, muted label) for Settings cards.
pub fn ui_section_header(title: impl IntoReactive<SharedString>) -> View {
    view().w_full().pt(px(SPACE_XS)).pb(px(SPACE_XS)).child(
        text(title)
            .text_size(px(BODY_PX))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(move || theme().muted_foreground),
    )
}

/// App-owned narrow button wrapping `nsh_base::button()` with default interactive state.
pub fn ui_button<F>(
    label: impl Into<SharedString>,
    variant: UiButtonVariant,
    size: UiButtonSize,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    ui_button_with_state(label, variant, size, UiControlState::default(), on_press)
}

fn styled_button_core<F>(
    label: SharedString,
    variant: UiButtonVariant,
    size: UiButtonSize,
    disabled: impl IntoReactive<bool>,
    state: UiControlState,
    with_selected_style: bool,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    let disabled = disabled.into_reactive();
    let (pad_x, pad_y) = match size {
        UiButtonSize::Sm => (px(SPACE_MD), px(SPACE_XS)),
        UiButtonSize::Md => (px(SPACE_LG), px(SPACE_SM)),
    };

    let base = button()
        .accessibility_label(Some(label.clone()))
        .disabled(move || disabled.get())
        .selected(state.selected)
        .busy(state.busy)
        .expanded(state.expanded)
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .px(pad_x)
        .py(pad_y)
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .bg(move || match variant {
            UiButtonVariant::Primary => theme().primary,
            UiButtonVariant::Secondary => theme().secondary,
            UiButtonVariant::Ghost => AdaptiveColor::TRANSPARENT,
        })
        .border_color(move || match variant {
            UiButtonVariant::Primary => theme().primary,
            UiButtonVariant::Secondary => theme().input,
            UiButtonVariant::Ghost => AdaptiveColor::TRANSPARENT,
        })
        .hover(move |s| match variant {
            UiButtonVariant::Primary => s.opacity(0.92),
            UiButtonVariant::Secondary | UiButtonVariant::Ghost => s.bg(move || theme().accent),
        })
        .active(move |s| s.opacity(0.84))
        .focus_visible(move |s| match variant {
            // Primary already uses `theme().primary == theme().ring`, so use high-contrast
            // `theme().foreground` at 2px to keep keyboard focus unmistakably visible.
            UiButtonVariant::Primary => s.border_2().border_color(move || theme().foreground),
            UiButtonVariant::Secondary | UiButtonVariant::Ghost => {
                s.border_2().border_color(move || theme().ring)
            }
        })
        .disabled_style(move |s| s.opacity(0.45))
        .child(
            text(label)
                .text_size(px(BODY_PX))
                .font_weight(match variant {
                    UiButtonVariant::Primary => FontWeight::SEMIBOLD,
                    UiButtonVariant::Secondary | UiButtonVariant::Ghost => FontWeight::NORMAL,
                })
                .text_color(move || match variant {
                    UiButtonVariant::Primary => theme().primary_foreground,
                    UiButtonVariant::Secondary => theme().secondary_foreground,
                    UiButtonVariant::Ghost => theme().foreground,
                }),
        );

    if with_selected_style {
        base.selected_style(move |s| {
            s.bg(move || theme().sidebar_accent)
                .border_color(move || theme().ring)
        })
        .into_element()
    } else {
        base.into_element()
    }
}

/// App-owned narrow button wrapping `nsh_base::button()` with explicit semantic `variant`, `size`,
/// and `UiControlState` (`disabled`/`selected`/`busy`/`expanded`).
///
/// Follows desktop anti-Web-inertia (`DA15`): default arrow cursor on in-app command buttons,
/// instant high-contrast `focus_visible` border (`theme().foreground` on `Primary` so the ring
/// never blends into the terracotta fill, `theme().ring` on `Secondary`/`Ghost`), and zero
/// `.style_when(..., PointerEvents::None)`.
pub fn ui_button_with_state<F>(
    label: impl Into<SharedString>,
    variant: UiButtonVariant,
    size: UiButtonSize,
    state: UiControlState,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    styled_button_core(
        label.into(),
        variant,
        size,
        state.disabled || state.busy,
        state,
        true,
        on_press,
    )
}

/// Reactive action button whose `disabled` state tracks live validation signals without re-creating
/// the component tree (desktop arrow cursor, zero `PointerEvents::None` in `.style_when`).
pub fn ui_action_button<F>(
    label: impl Into<SharedString>,
    variant: UiButtonVariant,
    size: UiButtonSize,
    disabled: impl IntoReactive<bool>,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    styled_button_core(
        label.into(),
        variant,
        size,
        disabled,
        UiControlState::default(),
        false,
        on_press,
    )
}

/// Reactive segmented choice button for Settings pickers (Theme mode, Windows Material Tier).
pub fn ui_option_button<F>(
    label: impl Into<SharedString>,
    selected: impl IntoReactive<bool>,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    let label = label.into();
    let selected = selected.into_reactive();
    let selected_prop = selected.clone();
    let selected_weight = selected;

    button()
        .accessibility_label(Some(label.clone()))
        .selected(move || selected_prop.get())
        .on_press(on_press)
        .flex_row()
        .items_center()
        .justify_center()
        .px(px(SPACE_MD))
        .py(px(SPACE_XS))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .bg(move || theme().secondary)
        .border_color(move || theme().input)
        .selected_style(|s| {
            s.bg(move || theme().sidebar_accent)
                .border_color(move || theme().ring)
        })
        .hover(|s| s.bg(move || theme().accent))
        .active(|s| s.opacity(0.84))
        .focus_visible(|s| s.border_2().border_color(move || theme().ring))
        .child(
            text(label)
                .text_size(px(BODY_PX))
                .font_weight(FontWeight::NORMAL)
                .style_when(
                    move || selected_weight.get(),
                    |s| s.font_weight(FontWeight::SEMIBOLD),
                )
                .text_color(move || theme().foreground),
        )
}

/// App-owned card container following `DESIGN.md` `8px` radius and `1px` hairline border.
pub fn ui_card() -> View {
    view()
        .flex_col()
        .rounded(px(RADIUS_CARD))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .p_6()
}

/// Grouped setting card (`64px` min-height, `8px` radius, `1px` hairline border) that wraps its
/// trailing control onto its own row whenever remaining label width falls below `120px`.
pub fn ui_setting_card(
    title: impl IntoReactive<SharedString>,
    description: Option<SharedString>,
    wrap_control: impl IntoReactive<bool>,
    control: impl IntoElement,
) -> View {
    let wrap = wrap_control.into_reactive();

    let mut label_col = view()
        .flex_1()
        .min_w(px(SETTING_LABEL_WRAP_MIN_WIDTH))
        .flex_col()
        .gap(px(SPACE_XS))
        .child(ui_text(title, UiTextRole::Body));

    if let Some(desc) = description {
        label_col = label_col.child(ui_text(desc, UiTextRole::Meta));
    }

    view()
        .w_full()
        .min_h(px(SETTING_CARD_MIN_HEIGHT))
        .px(px(SPACE_LG))
        .py(px(SPACE_MD))
        .rounded(px(RADIUS_CARD))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().card)
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(SPACE_LG))
        .style_when(
            move || wrap.get(),
            |s| s.flex_col().items_stretch().gap(px(SPACE_MD)),
        )
        .child(label_col)
        .child(view().flex_shrink_0().child(control))
}

/// Settings navigation rail entry supporting `232px` expanded mode and `54px` (`52–56px`) icon
/// collapse at `<= 760px` with `DESIGN.md`'s `3px` terracotta left accent selection indicator.
pub fn ui_nav_rail_item<F>(
    label: impl Into<SharedString>,
    icon_text: impl Into<SharedString>,
    selected: impl IntoReactive<bool>,
    collapsed: impl IntoReactive<bool>,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    let label = label.into();
    let icon_text = icon_text.into();
    let selected = selected.into_reactive();
    let selected_prop = selected.clone();
    let selected_indicator = selected.clone();
    let selected_icon = selected.clone();
    let selected_label = selected;
    let collapsed = collapsed.into_reactive();
    let collapsed_layout = collapsed.clone();
    let collapsed_label = collapsed;

    button()
        .accessibility_label(Some(label.clone()))
        .accessibility_hint(Some(label.clone()))
        .selected(move || selected_prop.get())
        .on_press(on_press)
        .w_full()
        .h(px(36.0))
        .px(px(SPACE_SM))
        .rounded(px(RADIUS_CONTROL))
        .flex_row()
        .items_center()
        .gap(px(SPACE_SM))
        .style_when(
            move || collapsed_layout.get(),
            |s| s.justify_center().px(px(SPACE_XS)).gap(px(SPACE_XS)),
        )
        .bg(AdaptiveColor::TRANSPARENT)
        .selected_style(|s| s.bg(move || theme().sidebar_accent))
        .hover(|s| s.bg(move || theme().accent))
        .active(|s| s.opacity(0.84))
        .focus_visible(|s| s.border_2().border_color(move || theme().ring))
        // 3px left-edge joined terracotta accent indicator (`DESIGN.md` / `#3` AC2)
        .child(
            view()
                .w(px(3.0))
                .h(px(16.0))
                .rounded(px(RADIUS_PILL))
                .bg(move || {
                    if selected_indicator.get() {
                        theme().sidebar_primary
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                }),
        )
        .child(
            view()
                .w(px(20.0))
                .h(px(20.0))
                .items_center()
                .justify_center()
                .child(
                    text(icon_text)
                        .text_size(px(BODY_PX))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            if selected_icon.get() {
                                theme().sidebar_primary
                            } else {
                                theme().muted_foreground
                            }
                        }),
                ),
        )
        .child(when(move || !collapsed_label.get(), {
            let label = label.clone();
            let selected_label = selected_label.clone();
            move || {
                let selected_weight = selected_label.clone();
                text(label.clone())
                    .text_size(px(BODY_PX))
                    .font_weight(FontWeight::NORMAL)
                    .style_when(
                        move || selected_weight.get(),
                        |s| s.font_weight(FontWeight::SEMIBOLD),
                    )
                    .text_color(move || theme().sidebar_foreground)
            }
        }))
}

/// App-owned narrow text input over `nsh_base::input()` with gated `control_edge` border (`theme().input`)
/// and high-contrast error (`theme().destructive`) + focus ring (`theme().ring`) styling.
pub fn ui_text_input<FChange, FSubmit>(
    value: impl IntoReactive<String>,
    placeholder: impl IntoReactive<String>,
    invalid: impl IntoReactive<bool>,
    on_change: FChange,
    on_submit: FSubmit,
) -> Input
where
    FChange: Fn(&str) + 'static,
    FSubmit: Fn(&str) + 'static,
{
    let invalid_border = invalid.into_reactive();
    let invalid_focus = invalid_border.clone();

    input()
        .value(value)
        .placeholder(placeholder)
        .placeholder_color(move || color(theme().muted_foreground))
        .caret_color(move || color(theme().foreground))
        .selection_color(move || color(theme().sidebar_accent))
        .on_change(on_change)
        .on_submit(on_submit)
        .h(px(34.0))
        .px(px(SPACE_MD))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(move || {
            if invalid_border.get() {
                theme().destructive
            } else {
                theme().input
            }
        })
        .bg(move || theme().background)
        .text_size(px(BODY_PX))
        .font_weight(FontWeight::NORMAL)
        .text_color(move || theme().foreground)
        .focus_visible(move |s| {
            s.border_2().border_color(move || {
                if invalid_focus.get() {
                    theme().destructive
                } else {
                    theme().ring
                }
            })
        })
}

/// App-owned narrow toggle switch over `nsh_base::switch()` bound strictly to `theme().*`
/// (desktop arrow cursor, gated `control_edge` unchecked border, terracotta checked fill).
pub fn ui_switch<F>(
    label: impl Into<SharedString>,
    checked: impl IntoReactive<bool>,
    disabled: impl IntoReactive<bool>,
    on_change: F,
) -> impl IntoElement
where
    F: Fn(&bool) + 'static,
{
    let label = label.into();
    let checked = checked.into_reactive();
    let disabled = disabled.into_reactive();

    switch()
        .checked(move || checked.get())
        .disabled(move || disabled.get())
        .accessibility_label(Some(label))
        .on_change(on_change)
        .rounded(px(RADIUS_PILL))
        .focus_visible(|s| s.border_2().border_color(move || theme().ring))
        .disabled_style(|s| s.opacity(0.45))
        .track_style(|s| {
            s.w(px(40.0))
                .h(px(22.0))
                .px(px(2.0))
                .flex_row()
                .items_center()
                .justify_start()
                .rounded(px(RADIUS_PILL))
                .border_1()
                .border_color(move || theme().input)
                .bg(move || theme().muted)
                .checked(|c| {
                    c.justify_end()
                        .bg(move || theme().primary)
                        .border_color(move || theme().primary)
                })
        })
        .thumb_style(|s| {
            s.w(px(16.0))
                .h(px(16.0))
                .rounded(px(RADIUS_PILL))
                .bg(move || theme().foreground)
                .checked(|c| c.bg(move || theme().primary_foreground))
        })
}

/// External hyperlink over `nsh_base::link()` (`LinkOpenWith::App` delegated to Host Shell).
///
/// This is the ONLY control in Mosaic permitted to apply `Cursor::Pointer` (`DA15` / `#3` AC6).
pub fn ui_external_link<F>(
    label: impl IntoReactive<SharedString>,
    href: impl IntoReactive<Option<SharedString>>,
    on_open: F,
) -> impl IntoElement
where
    F: Fn(&SharedString) + 'static,
{
    let label = label.into_reactive();
    let label_for_a11y = label.clone();
    let href = href.into_reactive();

    link()
        .href(move || href.get())
        .open_with(LinkOpenWith::App)
        .accessibility_label(move || Some(label_for_a11y.get()))
        .on_open(on_open)
        .cursor(Cursor::Pointer)
        .rounded(px(RADIUS_CHECK))
        .px(px(SPACE_XS))
        .py(px(2.0))
        .focus_visible(|s| s.border_2().border_color(move || theme().ring))
        .child(
            text(label)
                .text_size(px(BODY_PX))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || theme().primary)
                .hover(|s| s.underline()),
        )
}

/// Compact keycap / metadata badge with `4px` radius (`RADIUS_CHECK`) and hairline border.
pub fn ui_badge(label: impl Into<SharedString>) -> View {
    view()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_CHECK))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().muted)
        .px_2()
        .py_1()
        .child(ui_text(label.into(), UiTextRole::Meta))
}

/// Mosaic's 4×4 `PixelMark` identity rendered inside NSH using single-source `PIXEL_MARK_TILES`.
pub fn ui_pixel_mark_lg() -> View {
    let mut grid = view().flex_col().gap(px(SPACE_XS));
    for row_tiles in PIXEL_MARK_TILES {
        let mut row = view().flex_row().gap(px(SPACE_XS));
        for tile in row_tiles {
            let cell = match tile {
                None => view()
                    .w(px(SPACE_MD))
                    .h(px(SPACE_MD))
                    .rounded(px(2.0))
                    .bg(move || theme().primary),
                Some(alpha) => view()
                    .w(px(SPACE_MD))
                    .h(px(SPACE_MD))
                    .rounded(px(2.0))
                    .bg(move || theme().foreground)
                    .opacity(alpha),
            };
            row = row.child(cell);
        }
        grid = grid.child(row);
    }
    grid
}

/// Sidebar container pane binding `theme().sidebar` and `1px` right divider (`FolderTreeSurface`).
pub fn ui_sidebar_container() -> View {
    view()
        .flex_1()
        .w_full()
        .h_full()
        .flex_col()
        .bg(move || theme().sidebar)
        .border_r_1()
        .border_color(move || theme().sidebar_border)
}

/// Keep the header outside the scroll region; wrap controls rather than shrinking labels.
pub fn ui_sidebar_header() -> View {
    view()
        .w_full()
        .min_h(px(48.0))
        .py(px(SPACE_XS))
        .flex_shrink_0()
        .flex_row()
        .flex_wrap()
        .gap(px(SPACE_XS))
        .items_center()
        .justify_between()
        .px(px(SPACE_SM))
        .border_b_1()
        .border_color(move || theme().sidebar_border)
}

/// Muted `tabular-nums` metadata counter text (e.g. sidebar totals, recursive folder counts).
pub fn ui_tabular_meta_text(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .tabular_nums()
        .text_size(px(META_PX))
        .font_weight(FontWeight::NORMAL)
        .text_color(move || theme().muted_foreground)
}

// Child glyphs align with their parent label. Every guide runs through the
// parent chevron centre, including while the focus border is visible.
const TREE_GLYPH: f32 = 20.0;
const TREE_STEP: f32 = TREE_GLYPH + SPACE_XS;
const TREE_FOCUS: f32 = 2.0;
const TREE_GUIDE_X: f32 = TREE_FOCUS + SPACE_XS + TREE_GLYPH / 2.0;

fn max_tree_indent(width: f32) -> f32 {
    // Leave the row's glyph, name, dot and trailing action usable at any depth.
    ((width - 124.0) / TREE_STEP).floor().max(0.0) * TREE_STEP
}

fn tree_name_hint(label: SharedString) -> AnyElement {
    tooltip()
        .max_w(move || px(window().width.0 - 2.0 * SPACE_SM))
        .bg(move || theme().background)
        .border_1()
        .border_color(move || theme().sidebar_border)
        .rounded(px(RADIUS_CONTROL))
        .px(px(SPACE_SM))
        .py(px(SPACE_XS))
        .child(ui_text(label, UiTextRole::Body))
        .into_element()
}

/// Vertical `1px` tree indent guides (`theme().sidebar_border`) per nesting level.
pub fn ui_tree_indent_guides(depth: usize) -> View {
    let mut guides = view()
        .flex_row()
        .h_full()
        .flex_shrink_0()
        .max_w(move || px(max_tree_indent(window().width.0)))
        .overflow_hidden();
    for _ in 0..depth {
        guides = guides.child(
            view()
                .w(px(TREE_STEP))
                .h_full()
                .flex_shrink_0()
                .pl(px(TREE_GUIDE_X))
                .child(
                    view()
                        .w(px(1.0))
                        .h_full()
                        .bg(move || theme().sidebar_border),
                ),
        );
    }
    guides
}

/// Fixed-width `12px` slot displaying Mosaic's `6px` orange **Unexported State** dot (`theme().primary`).
pub fn ui_unexported_dot(visible: bool) -> View {
    let slot = view()
        .w(px(SPACE_MD))
        .h_full()
        .flex_shrink_0()
        .items_center()
        .justify_center();
    if visible {
        slot.child(
            view()
                .label(SharedString::from("已编辑未导出"))
                .w(px(6.0))
                .h(px(6.0))
                .rounded_full()
                .bg(move || theme().primary),
        )
    } else {
        slot
    }
}

/// Compact `24×24` tree-row icon button (e.g. document remove trigger) over `nsh_base::button()`.
pub fn ui_tree_icon_button<F>(
    glyph: impl Into<SharedString>,
    accessibility_label: impl Into<SharedString>,
    disabled: bool,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    button()
        .accessibility_label(Some(accessibility_label.into()))
        .disabled(disabled)
        .disabled_style(move |s| s.opacity(0.45))
        .on_press(on_press)
        .w(px(24.0))
        .h(px(24.0))
        .mr(px(SPACE_XS))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(RADIUS_CHECK))
        .bg(AdaptiveColor::TRANSPARENT)
        .hover(move |s| s.bg(move || theme().accent))
        .focus_visible(move |s| s.border_2().border_color(move || theme().ring))
        .child(
            text(glyph.into())
                .text_size(px(BODY_PX))
                .font_weight(FontWeight::NORMAL)
                .text_color(move || theme().muted_foreground),
        )
}

/// Compact `32px` collapsible folder row with aligned icon rail, `1px` vertical guides,
/// unexported ancestor dot, and right-aligned `tabular-nums` recursive file count.
pub fn ui_tree_folder_row<F>(
    label: impl Into<SharedString>,
    depth: usize,
    is_expanded: bool,
    file_count: usize,
    shows_unexported_dot: bool,
    on_toggle: F,
) -> AnyElement
where
    F: Fn() + 'static,
{
    let label = label.into();
    let chevron = if is_expanded { "▾" } else { "▸" };
    let count_text = SharedString::from(file_count.to_string());
    let a11y_label = SharedString::from(format!("文件夹 {label}，包含 {file_count} 个文件"));

    view()
        .w_full()
        .h(px(32.0))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .rounded(px(RADIUS_CONTROL))
        .child(
            // Matching 3px leading rail spacer so folder icons align identically with
            // document icons beneath the 3px terracotta selection pill column.
            view().w(px(3.0)).flex_shrink_0(),
        )
        .child(ui_tree_indent_guides(depth))
        .child(
            button()
                .accessibility_label(Some(a11y_label))
                .tooltip(tree_name_hint(label.clone()))
                .expanded(Some(is_expanded))
                .on_press(on_toggle)
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .flex_row()
                .items_center()
                .gap(px(SPACE_XS))
                .px(px(SPACE_XS))
                .border_2()
                .border_color(AdaptiveColor::TRANSPARENT)
                .rounded(px(RADIUS_CONTROL))
                .bg(AdaptiveColor::TRANSPARENT)
                .hover(move |s| s.bg(move || theme().accent))
                .focus_visible(move |s| s.border_2().border_color(move || theme().ring))
                .child(
                    // Unified left icon alignment rail
                    view()
                        .w(px(TREE_GLYPH))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .child(
                            text(chevron)
                                .text_size(px(META_PX))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(move || theme().muted_foreground),
                        ),
                )
                .child(
                    text(label)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(BODY_PX))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().sidebar_foreground),
                )
                .child(ui_unexported_dot(shows_unexported_dot))
                .child(
                    // Right-aligned tabular-nums recursive count visually decoupled from dot
                    view()
                        .min_w(px(24.0))
                        .flex_shrink_0()
                        .flex_row()
                        .justify_end()
                        .child(ui_tabular_meta_text(count_text).text_right()),
                ),
        )
        .into_element()
}

/// Visual properties for a document row in `FolderTreeSurface`.
pub struct UiTreeDocumentRowProps {
    pub label: SharedString,
    pub kind_glyph: SharedString,
    pub depth: usize,
    pub is_active: bool,
    pub shows_unexported_dot: bool,
    pub remove_disabled: bool,
}

/// Compact `32px` document row with `3px` terracotta left-edge selection pill, `1px` vertical
/// guides, aligned kind icon rail, unexported dot, and trailing remove icon button.
pub fn ui_tree_document_row<FSelect, FRemove>(
    props: UiTreeDocumentRowProps,
    on_select: FSelect,
    on_remove: FRemove,
) -> AnyElement
where
    FSelect: Fn() + 'static,
    FRemove: Fn() + 'static,
{
    let UiTreeDocumentRowProps {
        label,
        kind_glyph,
        depth,
        is_active,
        shows_unexported_dot,
        remove_disabled,
    } = props;
    let remove_label = SharedString::from(format!("移除 {label}"));

    view()
        .w_full()
        .h(px(32.0))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .rounded(px(RADIUS_CONTROL))
        .bg(move || {
            if is_active {
                theme().sidebar_accent
            } else {
                AdaptiveColor::TRANSPARENT
            }
        })
        .hover(move |s| {
            if is_active {
                s.bg(move || theme().sidebar_accent)
            } else {
                s.bg(move || theme().accent)
            }
        })
        .child(
            // 3px left-edge terracotta accent selection pill (`DESIGN.md` & `#4` AC3)
            view()
                .w(px(3.0))
                .h(px(16.0))
                .flex_shrink_0()
                .rounded_full()
                .bg(move || {
                    if is_active {
                        theme().sidebar_primary
                    } else {
                        AdaptiveColor::TRANSPARENT
                    }
                }),
        )
        .child(ui_tree_indent_guides(depth))
        .child(
            button()
                .accessibility_label(Some(label.clone()))
                .tooltip(tree_name_hint(label.clone()))
                .selected(is_active)
                .on_press(on_select)
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .flex_row()
                .items_center()
                .gap(px(SPACE_XS))
                .px(px(SPACE_XS))
                .border_2()
                .border_color(AdaptiveColor::TRANSPARENT)
                .rounded(px(RADIUS_CONTROL))
                .bg(AdaptiveColor::TRANSPARENT)
                .focus_visible(move |s| s.border_2().border_color(move || theme().ring))
                .child(
                    // Unified left icon alignment rail matching folder rows
                    view()
                        .w(px(TREE_GLYPH))
                        .flex_shrink_0()
                        .items_center()
                        .justify_center()
                        .child(
                            text(kind_glyph)
                                .text_size(px(META_PX))
                                .font_weight(FontWeight::NORMAL)
                                .text_color(move || {
                                    if is_active {
                                        theme().sidebar_primary
                                    } else {
                                        theme().muted_foreground
                                    }
                                }),
                        ),
                )
                .child(
                    text(label)
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(BODY_PX))
                        .font_weight(if is_active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(move || theme().sidebar_foreground),
                )
                .child(ui_unexported_dot(shows_unexported_dot)),
        )
        .child(ui_tree_icon_button(
            "×",
            remove_label,
            remove_disabled,
            on_remove,
        ))
        .into_element()
}

/// Returns `true` when the Settings viewport width is at or below the `760px` rail collapse threshold.
pub const fn should_collapse_settings_rail(viewport_width: f32) -> bool {
    viewport_width <= SETTINGS_RAIL_BREAKPOINT
}

/// Returns the active Settings navigation rail width (`232px` expanded, `54px` collapsed at `<= 760px`).
pub const fn settings_rail_width(viewport_width: f32) -> f32 {
    if should_collapse_settings_rail(viewport_width) {
        SETTINGS_RAIL_COLLAPSED_WIDTH
    } else {
        SETTINGS_RAIL_WIDTH
    }
}

/// Computes remaining label width inside a setting card given content width, trailing control width, and gap.
pub fn setting_card_remaining_label_width(
    card_content_width: f32,
    control_width: f32,
    gap: f32,
) -> f32 {
    (card_content_width - control_width - gap).max(0.0)
}

/// Returns `true` when remaining label width drops below `120px` so the trailing control wraps onto its own row.
pub const fn should_wrap_setting_card(remaining_label_width: f32) -> bool {
    remaining_label_width < SETTING_LABEL_WRAP_MIN_WIDTH
}

#[cfg(test)]
mod tests {
    use mosaic_core::theme::{
        SETTING_LABEL_WRAP_MIN_WIDTH, SETTINGS_RAIL_BREAKPOINT, SETTINGS_RAIL_COLLAPSED_WIDTH,
        SETTINGS_RAIL_WIDTH,
    };

    use super::{
        setting_card_remaining_label_width, settings_rail_width, should_collapse_settings_rail,
        should_wrap_setting_card,
    };

    #[test]
    fn deep_tree_keeps_whole_guides_and_space_for_label_dot_and_remove() {
        for width in [180.0, 240.0, 420.0] {
            let indent = super::max_tree_indent(width);
            assert!(
                indent >= 48.0,
                "root and nested folder must align with their children"
            );
            assert_eq!(indent % super::TREE_STEP, 0.0);
            assert!(
                width - indent >= 124.0,
                "indenting cannot displace the row actions"
            );
            assert!(width - indent < 124.0 + super::TREE_STEP);
        }
    }

    #[test]
    fn settings_rail_collapses_at_or_below_760px_into_52_to_56px_icon_strip() {
        assert!(should_collapse_settings_rail(SETTINGS_RAIL_BREAKPOINT));
        assert!(should_collapse_settings_rail(760.0));
        assert!(should_collapse_settings_rail(640.0));
        assert!(!should_collapse_settings_rail(760.5));
        assert!(!should_collapse_settings_rail(900.0));

        let collapsed = settings_rail_width(760.0);
        assert_eq!(collapsed, SETTINGS_RAIL_COLLAPSED_WIDTH);
        assert!(
            (52.0..=56.0).contains(&collapsed),
            "collapsed rail width {collapsed} must stay within 52..=56px"
        );
        assert_eq!(settings_rail_width(761.0), SETTINGS_RAIL_WIDTH);
        assert_eq!(settings_rail_width(900.0), 232.0);
    }

    #[test]
    fn setting_card_wraps_trailing_control_when_remaining_label_width_below_120px() {
        assert!(!should_wrap_setting_card(SETTING_LABEL_WRAP_MIN_WIDTH));
        assert!(!should_wrap_setting_card(120.0));
        assert!(!should_wrap_setting_card(240.0));
        assert!(should_wrap_setting_card(119.9));
        assert!(should_wrap_setting_card(0.0));

        let narrow_remaining = setting_card_remaining_label_width(400.0, 280.0, 16.0);
        assert_eq!(narrow_remaining, 104.0);
        assert!(should_wrap_setting_card(narrow_remaining));

        let wide_remaining = setting_card_remaining_label_width(520.0, 280.0, 16.0);
        assert_eq!(wide_remaining, 224.0);
        assert!(!should_wrap_setting_card(wide_remaining));

        // Clamps negative overflow to 0.0
        assert_eq!(setting_card_remaining_label_width(200.0, 260.0, 16.0), 0.0);
    }
}
