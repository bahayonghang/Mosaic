# Persistence & Bounded Memory Guidelines

> Local configuration persistence and deterministic working-memory budgets for Mosaic.

---

## Local Persistence Model

Mosaic is an offline local desktop tool with no SQL or embedded database. User preferences persist as a single versioned JSON file managed by `crates/mosaic-core/src/settings.rs`.

### Settings File (`%APPDATA%\Mosaic\settings.json`)

- **Dynamic path resolution**: Resolve via `directories::BaseDirs::new().map(|d| d.config_dir().join("Mosaic").join("settings.json"))`. Never hardcode OS user profile paths.
- **Versioned schema**: `AppSettings` carries `schema_version: u32` (`SETTINGS_SCHEMA_VERSION = 1`), `export_suffix: String` (default `"_打码版"`), `theme: ThemeMode` (`system | light | dark | black`), `backdrop: BackdropPreference` (`mica | mica_alt | acrylic | solid`), and `reduce_transparency: bool`.
- **Typography**: `ui_font_size` stores the logical body size as an integer from 14 to 20. Default to 15 for missing, malformed or out-of-range values without dropping any sibling fields. Do not persist the OS text scale or monitor DPI.
- **Font request**: `ui_font_family` stores one requested local family (trimmed, 1–128 Unicode scalar values, no controls, commas or leading `@`). Omitted means system default. Malformed values default independently; keep a well-formed unavailable request distinct from its resolved fallback. Never persist the inventory, search query or machine-specific fallback chain.
- **Forward compatibility**: Preserve unknown top-level JSON keys verbatim across load/save round-trips via `#[serde(flatten)] pub extra: BTreeMap<String, serde_json::Value>`.
- **Graceful fallback**: Missing, unreadable, non-object, or syntactically invalid JSON falls back to `AppSettings::default_for_os(windows_build)` (`Mica` on Windows 11 `>= 22621`, opaque `Solid` on Windows 10 or non-Windows). An invalid persisted `export_suffix` falls back to `DEFAULT_EXPORT_SUFFIX` without discarding valid sibling fields.
- **Atomic writes**: `save_settings_to` creates parent directories as needed, serializes pretty-printed JSON with a trailing newline, writes to a same-directory PID-suffixed temp file (`.<file>.tmp.<pid>`), renames into place, and removes the temp file on rename failure.
- **Write boundary**: `SettingsStore::persist` writes the current applied preferences, including the last successfully saved suffix. Retry takes those same live values, not the failed snapshot. Only `save_suffix` validates, normalizes and commits a new suffix; on error it restores the previous value before returning. A successful live write does not acknowledge a failed suffix save.
- **Isolation**: use `SettingsStore::at` with a temporary path in tests. For native debug QA set `MOSAIC_QA_CONFIG_DIR` to an absolute private test directory before `just dev`; both load and save resolve `Mosaic/settings.json` under it. Release builds ignore this override.

## Working Memory & Cache Budgets

- **Raster redaction buffers (`MosaicSurfaceBuffer` in `mosaic.rs`)**:
  - Holds one immutable `Arc<SourceImage>` (`1.0×` RGBA) and one mutable `composite_rgba` (`1.0×` RGBA), keeping `allocated_working_bytes()` at `2.0×` source RGBA (gated `<= 2.5×` on `24 MP` `6000×4000` in `crates/mosaic-core/tests/perf_24mp.rs`).
  - Pre-decode header validation in `image_loader.rs` enforces `MAX_DECODED_IMAGE_PIXELS` (`16384 × 16384 = 268,435,456` px) and tight decoder `Limits::max_alloc` before allocating full pixel buffers.
- **Bounded PDF page cache (`PdfPageCache` in `pdf.rs`)**:
  - Defaults to `PDF_DEFAULT_CACHE_MAX_ENTRIES = 8` and `PDF_DEFAULT_CACHE_MAX_BYTES = 128 * 1024 * 1024` (`128 MiB`) per PDF document, keyed by `PdfCacheKey { page_index, render_w, render_h }`.
  - Eviction (`insert`) and teardown (`clear`) explicitly drop evicted `Arc<SourceImage>` entries so memory is reclaimed deterministically when switching pages, removing documents, or resetting the workspace.
- **Direct RGBA export (`export.rs` & `pdf.rs`)**:
  - Raster exports encode directly from RGBA8 bytes into the target stream (`JpegEncoder` q92 over white-flattened RGB8, `PngEncoder` RGBA8, lossless `WebPEncoder` RGBA8, `BmpEncoder` white-flattened RGB8) with zero intermediate PNG round-trips and zero source EXIF/tEXt metadata copy.
  - PDF exports serialize pages sequentially through `pdfium-render` using **Redacted Page Replacement** (clearing objects/annotations on edited pages in place and replacing with a `200 DPI` capped-at-`8192px` JPEG `q=92` image) so untouched pages remain compact vectors.
