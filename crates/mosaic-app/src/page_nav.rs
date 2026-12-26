//! Status-bar PDF multi-page navigation widget (`PageNav`) with Prev/Next buttons, editable
//! clamped numeric jump input (`1..=page_count`), `"本页已打码"` badge, and `Escape` draft-cancel
//! protection against blur-commit jumps (`#8` AC3).

use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, FocusHandle, Focusable as _,
    FontWeight, InteractiveElement as _, IntoElement, KeyDownEvent, ParentElement as _, Render,
    Role, Stateful, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        input::{Input, InputEvent, InputState},
    },
    div,
    prelude::FluentBuilder as _,
    px, relative,
};
use mosaic_core::theme::{
    META_LINE_HEIGHT, META_REM, RADIUS_CONTROL, RADIUS_PILL, SPACE_SM, SPACE_XS, ThemeTokens,
};

use crate::{theme_bridge::to_gpui_hsla, toolbar::command::HintedButton};

/// Stable element IDs for `PageNav` controls and Seam 3 regression tests.
pub const PAGE_NAV_CONTAINER_ID: &str = "status-bar-page-nav";
pub const PAGE_NAV_PREV_ID: &str = "page-nav-prev";
pub const PAGE_NAV_INPUT_WRAPPER_ID: &str = "page-nav-input-wrapper";
pub const PAGE_NAV_INPUT_ID: &str = "page-nav-jump-input";
pub const PAGE_NAV_TOTAL_ID: &str = "page-nav-total";
pub const PAGE_NAV_NEXT_ID: &str = "page-nav-next";
pub const PAGE_NAV_REDACTED_BADGE_ID: &str = "page-nav-redacted-badge";
pub(crate) const REDACTED_BADGE_LABEL: &str = "本页已打码";

