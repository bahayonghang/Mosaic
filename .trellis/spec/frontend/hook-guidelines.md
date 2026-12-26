# Interaction, Lifecycle & Signal Guidelines

> Event observers, DWM lifecycle hooks, focus/overlay guards, and NSH reactive signals in Mosaic.

---

## GPUI Window Lifecycle & 4-Point DWM Sync (`shell.rs` + `windows_os.rs`)

- Store all GPUI observer `Subscription` handles on `MosaicShell._subscriptions`:
  - `cx.observe_window_appearance(window, ...)` — refreshes OS capabilities and re-syncs dark mode (including a deferred post-GPUI re-sync so pinned Light/Dark/OLED modes are never overwritten by OS `WM_SETTINGCHANGE`).
  - `cx.observe_window_activation(window, ...)` — resets transient drag/`Space` pan state on deactivation and refreshes OS capabilities + DWM dark mode.
  - `cx.on_blur(&root_focus, ...)` and `cx.on_blur(&viewport_focus, ...)` — clears `SpacePanState` and viewport pan state if neither root nor viewport remains focused.
  - `window.on_window_should_close(cx, ...)` — evaluates unexported documents via `evaluate_window_close_guard` and opens `ConfirmDialogKind::CloseWindow` when needed.
- Call `windows_os::sync_dwm_dark_mode(hwnd, is_dark)` unconditionally at all four lifecycle moments: (1) before first frame, (2) on system appearance callback, (3) on window activation, and (4) on settings change.
- Verify applied Windows 11 backdrops via `verify_dwm_backdrop(hwnd, effective)` and call `restore_dwm_default_corners(hwnd)` when leaving `Acrylic`.

## Overlay Guard & Centralized Shortcut Routing (`overlay_guard.rs` + `shortcuts.rs`)

- **Overlay-first gating**: Route window-level `KeyDownEvent` through `OverlayInputGuard::handle_key_down` before `shortcuts::route_key_down`.
  - `Escape` dismisses one nested menu or confirmation before leaving Settings. About is a category, not a dismissal layer. Settings owns keyboard navigation; suppress editor shortcuts and keep the editor and status controls out of focus order.
  - Returning to the workspace restores `settings_trigger_focus` on `titlebar-settings-trigger`. `Enter` and `Space` must open Appearance again.
  - Window `.can_drop(...)` checks `can_accept_external_paths(dragged, overlays)` so file drops are ignored while any overlay is open.
- **Shortcut safety (`route_key_down`)**:
  - Suppresses workspace shortcuts whenever `overlay_active` or `is_text_input_focused(window)` (`Input`, `TextInput`, `NumberInput`, `Combobox`, `OtpInput`, `Editor` in `window.context_stack()`).
  - Ignores OS key auto-repeat (`event.is_held`) on single-shot commands (`OpenFiles`, `OpenSettings`, `ExportCurrent`, `ToggleSidebar`).
  - Permits temporary `Space` pan (`WorkspaceShortcut::EngageSpacePan`) **only** when `is_canvas_focus_for_space_pan` returns `true` (focus on `root_focus`, `viewport_focus`, or `None`, and no open `Popover` context). Buttons, sliders, sidebar rows, and text inputs never lose `Space` activation.
- **`PageNav` `Escape` draft cancellation (`page_nav.rs`)**:
  - Pressing plain `Escape` inside `PageNav`'s `InputState` sets `escape_cancelled = true`, resets the input text to `current_page`, and exits focus to `restore_focus` (or `window.blur`). `handle_focus_lost` checks `escape_cancelled` and suppresses blur-commit navigation.

## High-Frequency Interaction Caching (`viewport.rs` + `toolbar.rs`)

- Persist drag geometry and active drag flags inside `ViewportSessionCache` and `ToolbarSessionCache` (`Rc<Cell<Bounds<Pixels>>>`, `Rc<Cell<bool>>`, dedicated slider `FocusHandle`s) owned by `MosaicShell`. This lets continuous brush strokes, rect previews, pan drags, and slider drags survive `cx.notify()` re-renders without per-frame layout queries.
- Never run full-page mosaic recomputation on the UI thread during drags; apply incremental dirty-region updates and cancel superseded background work via `RenderGeneration::next_token()`.

## Embedded NSH Signal Model (`crates/mosaic-nsh`)

- NSH `#[component]` functions run **once** to construct the element tree. Bind every reactive value and theme colour through closures (`move || theme().*`, `move || state.get().*`), never capturing stale one-shot values.
- Receive host snapshots via `on_host_event(EVENT_NAME, ...)` updating local `signal(...)` state, and emit user intent via `host_post(CHANNEL_NAME, payload)`.
- Each Host Shell listener registered with `app_view.read(cx).host().handle(CHANNEL, ...)` forwards a typed `NshShellEvent` with a cloned `async_channel::Sender::try_send`. Await `recv()` in the GPUI window task and apply events with `weak.update_in(cx, ...)`. Never hold a mutex or block an executor thread waiting for NSH input.
