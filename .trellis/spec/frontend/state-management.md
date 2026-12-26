# State Management

> Single-source state ownership across `mosaic-core`, `MosaicShell`, and Embedded NSH Surfaces.

---

## Domain Workspace (`mosaic_core::workspace::Workspace`)

- Owns the ordered collection of open `MosaicDocument`s, `active_document_id`, folder collapse keys, and derived `FolderTreeView` (`build_folder_tree()`).
- **Document identity**: Always deduplicate and compare documents via `canonical_path_key(path)` (strips Windows `\\?\` / `\\?\UNC\` verbatim prefixes, normalizes `/` to `\`, trims redundant trailing separators while preserving drive roots, lowercases on Windows). Never compare raw paths.
- **Edit & Unexported State invariants**:
  - `has_edits = has_ops || (rotation_quarter_turns % 4 != 0)` (`has_effective_edits()`).
  - `is_unexported() = has_effective_edits() && exported_version != Some(version)`.
  - Every `MosaicOperation` mutation (`push_op`, `undo`, `redo`) updates `has_ops` and increments `version`.
  - Image 90° rotation (`rotate_cw`, `rotate_ccw`, `rotate_quarter_turns`) applies only to `DocumentKind::Image`, is excluded from undo/redo history, leaves stored unrotated operations untouched, recomputes `has_edits`, and increments `version`.
  - `mark_exported_version(snapshot_version)` records the version captured **before** export began so edits made mid-export keep `is_unexported() == true`.
- **Folder Tree derivation**: Loose explicit files have `import_root: None`; folder-imported files retain `import_root` and `relative_parts` so subfolders sort ahead of files with recursive counts and collapsed-ancestor unexported dots (`FolderTreeRow::shows_unexported_dot()`). Selecting a document expands its ancestor folders without overriding explicit `CollapseAll`.

## Per-Document Editing Sessions (`MosaicShell.doc_sessions`)

- `HashMap<String, DocLoadState>` owns heavy runtime buffers outside `Workspace`:
  - `ImageEditSession`: `MosaicSurfaceBuffer` (`Arc<SourceImage>` + `composite_rgba`), `PageRedactionState` (per-page `ops` + `redo_stack`), per-document `MosaicSizes` + `default_sizes`, and cached rotated GPUI `RenderImage`.
  - `PdfEditSession`: `PdfDocumentMeta` (canonical `200 DPI` dimensions & page-1 defaults), per-page `PageRedactionState` map, active 0-based page index, per-document `MosaicSizes`, bounded `PdfPageCache` (`8` entries / `128 MiB`), and zoom-matched `RenderImage`.
- Removing a document or resetting the workspace calls `remove_doc_session` / clears `doc_sessions`, explicitly calling `PdfPageCache::clear()`, canceling in-flight renders via `RenderGeneration::cancel_all()`, and resetting `ViewportState`, `active_tool`, and `SpacePanState`.

## Host Shell Chrome, Overlay & Export State

- **Overlays (`OverlayInputGuard` / `OverlayStack`)**: `Settings < ConfirmDialog`. About belongs to Settings. Shared `overlay_active` state gates workspace shortcuts and file drops.
- **Sidebar (`SidebarHostState`)**: Stores `expanded_width` (`180.0..=420.0`, default `240.0`) and `collapsed: bool` (`effective_width() == 0.0` when collapsed while preserving `expanded_width`).
- **Viewport (`ViewportState`)**: Stores `zoom` (`0.05..=8.0`), `pan_x`, `pan_y`, `is_fitted`, viewport extents, source dimensions, and `rotation_quarter_turns`. Auto-fits on document switch and viewport resize while fitted without upscaling past `100%`.
- **Settings & Material (`AppSettings` + `MaterialInput` + `ResolvedMaterial`)**: Project applied choices to `ActiveMaterialGlobal`, GPUI Theme, every NSH `AppView` and `SettingsSurfaceState`. Keep the requested backdrop when the effective material is forced opaque. Keep export drafts separate from live writes and their retry; see [the write boundary](../backend/database-guidelines.md).
- **Global Export Lock (`MosaicShell.export_in_progress`)**: Serializes Export Current (`Ctrl+S`), Save As, and sequential Export All; surfaces live progress in `StatusBarProps::export_progress` and mirrors `export_busy: true` into `FolderTreeSurfaceState` so document removal and workspace reset stay disabled during export.
