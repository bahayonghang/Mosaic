# Error Handling

> How domain failures, partial batch skips, and background cancellation are represented in Mosaic.

---

## Typed Domain Errors (`crates/mosaic-core`)

All fallible core APIs return typed `Result<T, E>` enums implementing `std::fmt::Display` and `std::error::Error` (with `source()` chaining underlying `io::Error` / `ImageError` / `ExportError` / `ExportSuffixError`). User-facing `Display` strings are concise Simplified Chinese messages surfaced directly in Host Shell toasts or Embedded NSH Surfaces.

| Error Type | Module | Key Variants & Contracts |
|------------|--------|--------------------------|
| `ExportSuffixError` | `settings.rs` | `Empty`, `TooLong { len, max }`, `ControlChar(char)`, `ForbiddenChar(char)`; exposes `message_zh()` for Settings inline validation. |
| `ImageLoadError` | `image_loader.rs` | `Oversized` (exact message `OVERSIZED_IMAGE_ERROR_ZH`: `"图片尺寸过大（上限约 2.68 亿像素）"`, checked on headers before allocation), `ZeroDimensions`, `InvalidBufferLength`, `Io`, `Decode`. |
| `ExportError` | `export.rs` | `InvalidSuffix`, `UnsupportedFormat`, `InvalidDimensions`, `SameAsSource` (`"导出路径不能与源文件相同，已阻止覆盖原文件"`), `CollisionLimitExceeded`, `MissingParentDir`, `Encode`, `Io`. |
| `PdfError` | `pdf.rs` | `LibraryMissing` (guides developers to run `just fetch-pdfium` when local `pdfium.dll` is absent), `PasswordProtected` (`"无法打开受密码保护的 PDF 文件"`), `InvalidPageIndex`, `RenderFailed`, `ExportFailed`, `Export(ExportError)`. |

## Non-Overwriting & Partial-File Cleanup Rules

- **Source overwrite protection (`assert_distinct_from_source`)**: Both raster export and PDF export check target vs source using normalized `canonical_path_key` **and** OS file identity (`same_file::is_same_file`) to catch NTFS hard links, directory junctions, and case/separator aliases before opening the output file.
- **Atomic collision creation (`write_collision_safe_with`)**: Uses `OpenOptions::create_new(true)` across `<stem><suffix>[_2.._9999].<ext>` so existence check and creation are atomic; if encoding or flushing fails, the newly created partial file is removed before returning `Err`.
- **Save As (`write_save_as_with`)**: Rejects `SameAsSource` upfront, writes to a unique temp file in the target directory, flushes, and renames into place, deleting the temp file on any error.
- **PDFium serialization (`PDFIUM_SINGLETON`)**: All PDFium C API calls execute under one process-wide `Mutex<Option<Pdfium>>`, recovering cleanly from poisoned mutexes and mapping `PdfiumInternalError::PasswordError` to `PdfError::PasswordProtected`.

## Non-Fatal Partial Failures & Cooperative Cancellation

- **Import batch scanning (`import_scanner.rs`)**: `scan_import_paths` never aborts a batch on unsupported extensions, hidden/system files, symlinks, or unreadable subdirectories; it aggregates counts in `ImportScanResult { documents, ignored_count, skipped_count }` for summary toast reporting.
- **Background render cancellation (`mosaic.rs`)**: `RenderGeneration` / `RenderCancelToken` use lock-free `AtomicU64` generation counters checked per block-row band so superseded slider drags, brush updates, or document switches exit cleanly without panicking or blocking the UI thread.
- **DWM runtime fallback (`windows_os.rs` & `material.rs`)**: `verify_dwm_backdrop` verifies `DwmIsCompositionEnabled` and `DwmGetWindowAttribute(DWMWA_SYSTEMBACKDROP_TYPE)`; any mismatch feeds `MaterialInput::runtime_backdrop_error`, causing `resolve_material` to fall back deterministically to `EffectiveBackdrop::Opaque` with typed `MaterialOverrideReason::RuntimeBackdropError`.
