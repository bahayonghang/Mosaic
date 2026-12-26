# Component Guidelines

> Design Atlas `style:native-glass (terracotta)` composition rules and static style-guard invariants across GPUI Kit and Embedded NSH Surfaces.

---

## Single-Source Tokens & Theme Projection

- **One colour source of truth**: All 17 canonical colour roles across all 6 WCAG 2.2 AA contrast-gated groups (`{light, dark, oled} × {translucent-reference, opaque-fallback}`) live exclusively in `crates/mosaic-core/src/theme.rs`.
- **One projection bridge**: `crates/mosaic-app/src/theme_bridge.rs` is the sole site constructing GPUI or NSH `Hsla` values via `RgbaColor::to_hsla()` (`apply_to_gpui_theme` and `to_nsh_theme`). When switching GPUI polarity, update `theme.mode` first so mode reload never clobbers custom semantic tokens; explicitly set `theme.shadow = false`, `theme.colors.selection`, `title_bar`, and opaque `popover` fields afterward.
- **Root transparency isolation**: Only `crates/mosaic-app/src/root_plugin.rs` may call `transparent_black()` (strictly when `resolved.root_transparent` is `true` for Windows 11 translucent Material Tiers; otherwise it paints solid `window_bg`).

## Type and measurement

- `mosaic_core::theme` owns the logical sizes: body and actual command labels 15, metadata and numeric readouts 14, group headings 17, page headings 24. Use relative leading (1.5, 1.4, 1.4, 1.25 respectively) and weights 400/600. A compact control may reduce padding, not its label.
- `MosaicShell::sync_typography` combines `AppSettings.ui_font_size` and Windows accessibility text enlargement once. GPUI Kit sets the effective body as `rem`; use `META_REM` and `TITLE_REM` for secondary roles. NSH receives the same ratio to the default body via `AppView::set_font_scale` on every surface. NSH logical text tokens stay unscaled. Never apply monitor DPI, app zoom or document zoom to this calculation.
- Apply and retry typography through the live preference path. Size steps, reset and font changes must reflow mounted controls without starting a new Settings session or applying an unsaved suffix.
- Measure in the current window text style, including the installed family, verified Chinese-first fallback chain, `tnum` and the actual weight. Recompute on reflow; do not cache widths by label alone. Account for fixed icon geometry and rem-based internal gaps. Use the named-icon fallback before a line or its font metrics exceed the fixed caption strip. Keep full filenames recoverable outside it.

## Static Style Guards (`crates/mosaic-app/tests/style_guard.rs`)

CI statically scans every production file under `crates/{mosaic-core,mosaic-nsh,mosaic-app}/src/**/*.rs` (stopping at `#[cfg(test)]`) and fails on any violation of these seven rules:

1. **DirectWrite two-weight rule**: Zero `FontWeight::MEDIUM` (`500`). Use only `FontWeight::NORMAL` (`400`) and `FontWeight::SEMIBOLD` (`600`) across GPUI and NSH so mixed Latin/CJK rendering stays crisp on Windows DirectWrite.
2. **Zero raw colour literals**: No `RgbaColor::solid/rgba`, `AdaptiveColor::new/rgb`, `rgb/rgba/hsla(...)`, `"#RRGGBB"` hex strings, direct `Hsla {` outside `theme_bridge.rs`, or `transparent_black()` outside `root_plugin.rs`.
3. **Zero `.dropdown_menu(`**: GPUI dropdown menus hardcode drop shadows that create dark halos over Mica. Use a flat opaque surface with `1px` `flyout_border` instead (see `toolbar.rs`).
4. **Zero unguarded `Tooltip::new(`**: Avoid raw tooltip popups with unstyled shadows; rely on button `.tooltip(...)` / accessible labels and flat styling.
5. **Uncached `32px` custom title bar**: Zero `.cached(` calls in `crates/mosaic-app/src/title_bar.rs`. Caching the title bar breaks live per-frame `WindowControlArea::Drag` and `46×32` `Min`/`Max`/`Close` hitboxes needed for Windows 11 Snap Layouts.
6. **Zero `PointerEvents::None` inside `.style_when(...)` in `crates/mosaic-nsh/src/`**: Guards against the `nsh-core` class-cascade pointer lockout footgun using a UTF-8-safe character-window scan.
7. **Desktop anti-Web-inertia**: Zero `.cursor_pointer()` on desktop command controls in `title_bar.rs` and `mosaic-nsh/src/ui.rs`. Reserve the pointer cursor for external hyperlinks.

