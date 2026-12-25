//! Shared app-owned narrow UI wrapper over `nsh/base` (`ADR-0001` / `DESIGN.md` / `TKR-06`).
//!
//! Feature views inside `mosaic-nsh` MUST consume these narrow semantic primitives rather than
//! styling raw `nsh_base` controls ad hoc or declaring colour literals. Every style binding uses
//! reactive closures (`move || theme().*`) per NSH's one-time execution signal model.

use mosaic_core::theme::{
    BODY_PX, DISPLAY_PX, META_PX, RADIUS_CARD, RADIUS_CHECK, RADIUS_CONTROL, TITLE_PX,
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

/// Semantic typography role restricted to Windows DirectWrite `NORMAL (400)` and `SEMIBOLD (600)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiTextRole {
    Display,
    Title,
    Body,
    Meta,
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

/// App-owned narrow button wrapping `nsh_base::button()` with semantic tokens and instant focus ring.
///
/// Follows desktop anti-Web-inertia (`DA15`): default arrow cursor on in-app command buttons,
/// instant `focus_visible` outline using `theme().ring`, and zero `.style_when(..., PointerEvents::None)`.
pub fn ui_button<F>(
    label: impl Into<SharedString>,
    variant: UiButtonVariant,
    size: UiButtonSize,
    on_press: F,
) -> impl IntoElement
where
    F: Fn() + 'static,
{
    let label = label.into();
    let (pad_x, pad_y) = match size {
        UiButtonSize::Sm => (px(12.0), px(4.0)),
        UiButtonSize::Md => (px(16.0), px(8.0)),
    };

    button()
        .accessibility_label(Some(label.clone()))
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
        .focus_visible(move |s| s.border_color(move || theme().ring))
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

/// Mosaic's 4×4 `PixelMark` identity rendered inside NSH using projected `primary` and `foreground` tokens.
pub fn ui_pixel_mark_lg() -> View {
    const TILES: [[Option<f32>; 4]; 4] = [
        [Some(0.18), Some(0.32), Some(0.12), Some(0.26)],
        [Some(0.40), None, None, Some(0.20)],
        [Some(0.14), None, None, Some(0.36)],
        [Some(0.30), Some(0.10), Some(0.24), Some(0.16)],
    ];

    let mut grid = view().flex_col().gap(px(4.0));
    for row_tiles in TILES {
        let mut row = view().flex_row().gap(px(4.0));
        for tile in row_tiles {
            let cell = match tile {
                None => view()
                    .w(px(12.0))
                    .h(px(12.0))
                    .rounded(px(2.0))
                    .bg(move || theme().primary),
                Some(alpha) => view()
                    .w(px(12.0))
                    .h(px(12.0))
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
