# Type Safety

> Rust Edition 2024 type-safety patterns, Host ↔ NSH serialization contracts, and safe FFI boundaries.

---

## Compiler & Workspace Lint Baseline

- All three crates use Rust Edition `2024` (`rust-version = "1.100"`) with `[workspace.lints.rust] unsafe_op_in_unsafe_fn = "warn"` and `cargo clippy --workspace --all-targets -- -D warnings`.
- Never use `#[allow(...)]` broadly to silence type, unused-result, or clippy warnings; keep targeted `#[allow(dead_code)]` only where a helper exists for shared/test seams and prune it once wired.

## Typed Host Shell ↔ Embedded NSH Contracts

Every boundary between `crates/mosaic-app` (`MosaicShell`) and `crates/mosaic-nsh` (`AppView`) is governed by co-located channel/event constants and `#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]` structs and tagged enums:

| Surface | Host → NSH Event & Payload | NSH → Host Channel & Enum |
|---------|----------------------------|---------------------------|
| `EmptyStateSurface` | `EMPTY_STATE_DRAG_EVENT` (`bool`) | `WORKSPACE_ACTION_CHANNEL` → `EmptyStateAction` |
| `FolderTreeSurface` | `FOLDER_TREE_STATE_EVENT` → `FolderTreeSurfaceState` | `FOLDER_TREE_ACTION_CHANNEL` → `FolderTreeAction` |
| `SettingsSurface` | `SETTINGS_STATE_EVENT` → `SettingsSurfaceState`; `SETTINGS_EXIT_REQUEST_EVENT` → `SettingsExitRequest { session_id, intent }`; `SETTINGS_FONTS_EVENT` → `SettingsFonts { session_id, families }` | `SETTINGS_ACTION_CHANNEL` → `SettingsMessage { session_id, action: SettingsSurfaceAction }` |
| `ConfirmDialogSurface` | `CONFIRM_DIALOG_STATE_EVENT` → `ConfirmDialogState` | `CONFIRM_DIALOG_ACTION_CHANNEL` → `ConfirmDialogAction` |

- Tag action enums explicitly with `#[serde(tag = "...", rename_all = "snake_case")]` and cover every variant with a JSON round-trip unit test in the owning surface module.
- Never parse ad-hoc JSON maps by raw string keys inside `shell.rs` when a typed struct/enum exists.
- `SettingsSurfaceAction::OpenRepository` carries no URL. Only the host opens the fixed Mosaic repository; deny generic URL access, file and script URLs, and unrelated channels.
- `StepFontSize { delta }` carries one signed step. The host applies ±1 in message order within 14–20; never derive an absolute write from a potentially delayed snapshot. Publish the effective material and override reason again after monitor or OS changes, independently of the requested preference.
- `RequestFontFamilies` retrieves a cached local list on demand, not on every settings snapshot. Filter it inside the picker. `SetFontFamily` may select system default or a verified local family only; reject stale sessions. `ResetTypography` restores the system stack and 15 logical px together.

## Domain Value Types & Exhaustive Matching

- Represent distinct concepts with dedicated types rather than raw primitives or strings:
  - Geometry & redaction: `SourcePoint`, `DirtyRect`, `MosaicOp` (`Rect` | `Stroke`), `MosaicTool`, `MosaicSizes`.
  - Documents & overlays: `DocumentKind`, `ImportScanFilter`, `OverlayLayer`, `ConfirmDialogKind`.
  - Appearance & materials: `ThemeMode`, `ResolvedAppearance`, `RgbaColor`, `BackdropPreference`, `EffectiveBackdrop`, `MaterialOverrideReason`.
  - Shortcuts & toolbar tiers: `WorkspaceShortcut`, `ShortcutDecision`, `ToolbarTier`.
- Prefer exhaustive `match` statements over `if/else` or wildcard `_` fallbacks on domain enums so adding a new tool, dialog kind, theme mode, or backdrop preference produces a compile-time error at every unhandled call site.

## Unsafe FFI Isolation

- Keep `unsafe` strictly confined to Windows FFI (Win32, DWM, DirectWrite and icon handles in `crates/mosaic-core/src/windows_os.rs`, and Win32 `HWND` extraction in `crates/mosaic-app/src/shell.rs`).
- Every `unsafe` block must carry a `// SAFETY:` comment documenting buffer sizing, pointer validity, and handle lifetime invariants, and provide a safe `#[cfg(not(windows))]` stub where cross-platform compilation applies.