## Narrow NSH UI Wrapper (`crates/mosaic-nsh/src/ui.rs`)

- Wrap `nsh/base` controls behind semantic helpers (`ui_button`, `ui_button_with_state`, `ui_action_button`, `ui_option_button`, `ui_text`, `ui_selectable_text`, `ui_danger_text`, `ui_card`, `ui_setting_card`, `ui_nav_rail`, `ui_nav_rail_item`, `ui_text_input`, `ui_switch`, `ui_external_link`, `ui_pixel_mark_lg`).
- Expose narrow semantic parameters: `UiButtonVariant` (`Primary` — at most one per view — `Secondary`, `Ghost`), `UiButtonSize` (`Sm`, `Md`), `UiControlState` (`disabled`, `selected`, `busy`, `expanded`), and `UiTextRole` (`Display`, `Title`, `Body`, `Meta`).
- Use `theme().foreground` as the `focus_visible` border on `Primary` buttons (so the ring never blends into terracotta fill) and `theme().ring` on `Secondary`/`Ghost` controls.

## Surface Opacity, Responsive Chrome & Copy

- **Strictly opaque viewport & overlays**: The redaction viewport (`viewport.rs`), popups, overflow menus, drop overlay banner, and export toasts always render opaque (`alpha == 1.0`, `.shadow_none()`, `1px` border) so wallpaper tint never distorts redaction preview.
- **Responsive desktop chrome**:
  - Empty State omits editing and zoom controls. Keep the active name and unexported dot in the title strip. Use focus and hover to recover full names and the labels of icon-only commands. Keep build and material diagnostics in Settings/About.
  - Start with a `48px` toolbar and a `32px` full-window status bar. Let both grow for enlarged text. Only subtract the expanded sidebar and its `4px` splitter from the editor, never from the status bar.
  - Use `ToolbarTier::{FullLabels, CompactLabels, IconsOnly, OverflowMenu}` based on the editor width, tool and text size. Keep real sliders and reset reachable in overflow, history inline and rotation image-only. Keep 导出 and its adjacent menu independently focusable. Restore focus when dismissing a popup or moving the size controls between tiers.
  - In the independently scrolling Folder Tree, align each `1px` guide with the parent chevron. Reserve a `3px` selection rail separate from the unexported dot. Keep the row name, count and remove action reachable even in a deeply nested tree.
  - If the Windows work area is smaller than the usual minimum, use the same constrained tree width for layout, the toolbar budget and the splitter drag origin. Preserve the chosen width when resizing. Wrap commands without separating the export pair, and keep title hints below all command rows. Scroll the Folder Tree header with its rows so it cannot consume the entire list.
  - Let the PDF badge wrap before it reaches zoom. If one readout and zoom cannot fit side by side, move zoom to its own right-aligned row. Bound and scroll tall readouts; focusing PageNav must reveal it.
  - The `232px` Settings rail collapses to `54px` at `<= 760px` or when scaled labels no longer fit either axis. Keep accessible names, keyboard and hover hints, and independent scrolling. Setting cards wrap trailing controls onto their own row when remaining label width `< 120px`.
- **Chinese UI & `tabular-nums`**: All visible labels, tooltips, accessibility labels, and errors are Simplified Chinese. Enable `tabular-nums` (`tnum`, also applied globally in `MosaicRootPlugin`) on dimensions, zoom percentages, folder counts, slider readouts, and confirmation counts.
