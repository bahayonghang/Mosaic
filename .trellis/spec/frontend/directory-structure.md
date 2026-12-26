# Directory Structure

> How pure-Rust desktop UI code is organized across `crates/mosaic-nsh` and `crates/mosaic-app`.

---

## Embedded NSH Surfaces (`crates/mosaic-nsh`)

```text
crates/mosaic-nsh/
  Cargo.toml                 depends on mosaic-core, nsh-core, nsh-base, serde, serde_json
  src/
    lib.rs                   exports all 5 surfaces + ui_sets() registering nsh_base::registry()
    ui.rs                    app-owned narrow semantic UI wrapper over nsh/base (sole nsh_base style gate)
    empty_state.rs           EmptyStateSurface (PixelMark, drop guidance, Open Files / Open Folder)
    folder_tree.rs           FolderTreeSurface (nested tree, 3px terracotta pill, counts, unexported dots)
    settings_surface.rs      SettingsSurface & SettingsDraftState (export suffix, 4-mode theme, OS-stratified backdrop)
    about_surface.rs         AboutSurface (runtime version, non-overwriting copy, repository external link)
    confirm_dialog.rs        ConfirmDialogSurface (RemoveDocument, ResetWorkspace, CloseWindow with tabular-nums)
```

## GPUI Kit Host Shell (`crates/mosaic-app`)

```text
crates/mosaic-app/
  Cargo.toml                 depends on mosaic-core, mosaic-nsh, gpui-kit (gpui-fast), nsh-platform-gpui, rfd, open, log
  src/
    main.rs                  entry point, DirectWrite font probing, window clamping, MosaicRootPlugin registration
    shell.rs                 MosaicShell top-level view: AppView hosting, HostChannel bridge, doc sessions, export/close guard
    root_plugin.rs           MosaicRootPlugin: CJK FontFallbacks, global tnum, line-height, transparent_black vs window_bg
    theme_bridge.rs          sole Hsla projection from mosaic_core::theme::ThemeTokens to GPUI Kit and NSH Theme
    title_bar.rs             uncached 32px title bar (PixelMark, active name and state, Settings, Snap Layouts 46x32 captions)
    pixel_mark.rs            4x4 PixelMark vector/tile identity rendered from PIXEL_MARK_TILES
    settings_popover.rs      flat opaque .shadow_none() Popover anchored to titlebar-settings-trigger
    sidebar_host.rs          Folder Tree host sizing (180..=420px, default 240px, 0px collapse/restore, Ctrl+B)
    toolbar.rs               adaptive editing toolbar (48px default, size and export popovers)
    toolbar/command.rs       shared keyboard and pointer hints, command labels and text measurement
    viewport.rs              strictly opaque GPUI RenderImage canvas, 5%-800% cursor-anchored zoom, Rect/Brush/Hand gestures
    status_bar.rs            full-window status bar (32px default, dimensions, PageNav, export progress, zoom and fit)
    page_nav.rs              PDF PageNav widget (Prev/Next, clamped 1..=count jump input, redacted badge, Escape draft cancel)
    shortcuts.rs             centralized WorkspaceShortcut router, text-input & overlay suppression, SpacePanState safety
    overlay_guard.rs         OverlayInputGuard bridging OverlayStack into key-down and .can_drop() with focus restoration
    import_actions.rs        rfd::AsyncFileDialog pickers, background scan spawn, opaque drop banner, ImportToast
    export_actions.rs        rfd Save As builders (image/PDF), detached explorer /select reveal, ShellToast, Close Guard helper
  tests/
    style_guard.rs           static source scanner enforcing Design Atlas Windows GPUI & NSH invariants
```

## Dependency & Boundary Rules

- **`mosaic-nsh` stays platform-agnostic**: `crates/mosaic-nsh` depends on `mosaic-core`, `nsh-core`, and `nsh-base` only—never `gpui-kit`, `nsh-platform-gpui`, `rfd`, or `windows-sys`.
- **Single narrow UI wrapper**: All Embedded NSH feature surfaces (`empty_state.rs`, `folder_tree.rs`, `settings_surface.rs`, `about_surface.rs`, `confirm_dialog.rs`) consume `crate::ui::*` exclusively—zero direct `nsh_base` imports or raw `nsh_base` styling outside `crates/mosaic-nsh/src/ui.rs` (enforced by `crates/mosaic-app/tests/style_guard.rs`).
- **Single `gpui-fast` version**: `gpui-kit` and `nsh-platform-gpui` must unify onto one `gpui-fast` instance (`just tree-gpui`).
- **Co-located Seam 3 tests**: Headless `#[gpui_kit::test]` regression suites live inside `#[cfg(test)] mod tests` of the module they verify (`overlay_guard.rs`, `sidebar_host.rs`, `toolbar.rs`, `status_bar.rs`, `viewport.rs`, `shortcuts.rs`, `import_actions.rs`, `export_actions.rs`, `page_nav.rs`, `shell.rs`).
