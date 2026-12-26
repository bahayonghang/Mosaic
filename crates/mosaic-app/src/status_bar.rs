//! `28px` status bar with `tabular-nums` dimensions, truncated document info, optional PDF page
//! navigation slot, and accessible zoom controls (`#5` AC5).

#![allow(dead_code)]

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, Div, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    component::{
        Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use mosaic_core::theme::{META_PX, STATUSBAR_HEIGHT, ThemeTokens};

use crate::theme_bridge::to_gpui_hsla;

/// Stable element IDs for status bar readouts and zoom controls.
pub const STATUS_BAR_CONTAINER_ID: &str = "mosaic-status-bar";
pub const STATUS_DIMENSIONS_ID: &str = "status-bar-dimensions";
pub const STATUS_EXPORT_PROGRESS_ID: &str = "status-bar-export-progress";
pub const STATUS_ZOOM_OUT_ID: &str = "status-bar-zoom-out";
pub const STATUS_ZOOM_PERCENT_ID: &str = "status-bar-zoom-percent";
pub const STATUS_ZOOM_IN_ID: &str = "status-bar-zoom-in";
pub const STATUS_ZOOM_FIT_ID: &str = "status-bar-zoom-fit";

/// Snapshot of workspace, document, viewport, and host telemetry rendered in the `28px` status bar.
pub struct StatusBarProps<'a> {
    pub active_doc_name: Option<&'a str>,
    pub doc_count: usize,
    pub display_dimensions: Option<(u32, u32)>,
    pub zoom: f32,
    pub is_fitted: bool,
    pub has_active_doc: bool,
    pub os_summary: &'a str,
    pub motion_summary: &'a str,
    pub font_probe_summary: &'a str,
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

/// Renders Mosaic's `28px` status bar (`DESIGN.md` & `#5` AC5).
pub fn render_status_bar(
    props: StatusBarProps<'_>,
    tokens: &ThemeTokens,
    callbacks: StatusBarCallbacks,
) -> AnyElement {
    let tokens = *tokens;
    let dims_text = format_dimensions(props.display_dimensions);
    let zoom_text = format_zoom_percent(props.zoom, props.has_active_doc);
    let zoom_disabled = !props.has_active_doc;
    let fit_active = props.has_active_doc && props.is_fitted;
    let fit_selected_bg = to_gpui_hsla(tokens.selection.over(tokens.bar_bg.over(tokens.window_bg)));

    let status_summary = match props.active_doc_name {
        Some(name) => format!(
            "{name} · 共 {} 个文档 · {}",
            props.doc_count, props.os_summary
        ),
        None => format!(
            "就绪 · 无打开文档 · {} · {} · {}",
            props.os_summary, props.motion_summary, props.font_probe_summary
        ),
    };

    let on_zoom_out = callbacks.on_zoom_out;
    let on_zoom_in = callbacks.on_zoom_in;
    let on_fit = callbacks.on_fit;

    let left_section = div()
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_hidden()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .when_some(dims_text, |this, dims| {
            this.child(finish_status_element(
                div()
                    .id(STATUS_DIMENSIONS_ID)
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(META_PX))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_gpui_hsla(tokens.ink))
                    .child(dims),
            ))
        })
        .when_some(props.pdf_page_nav, |this, nav| {
            this.child(div().flex_shrink_0().flex().items_center().child(nav))
        })
        .when_some(props.export_progress, |this, progress| {
            this.child(finish_status_element(
                div()
                    .id(STATUS_EXPORT_PROGRESS_ID)
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(px(META_PX))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(to_gpui_hsla(tokens.accent_text))
                    .child(progress.to_owned()),
            ))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(META_PX))
                .font_weight(FontWeight::NORMAL)
                .text_color(to_gpui_hsla(tokens.muted))
                .child(status_summary),
        );

    let zoom_controls = div()
        .flex_shrink_0()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(2.0))
        .child(
            Button::new(STATUS_ZOOM_OUT_ID)
                .ghost()
                .xsmall()
                .compact()
                .icon(Icon::new(IconName::Minus).xsmall())
                .accessibility_label("缩小")
                .tooltip("缩小")
                .disabled(zoom_disabled)
                .text_color(to_gpui_hsla(tokens.ink))
                .on_click(move |_, window, cx| {
                    if let Some(ref cb) = on_zoom_out {
                        cb(window, cx);
                    }
                }),
        )
        .child(finish_status_element(
            div()
                .id(STATUS_ZOOM_PERCENT_ID)
                .w(px(42.0))
                .flex_shrink_0()
                .text_center()
                .whitespace_nowrap()
                .text_size(px(META_PX))
                .font_weight(FontWeight::NORMAL)
                .text_color(if zoom_disabled {
                    to_gpui_hsla(tokens.muted)
                } else {
                    to_gpui_hsla(tokens.ink)
                })
                .child(zoom_text),
        ))
        .child(
            Button::new(STATUS_ZOOM_IN_ID)
                .ghost()
                .xsmall()
                .compact()
                .icon(Icon::new(IconName::Plus).xsmall())
                .accessibility_label("放大")
                .tooltip("放大")
                .disabled(zoom_disabled)
                .text_color(to_gpui_hsla(tokens.ink))
                .on_click(move |_, window, cx| {
                    if let Some(ref cb) = on_zoom_in {
                        cb(window, cx);
                    }
                }),
        )
        .child(
            Button::new(STATUS_ZOOM_FIT_ID)
                .ghost()
                .xsmall()
                .compact()
                .icon(Icon::new(IconName::Maximize).xsmall())
                .label("适应")
                .accessibility_label("适应窗口")
                .tooltip("适应窗口")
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
        );

    finish_status_element(
        div()
            .id(STATUS_BAR_CONTAINER_ID)
            .role(Role::Status)
            .aria_label("状态栏")
            .w_full()
            .h(px(STATUSBAR_HEIGHT))
            .px_3()
            .flex()
            .flex_shrink_0()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .bg(to_gpui_hsla(tokens.bar_bg))
            .border_t_1()
            .border_color(to_gpui_hsla(tokens.divider))
            .text_size(px(META_PX))
            .text_color(to_gpui_hsla(tokens.muted))
            .child(left_section)
            .child(zoom_controls),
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
        div, px, size,
        test::{TestSupportExt as _, TestWindowExt as _},
    };
    use mosaic_core::theme::{STATUSBAR_HEIGHT, ThemeTokens};

    use super::{
        STATUS_BAR_CONTAINER_ID, STATUS_DIMENSIONS_ID, STATUS_EXPORT_PROGRESS_ID,
        STATUS_ZOOM_FIT_ID, STATUS_ZOOM_IN_ID, STATUS_ZOOM_OUT_ID, STATUS_ZOOM_PERCENT_ID,
        StatusBarCallbacks, StatusBarProps, format_dimensions, format_zoom_percent,
        render_status_bar,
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

    struct StatusBarHarness {
        has_active_doc: bool,
        zoom: f32,
        is_fitted: bool,
        with_pdf_nav: bool,
        export_progress: Option<String>,
        zoom_out_hits: Rc<Cell<usize>>,
        zoom_in_hits: Rc<Cell<usize>>,
        fit_hits: Rc<Cell<usize>>,
    }

    impl Render for StatusBarHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let z_out = self.zoom_out_hits.clone();
            let z_in = self.zoom_in_hits.clone();
            let z_fit = self.fit_hits.clone();
            let pdf_nav = self.with_pdf_nav.then(|| {
                div()
                    .id("test-pdf-page-nav")
                    .test_support()
                    .child("1 / 5")
                    .into_any_element()
            });

            div()
                .id("status-bar-harness-root")
                .size_full()
                .flex()
                .flex_col()
                .justify_end()
                .child(render_status_bar(
                    StatusBarProps {
                        active_doc_name: self.has_active_doc.then_some(
                            "very_long_confidential_contract_scan_2026_final_v2_reviewed.png",
                        ),
                        doc_count: if self.has_active_doc { 4 } else { 0 },
                        display_dimensions: self.has_active_doc.then_some((2400, 1600)),
                        zoom: self.zoom,
                        is_fitted: self.is_fitted,
                        has_active_doc: self.has_active_doc,
                        os_summary: "Win Build 26100",
                        motion_summary: "标准动效",
                        font_probe_summary: "字体: Segoe UI",
                        pdf_page_nav: pdf_nav,
                        export_progress: self.export_progress.as_deref(),
                    },
                    &tokens,
                    StatusBarCallbacks {
                        on_zoom_out: Some(Rc::new(move |_, _| z_out.set(z_out.get() + 1))),
                        on_zoom_in: Some(Rc::new(move |_, _| z_in.set(z_in.get() + 1))),
                        on_fit: Some(Rc::new(move |_, _| z_fit.set(z_fit.get() + 1))),
                    },
                ))
        }
    }

    #[gpui_kit::test]
    fn seam3_status_bar_renders_28px_height_dimensions_zoom_controls_and_pdf_slot(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let zoom_out_hits = Rc::new(Cell::new(0usize));
        let zoom_in_hits = Rc::new(Cell::new(0usize));
        let fit_hits = Rc::new(Cell::new(0usize));
        let mut harness_entity = None;

        let zo = zoom_out_hits.clone();
        let zi = zoom_in_hits.clone();
        let zf = fit_hits.clone();

        let window_handle = cx.open_window(size(px(900.0), px(600.0)), |window, cx| {
            let view = cx.new(|_| StatusBarHarness {
                has_active_doc: true,
                zoom: 1.25,
                is_fitted: false,
                with_pdf_nav: true,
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
            assert!(window.find("test-pdf-page-nav").visible());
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
                this.with_pdf_nav = false;
                this.export_progress = None;
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(STATUS_DIMENSIONS_ID).is_none());
            assert!(window.try_find("test-pdf-page-nav").is_none());
            assert!(window.try_find(STATUS_EXPORT_PROGRESS_ID).is_none());
            window.click(STATUS_ZOOM_OUT_ID, cx);
            window.click(STATUS_ZOOM_IN_ID, cx);
            window.click(STATUS_ZOOM_FIT_ID, cx);
            assert_eq!(zoom_out_hits.get(), 1);
            assert_eq!(zoom_in_hits.get(), 1);
            assert_eq!(fit_hits.get(), 1);
        })
        .unwrap();
    }
}