/// Callback invoked with a 1-based target page (`1..=page_count`) when navigation occurs.
pub type PageNavCallback = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Parses a user-entered page string and clamps it cleanly to `1..=page_count`.
///
/// Returns `None` for empty or non-integer text so invalid drafts revert to the active page.
pub fn parse_and_clamp_page(raw: &str, page_count: usize) -> Option<usize> {
    if page_count == 0 {
        return None;
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = trimmed.parse::<i64>().ok()?;
    let max_page = i64::try_from(page_count).unwrap_or(i64::MAX);
    Some(parsed.clamp(1, max_page) as usize)
}

#[cfg(test)]
fn finish_nav_element(el: Stateful<Div>) -> AnyElement {
    use gpui_kit::test::TestSupportExt as _;
    el.test_support().into_any_element()
}

#[cfg(not(test))]
fn finish_nav_element(el: Stateful<Div>) -> AnyElement {
    el.into_any_element()
}

fn is_plain_key(event: &KeyDownEvent, expected: &str) -> bool {
    let ks = &event.keystroke;
    ks.key.eq_ignore_ascii_case(expected)
        && !ks.modifiers.control
        && !ks.modifiers.alt
        && !ks.modifiers.platform
        && !ks.modifiers.shift
}

/// Stateful status-bar PDF navigation component (`#8` AC3).
///
/// Guarantees that pressing `Escape` inside the numeric jump input cancels the draft, restores the
/// active page string, and clears focus WITHOUT firing a blur-commit page jump.
pub struct PageNav {
    input_state: Entity<InputState>,
    current_page: usize,
    page_count: usize,
    current_page_has_ops: bool,
    escape_cancelled: bool,
    tokens: ThemeTokens,
    restore_focus: Option<FocusHandle>,
    on_navigate: Option<PageNavCallback>,
    _subscriptions: Vec<Subscription>,
}

impl PageNav {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input_state = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            state.set_value("1", window, cx);
            state
        });
        let input_focus = input_state.read(cx).focus_handle(cx);
        let sub_input = cx.subscribe_in(&input_state, window, Self::handle_input_event);
        let sub_focus = cx.on_focus(&input_focus, window, |this, _window, _cx| {
            this.escape_cancelled = false;
        });
        let sub_blur = cx.on_blur(&input_focus, window, Self::handle_focus_lost);

        Self {
            input_state,
            current_page: 1,
            page_count: 1,
            current_page_has_ops: false,
            escape_cancelled: false,
            tokens: ThemeTokens::light(),
            restore_focus: None,
            on_navigate: None,
            _subscriptions: vec![sub_input, sub_focus, sub_blur],
        }
    }

    pub fn set_on_navigate(&mut self, callback: PageNavCallback) {
        self.on_navigate = Some(callback);
    }

    pub fn set_restore_focus(&mut self, handle: FocusHandle) {
        self.restore_focus = Some(handle);
    }

    #[cfg(test)]
    pub fn current_page(&self) -> usize {
        self.current_page
    }

    #[cfg(test)]
    pub fn input_state(&self) -> &Entity<InputState> {
        &self.input_state
    }

    #[cfg(test)]
    pub fn input_value(&self, cx: &App) -> String {
        self.input_state.read(cx).value().to_string()
    }

    /// Synchronizes external PDF session state (1-based active page, total pages, redacted badge,
    /// and active theme tokens) without clobbering an in-progress user draft.
    pub fn sync_state(
        &mut self,
        current_page_1based: usize,
        page_count: usize,
        current_page_has_ops: bool,
        tokens: ThemeTokens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let safe_count = page_count.max(1);
        let safe_page = current_page_1based.clamp(1, safe_count);
        let page_changed = self.current_page != safe_page || self.page_count != safe_count;
        let changed = page_changed
            || self.current_page_has_ops != current_page_has_ops
            || self.tokens != tokens;

        self.page_count = safe_count;
        self.current_page = safe_page;
        self.current_page_has_ops = current_page_has_ops;
        self.tokens = tokens;

        let input_focused = self
            .input_state
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        if !input_focused {
            self.sync_input_to_current_page(window, cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn sync_input_to_current_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        let expected = self.current_page.to_string();
        if self.input_state.read(cx).value().as_ref() != expected.as_str() {
            self.input_state.update(cx, |state, cx| {
                state.set_value(expected, window, cx);
            });
        }
    }

    fn exit_input_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ref fh) = self.restore_focus {
            fh.focus(window, cx);
        } else {
            window.blur(cx);
        }
    }

    fn navigate_to(&mut self, target_1based: usize, window: &mut Window, cx: &mut Context<Self>) {
        let clamped = target_1based.clamp(1, self.page_count.max(1));
        self.escape_cancelled = false;
        let changed = clamped != self.current_page;
        self.current_page = clamped;
        self.sync_input_to_current_page(window, cx);
        if changed && let Some(cb) = self.on_navigate.clone() {
            window.defer(cx, move |window, cx| {
                cb(clamped, window, cx);
            });
        }
        cx.notify();
    }

    fn commit_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.input_state.read(cx).value().to_string();
        let target = parse_and_clamp_page(&raw, self.page_count).unwrap_or(self.current_page);
        self.navigate_to(target, window, cx);
    }

    fn cancel_draft_on_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Set cancellation guard BEFORE changing focus so any resulting Blur event is ignored.
        self.escape_cancelled = true;
        self.sync_input_to_current_page(window, cx);
        self.exit_input_focus(window, cx);
        cx.notify();
    }

    fn handle_focus_lost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.escape_cancelled {
            self.escape_cancelled = false;
            self.sync_input_to_current_page(window, cx);
            cx.notify();
        } else {
            self.commit_draft(window, cx);
        }
    }

    fn handle_input_event(
        &mut self,
        _state: &Entity<InputState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Focus => {
                self.escape_cancelled = false;
            }
            InputEvent::Change => {
                if self
                    .input_state
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)
                {
                    self.escape_cancelled = false;
                }
            }
            InputEvent::PressEnter { .. } => {
                self.escape_cancelled = false;
                self.commit_draft(window, cx);
                self.exit_input_focus(window, cx);
            }
            InputEvent::Blur => {
                self.handle_focus_lost(window, cx);
            }
        }
    }

    fn handle_capture_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .input_state
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
        {
            return;
        }
        if is_plain_key(event, "escape") {
            cx.stop_propagation();
            self.cancel_draft_on_escape(window, cx);
        } else if is_plain_key(event, "enter") || is_plain_key(event, "return") {
            cx.stop_propagation();
            self.escape_cancelled = false;
            self.commit_draft(window, cx);
            self.exit_input_focus(window, cx);
        } else {
            self.escape_cancelled = false;
        }
    }
}

