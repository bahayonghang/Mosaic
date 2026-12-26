# Cross-Layer Thinking Guide

> **Purpose**: Trace data flow, focus ownership, theme projection, coordinate spaces, and runtime dependencies across Mosaic's Rust desktop layers before implementing.

---

## Mosaic Layer Topology

```text
Windows OS / DWM / Filesystem / Bundled pdfium.dll
                      │
                      ▼
       crates/mosaic-core (Headless Domain)
  Workspace · Import · Mosaic · Export · PDF · Settings
  ThemeTokens · R1 Material · OverlayStack · Win32/DWM
                      │
                      ▼
     crates/mosaic-app (GPUI Kit Host Shell)
  MosaicShell · MosaicRootPlugin · theme_bridge · TitleBar
  Toolbar · Viewport · StatusBar · PageNav · Shortcuts/Guards
                      │
        AppView::host().send() / host().handle()
                      ▼
   crates/mosaic-nsh (Embedded Pure-Rust NSH Surfaces)
  narrow ui.rs wrapper -> EmptyState · FolderTree · Settings · About · ConfirmDialog
```

---

## Boundary 1: GPUI Host Shell ↔ Embedded NSH (`HostChannel`)

Every embedded surface (`EmptyStateSurface`, `FolderTreeSurface`, `SettingsSurface`, `AboutSurface`, `ConfirmDialogSurface`) runs inside `nsh_platform_gpui::AppView` via `NshApp::Rust(NshRoot::of::<Surface>())` with QuickJS disabled.

### Contract Checklist

- [ ] Define channel/event string constants and typed `Serialize`/`Deserialize` payloads in the owning `crates/mosaic-nsh/src/<surface>.rs` module (never inline raw JSON keys in `shell.rs`).
- [ ] Push authoritative state from Host Shell via `view.read(cx).host().send(EVENT, serde_json::to_value(snapshot))` and consume via `on_host_event(EVENT, ...)` updating an NSH `signal(...)`.
- [ ] Emit user intent from NSH via `host_post(CHANNEL, payload)` and register `view.read(cx).host().handle(CHANNEL, ...)` in `MosaicShell::new`, forwarding parsed `NshShellEvent` variants across the `mpsc` bridge to `MosaicShell::handle_nsh_event` on the GPUI main task.
- [ ] Keep NSH components one-time-execution safe: bind all reactive state and `theme().*` lookups inside closures (`move || ...`).
- [ ] Never call `PointerEvents::None` inside `.style_when(...)` (caught by `style_guard.rs`).
- [ ] Add a JSON round-trip unit test for every state struct and action enum variant.

---

## Boundary 2: Single-Source Theme & Material Propagation

Colour, typography, and Windows **Material Tier** decisions start in `mosaic-core` and must project identically into four targets:

1. **`ActiveMaterialGlobal` + `MosaicRootPlugin`** (`root_plugin.rs`): switches root background between `transparent_black()` (Windows 11 translucent tiers) and solid `window_bg` (opaque/OLED/High Contrast/Win10), and applies verified DirectWrite CJK `FontFallbacks` + `tnum`.
2. **GPUI Kit Global `Theme`** (`theme_bridge::apply_to_gpui_theme`): updates `theme.mode` first so mode reload never overwrites semantic tokens, clears shadows (`theme.shadow = false`), and projects opaque `popover` / `title_bar` / `selection`.
3. **Every Embedded NSH `AppView`** (`theme_bridge::to_nsh_theme` + `to_nsh_appearance`): syncs appearance, `NshTheme` tokens, and `build_nsh_sans_stack` across all 5 embedded views.
4. **Win32 DWM Attributes** (`windows_os.rs`): calls `sync_dwm_dark_mode` at all 4 lifecycle moments (before first frame, system appearance callback + deferred post-GPUI re-sync, window activation, settings change), verifies `DWMWA_SYSTEMBACKDROP_TYPE` via `verify_dwm_backdrop` (feeding `runtime_backdrop_error` back into `resolve_material` on failure), and restores default corners (`restore_dwm_default_corners`) after leaving `Acrylic`.

