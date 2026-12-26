//! Centralized desktop keyboard shortcut router, focus/overlay suppression, `Space` pan safety,
//! and Seam 3 headless GPUI regression tests (`#6` AC3, AC4).

use gpui_kit::{App, FocusHandle, KeyDownEvent, KeyUpEvent, Keystroke, Window};
use mosaic_core::mosaic_types::MosaicTool;

/// Canonical desktop workspace shortcut actions routed by the Host Shell (`#6` AC3, AC4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceShortcut {
    /// `Ctrl+O` — open files into the Workspace.
    OpenFiles,
    /// `Ctrl+S` — export active document (non-overwriting).
    ExportCurrent,
    /// `Ctrl+Z` — undo last Mosaic Operation on the active page.
    Undo,
    /// `Ctrl+Shift+Z` or `Ctrl+Y` — redo last undone Mosaic Operation on the active page.
    Redo,
    /// `Ctrl++` or `Ctrl+=` — zoom in one step.
    ZoomIn,
    /// `Ctrl+-` — zoom out one step.
    ZoomOut,
    /// `Ctrl+0` — fit active document to viewport.
    ZoomFit,
    /// `R` / `B` / `H` — select Rect, Brush, or Hand tool.
    SelectTool(MosaicTool),
    /// `[` — decrease brush radius by 10% (`4..=400`).
    DecreaseBrushRadius,
    /// `]` — increase brush radius by 10% (`4..=400`).
    IncreaseBrushRadius,
    /// `PageUp` — previous page (PDF multi-page navigation).
    PreviousPage,
    /// `PageDown` — next page (PDF multi-page navigation).
    NextPage,
    /// `Space` (hold) — temporary canvas pan mode while root or canvas holds focus.
    EngageSpacePan,
    /// `Ctrl+B` — collapse/restore Folder Tree sidebar.
    ToggleSidebar,
    /// `Ctrl+,` — open Settings overlay.
    OpenSettings,
}

impl WorkspaceShortcut {
    /// Returns `true` for editing/viewport shortcuts that only apply when a document is open.
    pub const fn requires_open_document(self) -> bool {
        !matches!(
            self,
            Self::OpenFiles | Self::OpenSettings | Self::ToggleSidebar
        )
    }

    /// Returns `true` for single-shot commands that should ignore OS key auto-repeat (`is_held`).
    pub const fn ignores_key_repeat(self) -> bool {
        matches!(
            self,
            Self::OpenFiles | Self::OpenSettings | Self::ExportCurrent | Self::ToggleSidebar
        )
    }
}

/// Focus and workspace preconditions supplied to [`route_key_down`].
pub struct ShortcutContext<'a> {
    pub overlay_active: bool,
    pub has_open_documents: bool,
    pub root_focus: &'a FocusHandle,
    pub canvas_focus: &'a FocusHandle,
}

/// Routing decision produced by [`route_key_down`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutDecision {
    /// Suppressed because an overlay (`Settings`/`About`/`ConfirmDialog`) or text input holds focus.
    Suppressed,
    /// Matched workspace shortcut ready to execute.
    Execute(WorkspaceShortcut),
    /// Not handled as a workspace shortcut (or `Space` while an interactive control holds focus).
    PassThrough,
}

/// Tracks temporary `Space`-hold canvas pan state with deterministic reset on key release,
/// overlay open, window blur, or window deactivation (`#6` AC4).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SpacePanState {
    pub space_pressed: bool,
    pub is_panning: bool,
}

impl SpacePanState {
    pub const fn new() -> Self {
        Self {
            space_pressed: false,
            is_panning: false,
        }
    }

    pub fn engage(&mut self) -> bool {
        let changed = !self.space_pressed;
        self.space_pressed = true;
        changed
    }

    pub fn release_if_space(&mut self, event: &KeyUpEvent) -> bool {
        if is_space_keystroke(&event.keystroke) && (self.space_pressed || self.is_panning) {
            self.reset()
        } else {
            false
        }
    }

    pub fn reset(&mut self) -> bool {
        let changed = self.space_pressed || self.is_panning;
        self.space_pressed = false;
        self.is_panning = false;
        changed
    }
}

/// Key-context identifiers indicating keyboard focus currently resides in a text-editing control.
const TEXT_INPUT_KEY_CONTEXTS: &[&str] = &[
    "Input",
    "TextInput",
    "NumberInput",
    "Combobox",
    "OtpInput",
    "Editor",
];