impl Render for PageNav {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.tokens;
        let prev_disabled = self.current_page <= 1;
        let next_disabled = self.current_page >= self.page_count;
        let badge_bg = to_gpui_hsla(tokens.selection.over(tokens.bar_bg.over(tokens.window_bg)));
        let meta = f32::from(window.rem_size()) * META_REM;
        let digits = self.page_count.ilog10() + 1;
        let digit = crate::toolbar::command::text_width(window, "8", meta, FontWeight::NORMAL);
        let input_width = (digit * digits as f32 + 20.0).max(36.0);
        let height = (meta * META_LINE_HEIGHT + 6.0).ceil().max(28.0);

        let weak_prev = cx.weak_entity();
        let weak_next = cx.weak_entity();

        finish_nav_element(
            div()
                .id(PAGE_NAV_CONTAINER_ID)
                .role(Role::Group)
                .aria_label("PDF 页面导航")
                .flex()
                .flex_row()
                .flex_wrap()
                .max_w_full()
                .flex_shrink_0()
                .items_center()
                .gap(px(SPACE_XS))
                .line_height(relative(META_LINE_HEIGHT))
                .child(
                    HintedButton::new(
                        PAGE_NAV_PREV_ID,
                        Button::new(PAGE_NAV_PREV_ID)
                            .ghost()
                            .with_size(px(20.0))
                            .w(px(28.0))
                            .h(px(height))
                            .icon(Icon::new(IconName::ChevronLeft).xsmall())
                            .disabled(prev_disabled)
                            .text_color(to_gpui_hsla(tokens.ink))
                            .on_click(move |_, window, cx| {
                                let _ = weak_prev.update(cx, |this, cx| {
                                    let target = this.current_page.saturating_sub(1).max(1);
                                    this.navigate_to(target, window, cx);
                                });
                            }),
                        "上一页",
                        &tokens,
                    )
                    .hint("上一页 (PageUp)"),
                )
                .child(
                    div()
                        .id(PAGE_NAV_INPUT_WRAPPER_ID)
                        .w(px(input_width))
                        .flex_shrink_0()
                        .capture_key_down(cx.listener(Self::handle_capture_key_down))
                        .child(
                            Input::new(&self.input_state)
                                .id(PAGE_NAV_INPUT_ID)
                                .small()
                                .h(px(height))
                                .px(px(SPACE_XS))
                                .py_0()
                                .aria_label("跳转到指定页码")
                                .accessibility_id(PAGE_NAV_INPUT_ID)
                                .rounded(px(RADIUS_CONTROL))
                                .text_size(px(meta))
                                .line_height(relative(META_LINE_HEIGHT)),
                        ),
                )
                .child(finish_nav_element(
                    div()
                        .id(PAGE_NAV_TOTAL_ID)
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_size(px(meta))
                        .font_weight(FontWeight::NORMAL)
                        .text_color(to_gpui_hsla(tokens.muted))
                        .child(format!("/ {}", self.page_count)),
                ))
                .child(
                    HintedButton::new(
                        PAGE_NAV_NEXT_ID,
                        Button::new(PAGE_NAV_NEXT_ID)
                            .ghost()
                            .with_size(px(20.0))
                            .w(px(28.0))
                            .h(px(height))
                            .icon(Icon::new(IconName::ChevronRight).xsmall())
                            .disabled(next_disabled)
                            .text_color(to_gpui_hsla(tokens.ink))
                            .on_click(move |_, window, cx| {
                                let _ = weak_next.update(cx, |this, cx| {
                                    let target =
                                        (this.current_page + 1).min(this.page_count.max(1));
                                    this.navigate_to(target, window, cx);
                                });
                            }),
                        "下一页",
                        &tokens,
                    )
                    .hint("下一页 (PageDown)"),
                )
                .when(self.current_page_has_ops, |this| {
                    this.child(finish_nav_element(
                        div()
                            .id(PAGE_NAV_REDACTED_BADGE_ID)
                            .role(Role::Status)
                            .aria_label(REDACTED_BADGE_LABEL)
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .px(px(SPACE_SM))
                            .rounded(px(RADIUS_PILL))
                            .shadow_none()
                            .bg(badge_bg)
                            .border_1()
                            .border_color(to_gpui_hsla(tokens.accent))
                            .text_size(px(meta))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(to_gpui_hsla(tokens.accent_text))
                            .child(REDACTED_BADGE_LABEL),
                    ))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
        IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
        Window, base::Root, div, px, size, test::TestWindowExt as _,
    };
    use mosaic_core::theme::ThemeTokens;

    use crate::status_bar::{StatusBarCallbacks, StatusBarProps, render_status_bar};

    use super::{
        PAGE_NAV_CONTAINER_ID, PAGE_NAV_NEXT_ID, PAGE_NAV_PREV_ID, PAGE_NAV_REDACTED_BADGE_ID,
        PageNav, parse_and_clamp_page,
    };

    #[test]
    fn parse_and_clamp_page_enforces_bounds_and_rejects_non_numeric_input() {
        assert_eq!(parse_and_clamp_page("1", 5), Some(1));
        assert_eq!(parse_and_clamp_page(" 3 ", 5), Some(3));
        assert_eq!(parse_and_clamp_page("999", 5), Some(5));
        assert_eq!(parse_and_clamp_page("0", 5), Some(1));
        assert_eq!(parse_and_clamp_page("-12", 5), Some(1));
        assert_eq!(parse_and_clamp_page("", 5), None);
        assert_eq!(parse_and_clamp_page("   ", 5), None);
        assert_eq!(parse_and_clamp_page("abc", 5), None);
        assert_eq!(parse_and_clamp_page("2", 0), None);
    }

    struct PageNavHarness {
        nav: Entity<PageNav>,
        canvas_focus: FocusHandle,
    }

    impl PageNavHarness {
        fn new(
            initial_page: usize,
            page_count: usize,
            has_ops: bool,
            jumps: Rc<RefCell<Vec<usize>>>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> Self {
            let canvas_focus = cx.focus_handle();
            let focus_for_nav = canvas_focus.clone();
            let nav = cx.new(|cx| {
                let mut n = PageNav::new(window, cx);
                n.set_restore_focus(focus_for_nav);
                n.set_on_navigate(Rc::new(move |page, _, _| {
                    jumps.borrow_mut().push(page);
                }));
                n.sync_state(
                    initial_page,
                    page_count,
                    has_ops,
                    ThemeTokens::light(),
                    window,
                    cx,
                );
                n
            });
            Self { nav, canvas_focus }
        }
    }

    impl Render for PageNavHarness {
        fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            div()
                .id("page-nav-harness-root")
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div()
                        .id("page-nav-harness-canvas")
                        .flex_1()
                        .track_focus(&self.canvas_focus),
                )
                .child(render_status_bar(
                    StatusBarProps {
                        display_dimensions: Some((1700, 2200)),
                        zoom: 1.0,
                        is_fitted: true,
                        has_active_doc: true,
                        pdf_page_nav: Some(self.nav.clone().into_any_element()),
                        export_progress: None,
                    },
                    &tokens,
                    StatusBarCallbacks::default(),
                    window,
                ))
        }
    }

    /// Seam 3 Regression Test (`#8` AC3):
    /// 1. Pressing `Escape` inside the numeric jump input cancels the draft cleanly (restores the
    ///    active page string and clears edit focus) WITHOUT firing a blur-commit page jump.
    /// 2. Valid and out-of-range inputs (`"999"` -> `page_count`, `"0"` -> `1`) commit cleanly on
    ///    Enter and Blur, Prev/Next buttons clamp properly, and `"本页已打码"` badge toggles cleanly.
    #[gpui_kit::test]
    fn seam3_page_nav_escape_cancels_draft_without_blur_jump_and_clamps_commits_and_badge(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let jumps = Rc::new(RefCell::new(Vec::<usize>::new()));
        let mut harness_entity = None;

        let jumps_init = jumps.clone();
        let window_handle = cx.open_window(size(px(960.0), px(600.0)), |window, cx| {
            let view = cx.new(|cx| PageNavHarness::new(2, 5, false, jumps_init, window, cx));
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("PageNav harness mounted");
        let mut vcx = VisualTestContext::from_window(window_handle.into(), cx);
        vcx.update(|window, _cx| window.activate_window());
        vcx.run_until_parked();

        vcx.update(|window, cx| {
            window.render_frame(cx);

            assert!(window.find(PAGE_NAV_CONTAINER_ID).visible());
            assert!(
                window.try_find(PAGE_NAV_REDACTED_BADGE_ID).is_none(),
                "badge must be hidden when current page has zero Mosaic Operations"
            );

            let nav = harness.read(cx).nav.clone();
            let input_state = nav.read(cx).input_state().clone();
            assert_eq!(nav.read(cx).current_page(), 2);
            assert_eq!(nav.read(cx).input_value(cx), "2");

            // --- 1. Seam 3 Escape regression: focus input, edit draft to "5", press Escape, blur ---
            let input_focus = input_state.read(cx).focus_handle(cx);
            input_focus.focus(window, cx);
            window.render_frame(cx);
            assert!(input_focus.is_focused(window));

            // Replace draft with "5" using real keyboard editing (select all + type "5").
            window.press("ctrl-a", cx);
            window.press("5", cx);
            window.render_frame(cx);
            assert_eq!(
                nav.read(cx).input_value(cx),
                "5",
                "typing inside focused jump input should update draft to 5"
            );
            assert_eq!(nav.read(cx).current_page(), 2);

            // Press Escape -> MUST cancel draft, restore "2", clear focus, and NOT fire jump!
            window.press("escape", cx);
            window.render_frame(cx);
            assert!(
                !input_focus.is_focused(window),
                "Escape MUST leave jump input focus cleanly"
            );
            assert_eq!(
                nav.read(cx).current_page(),
                2,
                "Escape MUST NOT jump active page"
            );
            assert_eq!(
                nav.read(cx).input_value(cx),
                "2",
                "Escape MUST revert draft text cleanly back to original page"
            );

            // Explicitly blur window as an extra guard -> STILL no blur-commit jump!
            window.blur(cx);
            window.render_frame(cx);
            assert_eq!(nav.read(cx).current_page(), 2);
            assert_eq!(nav.read(cx).input_value(cx), "2");
            assert!(
                jumps.borrow().is_empty(),
                "Escape + blur MUST NEVER fire a navigation jump: {:?}",
                *jumps.borrow()
            );

            // --- 2. Out-of-range clamping on Enter: "999" -> clamps to 5; "0" -> clamps to 1 ---
            input_focus.focus(window, cx);
            window.render_frame(cx);
            window.press("ctrl-a", cx);
            window.input("999", cx);
            assert_eq!(nav.read(cx).input_value(cx), "999");
            window.press("enter", cx);
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let nav = harness.read(cx).nav.clone();
            let input_focus = nav.read(cx).input_state().read(cx).focus_handle(cx);
            assert_eq!(nav.read(cx).current_page(), 5);
            assert_eq!(nav.read(cx).input_value(cx), "5");
            assert_eq!(*jumps.borrow(), vec![5]);
            assert_eq!(
                window.find(PAGE_NAV_NEXT_ID).disabled(),
                Some(true),
                "Next button must disable on last page"
            );

            // Blur-commit clamping "0" -> clamps to 1
            input_focus.focus(window, cx);
            window.render_frame(cx);
            assert!(
                input_focus.is_focused(window),
                "jump input must be focused before blur-commit test"
            );
            window.press("ctrl-a", cx);
            window.input("0", cx);
            assert_eq!(
                nav.read(cx).input_value(cx),
                "0",
                "draft must be '0' before blur-commit"
            );
            window.blur(cx);
            window.render_frame(cx);
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let nav = harness.read(cx).nav.clone();
            let input_focus = nav.read(cx).input_state().read(cx).focus_handle(cx);
            assert!(
                !input_focus.is_focused(window),
                "jump input must lose focus after window.blur"
            );
            assert_eq!(nav.read(cx).current_page(), 1);
            assert_eq!(nav.read(cx).input_value(cx), "1");
            assert_eq!(*jumps.borrow(), vec![5, 1]);
            assert_eq!(
                window.find(PAGE_NAV_PREV_ID).disabled(),
                Some(true),
                "Prev button must disable on page 1"
            );

            // Invalid draft ("abc") + blur reverts cleanly to active page without firing jump
            input_focus.focus(window, cx);
            window.render_frame(cx);
            window.press("ctrl-a", cx);
            window.input("abc", cx);
            window.blur(cx);
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 1);
            assert_eq!(nav.read(cx).input_value(cx), "1");
            assert_eq!(*jumps.borrow(), vec![5, 1]);

            // --- 3. Prev / Next click navigation ---
            window.click(PAGE_NAV_NEXT_ID, cx);
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 2);
            assert_eq!(nav.read(cx).input_value(cx), "2");
            assert_eq!(*jumps.borrow(), vec![5, 1, 2]);

            window.click(PAGE_NAV_PREV_ID, cx);
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 1);
            assert_eq!(*jumps.borrow(), vec![5, 1, 2, 1]);

            // --- 4. "本页已打码" badge visibility toggle ---
            nav.update(cx, |n, cx| {
                n.sync_state(1, 5, true, ThemeTokens::light(), window, cx);
            });
            window.render_frame(cx);
            assert!(
                window.find(PAGE_NAV_REDACTED_BADGE_ID).visible(),
                "本页已打码 badge MUST appear when current page has Mosaic Operations"
            );

            nav.update(cx, |n, cx| {
                n.sync_state(1, 5, false, ThemeTokens::light(), window, cx);
            });
            window.render_frame(cx);
            assert!(window.try_find(PAGE_NAV_REDACTED_BADGE_ID).is_none());
        });
    }

