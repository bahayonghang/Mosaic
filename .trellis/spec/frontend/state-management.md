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
- **Global Export Lock (`MosaicShell.export_in_progress`)**: Serializes Export Current (`Ctrl+S`), Save As, and sequential Export All; surfaces live progress in `StatusBarProps::export_progress` and mirrors `export_busy` to Folder Tree and Settings. Block removal, reset and window removal (including confirmed close) during export.

## Export suffix session

- `SettingsSession` owns raw input across category unmounts, activation, appearance or typography changes and snapshot refreshes. Seed from the applied suffix on entry. Preserve even invalid text. Export reset edits the draft only; typography reset leaves it alone. Submit only from the focused field outside IME composition or an explicit save control. Use the shared core validator and preview formatter.
- A live write or retry persists current preferences with the **last saved** suffix, never the draft. A successful explicit save persists current live preferences even after an appearance failure. Only its reply sets `suffix_save_completed`; preserve newer typing across that reply. A failed save leaves the applied value unchanged, announces the error and keeps the editable draft. Never clear a suffix failure just because an unrelated retry succeeded.
- Back, final Escape and window close use one guard. When changed, offer 保存后缀 / 放弃更改 / 继续编辑 in Settings. Continue, prompt Escape and failed validation or persistence return focus to the field. Save or discard resolves the original intent once. A clean draft needs no decision. Restore launcher focus on return. For window close, recheck the current workspace and export lock, not the counts at prompt entry. Cancelling document close must not replay a resolved suffix prompt.
- Window close and non-composing field Escape are asynchronous. Send the session ID and intent to NSH; wait for the input platform's focus acknowledgement and queued edits before checking the draft. Native Escape would drop text queued after Tab. Finish marked text into the draft before window close, never into preferences. Return the decision through the same ordered message queue as saves. Reject stale session IDs and actions from covered surfaces.
