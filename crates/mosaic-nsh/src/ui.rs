//! Shared app-owned narrow UI wrapper over `nsh/base` (`ADR-0001` / `DESIGN.md` / `TKR-06`).
//!
//! Feature views inside `mosaic-nsh` MUST consume these narrow semantic primitives rather than
//! styling raw `nsh_base` controls ad hoc or declaring colour literals. Every style binding uses
//! reactive closures (`move || theme().*`) per NSH's one-time execution signal model.

use mosaic_core::theme::{
    BODY_PX, DISPLAY_PX, META_PX, PIXEL_MARK_TILES, RADIUS_CARD, RADIUS_CHECK, RADIUS_CONTROL,
    SPACE_LG, SPACE_MD, SPACE_SM, SPACE_XS, TITLE_PX,
};
use nsh_base::{button, theme};
use nsh_core::prelude::*;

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
    let label = label.into();
    let (pad_x, pad_y) = match size {
        UiButtonSize::Sm => (px(SPACE_MD), px(SPACE_XS)),
        UiButtonSize::Md => (px(SPACE_LG), px(SPACE_SM)),
    };

    button()
        .accessibility_label(Some(label.clone()))
        .disabled(state.disabled || state.busy)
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
        .selected_style(move |s| {
            s.bg(move || theme().sidebar_accent)
                .border_color(move || theme().ring)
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
