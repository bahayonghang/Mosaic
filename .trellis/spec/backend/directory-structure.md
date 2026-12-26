# Directory Structure

> How headless domain core and build/runtime tooling are organized in Mosaic.

---

## Workspace Core Layout

```text
crates/mosaic-core/
  Cargo.toml                 pure-Rust headless crate (zero GPUI / NSH UI deps)
  src/
    lib.rs                   public module exports
    workspace.rs             Workspace, MosaicDocument, FolderTree derivation, canonical_path_key
    import_scanner.rs        deterministic file/folder scanner, supported extensions, toast copy
    image_loader.rs          header-first pixel-cap check (16384x16384), EXIF orientation normalization
    mosaic_types.rs          MosaicTool, MosaicOp, MosaicSizes, SourcePoint, DirtyRect, zoom/slider bounds
    mosaic.rs                deterministic (0, 0)-anchored dirty-region rayon CPU mosaic engine & PageRedactionState
    export.rs                direct RGBA Non-Overwriting Export, same-file hard-link guard, atomic collision naming
    pdf.rs                   serialized PDFium singleton, zoom-aware rendering, PdfPageCache, Redacted Page Replacement
    settings.rs              schema_version: 1 JSON persistence (%APPDATA%\Mosaic\settings.json) & export suffix validator
    overlay.rs               OverlayStack (Settings < ConfirmDialog) & overlay_active guard
    theme.rs                 single-source Design Atlas style:native-glass (terracotta) tokens & WCAG 2.2 AA contrast tests
    material.rs              Windows R1 Material Tier priority truth table (Mica/MicaAlt/Acrylic/Solid)
    windows_os.rs            Win32/DWM queries, DirectWrite inventory and coverage, per-window DPI icon ownership
  examples/
    pixel_mark.rs            renders Windows ICO and PNG assets from the shared theme grid
  tests/
    pixel_mark.rs            decodes each native frame and tests its tile geometry and contrast
    perf_24mp.rs             reproducible 24 MP (6000x4000) incremental latency/memory & multi-page PDF benchmark
scripts/
  fetch_pdfium.py            pins bblanchon/pdfium-binaries chromium/8179, verifies SHA-256, stages pdfium.dll into target/
  package_windows.py         builds & verifies Windows NSIS/MSI installers reusing pinned pdfium.dll
  check_pixelmark.py         checks ICO/PNG inputs, selected PE images and installer icon references
  test_pixelmark.py          isolated Windows resource and installer fixtures
Packager.toml                cargo-packager icon inputs and side-by-side mosaic-app.exe and pdfium.dll
```

## Structural Rules

- **Headless boundary**: `crates/mosaic-core` MUST NOT depend on `gpui-kit`, `nsh-core`, `nsh-base`, or `nsh-platform-gpui`. All UI-agnostic math, state transitions, validation, persistence, export, PDF, and theme/material resolution live here.
- **Single-source theme tokens**: `crates/mosaic-core/src/theme.rs` is the sole production file permitted to declare raw colour literals (enforced statically by `crates/mosaic-app/tests/style_guard.rs`).
- **Single-source supported extensions**: `IMAGE_EXTENSIONS`, `PDF_EXTENSIONS`, and `ALL_SUPPORTED_EXTENSIONS` live in `crates/mosaic-core/src/import_scanner.rs` and are reused by native file pickers (`crates/mosaic-app/src/import_actions.rs`).
- **Single-source export suffix validation & naming**:
  - `validate_and_normalize_export_suffix` and `format_export_filename_preview` in `crates/mosaic-core/src/settings.rs` enforce one rule shared across export and Settings UI: reject non-whitespace C0 controls, `U+007F`, and C1 controls (`U+0080..=U+009F`); trim surrounding whitespace; require `1..=32` Unicode scalar values (`chars().count()`); reject embedded controls and Windows reserved filename characters `\ / : * ? " < > |`.
  - Automatic **Non-Overwriting Export** (`crates/mosaic-core/src/export.rs`) writes `<stem><suffix>.<ext>`, then `<stem><suffix>_<n>.<ext>` (`n = 2..=9999`) via atomic `OpenOptions::create_new(true)`.
- **Bundled PDFium dynamic binding (`ADR-0002`)**:
  - `scripts/fetch_pdfium.py` pins `bblanchon/pdfium-binaries` tag `chromium/8179` (`x64` and `arm64`, matching `pdfium-render 0.9.8`'s default `pdfium_8179` feature), verifies archive SHA-256 (deleting corrupt downloads immediately), writes `target/pdfium/win-<arch>/MANIFEST.json`, and stages `pdfium.dll` into gitignored `target/` paths.
  - `resolve_pdfium_dll_path()` in `crates/mosaic-core/src/pdf.rs` searches `<exe_dir>/pdfium.dll`, `<exe_dir>/../pdfium.dll`, and (in `debug`/`test` builds only) `target/pdfium/win-<arch>/pdfium.dll` and `target/debug/pdfium.dll`. It **never** queries system `PATH`.
  - Never commit compiled binaries (`.exe`, `.msi`, `pdfium.dll`) to Git; all build, PDFium, and packager outputs stay inside gitignored `target/`.
