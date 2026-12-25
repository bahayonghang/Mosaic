# Mosaic

A Windows desktop application for applying irreversible mosaic redaction to images and PDFs, exporting edits to new files without overwriting originals.

## Language

### Workspace & Files

**Workspace**:
The collection of open **Mosaic Documents** and folder groupings managed in the current session.
_Avoid_: Project, session list, file pool

**Mosaic Document**:
A single imported image or multi-page PDF tracked by its source path, import root grouping, page list, image rotation, and export version state.
_Avoid_: File item, asset, tab

**Import Batch**:
A group of files or folders brought into the **Workspace** in one open or drag-and-drop action; the first valid **Mosaic Document** in the batch becomes active.
_Avoid_: Upload, drop payload

**Folder Tree**:
The hierarchical view of **Workspace** entries where folder-imported **Mosaic Documents** nest under their import root (subfolders before files) alongside root-level loose files.
_Avoid_: Explorer, file browser

### Redaction & Editing

**Mosaic Operation**:
A deterministic redaction instruction (`Rect` or `Stroke`) carrying its pixel block size and stored in unrotated source raster coordinates on a single page of a **Mosaic Document**.
_Avoid_: Mask, annotation, edit layer, effect

**Dirty Region**:
The block-grid-aligned bounding rectangle of source pixels affected by a new or reverted **Mosaic Operation**, recomputed incrementally instead of re-pixelating the full page.
_Avoid_: Tile diff, invalidation rect

**Unexported State**:
The condition where a **Mosaic Document** has at least one **Mosaic Operation** or a non-zero image rotation whose latest version has not been exported; it governs the edited dot indicator, remove confirmation, workspace reset warning, and close guard.
_Avoid_: Dirty flag, unsaved changes

### Export & PDF Redaction

**Non-Overwriting Export**:
Writing redacted output to a new file path derived from the original filename and configured export suffix (or a user-chosen Save As path), rejecting any target equal to the source file.
_Avoid_: Save, overwrite save

**Redacted Page Replacement**:
The PDF export strategy that clears all original objects on pages containing at least one **Mosaic Operation** and replaces each with a flattened mosaic raster image so underlying sensitive text cannot be selected or copied, while preserving unedited pages as original vectors and keeping document bookmarks intact.
_Avoid_: Flatten PDF, raster export

### Desktop Architecture & Appearance

**Host Shell**:
The native GPUI Kit desktop shell that owns the operating system window, title bar and caption hit-testing, adaptive command toolbar, status bar, native file dialogs, close guard, and high-performance redaction viewport.
_Avoid_: Container, outer frame

**Embedded NSH Surface**:
A pure-Rust Native Shell view embedded inside the **Host Shell** for declarative workbench panels (empty state, **Folder Tree** sidebar, settings page, and about panel), styled strictly through an app-owned narrow UI layer over `nsh/base`.
_Avoid_: Plugin view, webview, sub-app

**Material Tier**:
The resolved Windows window backing selected by the priority truth table—system backdrop (`Mica`, `Mica Alt`, `Acrylic`) or opaque `Solid`—honoring High Contrast, OLED Pure Black, Reduce Transparency, and Windows 10 build limits.
_Avoid_: Glass mode, blur theme