    /// Seam 3 Regression Test (`#8` AC3):
    /// Proves that when `on_navigate` re-enters `Entity<PageNav>` via `nav.update(cx, |n, cx| n.sync_state(...))`
    /// (the exact `MosaicShell::go_to_active_pdf_page -> sync_page_nav` path), clicking Prev/Next,
    /// pressing Enter, and blur-committing NEVER panic with `double_lease_panic`.
    #[gpui_kit::test]
    fn seam3_page_nav_reentrant_sync_state_in_on_navigate_never_panics(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let jumps = Rc::new(RefCell::new(Vec::<usize>::new()));
        let mut harness_entity = None;

        let jumps_init = jumps.clone();
        let window_handle = cx.open_window(size(px(960.0), px(600.0)), |window, cx| {
            let view = cx.new(|cx| {
                let harness = PageNavHarness::new(2, 5, false, jumps_init.clone(), window, cx);
                let weak_nav = harness.nav.downgrade();
                let jumps_cb = jumps_init;
                harness.nav.update(cx, |nav, _| {
                    nav.set_on_navigate(Rc::new(move |page_1based, window, cx| {
                        jumps_cb.borrow_mut().push(page_1based);
                        // Mirrors MosaicShell::go_to_active_pdf_page -> sync_page_nav -> page_nav.update(...)
                        let _ = weak_nav.update(cx, |n, cx| {
                            n.sync_state(
                                page_1based,
                                5,
                                page_1based % 2 == 1,
                                ThemeTokens::light(),
                                window,
                                cx,
                            );
                        });
                    }));
                });
                harness
            });
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("re-entrant PageNav harness mounted");
        let mut vcx = VisualTestContext::from_window(window_handle.into(), cx);
        vcx.update(|window, _cx| window.activate_window());
        vcx.run_until_parked();

        // 1. Click Next -> must NOT double-lease panic; sync_state runs and shows badge for page 3
        vcx.update(|window, cx| {
            window.render_frame(cx);
            window.click(PAGE_NAV_NEXT_ID, cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 3);
            assert_eq!(*jumps.borrow(), vec![3]);
            assert!(window.find(PAGE_NAV_REDACTED_BADGE_ID).visible());

            // 2. Click Prev -> page 2, badge hides via re-entrant sync_state
            window.click(PAGE_NAV_PREV_ID, cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 2);
            assert_eq!(*jumps.borrow(), vec![3, 2]);
            assert!(window.try_find(PAGE_NAV_REDACTED_BADGE_ID).is_none());

            // 3. Press Enter inside jump input -> jump to page 5 without panic
            let input_focus = nav.read(cx).input_state().read(cx).focus_handle(cx);
            input_focus.focus(window, cx);
            window.render_frame(cx);
            window.press("ctrl-a", cx);
            window.input("5", cx);
            window.press("enter", cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 5);
            assert_eq!(*jumps.borrow(), vec![3, 2, 5]);
            assert!(window.find(PAGE_NAV_REDACTED_BADGE_ID).visible());

            // 4. Blur-commit inside jump input -> jump to page 4 without panic
            let input_focus = nav.read(cx).input_state().read(cx).focus_handle(cx);
            input_focus.focus(window, cx);
            window.render_frame(cx);
            window.press("ctrl-a", cx);
            window.input("4", cx);
            window.blur(cx);
            window.render_frame(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let nav = harness.read(cx).nav.clone();
            assert_eq!(nav.read(cx).current_page(), 4);
            assert_eq!(*jumps.borrow(), vec![3, 2, 5, 4]);
            assert!(window.try_find(PAGE_NAV_REDACTED_BADGE_ID).is_none());
        });
    }
}
