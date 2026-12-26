# Quality Guidelines

> Build, static analysis, benchmark, and packaging gates for Mosaic's pure-Rust workspace.

---

## Standard Commands (`justfile`)

Run `just fetch-pdfium` once on a fresh checkout to download, SHA-256 verify, and stage the pinned `chromium/8179` `pdfium.dll` into gitignored `target/` before running full tests or packaging.

```bash
just fetch-pdfium                # download, verify SHA-256, stage target/pdfium + target/{debug,release}/pdfium.dll
just fetch-pdfium --verify-only  # verify staged pdfium.dll against target/pdfium/win-<arch>/MANIFEST.json
just ci                          # cargo fmt --all -- --check + clippy -D warnings + cargo test --workspace
just tree-gpui                   # assert single gpui-fast version instance in dependency graph
just bench-24mp                  # cargo test --release -p mosaic-core --test perf_24mp -- --nocapture
just build                       # cargo build --release -p mosaic-app
just check-pixelmark             # after cargo build -p mosaic-app and just build; no app launch
just package                     # python scripts/package_windows.py (NSIS + MSI with bundled pdfium.dll)
just package-nsis                # Simplified Chinese NSIS installer only
just package-msi                 # Windows MSI installer only
```

## Coding & Verification Rules

- **Zero warnings policy**: `cargo clippy --workspace --all-targets -- -D warnings` and `cargo fmt --all -- --check` must pass clean before committing.
- **Single `gpui-fast` instance**: `just tree-gpui` (`cargo tree -i gpui-fast`) must resolve to exactly one `gpui-fast` version shared by `gpui-kit` and `nsh-platform-gpui`.
- **Unsafe FFI discipline**: Workspace lint `unsafe_op_in_unsafe_fn = "warn"` is enabled in root `Cargo.toml`. Every `unsafe` block (restricted to Win32/DWM FFI in `windows_os.rs` and HWND extraction in `shell.rs`) must carry a clear `// SAFETY:` justification comment.
- **Co-located unit tests**: Pure functions and domain state machines (`mosaic.rs`, `export.rs`, `pdf.rs`, `settings.rs`, `workspace.rs`, `import_scanner.rs`, `image_loader.rs`, `theme.rs`, `material.rs`, `overlay.rs`) maintain `#[cfg(test)] mod tests` in the same file.
- **PDF redaction invariants**: Automated PDF tests use `lopdf` dev-only fixtures plus the pinned `pdfium.dll` and must verify both privacy and fidelity:
  1. Edited pages retain **zero** extractable original text objects after **Redacted Page Replacement**.
  2. Unedited pages preserve original vector text, and document bookmarks remain intact.
- **24 MP release performance & memory budget (`crates/mosaic-core/tests/perf_24mp.rs`)**:
  - Incremental single-rect dirty-region update on `6000×4000` (`96 MB` RGBA): `< 33 ms`.
  - Incremental brush-segment dirty-region update: `< 33 ms`.
  - Incremental undo dirty-region recompute: `< 33 ms`.
  - Peak working memory: `allocated_working_bytes() <= 2.5 × source_bytes` (`2.00×` baseline).
  - Multi-page PDF open + zoom-aware render + Redacted Page Replacement timing verified on a deterministic 5-page `lopdf` fixture.
- **Reproducible Windows packaging**: `scripts/package_windows.py` reuses `scripts/fetch_pdfium.py` and `MANIFEST.json` (never duplicating pin constants), builds release `mosaic-app.exe`, runs `cargo-packager` against `Packager.toml`, outputs installers inside gitignored `target/release/packager/`, and verifies `pdfium.dll` sits directly beside `mosaic-app.exe` with matching SHA-256 and zero `PATH` dependency.
- **Windows identity**: `cargo run -p mosaic-core --example pixel_mark` regenerates Windows artwork from `PIXEL_MARK_TILES` and the theme palette. Review all sizes on both backgrounds before changing the ICO/PNG fingerprints in `scripts/check_pixelmark.py`. Keep group 1 first in `mosaic-app` so Explorer index 0, GPUI and both `WM_SETICON` roles agree. `just check-pixelmark` checks the source, fixtures and both built profiles.
- **Per-monitor icons**: assign both window icon roles at creation and when the monitor scale changes. Move a live window between 125% and 150% displays and compare `WM_GETICON` small/large images with the 20/40 and 24/48 px source frames, respectively.
- **Installer evidence**: Require `7z` for NSIS and `msiexec /a` for MSI; neither inspection may silently skip extraction. Check the installed payload against the release EXE, the NSIS default icon group and generated shortcut/DisplayIcon instructions, and the compiled MSI `ARPPRODUCTICON` stream, shortcut target and icon associations. Extraction does not test a live window or a pin. Use the [README procedure](../../../README.md#windows-图标校验) for native checks and record unavailable cases as `unverified`.