/// Returns `true` when `keystroke` is the `Space` key.
pub fn is_space_keystroke(keystroke: &Keystroke) -> bool {
    keystroke.key.eq_ignore_ascii_case("space")
}

/// Parses a GPUI [`Keystroke`] into a canonical [`WorkspaceShortcut`].
pub fn match_workspace_shortcut(keystroke: &Keystroke) -> Option<WorkspaceShortcut> {
    let m = &keystroke.modifiers;
    if m.alt || m.platform {
        return None;
    }

    let key = keystroke.key.as_str();
    if m.control {
        if m.shift {
            return match key {
                "z" | "Z" => Some(WorkspaceShortcut::Redo),
                "+" | "=" => Some(WorkspaceShortcut::ZoomIn),
                _ => None,
            };
        }
        return match key {
            "o" | "O" => Some(WorkspaceShortcut::OpenFiles),
            "s" | "S" => Some(WorkspaceShortcut::ExportCurrent),
            "z" | "Z" => Some(WorkspaceShortcut::Undo),
            "y" | "Y" => Some(WorkspaceShortcut::Redo),
            "+" | "=" => Some(WorkspaceShortcut::ZoomIn),
            "-" | "_" => Some(WorkspaceShortcut::ZoomOut),
            "0" => Some(WorkspaceShortcut::ZoomFit),
            "b" | "B" => Some(WorkspaceShortcut::ToggleSidebar),
            "," => Some(WorkspaceShortcut::OpenSettings),
            _ => None,
        };
    }

    if !m.shift {
        return match key {
            "r" | "R" => Some(WorkspaceShortcut::SelectTool(MosaicTool::Rect)),
            "b" | "B" => Some(WorkspaceShortcut::SelectTool(MosaicTool::Brush)),
            "h" | "H" => Some(WorkspaceShortcut::SelectTool(MosaicTool::Hand)),
            "[" => Some(WorkspaceShortcut::DecreaseBrushRadius),
            "]" => Some(WorkspaceShortcut::IncreaseBrushRadius),
            "pageup" => Some(WorkspaceShortcut::PreviousPage),
            "pagedown" => Some(WorkspaceShortcut::NextPage),
            "space" => Some(WorkspaceShortcut::EngageSpacePan),
            _ => None,
        };
    }

    None
}

/// Returns `true` when GPUI's active key-context stack indicates keyboard focus resides in a
/// text input control (`Input`, `TextInput`, `NumberInput`, `Combobox`, `OtpInput`, `Editor`).
pub fn is_text_input_focused(window: &Window) -> bool {
    window.context_stack().iter().any(|ctx| {
        TEXT_INPUT_KEY_CONTEXTS
            .iter()
            .any(|name| ctx.contains(name))
    })
}

/// Returns `true` only when keyboard focus resides on the workspace root or redaction canvas
/// (or nothing is focused), preventing `Space` pan mode from ever hijacking toolbar buttons,
/// sliders, sidebar controls, popovers, or text inputs (`#6` AC4).
pub fn is_canvas_focus_for_space_pan(
    window: &Window,
    cx: &App,
    root_focus: &FocusHandle,
    canvas_focus: &FocusHandle,
) -> bool {
    if is_text_input_focused(window) {
        return false;
    }
    if window
        .context_stack()
        .iter()
        .any(|ctx| ctx.contains("Popover") || ctx.contains("PopoverContent"))
    {
        return false;
    }
    match window.focused(cx) {
        None => true,
        Some(focused) => focused == *root_focus || focused == *canvas_focus,
    }
}