### Contract Checklist

- [ ] Never add a raw colour literal outside `crates/mosaic-core/src/theme.rs`.
- [ ] Never construct `Hsla` outside `crates/mosaic-app/src/theme_bridge.rs`.
- [ ] Re-run both contrast tests (`mosaic-core`) and `crates/mosaic-app/tests/style_guard.rs` after any visual change.

---

## Boundary 3: Coordinate Spaces (Unrotated Source vs Display Rotation vs Zoomed PDF)

Bugs commonly appear when editing, preview, and export disagree on coordinate space:

- **Stored `MosaicOp`s** always live in **unrotated source raster pixels** (for images) or **canonical `200 DPI` (capped at `8192px` longest side) page pixels** (for PDFs).
- **Image rotation (`0°/90°/180°/270°`)** never mutates stored `MosaicOp`s or `MosaicSurfaceBuffer`:
  - `viewport.rs` applies rotation to display dimensions, hit-testing / pointer inverse-transform, rect preview, and `build_gpui_render_image_rotated`.
  - `status_bar.rs` displays `ViewportState::display_dimensions()`.
  - `export.rs` calls `rotate_rgba_cw` on the composited RGBA buffer immediately before encoding.
- **PDF zoom-aware rendering**:
  - `pdf.rs` computes zoomed raster size via `zoom_render_dimensions(canonical_w, canonical_h, zoom)` (clamped to `8192px`) and maps stored canonical ops/points/radii into render space via `scale_op_to_render_space`, `scale_point_to_render_space`, `scale_radius_to_render_space`, and `scale_block_size_to_render_space`.
  - **Redacted Page Replacement** exports directly at canonical `200 DPI` (capped at `8192px`), matching stored op coordinates 1:1.

### Contract Checklist

- [ ] Verify pointer-to-source transforms for all four rotations (`0`, `90`, `180`, `270`).
- [ ] Verify dirty-region incremental composites match `render_full_reference` pixel-for-pixel.
- [ ] Verify edited PDF pages export with zero extractable original text while unedited pages keep vector text and bookmarks.

---

## Boundary 4: Overlay Suppression, Shortcuts & Focus Restoration

Input passes through multiple layers (`Window` → `OverlayInputGuard` → `PageNav` / text inputs → `shortcuts::route_key_down` → `Viewport` / `SidebarHostState`):

- [ ] Gate both keyboard shortcuts and `.can_drop(...)` through the shared `OverlayStack` (`overlay_active`).
- [ ] Ensure `Escape` dismisses only the topmost layer (`ConfirmDialog` before `About` before `Settings`), and restores focus to `titlebar-settings-trigger` when returning to the base workspace.
- [ ] Ensure `Space` pan activates only when focus is on `root_focus`, `viewport_focus`, or `None` (never inside buttons, sliders, popovers, or inputs), and resets on key release, blur, overlay open, and window deactivation.
- [ ] Ensure `PageNav` `Escape` cancels drafts without triggering a blur-commit page jump.
- [ ] Cover every new interaction edge case with a Seam 3 `#[gpui_kit::test]` headless test.

---

## Boundary 5: Export Lock, Version Snapshots & Bundled Packaging

- **Export lifecycle**: Capture each document's `doc.version` **before** spawning background export work and pass it to `mark_exported_version(snapshot_version)` on completion so mid-export edits never lose **Unexported State**. Mirror `export_in_progress` into `ToolbarProps::export_in_progress` and `FolderTreeSurfaceState::export_busy`.
- **PDFium pin & Windows packaging**: `scripts/fetch_pdfium.py` is the single source of truth for the pinned `chromium/8179` archives and SHA-256 digests (`target/pdfium/win-<arch>/MANIFEST.json`). `scripts/package_windows.py` invokes `fetch_pdfium.py`, verifies `MANIFEST.json`, bundles `pdfium.dll` directly beside `mosaic-app.exe` via `Packager.toml`, and verifies `mosaic-core/src/pdf.rs` resolves `<exe_dir>/pdfium.dll` without `PATH`.
