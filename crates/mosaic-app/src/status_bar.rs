//! Full-window status and zoom controls, independent of the Folder Tree.

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    RenderOnce, Role, ScrollHandle, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window,
    component::{
        Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    div,
    prelude::FluentBuilder as _,
    px, relative,
};
use mosaic_core::{
    mosaic_types::{ZOOM_MAX, ZOOM_MIN},
    theme::{
        BODY_LINE_HEIGHT, META_LINE_HEIGHT, META_REM, SPACE_MD, SPACE_SM, SPACE_XS,
        STATUSBAR_HEIGHT, TITLEBAR_HEIGHT, TOOLBAR_HEIGHT, ThemeTokens,
    },
};

use crate::{
    page_nav::REDACTED_BADGE_LABEL,
    theme_bridge::to_gpui_hsla,
    toolbar::command::{HintedButton, text_metrics, text_width},
};

/// Stable element IDs for status bar readouts and zoom controls.
pub const STATUS_BAR_CONTAINER_ID: &str = "mosaic-status-bar";
const STATUS_READOUTS_ID: &str = "status-bar-readouts";
pub const STATUS_DIMENSIONS_ID: &str = "status-bar-dimensions";
pub const STATUS_EXPORT_PROGRESS_ID: &str = "status-bar-export-progress";
pub const STATUS_ZOOM_OUT_ID: &str = "status-bar-zoom-out";
pub const STATUS_ZOOM_PERCENT_ID: &str = "status-bar-zoom-percent";
pub const STATUS_ZOOM_IN_ID: &str = "status-bar-zoom-in";
pub const STATUS_ZOOM_FIT_ID: &str = "status-bar-zoom-fit";

pub struct StatusBarProps<'a> {
    pub display_dimensions: Option<(u32, u32)>,
    pub zoom: f32,
    pub is_fitted: bool,
    pub has_active_doc: bool,
    pub pdf_page_nav: Option<AnyElement>,
    pub export_progress: Option<&'a str>,
}

/// Shared callback type for status bar zoom/fit command buttons.
pub type StatusActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;

/// Callback hooks for status bar zoom and fit controls.
#[derive(Default)]
pub struct StatusBarCallbacks {
    pub on_zoom_out: Option<StatusActionCallback>,
    pub on_zoom_in: Option<StatusActionCallback>,
    pub on_fit: Option<StatusActionCallback>,
}

/// Formats rotated display pixel dimensions (`W × H`) for `tabular-nums` display.
pub fn format_dimensions(dims: Option<(u32, u32)>) -> Option<String> {
    dims.map(|(w, h)| format!("{w} × {h}"))
}

/// Formats viewport zoom ratio into a rounded percentage (`100%`) or `–` when inactive/invalid.
pub fn format_zoom_percent(zoom: f32, has_active_doc: bool) -> String {
    if !has_active_doc || !zoom.is_finite() || zoom <= 0.0 {
        return "–".to_owned();
    }
    let pct = (zoom * 100.0).round().max(1.0) as u32;
    format!("{pct}%")
}

#[cfg(test)]
fn finish_status_element(el: Stateful<Div>) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    el.test_support().into_any_element()
}

#[cfg(not(test))]
fn finish_status_element(el: Stateful<Div>) -> AnyElement {
    el.into_any_element()
}

#[derive(IntoElement)]
struct StatusReadouts {
    row: Div,
    nav_index: usize,
}

impl RenderOnce for StatusReadouts {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state =
            window.use_keyed_state((STATUS_READOUTS_ID, self.nav_index), cx, |window, cx| {
                let focus = cx.focus_handle();
                let scroll = ScrollHandle::new();
                let reveal = scroll.clone();
                let subscription = window.on_focus_in(&focus, cx, move |window, _| {
                    if reveal.max_offset().y > px(0.) {
                        reveal.scroll_to_item(self.nav_index);
                        window.refresh();
                    }
                });
                (focus, scroll, subscription)
            });
        let (focus, scroll, _) = state.read(cx);
        finish_status_element(
            self.row
                .id(STATUS_READOUTS_ID)
                .track_focus(focus)
                .track_scroll(scroll)
                .overflow_y_scroll(),
        )
    }
}

