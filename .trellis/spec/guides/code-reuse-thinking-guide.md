# Code Reuse Thinking Guide

> **Purpose**: Keep every Mosaic rule owned by one canonical Rust module or script so behavior never drifts across crates or export paths.

---

## Before Writing New Code

1. **Search the workspace first** across `crates/mosaic-core/src/`, `crates/mosaic-nsh/src/`, `crates/mosaic-app/src/`, and `scripts/` before adding a constant, validator, path helper, or UI primitive.
2. **Place shared logic at the lowest valid layer**:
   - UI-agnostic domain rules, validation, theme tokens, and material resolution belong in `crates/mosaic-core`.
   - Declarative NSH styling primitives belong in `crates/mosaic-nsh/src/ui.rs`.
   - GPUI chrome helpers, theme projection, and shortcut/overlay routing belong in `crates/mosaic-app`.

---

## Canonical Single-Source Owners in Mosaic

Do not duplicate any of the following rules in a second file:

| Concern | Single Source of Truth | Consumers |
|---------|------------------------|-----------|
| Colour palette, typography scale, radii, 4px spacing, chrome dimensions, `PixelMark` grid | `crates/mosaic-core/src/theme.rs` | `theme_bridge.rs`, `root_plugin.rs`, `mosaic-nsh/src/ui.rs`, `title_bar.rs`, `toolbar.rs`, `status_bar.rs`, `sidebar_host.rs` |
| Windows R1 Material Tier & supported OS backdrops | `crates/mosaic-core/src/material.rs` | `shell.rs`, `settings_popover.rs`, `settings_surface.rs` |
| Export suffix validation & live filename preview | `crates/mosaic-core/src/settings.rs` (`validate_and_normalize_export_suffix`, `format_export_filename_preview`) | `export.rs`, `pdf.rs`, `export_actions.rs`, `settings_surface.rs` |
| Non-Overwriting collision naming & `same-file` overwrite protection | `crates/mosaic-core/src/export.rs` (`assert_distinct_from_source`, `write_collision_safe_with`, `write_save_as_with`) | Image export (`export.rs`) **and** PDF export (`pdf.rs`) |
| Supported media extensions & canonical Windows path keys | `crates/mosaic-core/src/import_scanner.rs` + `workspace.rs` (`canonical_path_key`) | `import_actions.rs`, `workspace.rs`, `export.rs` |
| Mosaic slider limits, default sizes, brush stepping & dirty-grid snapping | `crates/mosaic-core/src/mosaic_types.rs` | `mosaic.rs`, `pdf.rs`, `toolbar.rs`, `viewport.rs`, `shell.rs` |
| Narrow NSH controls over `nsh/base` | `crates/mosaic-nsh/src/ui.rs` | `empty_state.rs`, `folder_tree.rs`, `settings_surface.rs`, `about_surface.rs`, `confirm_dialog.rs` |
| Theme projection into GPUI & NSH `Hsla` | `crates/mosaic-app/src/theme_bridge.rs` | `shell.rs`, `root_plugin.rs`, `title_bar.rs`, `toolbar.rs`, `viewport.rs`, `status_bar.rs`, `page_nav.rs` |
| Pinned PDFium `chromium/8179` URLs & SHA-256 digests | `scripts/fetch_pdfium.py` (+ `MANIFEST.json`) | `just fetch-pdfium`, `scripts/package_windows.py` |

---

## Anti-Duplication Patterns

### 1. Eliminating Asymmetric Mechanisms

Whenever two paths enforce the same invariant—such as raster image export vs PDF export, or dev PDFium staging vs NSIS/MSI packaging—route both through one shared helper:

- **Good**: `pdf.rs` delegates overwrite protection and atomic collision/Save-As file writes directly to `export::assert_distinct_from_source`, `export::write_collision_safe_with`, and `export::write_save_as_with`.
- **Good**: `scripts/package_windows.py` invokes `scripts/fetch_pdfium.py` and reads `target/pdfium/win-<arch>/MANIFEST.json` rather than repeating archive URLs or SHA-256 hashes.
- **Bad**: Copying suffix validation rules, filename collision loops, or colour hex constants into a UI component or second script.

### 2. Exhaustive `match` Over Domain Enums

Use exhaustive Rust `match` expressions instead of `if/else` chains or catch-all `_ => ...` branches on domain enums (`MosaicTool`, `DocumentKind`, `ThemeMode`, `BackdropPreference`, `OverlayLayer`, `ConfirmDialogKind`, `WorkspaceShortcut`, `ToolbarTier`). That guarantees the compiler flags every handler whenever a new variant is introduced.

### 3. When NOT to Abstract

- Do not force unrelated GPUI chrome widgets into an over-generic builder when a clear 20-line helper is easier to audit for `style_guard.rs` and Seam 3 tests.
- Keep `mosaic-core` pure and cohesive—do not push GPUI-specific layout state (`FocusHandle`, `RenderImage`, `Bounds<Pixels>`) down into `mosaic-core`.

---

## Pre-Commit Reuse Checklist

- [ ] Searched `crates/` and `scripts/` for an existing owner before introducing a new helper or constant
- [ ] Reused `mosaic-core` validators/export guards instead of duplicating rules in `mosaic-nsh` or `mosaic-app`
- [ ] Consumed `crates/mosaic-nsh/src/ui.rs` primitives for Embedded NSH surfaces
- [ ] Kept `match` arms exhaustive over domain enums without silent wildcard fallthroughs
- [ ] Verified no new colour literals, `FontWeight::MEDIUM`, or duplicated pin constants crept in (`just ci`)