/// Evaluates a window-level `KeyDownEvent` against overlay/text-input suppression, open-document
/// state, and `Space` interactive-control focus protection (`#6` AC3, AC4).
pub fn route_key_down(
    event: &KeyDownEvent,
    ctx: ShortcutContext<'_>,
    window: &Window,
    cx: &App,
) -> ShortcutDecision {
    if ctx.overlay_active || is_text_input_focused(window) {
        return ShortcutDecision::Suppressed;
    }

    let Some(shortcut) = match_workspace_shortcut(&event.keystroke) else {
        return ShortcutDecision::PassThrough;
    };

    if shortcut.requires_open_document() && !ctx.has_open_documents {
        return ShortcutDecision::PassThrough;
    }

    if event.is_held && shortcut.ignores_key_repeat() {
        return ShortcutDecision::PassThrough;
    }

    if shortcut == WorkspaceShortcut::EngageSpacePan
        && !is_canvas_focus_for_space_pan(window, cx, ctx.root_focus, ctx.canvas_focus)
    {
        return ShortcutDecision::PassThrough;
    }

    ShortcutDecision::Execute(shortcut)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{
        AppContext as _, Context, Entity, FocusHandle, Focusable as _, InteractiveElement as _,
        IntoElement, KeyDownEvent, KeyUpEvent, Keystroke, ParentElement as _, Render, Role,
        StatefulInteractiveElement as _, Styled as _, Subscription, TestAppContext,
        VisualTestContext, Window,
        base::Root,
        component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            input::{Input, InputState},
        },
        div, px, size,
        test::{TestEventExt as _, TestSupportExt as _, TestWindowExt as _},
    };
    use mosaic_core::{mosaic_types::MosaicTool, overlay::ConfirmDialogKind, theme::ThemeTokens};

    use crate::{
        overlay_guard::{OverlayInputGuard, OverlayKeyHandling},
        sidebar_host::{SIDEBAR_TOGGLE_BUTTON_ID, render_sidebar_chrome_toggle},
        toolbar::{
            TOOLBAR_BLOCK_TRACK_ID, TOOLBAR_UNDO_ID, ToolbarCallbacks, ToolbarProps,
            ToolbarSessionCache, render_toolbar,
        },
    };

    use super::{
        ShortcutContext, ShortcutDecision, SpacePanState, WorkspaceShortcut,
        match_workspace_shortcut, route_key_down,
    };

    fn parse(spec: &'static str) -> Keystroke {
        Keystroke::parse(spec).expect("valid keystroke spec")
    }

    #[test]
    fn match_workspace_shortcut_covers_all_required_desktop_bindings() {
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-o")),
            Some(WorkspaceShortcut::OpenFiles)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-s")),
            Some(WorkspaceShortcut::ExportCurrent)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-z")),
            Some(WorkspaceShortcut::Undo)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-shift-z")),
            Some(WorkspaceShortcut::Redo)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-y")),
            Some(WorkspaceShortcut::Redo)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-+")),
            Some(WorkspaceShortcut::ZoomIn)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-=")),
            Some(WorkspaceShortcut::ZoomIn)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-shift-=")),
            Some(WorkspaceShortcut::ZoomIn)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-shift-+")),
            Some(WorkspaceShortcut::ZoomIn)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl--")),
            Some(WorkspaceShortcut::ZoomOut)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-0")),
            Some(WorkspaceShortcut::ZoomFit)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-b")),
            Some(WorkspaceShortcut::ToggleSidebar)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("ctrl-,")),
            Some(WorkspaceShortcut::OpenSettings)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("r")),
            Some(WorkspaceShortcut::SelectTool(MosaicTool::Rect))
        );
        assert_eq!(
            match_workspace_shortcut(&parse("b")),
            Some(WorkspaceShortcut::SelectTool(MosaicTool::Brush))
        );
        assert_eq!(
            match_workspace_shortcut(&parse("h")),
            Some(WorkspaceShortcut::SelectTool(MosaicTool::Hand))
        );
        assert_eq!(
            match_workspace_shortcut(&parse("[")),
            Some(WorkspaceShortcut::DecreaseBrushRadius)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("]")),
            Some(WorkspaceShortcut::IncreaseBrushRadius)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("pageup")),
            Some(WorkspaceShortcut::PreviousPage)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("pagedown")),
            Some(WorkspaceShortcut::NextPage)
        );
        assert_eq!(
            match_workspace_shortcut(&parse("space")),
            Some(WorkspaceShortcut::EngageSpacePan)
        );

        // Alt/Win-modified or unknown keys must not collide
        assert_eq!(match_workspace_shortcut(&parse("alt-r")), None);
        assert_eq!(match_workspace_shortcut(&parse("alt-space")), None);
        assert_eq!(match_workspace_shortcut(&parse("shift-space")), None);
        assert_eq!(match_workspace_shortcut(&parse("ctrl-space")), None);
    }

    struct ShortcutHarness {
        root_focus: FocusHandle,
        canvas_focus: FocusHandle,
        sidebar_item_focus: FocusHandle,
        toolbar_cache: ToolbarSessionCache,
        overlay_guard: OverlayInputGuard,
        text_input: Entity<InputState>,
        has_open_documents: bool,
        space_pan: SpacePanState,
        block_size: u32,
        dispatched: Vec<WorkspaceShortcut>,
        undo_button_clicks: Rc<Cell<usize>>,
        sidebar_toggle_clicks: Rc<Cell<usize>>,
        sidebar_item_clicks: Rc<Cell<usize>>,
        _subscriptions: Vec<Subscription>,
    }

    impl ShortcutHarness {
        fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
            let root_focus = cx.focus_handle();
            let canvas_focus = cx.focus_handle();
            let sidebar_item_focus = cx.focus_handle();
            let toolbar_cache =
                ToolbarSessionCache::with_focus_handles(cx.focus_handle(), cx.focus_handle());
            let overlay_guard = OverlayInputGuard::new(cx.focus_handle());
            let text_input = cx.new(|cx| InputState::new(window, cx));

            let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() && this.space_pan.reset() {
                    cx.notify();
                }
            });
            let canvas_for_root_blur = canvas_focus.clone();
            let sub_root_blur = cx.on_blur(&root_focus, window, move |this, window, cx| {
                if !canvas_for_root_blur.is_focused(window) && this.space_pan.reset() {
                    cx.notify();
                }
            });
            let root_for_canvas_blur = root_focus.clone();
            let sub_canvas_blur = cx.on_blur(&canvas_focus, window, move |this, window, cx| {
                if !root_for_canvas_blur.is_focused(window) && this.space_pan.reset() {
                    cx.notify();
                }
            });

            Self {
                root_focus,
                canvas_focus,
                sidebar_item_focus,
                toolbar_cache,
                overlay_guard,
                text_input,
                has_open_documents: true,
                space_pan: SpacePanState::new(),
                block_size: 24,
                dispatched: Vec::new(),
                undo_button_clicks: Rc::new(Cell::new(0)),
                sidebar_toggle_clicks: Rc::new(Cell::new(0)),
                sidebar_item_clicks: Rc::new(Cell::new(0)),
                _subscriptions: vec![sub_activation, sub_root_blur, sub_canvas_blur],
            }
        }

        fn handle_capture_key_down(
            &mut self,
            event: &KeyDownEvent,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            match self.overlay_guard.handle_key_down(event, window, cx) {
                OverlayKeyHandling::Dismissed(_) => {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                OverlayKeyHandling::Suppressed => return,
                OverlayKeyHandling::PassThrough => {}
            }

            let decision = route_key_down(
                event,
                ShortcutContext {
                    overlay_active: self.overlay_guard.is_overlay_active(),
                    has_open_documents: self.has_open_documents,
                    root_focus: &self.root_focus,
                    canvas_focus: &self.canvas_focus,
                },
                window,
                cx,
            );

            if let ShortcutDecision::Execute(shortcut) = decision {
                cx.stop_propagation();
                if shortcut == WorkspaceShortcut::EngageSpacePan {
                    if self.space_pan.engage() {
                        cx.notify();
                    }
                } else {
                    self.dispatched.push(shortcut);
                    cx.notify();
                }
            }
        }

        fn handle_capture_key_up(
            &mut self,
            event: &KeyUpEvent,
            _window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            if self.space_pan.release_if_space(event) {
                cx.notify();
            }
        }
    }

    impl Render for ShortcutHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let undo_clicks = self.undo_button_clicks.clone();
            let sidebar_toggle_clicks = self.sidebar_toggle_clicks.clone();
            let sidebar_item_clicks = self.sidebar_item_clicks.clone();
            let weak_block = cx.weak_entity();

            let toolbar = render_toolbar(
                ToolbarProps {
                    available_width: 1200.0,
                    tool: MosaicTool::Rect,
                    block_size: self.block_size,
                    brush_radius: 40,
                    at_default_sizes: false,
                    has_active_doc: self.has_open_documents,
                    can_undo: true,
                    can_redo: true,
                    can_rotate: true,
                    can_export: true,
                    can_export_all: true,
                    export_in_progress: false,
                    tokens: &tokens,
                },
                ToolbarCallbacks {
                    session_cache: self.toolbar_cache.clone(),
                    on_undo: Some(Rc::new(move |_, _| {
                        undo_clicks.set(undo_clicks.get() + 1);
                    })),
                    on_change_block_size: Some(Rc::new(move |val, _, cx| {
                        let _ = weak_block.update(cx, |this, cx| {
                            this.block_size = val;
                            cx.notify();
                        });
                    })),
                    ..ToolbarCallbacks::default()
                },
                window,
                cx,
            );

            div()
                .id("shortcut-harness-root")
                .size_full()
                .flex()
                .flex_col()
                .track_focus(&self.root_focus)
                .capture_key_down(cx.listener(Self::handle_capture_key_down))
                .capture_key_up(cx.listener(Self::handle_capture_key_up))
                .child(
                    div()
                        .id("harness-top-chrome")
                        .w_full()
                        .h(px(32.0))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(render_sidebar_chrome_toggle(
                            false,
                            &tokens,
                            Some(15.),
                            move |_, _| {
                                sidebar_toggle_clicks.set(sidebar_toggle_clicks.get() + 1);
                            },
                        ))
                        .child(div().w(px(200.0)).child(Input::new(&self.text_input))),
                )
                .child(toolbar)
                .child(
                    div()
                        .flex_1()
                        .w_full()
                        .flex()
                        .flex_row()
                        .child(
                            div().id("harness-sidebar").w(px(220.0)).h_full().child(
                                Button::new("sidebar-doc-control")
                                    .ghost()
                                    .xsmall()
                                    .label("sample.jpg")
                                    .track_focus(&self.sidebar_item_focus)
                                    .on_click(move |_, _, _| {
                                        sidebar_item_clicks.set(sidebar_item_clicks.get() + 1);
                                    }),
                            ),
                        )
                        .child(
                            div()
                                .id("harness-canvas")
                                .role(Role::Group)
                                .test_support()
                                .flex_1()
                                .h_full()
                                .track_focus(&self.canvas_focus),
                        ),
                )
        }
    }

    fn mount_harness(cx: &mut TestAppContext) -> (VisualTestContext, Entity<ShortcutHarness>) {
        cx.update(gpui_kit::init);
        let mut entity = None;
        let window_handle = cx.open_window(size(px(1200.0), px(720.0)), |window, cx| {
            let view = cx.new(|cx| ShortcutHarness::new(window, cx));
            entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let visual_cx = VisualTestContext::from_window(window_handle.into(), cx);
        (visual_cx, entity.expect("harness mounted"))
    }

    /// Seam 3(a): All global workspace shortcuts route cleanly when root/canvas holds focus,
    /// and are suppressed cleanly whenever a text input or Settings/About/ConfirmDialog overlay
    /// is active (`#6` AC3).
    #[gpui_kit::test]
    fn seam3_global_shortcuts_route_on_canvas_and_suppress_in_text_input_and_overlays(
        cx: &mut TestAppContext,
    ) {
        let (mut vcx, view) = mount_harness(cx);

        let all_shortcuts: &[(&str, WorkspaceShortcut)] = &[
            ("ctrl-o", WorkspaceShortcut::OpenFiles),
            ("ctrl-s", WorkspaceShortcut::ExportCurrent),
            ("ctrl-z", WorkspaceShortcut::Undo),
            ("ctrl-shift-z", WorkspaceShortcut::Redo),
            ("ctrl-y", WorkspaceShortcut::Redo),
            ("ctrl-+", WorkspaceShortcut::ZoomIn),
            ("ctrl-=", WorkspaceShortcut::ZoomIn),
            ("ctrl--", WorkspaceShortcut::ZoomOut),
            ("ctrl-0", WorkspaceShortcut::ZoomFit),
            ("r", WorkspaceShortcut::SelectTool(MosaicTool::Rect)),
            ("b", WorkspaceShortcut::SelectTool(MosaicTool::Brush)),
            ("h", WorkspaceShortcut::SelectTool(MosaicTool::Hand)),
            ("[", WorkspaceShortcut::DecreaseBrushRadius),
            ("]", WorkspaceShortcut::IncreaseBrushRadius),
            ("pageup", WorkspaceShortcut::PreviousPage),
            ("pagedown", WorkspaceShortcut::NextPage),
            ("ctrl-b", WorkspaceShortcut::ToggleSidebar),
            ("ctrl-,", WorkspaceShortcut::OpenSettings),
        ];

        vcx.update(|window, cx| {
            window.render_frame(cx);
            let canvas_focus = view.read(cx).canvas_focus.clone();
            canvas_focus.focus(window, cx);
            window.render_frame(cx);

            // 1. Canvas focus -> every global shortcut dispatches cleanly.
            for (key, _) in all_shortcuts {
                window.press(key, cx);
            }
            let expected: Vec<WorkspaceShortcut> = all_shortcuts.iter().map(|(_, s)| *s).collect();
            assert_eq!(view.read(cx).dispatched, expected);

            // 2. Real GPUI Input focus -> ALL shortcuts (including Space) are suppressed.
            view.update(cx, |this, _| this.dispatched.clear());
            let input_focus = view.read(cx).text_input.read(cx).focus_handle(cx);
            input_focus.focus(window, cx);
            window.render_frame(cx);

            for (key, _) in all_shortcuts {
                window.press(key, cx);
            }
            window.key_down("space", false, cx);
            assert!(
                view.read(cx).dispatched.is_empty(),
                "shortcuts must be suppressed while text Input has focus: {:?}",
                view.read(cx).dispatched
            );
            assert!(
                !view.read(cx).space_pan.space_pressed,
                "Space pan must NOT engage while text Input has focus"
            );
            window.key_up("space", cx);

            // 3. Settings, About, and ConfirmDialog overlays -> ALL shortcuts suppressed.
            canvas_focus.focus(window, cx);
            window.render_frame(cx);

            for stage in ["settings", "about", "confirm"] {
                view.update(cx, |this, cx| {
                    this.dispatched.clear();
                    this.overlay_guard.stack_mut().clear();
                    match stage {
                        "settings" => this.overlay_guard.open_settings(),
                        "about" => this.overlay_guard.open_about(),
                        _ => this
                            .overlay_guard
                            .open_confirm(ConfirmDialogKind::CloseWindow {
                                unexported_count: 1,
                            }),
                    }
                    cx.notify();
                });
                window.render_frame(cx);

                for (key, _) in all_shortcuts {
                    window.press(key, cx);
                }
                window.key_down("space", false, cx);
                assert!(
                    view.read(cx).dispatched.is_empty(),
                    "shortcuts must be suppressed while {stage} overlay is active"
                );
                assert!(
                    !view.read(cx).space_pan.space_pressed,
                    "Space pan must NOT engage while {stage} overlay is active"
                );
                window.key_up("space", cx);
            }
        });
    }

    /// Seam 3(b): Holding `Space` enters pan mode on canvas focus and resets IMMEDIATELY on both
    /// window deactivation (`deactivate_window`) and focus blur (`window.blur`) (`#6` AC4).
    #[gpui_kit::test]
    fn seam3_space_pan_engages_on_canvas_and_resets_immediately_on_blur_and_deactivation(
        cx: &mut TestAppContext,
    ) {
        let (mut vcx, view) = mount_harness(cx);

        // Activate window and focus canvas
        vcx.update(|window, _cx| window.activate_window());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            let canvas_focus = view.read(cx).canvas_focus.clone();
            canvas_focus.focus(window, cx);
            window.render_frame(cx);

            // Hold Space + start panning -> both flags become true.
            window.key_down("space", false, cx);
            assert!(view.read(cx).space_pan.space_pressed);
            view.update(cx, |this, cx| {
                this.space_pan.is_panning = true;
                cx.notify();
            });
            assert!(view.read(cx).space_pan.is_panning);
        });

        // Simulate OS window deactivation (Alt+Tab / losing window focus)
        vcx.deactivate_window();
        vcx.update(|_window, cx| {
            let pan = view.read(cx).space_pan;
            assert!(
                !pan.space_pressed && !pan.is_panning,
                "Space pan mode MUST reset immediately on window deactivation: {pan:?}"
            );
        });

        // Re-activate, re-hold Space + pan, then simulate window.blur(cx)
        vcx.update(|window, _cx| window.activate_window());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let canvas_focus = view.read(cx).canvas_focus.clone();
            canvas_focus.focus(window, cx);
            window.render_frame(cx);

            window.key_down("space", false, cx);
            assert!(view.read(cx).space_pan.space_pressed);
            view.update(cx, |this, cx| {
                this.space_pan.is_panning = true;
                cx.notify();
            });

            window.blur(cx);
            window.render_frame(cx);
            let pan = view.read(cx).space_pan;
            assert!(
                !pan.space_pressed && !pan.is_panning,
                "Space pan mode MUST reset immediately on window blur: {pan:?}"
            );
        });
    }

    fn focus_control_by_tab(window: &mut Window, cx: &mut gpui_kit::App, id: &'static str) {
        for _ in 0..48 {
            window.focus_next(cx);
            window.render_frame(cx);
            if window.find(id).focused() == Some(true) {
                return;
            }
        }
        panic!("expected Tab traversal to reach focusable control `{id}`");
    }

    /// Seam 3(c): Pressing `Space` while a toolbar button, toolbar slider, or sidebar control
    /// holds keyboard focus activates that control and NEVER engages `Space` pan mode (`#6` AC4).
    #[gpui_kit::test]
    fn seam3_space_activates_focused_toolbar_button_slider_and_sidebar_control_without_panning(
        cx: &mut TestAppContext,
    ) {
        let (mut vcx, view) = mount_harness(cx);

        vcx.update(|window, cx| {
            window.render_frame(cx);

            // 1. Focus toolbar Undo button via real keyboard Tab traversal, then press Space.
            focus_control_by_tab(window, cx, TOOLBAR_UNDO_ID);
            assert_eq!(window.find(TOOLBAR_UNDO_ID).focused(), Some(true));
            assert_eq!(view.read(cx).undo_button_clicks.get(), 0);

            window.key_down("space", false, cx);
            assert!(
                !view.read(cx).space_pan.space_pressed && !view.read(cx).space_pan.is_panning,
                "Space on focused toolbar button MUST NOT engage Space pan mode"
            );
            window.key_up("space", cx);
            assert_eq!(
                view.read(cx).undo_button_clicks.get(),
                1,
                "Space on focused toolbar button MUST activate button click handler"
            );

            // 2. Focus toolbar block-size slider -> pressing Space steps the slider & NEVER pans.
            let slider_focus = view
                .read(cx)
                .toolbar_cache
                .block_slider_focus()
                .expect("slider focus handle")
                .clone();
            slider_focus.focus(window, cx);
            window.render_frame(cx);
            assert_eq!(window.find(TOOLBAR_BLOCK_TRACK_ID).focused(), Some(true));

            let size_before = view.read(cx).block_size;
            window.key_down("space", false, cx);
            assert!(
                !view.read(cx).space_pan.space_pressed && !view.read(cx).space_pan.is_panning,
                "Space on focused toolbar slider MUST NOT engage Space pan mode"
            );
            window.key_up("space", cx);
            assert_ne!(
                view.read(cx).block_size,
                size_before,
                "Space on focused toolbar slider MUST activate slider adjustment"
            );

            // 3. Focus sidebar item control -> pressing Space activates sidebar control & NEVER pans.
            let sidebar_item_focus = view.read(cx).sidebar_item_focus.clone();
            sidebar_item_focus.focus(window, cx);
            window.render_frame(cx);

            window.key_down("space", false, cx);
            assert!(
                !view.read(cx).space_pan.space_pressed && !view.read(cx).space_pan.is_panning,
                "Space on focused sidebar item MUST NOT engage Space pan mode"
            );
            window.key_up("space", cx);
            assert_eq!(
                view.read(cx).sidebar_item_clicks.get(),
                1,
                "Space on focused sidebar control MUST activate it"
            );

            // 4. Focus chrome sidebar toggle button via Tab -> pressing Space toggles sidebar & NEVER pans.
            focus_control_by_tab(window, cx, SIDEBAR_TOGGLE_BUTTON_ID);
            assert_eq!(window.find(SIDEBAR_TOGGLE_BUTTON_ID).focused(), Some(true));
            assert_eq!(view.read(cx).sidebar_toggle_clicks.get(), 0);
            window.key_down("space", false, cx);
            assert!(
                !view.read(cx).space_pan.space_pressed && !view.read(cx).space_pan.is_panning,
                "Space on focused sidebar toggle button MUST NOT engage Space pan mode"
            );
            window.key_up("space", cx);
            assert_eq!(
                view.read(cx).sidebar_toggle_clicks.get(),
                1,
                "Space on focused sidebar toggle button MUST activate it"
            );
        });
    }
}