/// Allow progress and page controls to wrap instead of clipping them beside zoom.
pub fn render_status_bar(
    props: StatusBarProps<'_>,
    tokens: &ThemeTokens,
    callbacks: StatusBarCallbacks,
    window: &Window,
) -> AnyElement {
    if !props.has_active_doc && props.export_progress.is_none() {
        return gpui_kit::Empty.into_any_element();
    }
    let em = f32::from(window.rem_size());
    let meta = em * META_REM;
    let control_height = (em * BODY_LINE_HEIGHT + SPACE_XS).ceil().max(28.0);
    let tokens = *tokens;
    let dims_text = format_dimensions(props.display_dimensions).map(SharedString::from);
    let zoom_text = format_zoom_percent(props.zoom, props.has_active_doc);
    let zoom_disabled = !props.has_active_doc;
    let fit_active = props.has_active_doc && props.is_fitted;
    let fit_selected_bg = to_gpui_hsla(tokens.selection.over(tokens.bar_bg.over(tokens.window_bg)));

    let on_zoom_out = callbacks.on_zoom_out;
    let on_zoom_in = callbacks.on_zoom_in;
    let on_fit = callbacks.on_fit;

    // Wrap zoom to the right of a new line before a single readout can overlap it.
    let mut min_width = dims_text.as_ref().map_or(0., |dims| {
        text_metrics(window, dims.clone(), meta, FontWeight::SEMIBOLD).0
    });
    if props.pdf_page_nav.is_some() {
        min_width = min_width.max(
            text_width(window, REDACTED_BADGE_LABEL, meta, FontWeight::SEMIBOLD)
                + 2. * (SPACE_SM + 1.),
        );
    }
    let nav_index = usize::from(dims_text.is_some());
    // Leave room for the title, commands, one control-height of canvas and a
    // separate zoom row. Two rows keep the page controls together on focus.
    let reserved = TITLEBAR_HEIGHT
        + TOOLBAR_HEIGHT.max(control_height + SPACE_MD)
        + 2. * control_height
        + SPACE_SM
        + 1.;
    let max_height = (window.viewport_size().height - px(reserved)).max(px(2. * control_height));
    let left_section = div()
        .flex_1()
        .min_w(px(min_width))
        .max_w_full()
        .max_h(max_height)
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(SPACE_SM))
        .when_some(dims_text, |this, dims| {
            this.child(finish_status_element(
                div()
                    .id(STATUS_DIMENSIONS_ID)
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(meta))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_gpui_hsla(tokens.ink))
                    .child(dims),
            ))
        })
        .when_some(props.pdf_page_nav, |this, nav| this.child(nav))
        .when_some(props.export_progress, |this, progress| {
            this.child(finish_status_element(
                div()
                    .id(STATUS_EXPORT_PROGRESS_ID)
                    .role(Role::Status)
                    .aria_label(progress.to_owned())
                    .max_w_full()
                    .text_size(px(meta))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_gpui_hsla(tokens.accent_text))
                    .child(progress.to_owned()),
            ))
        });

    let zoom_controls = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SPACE_XS))
        .child(HintedButton::new(
            STATUS_ZOOM_OUT_ID,
            Button::new(STATUS_ZOOM_OUT_ID)
                .ghost()
                .with_size(px(20.0))
                .w(px(28.0))
                .h(px(control_height))
                .icon(Icon::new(IconName::Minus).xsmall())
                .disabled(zoom_disabled || props.zoom <= ZOOM_MIN)
                .text_color(to_gpui_hsla(tokens.ink))
                .on_click(move |_, window, cx| {
                    if let Some(ref cb) = on_zoom_out {
                        cb(window, cx);
                    }
                }),
            "缩小",
            &tokens,
        ))
        .child(finish_status_element(
            div()
                .id(STATUS_ZOOM_PERCENT_ID)
                .min_w(px(meta * 3.0))
                .flex_shrink_0()
                .text_center()
                .whitespace_nowrap()
                .text_size(px(meta))
                .font_weight(FontWeight::NORMAL)
                .text_color(if zoom_disabled {
                    to_gpui_hsla(tokens.muted)
                } else {
                    to_gpui_hsla(tokens.ink)
                })
                .child(zoom_text),
        ))
        .child(HintedButton::new(
            STATUS_ZOOM_IN_ID,
            Button::new(STATUS_ZOOM_IN_ID)
                .ghost()
                .with_size(px(20.0))
                .w(px(28.0))
                .h(px(control_height))
                .icon(Icon::new(IconName::Plus).xsmall())
                .disabled(zoom_disabled || props.zoom >= ZOOM_MAX)
                .text_color(to_gpui_hsla(tokens.ink))
                .on_click(move |_, window, cx| {
                    if let Some(ref cb) = on_zoom_in {
                        cb(window, cx);
                    }
                }),
            "放大",
            &tokens,
        ))
        .child(HintedButton::new(
            STATUS_ZOOM_FIT_ID,
            Button::new(STATUS_ZOOM_FIT_ID)
                .ghost()
                .with_size(px(20.0))
                .w(px(28.0))
                .h(px(control_height))
                .icon(Icon::new(IconName::Maximize).xsmall())
                .w_auto()
                .px(px(SPACE_SM))
                .child(crate::toolbar::command::label("适应", em))
                .selected(fit_active)
                .disabled(zoom_disabled)
                .text_color(if fit_active {
                    to_gpui_hsla(tokens.accent_text)
                } else {
                    to_gpui_hsla(tokens.ink)
                })
                .when(fit_active, |btn| {
                    btn.bg(fit_selected_bg).font_weight(FontWeight::SEMIBOLD)
                })
                .on_click(move |_, window, cx| {
                    if let Some(ref cb) = on_fit {
                        cb(window, cx);
                    }
                }),
            "适应窗口",
            &tokens,
        ));

    finish_status_element(
        div()
            .id(STATUS_BAR_CONTAINER_ID)
            .role(Role::Status)
            .aria_label("状态栏")
            .w_full()
            .min_h(px(STATUSBAR_HEIGHT.max(control_height + SPACE_XS)))
            .px(px(SPACE_MD))
            .flex()
            .flex_shrink_0()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(SPACE_SM))
            .bg(to_gpui_hsla(tokens.bar_bg))
            .border_t_1()
            .border_color(to_gpui_hsla(tokens.divider))
            .text_size(px(meta))
            .line_height(relative(META_LINE_HEIGHT))
            .text_color(to_gpui_hsla(tokens.muted))
            .child(StatusReadouts {
                row: left_section,
                nav_index,
            })
            .when(props.has_active_doc, |bar| bar.child(zoom_controls)),
    )
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use crate::{
        export_actions::format_export_pdf_page_progress,
        page_nav::{
            PAGE_NAV_CONTAINER_ID, PAGE_NAV_INPUT_ID, PAGE_NAV_NEXT_ID, PAGE_NAV_PREV_ID,
            PAGE_NAV_REDACTED_BADGE_ID, PAGE_NAV_TOTAL_ID, PageNav,
        },
        root_plugin::MosaicRootPlugin,
    };
    use gpui_kit::{
        AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
        Render, ScrollDelta, Styled as _, TestAppContext, VisualTestContext, Window, base::Root,
        component::Theme, div, point, px, size, test::TestWindowExt as _,
    };
    use mosaic_core::theme::{
        SPACE_MD, STATUSBAR_HEIGHT, TITLEBAR_HEIGHT, TOOLBAR_HEIGHT, ThemeTokens,
    };

    use super::{
        STATUS_BAR_CONTAINER_ID, STATUS_DIMENSIONS_ID, STATUS_EXPORT_PROGRESS_ID,
        STATUS_READOUTS_ID, STATUS_ZOOM_FIT_ID, STATUS_ZOOM_IN_ID, STATUS_ZOOM_OUT_ID,
        STATUS_ZOOM_PERCENT_ID, StatusBarCallbacks, StatusBarProps, format_dimensions,
        format_zoom_percent, render_status_bar,
    };

    #[test]
    fn format_dimensions_and_zoom_percent_handle_normal_and_edge_cases() {
        assert_eq!(
            format_dimensions(Some((1920, 1080))),
            Some("1920 × 1080".to_owned())
        );
        assert_eq!(format_dimensions(None), None);
        assert_eq!(format_zoom_percent(1.0, true), "100%");
        assert_eq!(format_zoom_percent(0.334, true), "33%");
        assert_eq!(format_zoom_percent(8.0, true), "800%");
        assert_eq!(format_zoom_percent(0.05, true), "5%");
        assert_eq!(format_zoom_percent(1.0, false), "–");
        assert_eq!(format_zoom_percent(f32::NAN, true), "–");
    }

    #[derive(Default)]
    struct StatusBarHarness {
        has_active_doc: bool,
        zoom: f32,
        is_fitted: bool,
        pdf_nav: Option<Entity<PageNav>>,
        export_progress: Option<String>,
        zoom_out_hits: Rc<Cell<usize>>,
        zoom_in_hits: Rc<Cell<usize>>,
        fit_hits: Rc<Cell<usize>>,
    }

    impl Render for StatusBarHarness {
        fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let z_out = self.zoom_out_hits.clone();
            let z_in = self.zoom_in_hits.clone();
            let z_fit = self.fit_hits.clone();
            let pdf_nav = self.pdf_nav.clone().map(IntoElement::into_any_element);

            div()
                .id("status-bar-harness-root")
                .size_full()
                .flex()
                .flex_col()
                .justify_end()
                .child(render_status_bar(
                    StatusBarProps {
                        display_dimensions: self.has_active_doc.then_some((2400, 1600)),
                        zoom: self.zoom,
                        is_fitted: self.is_fitted,
                        has_active_doc: self.has_active_doc,
                        pdf_page_nav: pdf_nav,
                        export_progress: self.export_progress.as_deref(),
                    },
                    &tokens,
                    StatusBarCallbacks {
                        on_zoom_out: Some(Rc::new(move |_, _| z_out.set(z_out.get() + 1))),
                        on_zoom_in: Some(Rc::new(move |_, _| z_in.set(z_in.get() + 1))),
                        on_fit: Some(Rc::new(move |_, _| z_fit.set(z_fit.get() + 1))),
                    },
                    window,
                ))
        }
    }

    #[gpui_kit::test]
    fn seam3_status_bar_separates_redacted_page_and_zoom_at_max_text(cx: &mut TestAppContext) {
        *cx = TestAppContext::build_with_text_system(
            cx.dispatcher.clone(),
            Some("seam3_status_bar_separates_redacted_page_and_zoom_at_max_text"),
            gpui_kit::platform::current_text_system(),
        );
        cx.update(|cx| {
            gpui_kit::init(cx);
            Root::register_plugin::<MosaicRootPlugin>(cx, MosaicRootPlugin::build);
            Theme::update(cx, |theme| {
                theme.font_size = px(20. * 2.25);
                theme.font_family = "Consolas".into();
            });
        });

        for (width, height, page, count) in [
            (400., 540., 12_345, 23_456),
            (900., 600., 12_345, 23_456),
            (640., 600., 12_345, 23_456),
            (900., 600., 2, 12),
            (640., 360., 12_345, 23_456),
        ] {
            let fit_hits = Rc::new(Cell::new(0));
            let window = cx.open_window(size(px(width), px(height)), |window, cx| {
                let nav = cx.new(|cx| {
                    let mut nav = PageNav::new(window, cx);
                    nav.sync_state(page, count, true, ThemeTokens::light(), window, cx);
                    nav
                });
                let view = cx.new(|_| StatusBarHarness {
                    has_active_doc: true,
                    zoom: 1.25,
                    pdf_nav: Some(nav),
                    export_progress: Some(format_export_pdf_page_progress(2, 5, 12_345, 23_456)),
                    fit_hits: fit_hits.clone(),
                    ..Default::default()
                });
                Root::new(view, window, cx)
            });
            let mut vcx = VisualTestContext::from_window(window.into(), cx);
            vcx.update(|window, _| window.activate_window());
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.render_frame(cx);
                assert_eq!(window.rem_size(), px(45.));
                let bar = window.find(STATUS_BAR_CONTAINER_ID).bounds();
                assert_eq!(bar.size.width, px(width));
                let zoom = window.find(STATUS_ZOOM_OUT_ID).bounds();
                let fit = window.find(STATUS_ZOOM_FIT_ID).bounds();
                assert_eq!(fit.right(), bar.right() - px(SPACE_MD));
                let readouts = window.find(STATUS_READOUTS_ID).bounds();
                assert!(
                    readouts.right() <= zoom.left() || readouts.bottom() <= zoom.top(),
                    "{width}: {readouts:?} overlaps {zoom:?}"
                );
                assert!(
                    bar.top() >= px(TITLEBAR_HEIGHT + TOOLBAR_HEIGHT) + fit.size.height
                        && bar.bottom() <= px(height),
                    "{bar:?}"
                );
                assert!(zoom.top() >= bar.top() && zoom.bottom() <= bar.bottom());
                // The same five-digit numbers occur in PageNav and the export readout.
                // Check each mounted control by ID, not the first match for its text.
                for (area, controls) in [
                    (
                        readouts,
                        &[
                            STATUS_DIMENSIONS_ID,
                            PAGE_NAV_PREV_ID,
                            PAGE_NAV_INPUT_ID,
                            PAGE_NAV_TOTAL_ID,
                            PAGE_NAV_NEXT_ID,
                            PAGE_NAV_REDACTED_BADGE_ID,
                            STATUS_EXPORT_PROGRESS_ID,
                        ][..],
                    ),
                    (
                        bar,
                        &[
                            STATUS_ZOOM_OUT_ID,
                            STATUS_ZOOM_PERCENT_ID,
                            STATUS_ZOOM_IN_ID,
                            STATUS_ZOOM_FIT_ID,
                        ][..],
                    ),
                ] {
                    for (i, &id) in controls.iter().enumerate() {
                        let control = window.find(id);
                        let bounds = control.bounds();
                        if bounds.bottom() <= area.bottom() {
                            assert!(
                                control.visible() && bounds.top() >= area.top(),
                                "{width}: {id} not visible"
                            );
                        }
                        assert!(
                            bounds.left() >= area.left() && bounds.right() <= area.right(),
                            "{width}: {id} {bounds:?} outside {area:?}"
                        );
                        for &other in &controls[..i] {
                            let rect = window.find(other).bounds();
                            assert!(
                                !bounds.intersects(&rect),
                                "{width}: {id} {bounds:?} overlaps {other} {rect:?}"
                            );
                        }
                    }
                }
                for id in [PAGE_NAV_REDACTED_BADGE_ID, STATUS_EXPORT_PROGRESS_ID] {
                    let overflow = window.find(id).bounds().bottom() - readouts.bottom();
                    if overflow > px(0.) {
                        window.scroll(
                            STATUS_READOUTS_ID,
                            ScrollDelta::Pixels(point(px(0.), -overflow)),
                            cx,
                        );
                        window.render_frame(cx);
                    }
                    let end = window.find(id).bounds();
                    assert!(
                        end.bottom() <= readouts.bottom() && end.bottom() > readouts.top(),
                        "{width}: {id} {end:?} vs {readouts:?}"
                    );
                    assert_eq!(window.find(STATUS_ZOOM_FIT_ID).bounds(), fit);
                }
            });
            for id in [
                PAGE_NAV_PREV_ID,
                PAGE_NAV_NEXT_ID,
                STATUS_ZOOM_OUT_ID,
                STATUS_ZOOM_IN_ID,
                STATUS_ZOOM_FIT_ID,
            ] {
                vcx.update(|window, cx| {
                    for _ in 0..6 {
                        window.focus_next(cx);
                        window.render_frame(cx);
                        if window.find(id).focused() == Some(true) {
                            break;
                        }
                    }
                    assert_eq!(
                        window.find(id).focused(),
                        Some(true),
                        "Tab to {id} at {width}"
                    );
                });
                vcx.run_until_parked();
                vcx.update(|window, cx| {
                    window.render_frame(cx);
                    let bounds = window.find(id).bounds();
                    let area = window
                        .find(if matches!(id, PAGE_NAV_PREV_ID | PAGE_NAV_NEXT_ID) {
                            STATUS_READOUTS_ID
                        } else {
                            STATUS_BAR_CONTAINER_ID
                        })
                        .bounds();
                    assert!(
                        bounds.top() >= area.top() && bounds.bottom() <= area.bottom(),
                        "{width}: {id} {bounds:?} vs {area:?}"
                    );
                });
            }
            vcx.update(|window, cx| window.press("enter", cx));
            assert_eq!(fit_hits.get(), 1, "keyboard Fit at {width}");
        }
    }

    #[gpui_kit::test]
    fn seam3_status_bar_renders_dimensions_zoom_progress_and_pdf_slot(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let zoom_out_hits = Rc::new(Cell::new(0usize));
        let zoom_in_hits = Rc::new(Cell::new(0usize));
        let fit_hits = Rc::new(Cell::new(0usize));
        let mut harness_entity = None;

        let zo = zoom_out_hits.clone();
        let zi = zoom_in_hits.clone();
        let zf = fit_hits.clone();

        let window_handle = cx.open_window(size(px(900.0), px(600.0)), |window, cx| {
            let view = cx.new(|cx| StatusBarHarness {
                has_active_doc: true,
                zoom: 1.25,
                is_fitted: false,
                pdf_nav: Some(cx.new(|cx| {
                    let mut nav = PageNav::new(window, cx);
                    nav.sync_state(1, 5, false, ThemeTokens::light(), window, cx);
                    nav
                })),
                export_progress: Some("正在导出 2/5…".to_owned()),
                zoom_out_hits: zo,
                zoom_in_hits: zi,
                fit_hits: zf,
            });
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("harness mounted");

        cx.update_window(window_handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let bar = window.find(STATUS_BAR_CONTAINER_ID);
            assert_eq!(bar.bounds().size.height, px(STATUSBAR_HEIGHT));
            assert!(window.find(STATUS_DIMENSIONS_ID).visible());
            assert!(window.find(PAGE_NAV_CONTAINER_ID).visible());
            assert!(window.find(STATUS_EXPORT_PROGRESS_ID).visible());

            for id in [
                STATUS_ZOOM_OUT_ID,
                STATUS_ZOOM_PERCENT_ID,
                STATUS_ZOOM_IN_ID,
                STATUS_ZOOM_FIT_ID,
            ] {
                let el = window.find(id);
                assert!(el.visible(), "expected `{id}` visible");
                assert!(
                    el.bounds().right() <= px(900.5),
                    "`{id}` overflowed 900px window right edge: {:?}",
                    el.bounds().right()
                );
            }

            window.click(STATUS_ZOOM_OUT_ID, cx);
            window.click(STATUS_ZOOM_IN_ID, cx);
            window.click(STATUS_ZOOM_FIT_ID, cx);
            assert_eq!(zoom_out_hits.get(), 1);
            assert_eq!(zoom_in_hits.get(), 1);
            assert_eq!(fit_hits.get(), 1);

            harness.update(cx, |this, cx| {
                this.has_active_doc = false;
                this.pdf_nav = None;
                this.export_progress = None;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(STATUS_DIMENSIONS_ID).is_none());
            assert!(window.try_find(PAGE_NAV_CONTAINER_ID).is_none());
            assert!(window.try_find(STATUS_EXPORT_PROGRESS_ID).is_none());
            assert!(window.try_find(STATUS_ZOOM_OUT_ID).is_none());
            assert!(window.try_find(STATUS_ZOOM_IN_ID).is_none());
            assert!(window.try_find(STATUS_ZOOM_FIT_ID).is_none());
        })
        .unwrap();
    }
}
