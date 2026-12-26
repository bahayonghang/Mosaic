---
version: alpha
name: 原生玻璃工作台 · Native Glass
description: "Cross-platform native desktop glass design language covering Windows 11 Mica/Mica Alt/Acrylic, Windows 10 layered fallback, macOS Liquid Glass/Vibrancy, opt-in HyperGlass, and Light/Dark/OLED Pure Black modes gated by six-group WCAG 2.2 AA contrast checks."
colors:
  window-bg: "#F3F3F3"
  content-bg: "rgba(255,255,255,0.50)"
  tile-bg: "rgba(255,255,255,0.65)"
  card-bg: "rgba(255,255,255,0.75)"
  bar-bg: "rgba(255,255,255,0.70)"
  hover: "rgba(0,0,0,0.04)"
  pressed: "rgba(0,0,0,0.08)"
  selection: "rgba(158,62,20,0.12)"
  border: "rgba(0,0,0,0.08)"
  divider: "rgba(0,0,0,0.06)"
  control-edge: "rgba(0,0,0,0.52)"
  ink: "#1A1A1A"
  muted: "#595959"
  accent: "#9E3E14"
  accent-text: "#8C3510"
  on-accent: "#FFFFFF"
  danger: "#B91C1C"
  window-bg-dark: "#202020"
  content-bg-dark: "rgba(255,255,255,0.04)"
  tile-bg-dark: "rgba(255,255,255,0.06)"
  card-bg-dark: "rgba(255,255,255,0.07)"
  bar-bg-dark: "rgba(38,38,38,0.70)"
  hover-dark: "rgba(255,255,255,0.08)"
  pressed-dark: "rgba(255,255,255,0.05)"
  selection-dark: "rgba(242,160,114,0.18)"
  border-dark: "rgba(255,255,255,0.09)"
  divider-dark: "rgba(255,255,255,0.07)"
  control-edge-dark: "rgba(255,255,255,0.55)"
  ink-dark: "#F3F3F3"
  muted-dark: "#B4B4B4"
  accent-dark: "#F2A072"
  accent-text-dark: "#F6B089"
  on-accent-dark: "#101418"
  danger-dark: "#FF99A4"
  window-bg-oled: "#000000"
  content-bg-oled: "#0B0B0B"
  tile-bg-oled: "#121212"
  card-bg-oled: "#161616"
  bar-bg-oled: "#0A0A0A"
  hover-oled: "#1E1E1E"
  pressed-oled: "#141414"
  selection-oled: "#35261E"
  border-oled: "#262626"
  divider-oled: "#1F1F1F"
  control-edge-oled: "#8A8A8A"
  ink-oled: "#F5F5F5"
  muted-oled: "#ADADAD"
  accent-oled: "#F2A072"
  accent-text-oled: "#F6B089"
  on-accent-oled: "#101418"
  danger-oled: "#FF99A4"
typography:
  display:
    fontFamily: '"Segoe UI Variable Display", "SF Pro Display", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif'
    fontSize: 24px
    fontWeight: 600
    lineHeight: 1.25
  title:
    fontFamily: '"Segoe UI Variable Text", "SF Pro Text", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif'
    fontSize: 17px
    fontWeight: 600
    lineHeight: 1.4
  body:
    fontFamily: '"Segoe UI Variable Text", "SF Pro Text", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif'
    fontSize: 15px
    fontWeight: 400
    lineHeight: 1.5
  meta:
    fontFamily: '"Segoe UI Variable Text", "SF Pro Text", "PingFang SC", "Microsoft YaHei UI", system-ui, sans-serif'
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.4
  code:
    fontFamily: '"Cascadia Mono", "SF Mono", Consolas, ui-monospace, monospace'
    fontSize: 14px
    fontWeight: 400
    lineHeight: 1.5
rounded:
  check: 4px
  control: 6px
  card: 8px
  pill: 999px
spacing:
  xs: 4px
  sm: 8px
  md: 12px
  lg: 16px
  xl: 24px
---
<!-- design-atlas: entry=style:native-glass; source=first-party; license=MIT -->
<!-- palette: terracotta; reason: explicit --palette terracotta -->
<!-- customized: Mosaic Windows GPUI Kit Host Shell + Embedded pure-Rust NSH Surface, readable UI scale, adaptive editing controls, unified Settings and PixelMark identity. -->

## Overview

原生玻璃工作台（`style:native-glass`）is a cross-platform native desktop design language built around OS-owned System Backdrops (Windows 11 Mica, Mica Alt, and Acrylic; Windows 10 layered fallback; macOS 26+ `NSGlassEffectView` and macOS 13–15 `NSVisualEffectView`), opt-in real-time frosted/refractive **HyperGlass**, and unconditional opaque overrides for High Contrast, Reduce Transparency, Linux, and OLED Pure Black (`theme = "black"`). Unlike Web **Synthesized Glass** (`style:airy-glass`), it paints no tinted gradient field or radial blobs; depth comes from neutral translucent surface washes, crisp 1 px hairlines, small desktop radii (`6 px` / `8 px`), and a `3 px` left-edge joined accent selection indicator.

## Colourway

The `native-glass` Colourway Dial fixes 17 canonical token roles across three appearance modes (Light, Dark, OLED Pure Black) and two surface states (translucent-reference composited over `#F3F3F3` / `#202020`, and opaque-fallback at `alpha == 1.0`). It ships six curated chromatic accent presets (`fluent-blue`, `terracotta`, `emerald`, `violet`, `rose`, `graphite`) plus `hue:<0-359>` accent derivation shaded separately for light and dark/OLED grounds.

<!-- palette:begin colourway -->
Colourway: `terracotta` (陶土暖橙 · Terracotta / Terracotta) — Light translucent-reference (composited over `#F3F3F3`).

- Available presets: `fluent-blue`, `terracotta`, `emerald`, `violet`, `rose`, `graphite`, or `hue:<0-359>`.

| Role | Value |
| --- | --- |
| `window-bg` | `#F3F3F3` |
| `content-bg` | `rgba(255,255,255,0.50)` |
| `tile-bg` | `rgba(255,255,255,0.65)` |
| `card-bg` | `rgba(255,255,255,0.75)` |
| `bar-bg` | `rgba(255,255,255,0.70)` |
| `hover` | `rgba(0,0,0,0.04)` |
| `pressed` | `rgba(0,0,0,0.08)` |
| `selection` | `rgba(158,62,20,0.12)` |
| `border` | `rgba(0,0,0,0.08)` |
| `divider` | `rgba(0,0,0,0.06)` |
| `control-edge` | `rgba(0,0,0,0.52)` |
| `ink` | `#1A1A1A` |
| `muted` | `#595959` |
| `accent` | `#9E3E14` |
| `accent-text` | `#8C3510` |
| `on-accent` | `#FFFFFF` |
| `danger` | `#B91C1C` |
<!-- palette:end colourway -->

<!-- palette:begin colourway-dark -->
Dark translucent-reference of `terracotta` (陶土暖橙 · Terracotta / Terracotta) (composited over `#202020`).

| Role | Value |
| --- | --- |
| `window-bg` | `#202020` |
| `content-bg` | `rgba(255,255,255,0.04)` |
| `tile-bg` | `rgba(255,255,255,0.06)` |
| `card-bg` | `rgba(255,255,255,0.07)` |
| `bar-bg` | `rgba(38,38,38,0.70)` |
| `hover` | `rgba(255,255,255,0.08)` |
| `pressed` | `rgba(255,255,255,0.05)` |
| `selection` | `rgba(242,160,114,0.18)` |
| `border` | `rgba(255,255,255,0.09)` |
| `divider` | `rgba(255,255,255,0.07)` |
| `control-edge` | `rgba(255,255,255,0.55)` |
| `ink` | `#F3F3F3` |
| `muted` | `#B4B4B4` |
| `accent` | `#F2A072` |
| `accent-text` | `#F6B089` |
| `on-accent` | `#101418` |
| `danger` | `#FF99A4` |
<!-- palette:end colourway-dark -->

<!-- palette:begin colourway-oled -->
OLED Pure Black (`#000000`, `alpha == 1.0`) of `terracotta` (陶土暖橙 · Terracotta / Terracotta).

| Role | Value |
| --- | --- |
| `window-bg` | `#000000` |
| `content-bg` | `#0B0B0B` |
| `tile-bg` | `#121212` |
| `card-bg` | `#161616` |
| `bar-bg` | `#0A0A0A` |
| `hover` | `#1E1E1E` |
| `pressed` | `#141414` |
| `selection` | `#35261E` |
| `border` | `#262626` |
| `divider` | `#1F1F1F` |
| `control-edge` | `#8A8A8A` |
| `ink` | `#F5F5F5` |
| `muted` | `#ADADAD` |
| `accent` | `#F2A072` |
| `accent-text` | `#F6B089` |
| `on-accent` | `#101418` |
| `danger` | `#FF99A4` |
<!-- palette:end colourway-oled -->

<!-- palette:begin colourway-opaque -->
Opaque fallback groups (`alpha == 1.0`) for `terracotta` (陶土暖橙 · Terracotta / Terracotta).

| Role | Light Opaque | Dark Opaque | OLED Pure Black |
| --- | --- | --- | --- |
| `window-bg` | `#F3F3F3` | `#202020` | `#000000` |
| `content-bg` | `#F9F9F9` | `#292929` | `#0B0B0B` |
| `tile-bg` | `#FBFBFB` | `#2D2D2D` | `#121212` |
| `card-bg` | `#FCFCFC` | `#303030` | `#161616` |
| `bar-bg` | `#FBFBFB` | `#242424` | `#0A0A0A` |
| `hover` | `#E9E9E9` | `#323232` | `#1E1E1E` |
| `pressed` | `#E0E0E0` | `#2B2B2B` | `#141414` |
| `selection` | `#EEE3DE` | `#4D3E36` | `#35261E` |
| `border` | `#E0E0E0` | `#343434` | `#262626` |
| `divider` | `#E4E4E4` | `#303030` | `#1F1F1F` |
| `control-edge` | `#757575` | `#9B9B9B` | `#8A8A8A` |
| `ink` | `#1A1A1A` | `#F3F3F3` | `#F5F5F5` |
| `muted` | `#595959` | `#B4B4B4` | `#ADADAD` |
| `accent` | `#9E3E14` | `#F2A072` | `#F2A072` |
| `accent-text` | `#8C3510` | `#F6B089` | `#F6B089` |
| `on-accent` | `#FFFFFF` | `#101418` | `#101418` |
| `danger` | `#B91C1C` | `#FF99A4` | `#FF99A4` |
<!-- palette:end colourway-opaque -->

Switch colourways with `apply style:native-glass --force --palette <preset|hue:N>` or export CSS custom properties with `palette style:native-glass --palette <preset|hue:N> --format css`. Do not edit dial values by hand.

## Colors

- **Surface stack (5 roles)**: `{colors.window-bg}` (opaque reference / inactive backing), `{colors.content-bg}` (main scrollable canvas), `{colors.tile-bg}` (home Quick Access tiles and navigation entries), `{colors.card-bg}` (64 px setting cards and expanders), and `{colors.bar-bg}` (title/tab/address/command bars with a readable **Surface Wash** floor).
- **Interactive state & lines (6 roles)**: `{colors.hover}`, `{colors.pressed}`, `{colors.selection}`, decorative `{colors.border}` and `{colors.divider}` (exempt from 3:1), and gated `{colors.control-edge}` (`>= 3.0:1` for enabled inputs, checkboxes, radios, and switch tracks).
- **Text & semantic roles (6 roles)**: `{colors.ink}`, `{colors.muted}`, `{colors.accent}` (primary fill & focus ring `>= 3.0:1`), `{colors.accent-text}` (`>= 4.5:1` across every interactive surface), `{colors.on-accent}` (`>= 4.5:1` on `{colors.accent}`), and `{colors.danger}` (`>= 4.5:1` across primary surfaces).
- **OLED Pure Black (`theme = "black"`) & opaque fallback**: All 17 tokens resolve to solid `#RRGGBB` values (`alpha == 1.0`) anchored on `#000000` (OLED) or pre-composited over `#F3F3F3` / `#202020` (Light / Dark opaque).

## Typography

GPUI Kit and Embedded NSH both apply the default roles below to rendered controls. Compact variants change padding, not glyph size. Use unitless leading and measure after applying the resolved font, tabular features and Windows text scale.

- Prefer host OS native variable sans stacks (`Segoe UI Variable`, `SF Pro`, system CJK fallbacks) with tabular numerals (`tnum`) enabled on counters, metrics, and slider readouts.
- On Windows stock DirectWrite, use `NORMAL` (400) and `SEMIBOLD` (600) only; avoid `500` on mixed Latin/CJK chains.

## Mosaic workbench redesign

**Implemented:** adaptive workbench, Windows PixelMark resources and one Settings page (外观 / 字体与大小 / 导出 / 关于). The local family picker and 14–20 logical px body size share a live preview. Reset restores the system stack and 15 px before system text enlargement. About distinguishes the requested family from the effective font and fallback.
The Settings session now protects the export suffix across navigation and prompts before returning or closing.

The 2026-12-26 design review set the following targets, including the typography tokens above. They are **not** a runtime verification record. The migration build uses 13 px body / 12 px metadata, a 40 px command bar, a 28 px status bar and separate Settings, About and appearance flyout surfaces. Prior Windows results below apply only to that build.

- **Readable controls**: use 15 logical px for body text and actual button labels, 14 for supporting text and numbers, 17 for groups and 24 for page headings. Apply one shared scale to Host Shell and Embedded NSH Surfaces, including inputs, dialogs, menus, notifications and the Empty State. Changing a container's size must not reduce its label. Measure with the same fonts, fallback order and tabular figures used to draw. Allow controls to grow and reflow before hiding secondary labels. Windows DPI and system text enlargement must not be applied twice. UI preferences never change document zoom, source coordinates, Mosaic Operations or exported pixels.
- **Editing**: the uncached `32 px` title strip keeps a continuous drag area and `46×32 px` native captions. Named icons with keyboard and hover hints replace **设置** and the sidebar label when the text would not fit. Preserve a visible Unexported State dot and reveal the full active name on focus outside the strip. Build and material details belong in Settings/About. Group tools, relevant sizes, history and image rotation separately. Mark selection with a `3 px` rail, distinct from the dot. Only **导出** gets primary fill; **另存为** and **全部导出** share its adjacent keyboard menu. Keep dimensions and PDF navigation with current-page redaction on the left, zoom and fit on the right. Give progress its own line when needed and keep errors readable.
- **One Settings page**: **设置** or `Ctrl+,` opens **外观** in the same window, replacing the long flyout and separate About destination. Keep the title bar; remove the editor's commands and status bar from view and focus order. The four destinations are **外观**, **字体与大小**, **导出**, **关于**. Only the font picker needs search. Close nested controls one level at a time with `Escape`; returning restores focus to the launcher and preserves document, page, zoom, pan, history and edits. No background editing or dropped files.
- **外观**: show System, Light, Dark and OLED previews, supported materials only (Mica, Mica Alt, Acrylic, Solid where available), Reduce Transparency, effective material and any override reason. Preserve the requested material across forced opaque states. **字体与大小**: searchable installed families, system default with CJK fallback, 14–20 logical px in steps of 1, mixed-script preview and reset. No separate application zoom. Apply both categories immediately, persist locally, and expose write failures with retry.
- **导出**: keep the existing suffix validation, filename preview, default and explicit save. Preserve drafts across category, theme and focus changes. Before leaving with a changed draft offer save, discard or continue editing. Never confuse a draft with an applied suffix or bypass the document close guard. **关于**: version, supported formats, non-overwriting guarantee, repository link, system build and actual font diagnostics.
- **Windows identity**: carry the in-app 4×4 PixelMark into the executable, window, NSIS installer and MSI product/shortcut icons. Keep the four terracotta centre cells separated by transparent gutters and the outer tiles visible against light and dark taskbars at 16, 20, 24, 32, 40, 48, 64 and 256 px. Check taskbar, Alt+Tab, grouping, caption actions and Snap Layouts at 125% and 150% per launch source (debug, release, each installed executable, shortcut and fresh pin). Resource checks are not native evidence; record unobserved cases as `unverified`.
- **Windows verification for [#10](https://github.com/bahayonghang/Mosaic/issues/10)**: automated checks must pass. If an interactive desktop, a required DPI or an authorized test installation is unavailable, implementation may be delivered with each missing native check and reason marked `unverified`. A failed native check is not an unavailable check. Keep captures private; never infer native success from headless results.

## Layout

- Pair transparent chrome bars (`40 px` / compact `32 px` title/tab strip, `48 px` / compact `40 px` address row, `44 px` / compact `38 px` command bar) with a `232 px` two-pane Settings navigation rail collapsing to an icon strip on narrow widths and a `980 px` max-width scrolling detail column.
- Full cross-stack shell, setting card wrapping, whole-row expander, live search highlight, Appearance controls, and Home Quick Setup / Quick Access specifications live in `references/desktop-shell-settings.md`.

## Elevation & Depth

- Use neutral surface washes and 1 px hairlines rather than outer drop shadows on translucent cards, menus, or tooltips.
- Full cross-platform capability stratification (Windows 11, Windows 10 layered fallback, macOS 26+, macOS 13–15, Linux, accessibility/OLED overrides) and opt-in **HyperGlass** (**Optical Lens** & **Liquid Control**) architecture live in `references/desktop-materials.md`.

## Accessibility

Every preset and derived `hue:<0-359>` colourway must pass unrounded WCAG 2.2 AA contrast gates across all six groups (`{light, dark, oled} x {translucent-reference, opaque-fallback}`), plus `alpha == 1.0` enforcement on OLED and opaque fallback groups.

<!-- palette:begin contrast -->
Light translucent-reference contrast (composited over `#F3F3F3`):

| ID | 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- | --- |
| `ink-window-bg` | `#1A1A1A` | `#F3F3F3` | 15.68 | 4.5 | 正文/标题,窗口参考底 |
| `ink-content-bg` | `#1A1A1A` | `#F9F9F9` | 16.53 | 4.5 | 正文/标题,内容画布 |
| `ink-tile-bg` | `#1A1A1A` | `#FBFBFB` | 16.82 | 4.5 | 正文/标题,瓷砖/入口面 |
| `ink-card-bg` | `#1A1A1A` | `#FCFCFC` | 16.96 | 4.5 | 正文/标题,设置卡片面 |
| `ink-bar-bg` | `#1A1A1A` | `#FBFBFB` | 16.82 | 4.5 | 正文/标题,顶栏/命令栏 |
| `ink-hover` | `#1A1A1A` | `#E9E9E9` | 14.34 | 4.5 | 正文/标题,悬停态 |
| `ink-pressed` | `#1A1A1A` | `#E0E0E0` | 13.18 | 4.5 | 正文/标题,按压态 |
| `ink-selection` | `#1A1A1A` | `#EEE3DE` | 13.82 | 4.5 | 正文/标题,选中态 |
| `muted-window-bg` | `#595959` | `#F3F3F3` | 6.31 | 4.5 | 次要文字,窗口参考底 |
| `muted-content-bg` | `#595959` | `#F9F9F9` | 6.65 | 4.5 | 次要文字,内容画布 |
| `muted-tile-bg` | `#595959` | `#FBFBFB` | 6.77 | 4.5 | 次要文字,瓷砖/入口面 |
| `muted-card-bg` | `#595959` | `#FCFCFC` | 6.83 | 4.5 | 次要文字,设置卡片面 |
| `muted-bar-bg` | `#595959` | `#FBFBFB` | 6.77 | 4.5 | 次要文字,顶栏/命令栏 |
| `muted-hover` | `#595959` | `#E9E9E9` | 5.77 | 4.5 | 次要文字,悬停态 |
| `muted-pressed` | `#595959` | `#E0E0E0` | 5.31 | 4.5 | 次要文字,按压态 |
| `muted-selection` | `#595959` | `#EEE3DE` | 5.56 | 4.5 | 次要文字,选中态 |
| `accent-text-window-bg` | `#8C3510` | `#F3F3F3` | 7.19 | 4.5 | 强调链接/文字,窗口参考底 |
| `accent-text-content-bg` | `#8C3510` | `#F9F9F9` | 7.58 | 4.5 | 强调链接/文字,内容画布 |
| `accent-text-tile-bg` | `#8C3510` | `#FBFBFB` | 7.71 | 4.5 | 强调链接/文字,瓷砖/入口面 |
| `accent-text-card-bg` | `#8C3510` | `#FCFCFC` | 7.78 | 4.5 | 强调链接/文字,设置卡片面 |
| `accent-text-bar-bg` | `#8C3510` | `#FBFBFB` | 7.71 | 4.5 | 强调链接/文字,顶栏/命令栏 |
| `accent-text-hover` | `#8C3510` | `#E9E9E9` | 6.57 | 4.5 | 强调链接/文字,悬停态 |
| `accent-text-pressed` | `#8C3510` | `#E0E0E0` | 6.04 | 4.5 | 强调链接/文字,按压态 |
| `accent-text-selection` | `#8C3510` | `#EEE3DE` | 6.34 | 4.5 | 强调链接/文字,选中态 |
| `on-accent-accent` | `#FFFFFF` | `#9E3E14` | 6.66 | 4.5 | 主按钮/强调块前景字 |
| `danger-window-bg` | `#B91C1C` | `#F3F3F3` | 5.83 | 4.5 | 危险/报错文字,窗口参考底 |
| `danger-content-bg` | `#B91C1C` | `#F9F9F9` | 6.15 | 4.5 | 危险/报错文字,内容画布 |
| `danger-tile-bg` | `#B91C1C` | `#FBFBFB` | 6.25 | 4.5 | 危险/报错文字,瓷砖/入口面 |
| `danger-card-bg` | `#B91C1C` | `#FCFCFC` | 6.31 | 4.5 | 危险/报错文字,设置卡片面 |
| `danger-bar-bg` | `#B91C1C` | `#FBFBFB` | 6.25 | 4.5 | 危险/报错文字,顶栏/命令栏 |
| `control-edge-window-bg` | `#757575` | `#F3F3F3` | 4.15 | 3 | 控件边界,窗口参考底 |
| `control-edge-content-bg` | `#787878` | `#F9F9F9` | 4.19 | 3 | 控件边界,内容画布 |
| `control-edge-tile-bg` | `#787878` | `#FBFBFB` | 4.27 | 3 | 控件边界,瓷砖/入口面 |
| `control-edge-card-bg` | `#797979` | `#FCFCFC` | 4.24 | 3 | 控件边界,设置卡片面 |
| `control-edge-bar-bg` | `#787878` | `#FBFBFB` | 4.27 | 3 | 控件边界,顶栏/命令栏 |
| `control-edge-hover` | `#707070` | `#E9E9E9` | 4.08 | 3 | 控件边界,悬停态 |
| `control-edge-pressed` | `#6C6C6C` | `#E0E0E0` | 3.98 | 3 | 控件边界,按压态 |
| `accent-focus-window-bg` | `#9E3E14` | `#F3F3F3` | 6.00 | 3 | 焦点环/选中指示,窗口参考底 |
| `accent-focus-content-bg` | `#9E3E14` | `#F9F9F9` | 6.33 | 3 | 焦点环/选中指示,内容画布 |
| `accent-focus-tile-bg` | `#9E3E14` | `#FBFBFB` | 6.44 | 3 | 焦点环/选中指示,瓷砖/入口面 |
| `accent-focus-card-bg` | `#9E3E14` | `#FCFCFC` | 6.49 | 3 | 焦点环/选中指示,设置卡片面 |
| `accent-focus-bar-bg` | `#9E3E14` | `#FBFBFB` | 6.44 | 3 | 焦点环/选中指示,顶栏/命令栏 |
| `border-window-bg` | `#E0E0E0` | `#F3F3F3` | 1.19 | 只报告 | 装饰边框,只报告,窗口参考底 |
| `border-card-bg` | `#E8E8E8` | `#FCFCFC` | 1.19 | 只报告 | 装饰边框,只报告,设置卡片面 |
| `divider-window-bg` | `#E4E4E4` | `#F3F3F3` | 1.15 | 只报告 | 装饰分割线,只报告,窗口参考底 |
| `divider-card-bg` | `#EDEDED` | `#FCFCFC` | 1.14 | 只报告 | 装饰分割线,只报告,设置卡片面 |
<!-- palette:end contrast -->

<!-- palette:begin contrast-dark -->
Dark translucent-reference contrast (composited over `#202020`):

| ID | 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- | --- |
| `ink-window-bg` | `#F3F3F3` | `#202020` | 14.68 | 4.5 | 正文/标题,窗口参考底 |
| `ink-content-bg` | `#F3F3F3` | `#292929` | 13.11 | 4.5 | 正文/标题,内容画布 |
| `ink-tile-bg` | `#F3F3F3` | `#2D2D2D` | 12.41 | 4.5 | 正文/标题,瓷砖/入口面 |
| `ink-card-bg` | `#F3F3F3` | `#303030` | 11.89 | 4.5 | 正文/标题,设置卡片面 |
| `ink-bar-bg` | `#F3F3F3` | `#242424` | 13.99 | 4.5 | 正文/标题,顶栏/命令栏 |
| `ink-hover` | `#F3F3F3` | `#323232` | 11.55 | 4.5 | 正文/标题,悬停态 |
| `ink-pressed` | `#F3F3F3` | `#2B2B2B` | 12.76 | 4.5 | 正文/标题,按压态 |
| `ink-selection` | `#F3F3F3` | `#4D3E36` | 9.20 | 4.5 | 正文/标题,选中态 |
| `muted-window-bg` | `#B4B4B4` | `#202020` | 7.86 | 4.5 | 次要文字,窗口参考底 |
| `muted-content-bg` | `#B4B4B4` | `#292929` | 7.02 | 4.5 | 次要文字,内容画布 |
| `muted-tile-bg` | `#B4B4B4` | `#2D2D2D` | 6.64 | 4.5 | 次要文字,瓷砖/入口面 |
| `muted-card-bg` | `#B4B4B4` | `#303030` | 6.37 | 4.5 | 次要文字,设置卡片面 |
| `muted-bar-bg` | `#B4B4B4` | `#242424` | 7.49 | 4.5 | 次要文字,顶栏/命令栏 |
| `muted-hover` | `#B4B4B4` | `#323232` | 6.18 | 4.5 | 次要文字,悬停态 |
| `muted-pressed` | `#B4B4B4` | `#2B2B2B` | 6.83 | 4.5 | 次要文字,按压态 |
| `muted-selection` | `#B4B4B4` | `#4D3E36` | 4.92 | 4.5 | 次要文字,选中态 |
| `accent-text-window-bg` | `#F6B089` | `#202020` | 8.91 | 4.5 | 强调链接/文字,窗口参考底 |
| `accent-text-content-bg` | `#F6B089` | `#292929` | 7.96 | 4.5 | 强调链接/文字,内容画布 |
| `accent-text-tile-bg` | `#F6B089` | `#2D2D2D` | 7.54 | 4.5 | 强调链接/文字,瓷砖/入口面 |
| `accent-text-card-bg` | `#F6B089` | `#303030` | 7.22 | 4.5 | 强调链接/文字,设置卡片面 |
| `accent-text-bar-bg` | `#F6B089` | `#242424` | 8.49 | 4.5 | 强调链接/文字,顶栏/命令栏 |
| `accent-text-hover` | `#F6B089` | `#323232` | 7.01 | 4.5 | 强调链接/文字,悬停态 |
| `accent-text-pressed` | `#F6B089` | `#2B2B2B` | 7.75 | 4.5 | 强调链接/文字,按压态 |
| `accent-text-selection` | `#F6B089` | `#4D3E36` | 5.58 | 4.5 | 强调链接/文字,选中态 |
| `on-accent-accent` | `#101418` | `#F2A072` | 8.85 | 4.5 | 主按钮/强调块前景字 |
| `danger-window-bg` | `#FF99A4` | `#202020` | 8.03 | 4.5 | 危险/报错文字,窗口参考底 |
| `danger-content-bg` | `#FF99A4` | `#292929` | 7.17 | 4.5 | 危险/报错文字,内容画布 |
| `danger-tile-bg` | `#FF99A4` | `#2D2D2D` | 6.78 | 4.5 | 危险/报错文字,瓷砖/入口面 |
| `danger-card-bg` | `#FF99A4` | `#303030` | 6.50 | 4.5 | 危险/报错文字,设置卡片面 |
| `danger-bar-bg` | `#FF99A4` | `#242424` | 7.65 | 4.5 | 危险/报错文字,顶栏/命令栏 |
| `control-edge-window-bg` | `#9B9B9B` | `#202020` | 5.86 | 3 | 控件边界,窗口参考底 |
| `control-edge-content-bg` | `#9F9F9F` | `#292929` | 5.50 | 3 | 控件边界,内容画布 |
| `control-edge-tile-bg` | `#A1A1A1` | `#2D2D2D` | 5.33 | 3 | 控件边界,瓷砖/入口面 |
| `control-edge-card-bg` | `#A2A2A2` | `#303030` | 5.17 | 3 | 控件边界,设置卡片面 |
| `control-edge-bar-bg` | `#9C9C9C` | `#242424` | 5.65 | 3 | 控件边界,顶栏/命令栏 |
| `control-edge-hover` | `#A3A3A3` | `#323232` | 5.08 | 3 | 控件边界,悬停态 |
| `control-edge-pressed` | `#A0A0A0` | `#2B2B2B` | 5.41 | 3 | 控件边界,按压态 |
| `accent-focus-window-bg` | `#F2A072` | `#202020` | 7.79 | 3 | 焦点环/选中指示,窗口参考底 |
| `accent-focus-content-bg` | `#F2A072` | `#292929` | 6.96 | 3 | 焦点环/选中指示,内容画布 |
| `accent-focus-tile-bg` | `#F2A072` | `#2D2D2D` | 6.59 | 3 | 焦点环/选中指示,瓷砖/入口面 |
| `accent-focus-card-bg` | `#F2A072` | `#303030` | 6.31 | 3 | 焦点环/选中指示,设置卡片面 |
| `accent-focus-bar-bg` | `#F2A072` | `#242424` | 7.43 | 3 | 焦点环/选中指示,顶栏/命令栏 |
| `border-window-bg` | `#343434` | `#202020` | 1.31 | 只报告 | 装饰边框,只报告,窗口参考底 |
| `border-card-bg` | `#434343` | `#303030` | 1.33 | 只报告 | 装饰边框,只报告,设置卡片面 |
| `divider-window-bg` | `#303030` | `#202020` | 1.23 | 只报告 | 装饰分割线,只报告,窗口参考底 |
| `divider-card-bg` | `#3E3E3E` | `#303030` | 1.23 | 只报告 | 装饰分割线,只报告,设置卡片面 |
<!-- palette:end contrast-dark -->

<!-- palette:begin contrast-oled -->
OLED Pure Black (`#000000`, `alpha == 1.0`) contrast:

| ID | 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- | --- |
| `ink-window-bg` | `#F5F5F5` | `#000000` | 19.26 | 4.5 | 正文/标题,窗口参考底 |
| `ink-content-bg` | `#F5F5F5` | `#0B0B0B` | 18.05 | 4.5 | 正文/标题,内容画布 |
| `ink-tile-bg` | `#F5F5F5` | `#121212` | 17.18 | 4.5 | 正文/标题,瓷砖/入口面 |
| `ink-card-bg` | `#F5F5F5` | `#161616` | 16.60 | 4.5 | 正文/标题,设置卡片面 |
| `ink-bar-bg` | `#F5F5F5` | `#0A0A0A` | 18.16 | 4.5 | 正文/标题,顶栏/命令栏 |
| `ink-hover` | `#F5F5F5` | `#1E1E1E` | 15.29 | 4.5 | 正文/标题,悬停态 |
| `ink-pressed` | `#F5F5F5` | `#141414` | 16.90 | 4.5 | 正文/标题,按压态 |
| `ink-selection` | `#F5F5F5` | `#35261E` | 13.31 | 4.5 | 正文/标题,选中态 |
| `muted-window-bg` | `#ADADAD` | `#000000` | 9.36 | 4.5 | 次要文字,窗口参考底 |
| `muted-content-bg` | `#ADADAD` | `#0B0B0B` | 8.77 | 4.5 | 次要文字,内容画布 |
| `muted-tile-bg` | `#ADADAD` | `#121212` | 8.35 | 4.5 | 次要文字,瓷砖/入口面 |
| `muted-card-bg` | `#ADADAD` | `#161616` | 8.06 | 4.5 | 次要文字,设置卡片面 |
| `muted-bar-bg` | `#ADADAD` | `#0A0A0A` | 8.82 | 4.5 | 次要文字,顶栏/命令栏 |
| `muted-hover` | `#ADADAD` | `#1E1E1E` | 7.43 | 4.5 | 次要文字,悬停态 |
| `muted-pressed` | `#ADADAD` | `#141414` | 8.21 | 4.5 | 次要文字,按压态 |
| `muted-selection` | `#ADADAD` | `#35261E` | 6.47 | 4.5 | 次要文字,选中态 |
| `accent-text-window-bg` | `#F6B089` | `#000000` | 11.49 | 4.5 | 强调链接/文字,窗口参考底 |
| `accent-text-content-bg` | `#F6B089` | `#0B0B0B` | 10.77 | 4.5 | 强调链接/文字,内容画布 |
| `accent-text-tile-bg` | `#F6B089` | `#121212` | 10.25 | 4.5 | 强调链接/文字,瓷砖/入口面 |
| `accent-text-card-bg` | `#F6B089` | `#161616` | 9.90 | 4.5 | 强调链接/文字,设置卡片面 |
| `accent-text-bar-bg` | `#F6B089` | `#0A0A0A` | 10.83 | 4.5 | 强调链接/文字,顶栏/命令栏 |
| `accent-text-hover` | `#F6B089` | `#1E1E1E` | 9.12 | 4.5 | 强调链接/文字,悬停态 |
| `accent-text-pressed` | `#F6B089` | `#141414` | 10.08 | 4.5 | 强调链接/文字,按压态 |
| `accent-text-selection` | `#F6B089` | `#35261E` | 7.94 | 4.5 | 强调链接/文字,选中态 |
| `on-accent-accent` | `#101418` | `#F2A072` | 8.85 | 4.5 | 主按钮/强调块前景字 |
| `danger-window-bg` | `#FF99A4` | `#000000` | 10.34 | 4.5 | 危险/报错文字,窗口参考底 |
| `danger-content-bg` | `#FF99A4` | `#0B0B0B` | 9.70 | 4.5 | 危险/报错文字,内容画布 |
| `danger-tile-bg` | `#FF99A4` | `#121212` | 9.23 | 4.5 | 危险/报错文字,瓷砖/入口面 |
| `danger-card-bg` | `#FF99A4` | `#161616` | 8.91 | 4.5 | 危险/报错文字,设置卡片面 |
| `danger-bar-bg` | `#FF99A4` | `#0A0A0A` | 9.75 | 4.5 | 危险/报错文字,顶栏/命令栏 |
| `control-edge-window-bg` | `#8A8A8A` | `#000000` | 6.08 | 3 | 控件边界,窗口参考底 |
| `control-edge-content-bg` | `#8A8A8A` | `#0B0B0B` | 5.70 | 3 | 控件边界,内容画布 |
| `control-edge-tile-bg` | `#8A8A8A` | `#121212` | 5.43 | 3 | 控件边界,瓷砖/入口面 |
| `control-edge-card-bg` | `#8A8A8A` | `#161616` | 5.24 | 3 | 控件边界,设置卡片面 |
| `control-edge-bar-bg` | `#8A8A8A` | `#0A0A0A` | 5.73 | 3 | 控件边界,顶栏/命令栏 |
| `control-edge-hover` | `#8A8A8A` | `#1E1E1E` | 4.83 | 3 | 控件边界,悬停态 |
| `control-edge-pressed` | `#8A8A8A` | `#141414` | 5.34 | 3 | 控件边界,按压态 |
| `accent-focus-window-bg` | `#F2A072` | `#000000` | 10.05 | 3 | 焦点环/选中指示,窗口参考底 |
| `accent-focus-content-bg` | `#F2A072` | `#0B0B0B` | 9.42 | 3 | 焦点环/选中指示,内容画布 |
| `accent-focus-tile-bg` | `#F2A072` | `#121212` | 8.96 | 3 | 焦点环/选中指示,瓷砖/入口面 |
| `accent-focus-card-bg` | `#F2A072` | `#161616` | 8.66 | 3 | 焦点环/选中指示,设置卡片面 |
| `accent-focus-bar-bg` | `#F2A072` | `#0A0A0A` | 9.47 | 3 | 焦点环/选中指示,顶栏/命令栏 |
| `border-window-bg` | `#262626` | `#000000` | 1.39 | 只报告 | 装饰边框,只报告,窗口参考底 |
| `border-card-bg` | `#262626` | `#161616` | 1.20 | 只报告 | 装饰边框,只报告,设置卡片面 |
| `divider-window-bg` | `#1F1F1F` | `#000000` | 1.27 | 只报告 | 装饰分割线,只报告,窗口参考底 |
| `divider-card-bg` | `#1F1F1F` | `#161616` | 1.10 | 只报告 | 装饰分割线,只报告,设置卡片面 |
<!-- palette:end contrast-oled -->

<!-- palette:begin contrast-opaque -->
Opaque fallback — Light (`alpha == 1.0`):

| ID | 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- | --- |
| `ink-window-bg` | `#1A1A1A` | `#F3F3F3` | 15.68 | 4.5 | 正文/标题,窗口参考底 |
| `ink-content-bg` | `#1A1A1A` | `#F9F9F9` | 16.53 | 4.5 | 正文/标题,内容画布 |
| `ink-tile-bg` | `#1A1A1A` | `#FBFBFB` | 16.82 | 4.5 | 正文/标题,瓷砖/入口面 |
| `ink-card-bg` | `#1A1A1A` | `#FCFCFC` | 16.96 | 4.5 | 正文/标题,设置卡片面 |
| `ink-bar-bg` | `#1A1A1A` | `#FBFBFB` | 16.82 | 4.5 | 正文/标题,顶栏/命令栏 |
| `ink-hover` | `#1A1A1A` | `#E9E9E9` | 14.34 | 4.5 | 正文/标题,悬停态 |
| `ink-pressed` | `#1A1A1A` | `#E0E0E0` | 13.18 | 4.5 | 正文/标题,按压态 |
| `ink-selection` | `#1A1A1A` | `#EEE3DE` | 13.82 | 4.5 | 正文/标题,选中态 |
| `muted-window-bg` | `#595959` | `#F3F3F3` | 6.31 | 4.5 | 次要文字,窗口参考底 |
| `muted-content-bg` | `#595959` | `#F9F9F9` | 6.65 | 4.5 | 次要文字,内容画布 |
| `muted-tile-bg` | `#595959` | `#FBFBFB` | 6.77 | 4.5 | 次要文字,瓷砖/入口面 |
| `muted-card-bg` | `#595959` | `#FCFCFC` | 6.83 | 4.5 | 次要文字,设置卡片面 |
| `muted-bar-bg` | `#595959` | `#FBFBFB` | 6.77 | 4.5 | 次要文字,顶栏/命令栏 |
| `muted-hover` | `#595959` | `#E9E9E9` | 5.77 | 4.5 | 次要文字,悬停态 |
| `muted-pressed` | `#595959` | `#E0E0E0` | 5.31 | 4.5 | 次要文字,按压态 |
| `muted-selection` | `#595959` | `#EEE3DE` | 5.56 | 4.5 | 次要文字,选中态 |
| `accent-text-window-bg` | `#8C3510` | `#F3F3F3` | 7.19 | 4.5 | 强调链接/文字,窗口参考底 |
| `accent-text-content-bg` | `#8C3510` | `#F9F9F9` | 7.58 | 4.5 | 强调链接/文字,内容画布 |
| `accent-text-tile-bg` | `#8C3510` | `#FBFBFB` | 7.71 | 4.5 | 强调链接/文字,瓷砖/入口面 |
| `accent-text-card-bg` | `#8C3510` | `#FCFCFC` | 7.78 | 4.5 | 强调链接/文字,设置卡片面 |
| `accent-text-bar-bg` | `#8C3510` | `#FBFBFB` | 7.71 | 4.5 | 强调链接/文字,顶栏/命令栏 |
| `accent-text-hover` | `#8C3510` | `#E9E9E9` | 6.57 | 4.5 | 强调链接/文字,悬停态 |
| `accent-text-pressed` | `#8C3510` | `#E0E0E0` | 6.04 | 4.5 | 强调链接/文字,按压态 |
| `accent-text-selection` | `#8C3510` | `#EEE3DE` | 6.34 | 4.5 | 强调链接/文字,选中态 |
| `on-accent-accent` | `#FFFFFF` | `#9E3E14` | 6.66 | 4.5 | 主按钮/强调块前景字 |
| `danger-window-bg` | `#B91C1C` | `#F3F3F3` | 5.83 | 4.5 | 危险/报错文字,窗口参考底 |
| `danger-content-bg` | `#B91C1C` | `#F9F9F9` | 6.15 | 4.5 | 危险/报错文字,内容画布 |
| `danger-tile-bg` | `#B91C1C` | `#FBFBFB` | 6.25 | 4.5 | 危险/报错文字,瓷砖/入口面 |
| `danger-card-bg` | `#B91C1C` | `#FCFCFC` | 6.31 | 4.5 | 危险/报错文字,设置卡片面 |
| `danger-bar-bg` | `#B91C1C` | `#FBFBFB` | 6.25 | 4.5 | 危险/报错文字,顶栏/命令栏 |
| `control-edge-window-bg` | `#757575` | `#F3F3F3` | 4.15 | 3 | 控件边界,窗口参考底 |
| `control-edge-content-bg` | `#757575` | `#F9F9F9` | 4.38 | 3 | 控件边界,内容画布 |
| `control-edge-tile-bg` | `#757575` | `#FBFBFB` | 4.45 | 3 | 控件边界,瓷砖/入口面 |
| `control-edge-card-bg` | `#757575` | `#FCFCFC` | 4.49 | 3 | 控件边界,设置卡片面 |
| `control-edge-bar-bg` | `#757575` | `#FBFBFB` | 4.45 | 3 | 控件边界,顶栏/命令栏 |
| `control-edge-hover` | `#757575` | `#E9E9E9` | 3.80 | 3 | 控件边界,悬停态 |
| `control-edge-pressed` | `#757575` | `#E0E0E0` | 3.49 | 3 | 控件边界,按压态 |
| `accent-focus-window-bg` | `#9E3E14` | `#F3F3F3` | 6.00 | 3 | 焦点环/选中指示,窗口参考底 |
| `accent-focus-content-bg` | `#9E3E14` | `#F9F9F9` | 6.33 | 3 | 焦点环/选中指示,内容画布 |
| `accent-focus-tile-bg` | `#9E3E14` | `#FBFBFB` | 6.44 | 3 | 焦点环/选中指示,瓷砖/入口面 |
| `accent-focus-card-bg` | `#9E3E14` | `#FCFCFC` | 6.49 | 3 | 焦点环/选中指示,设置卡片面 |
| `accent-focus-bar-bg` | `#9E3E14` | `#FBFBFB` | 6.44 | 3 | 焦点环/选中指示,顶栏/命令栏 |
| `border-window-bg` | `#E0E0E0` | `#F3F3F3` | 1.19 | 只报告 | 装饰边框,只报告,窗口参考底 |
| `border-card-bg` | `#E0E0E0` | `#FCFCFC` | 1.29 | 只报告 | 装饰边框,只报告,设置卡片面 |
| `divider-window-bg` | `#E4E4E4` | `#F3F3F3` | 1.15 | 只报告 | 装饰分割线,只报告,窗口参考底 |
| `divider-card-bg` | `#E4E4E4` | `#FCFCFC` | 1.24 | 只报告 | 装饰分割线,只报告,设置卡片面 |

Opaque fallback — Dark (`alpha == 1.0`):

| ID | 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- | --- |
| `ink-window-bg` | `#F3F3F3` | `#202020` | 14.68 | 4.5 | 正文/标题,窗口参考底 |
| `ink-content-bg` | `#F3F3F3` | `#292929` | 13.11 | 4.5 | 正文/标题,内容画布 |
| `ink-tile-bg` | `#F3F3F3` | `#2D2D2D` | 12.41 | 4.5 | 正文/标题,瓷砖/入口面 |
| `ink-card-bg` | `#F3F3F3` | `#303030` | 11.89 | 4.5 | 正文/标题,设置卡片面 |
| `ink-bar-bg` | `#F3F3F3` | `#242424` | 13.99 | 4.5 | 正文/标题,顶栏/命令栏 |
| `ink-hover` | `#F3F3F3` | `#323232` | 11.55 | 4.5 | 正文/标题,悬停态 |
| `ink-pressed` | `#F3F3F3` | `#2B2B2B` | 12.76 | 4.5 | 正文/标题,按压态 |
| `ink-selection` | `#F3F3F3` | `#4D3E36` | 9.20 | 4.5 | 正文/标题,选中态 |
| `muted-window-bg` | `#B4B4B4` | `#202020` | 7.86 | 4.5 | 次要文字,窗口参考底 |
| `muted-content-bg` | `#B4B4B4` | `#292929` | 7.02 | 4.5 | 次要文字,内容画布 |
| `muted-tile-bg` | `#B4B4B4` | `#2D2D2D` | 6.64 | 4.5 | 次要文字,瓷砖/入口面 |
| `muted-card-bg` | `#B4B4B4` | `#303030` | 6.37 | 4.5 | 次要文字,设置卡片面 |
| `muted-bar-bg` | `#B4B4B4` | `#242424` | 7.49 | 4.5 | 次要文字,顶栏/命令栏 |
| `muted-hover` | `#B4B4B4` | `#323232` | 6.18 | 4.5 | 次要文字,悬停态 |
| `muted-pressed` | `#B4B4B4` | `#2B2B2B` | 6.83 | 4.5 | 次要文字,按压态 |
| `muted-selection` | `#B4B4B4` | `#4D3E36` | 4.92 | 4.5 | 次要文字,选中态 |
| `accent-text-window-bg` | `#F6B089` | `#202020` | 8.91 | 4.5 | 强调链接/文字,窗口参考底 |
| `accent-text-content-bg` | `#F6B089` | `#292929` | 7.96 | 4.5 | 强调链接/文字,内容画布 |
| `accent-text-tile-bg` | `#F6B089` | `#2D2D2D` | 7.54 | 4.5 | 强调链接/文字,瓷砖/入口面 |
| `accent-text-card-bg` | `#F6B089` | `#303030` | 7.22 | 4.5 | 强调链接/文字,设置卡片面 |
| `accent-text-bar-bg` | `#F6B089` | `#242424` | 8.49 | 4.5 | 强调链接/文字,顶栏/命令栏 |
| `accent-text-hover` | `#F6B089` | `#323232` | 7.01 | 4.5 | 强调链接/文字,悬停态 |
| `accent-text-pressed` | `#F6B089` | `#2B2B2B` | 7.75 | 4.5 | 强调链接/文字,按压态 |
| `accent-text-selection` | `#F6B089` | `#4D3E36` | 5.58 | 4.5 | 强调链接/文字,选中态 |
| `on-accent-accent` | `#101418` | `#F2A072` | 8.85 | 4.5 | 主按钮/强调块前景字 |
| `danger-window-bg` | `#FF99A4` | `#202020` | 8.03 | 4.5 | 危险/报错文字,窗口参考底 |
| `danger-content-bg` | `#FF99A4` | `#292929` | 7.17 | 4.5 | 危险/报错文字,内容画布 |
| `danger-tile-bg` | `#FF99A4` | `#2D2D2D` | 6.78 | 4.5 | 危险/报错文字,瓷砖/入口面 |
| `danger-card-bg` | `#FF99A4` | `#303030` | 6.50 | 4.5 | 危险/报错文字,设置卡片面 |
| `danger-bar-bg` | `#FF99A4` | `#242424` | 7.65 | 4.5 | 危险/报错文字,顶栏/命令栏 |
| `control-edge-window-bg` | `#9B9B9B` | `#202020` | 5.86 | 3 | 控件边界,窗口参考底 |
| `control-edge-content-bg` | `#9B9B9B` | `#292929` | 5.23 | 3 | 控件边界,内容画布 |
| `control-edge-tile-bg` | `#9B9B9B` | `#2D2D2D` | 4.96 | 3 | 控件边界,瓷砖/入口面 |
| `control-edge-card-bg` | `#9B9B9B` | `#303030` | 4.75 | 3 | 控件边界,设置卡片面 |
| `control-edge-bar-bg` | `#9B9B9B` | `#242424` | 5.58 | 3 | 控件边界,顶栏/命令栏 |
| `control-edge-hover` | `#9B9B9B` | `#323232` | 4.61 | 3 | 控件边界,悬停态 |
| `control-edge-pressed` | `#9B9B9B` | `#2B2B2B` | 5.09 | 3 | 控件边界,按压态 |
| `accent-focus-window-bg` | `#F2A072` | `#202020` | 7.79 | 3 | 焦点环/选中指示,窗口参考底 |
| `accent-focus-content-bg` | `#F2A072` | `#292929` | 6.96 | 3 | 焦点环/选中指示,内容画布 |
| `accent-focus-tile-bg` | `#F2A072` | `#2D2D2D` | 6.59 | 3 | 焦点环/选中指示,瓷砖/入口面 |
| `accent-focus-card-bg` | `#F2A072` | `#303030` | 6.31 | 3 | 焦点环/选中指示,设置卡片面 |
| `accent-focus-bar-bg` | `#F2A072` | `#242424` | 7.43 | 3 | 焦点环/选中指示,顶栏/命令栏 |
| `border-window-bg` | `#343434` | `#202020` | 1.31 | 只报告 | 装饰边框,只报告,窗口参考底 |
| `border-card-bg` | `#343434` | `#303030` | 1.06 | 只报告 | 装饰边框,只报告,设置卡片面 |
| `divider-window-bg` | `#303030` | `#202020` | 1.23 | 只报告 | 装饰分割线,只报告,窗口参考底 |
| `divider-card-bg` | `#303030` | `#303030` | 1.00 | 只报告 | 装饰分割线,只报告,设置卡片面 |

Opaque fallback — OLED Pure Black (`alpha == 1.0`):

| ID | 前景 | 背景 | 比值 | 门槛 | 用途 |
| --- | --- | --- | --- | --- | --- |
| `ink-window-bg` | `#F5F5F5` | `#000000` | 19.26 | 4.5 | 正文/标题,窗口参考底 |
| `ink-content-bg` | `#F5F5F5` | `#0B0B0B` | 18.05 | 4.5 | 正文/标题,内容画布 |
| `ink-tile-bg` | `#F5F5F5` | `#121212` | 17.18 | 4.5 | 正文/标题,瓷砖/入口面 |
| `ink-card-bg` | `#F5F5F5` | `#161616` | 16.60 | 4.5 | 正文/标题,设置卡片面 |
| `ink-bar-bg` | `#F5F5F5` | `#0A0A0A` | 18.16 | 4.5 | 正文/标题,顶栏/命令栏 |
| `ink-hover` | `#F5F5F5` | `#1E1E1E` | 15.29 | 4.5 | 正文/标题,悬停态 |
| `ink-pressed` | `#F5F5F5` | `#141414` | 16.90 | 4.5 | 正文/标题,按压态 |
| `ink-selection` | `#F5F5F5` | `#35261E` | 13.31 | 4.5 | 正文/标题,选中态 |
| `muted-window-bg` | `#ADADAD` | `#000000` | 9.36 | 4.5 | 次要文字,窗口参考底 |
| `muted-content-bg` | `#ADADAD` | `#0B0B0B` | 8.77 | 4.5 | 次要文字,内容画布 |
| `muted-tile-bg` | `#ADADAD` | `#121212` | 8.35 | 4.5 | 次要文字,瓷砖/入口面 |
| `muted-card-bg` | `#ADADAD` | `#161616` | 8.06 | 4.5 | 次要文字,设置卡片面 |
| `muted-bar-bg` | `#ADADAD` | `#0A0A0A` | 8.82 | 4.5 | 次要文字,顶栏/命令栏 |
| `muted-hover` | `#ADADAD` | `#1E1E1E` | 7.43 | 4.5 | 次要文字,悬停态 |
| `muted-pressed` | `#ADADAD` | `#141414` | 8.21 | 4.5 | 次要文字,按压态 |
| `muted-selection` | `#ADADAD` | `#35261E` | 6.47 | 4.5 | 次要文字,选中态 |
| `accent-text-window-bg` | `#F6B089` | `#000000` | 11.49 | 4.5 | 强调链接/文字,窗口参考底 |
| `accent-text-content-bg` | `#F6B089` | `#0B0B0B` | 10.77 | 4.5 | 强调链接/文字,内容画布 |
| `accent-text-tile-bg` | `#F6B089` | `#121212` | 10.25 | 4.5 | 强调链接/文字,瓷砖/入口面 |
| `accent-text-card-bg` | `#F6B089` | `#161616` | 9.90 | 4.5 | 强调链接/文字,设置卡片面 |
| `accent-text-bar-bg` | `#F6B089` | `#0A0A0A` | 10.83 | 4.5 | 强调链接/文字,顶栏/命令栏 |
| `accent-text-hover` | `#F6B089` | `#1E1E1E` | 9.12 | 4.5 | 强调链接/文字,悬停态 |
| `accent-text-pressed` | `#F6B089` | `#141414` | 10.08 | 4.5 | 强调链接/文字,按压态 |
| `accent-text-selection` | `#F6B089` | `#35261E` | 7.94 | 4.5 | 强调链接/文字,选中态 |
| `on-accent-accent` | `#101418` | `#F2A072` | 8.85 | 4.5 | 主按钮/强调块前景字 |
| `danger-window-bg` | `#FF99A4` | `#000000` | 10.34 | 4.5 | 危险/报错文字,窗口参考底 |
| `danger-content-bg` | `#FF99A4` | `#0B0B0B` | 9.70 | 4.5 | 危险/报错文字,内容画布 |
| `danger-tile-bg` | `#FF99A4` | `#121212` | 9.23 | 4.5 | 危险/报错文字,瓷砖/入口面 |
| `danger-card-bg` | `#FF99A4` | `#161616` | 8.91 | 4.5 | 危险/报错文字,设置卡片面 |
| `danger-bar-bg` | `#FF99A4` | `#0A0A0A` | 9.75 | 4.5 | 危险/报错文字,顶栏/命令栏 |
| `control-edge-window-bg` | `#8A8A8A` | `#000000` | 6.08 | 3 | 控件边界,窗口参考底 |
| `control-edge-content-bg` | `#8A8A8A` | `#0B0B0B` | 5.70 | 3 | 控件边界,内容画布 |
| `control-edge-tile-bg` | `#8A8A8A` | `#121212` | 5.43 | 3 | 控件边界,瓷砖/入口面 |
| `control-edge-card-bg` | `#8A8A8A` | `#161616` | 5.24 | 3 | 控件边界,设置卡片面 |
| `control-edge-bar-bg` | `#8A8A8A` | `#0A0A0A` | 5.73 | 3 | 控件边界,顶栏/命令栏 |
| `control-edge-hover` | `#8A8A8A` | `#1E1E1E` | 4.83 | 3 | 控件边界,悬停态 |
| `control-edge-pressed` | `#8A8A8A` | `#141414` | 5.34 | 3 | 控件边界,按压态 |
| `accent-focus-window-bg` | `#F2A072` | `#000000` | 10.05 | 3 | 焦点环/选中指示,窗口参考底 |
| `accent-focus-content-bg` | `#F2A072` | `#0B0B0B` | 9.42 | 3 | 焦点环/选中指示,内容画布 |
| `accent-focus-tile-bg` | `#F2A072` | `#121212` | 8.96 | 3 | 焦点环/选中指示,瓷砖/入口面 |
| `accent-focus-card-bg` | `#F2A072` | `#161616` | 8.66 | 3 | 焦点环/选中指示,设置卡片面 |
| `accent-focus-bar-bg` | `#F2A072` | `#0A0A0A` | 9.47 | 3 | 焦点环/选中指示,顶栏/命令栏 |
| `border-window-bg` | `#262626` | `#000000` | 1.39 | 只报告 | 装饰边框,只报告,窗口参考底 |
| `border-card-bg` | `#262626` | `#161616` | 1.20 | 只报告 | 装饰边框,只报告,设置卡片面 |
| `divider-window-bg` | `#1F1F1F` | `#000000` | 1.27 | 只报告 | 装饰分割线,只报告,窗口参考底 |
| `divider-card-bg` | `#1F1F1F` | `#161616` | 1.10 | 只报告 | 装饰分割线,只报告,设置卡片面 |
<!-- palette:end contrast-opaque -->

## Do's and Don'ts

### Do

- Stratify material pickers honestly by host OS capability and hide unsupported options.
- Force opaque `Solid` (`alpha == 1.0`) unconditionally under High Contrast, Reduce Transparency, OLED Pure Black, Linux, and any backdrop or capture error.
- Keep `control-edge` (`>= 3.0:1`) distinct from decorative `border` and `divider` hairlines.
- Keep popups, menus, and secondary windows opaque on Windows 10 (`build < 22621`).
- Honor reduced-motion settings for **Optical Lens** glides and **Liquid Control** capsule morphs.
- Keep the image/PDF redaction viewport canvas and all popups, menus, dropdowns, and tooltips strictly opaque (`alpha == 1.0`, `.shadow_none()`, `1 px` border) so wallpaper tint never distorts redaction preview or produces halos over Mica.
- Sync `DWMWA_USE_IMMERSIVE_DARK_MODE` unconditionally before first frame, on system appearance change, on window activation, and on settings change.
- Restrict Windows stock DirectWrite text to `NORMAL (400)` and `SEMIBOLD (600)` only, with explicit locale-grouped CJK `FontFallbacks` (`Microsoft YaHei UI` ahead of Japanese fallback faces) and `tabular-nums` on dynamic counters and coordinates.
- Confine `nsh/base` primitives inside an app-owned narrow UI wrapper layer (`variant`, `size`, semantic states) synchronized from the single `theme` token module, and preserve `PixelMark` (4×4 grid with terracotta 2×2 center) as Mosaic's brand mark.
- Keep the `32 px` custom title bar uncached (never `.cached(...)`) with continuous `WindowControlArea::Drag` and `46×32` native caption hit-test areas (`Min` / `Max` / `Close`) to preserve Windows 11 Snap Layouts.

### Don't

- Never paint a synthesized gradient blob field or CSS `backdrop-filter` mimic inside GPUI when OS **System Backdrop** is available.
- Never show non-functional placeholder **HyperGlass** sliders on operating systems that cannot honor them.
- Never fork or patch upstream GPUI merely for visual glass polish.
- Never let pure `#000000` or `#FFFFFF` leak into component rules outside `:root` / `:root[data-theme=...]` token blocks in Web/Tauri builds.
- Never use `FontWeight::MEDIUM (500)` on Windows DirectWrite or hardcode colour literals outside the single `theme` token module.
- Never put `PointerEvents::None` inside `.style_when(...)` on **Embedded NSH Surfaces** (`nsh-core` class-cascade lockout pitfall).
- Never render a disabled editing toolbar wall in Empty State or shrink text to fit the command bar at `900×600`.

## Responsive Behavior

- Collapse the `232 px` Settings navigation rail into a named icon strip with tooltips at `<= 760 px` or if enlarged labels would exceed the rail width or height. Allow the rail to scroll independently in unusually short work areas.
- Wrap setting-card trailing controls onto their own row whenever remaining label width falls below `120 px`.
- Mosaic uses a fixed `32 px` title strip, `48 px` default toolbar and `32 px` default status bar. These override the generic shell metrics above. Let control rows grow rather than shrink type. Clamp `window_min_size` (`900×600`) against the primary monitor work area (`visible_bounds`).
- Hide editing commands with zero open documents. At `900 px`, the `240 px` or `420 px` Folder Tree plus a `4 px` splitter leaves `656 px` or `476 px` for the toolbar; the status bar spans the full window. Use full labels, compact labels, named icons with tooltips, then keyboard-accessible overflow. Keep tool choice and export direct. On smaller work areas, temporarily constrain the tree width before wrapping commands; keep the export pair together. Let the PDF badge wrap separately from navigation rather than crowd zoom. Indent Folder Tree children along a `1 px` guide and reveal shortened names on demand.
- Provide an always-reachable sidebar collapse/restore toggle in window chrome or shortcut when the **Folder Tree** sidebar is collapsed to `0 px`.

## Known Gaps

- **Verified on real Windows 11 Build `26300` (x64, `125%` DPI, release build)**: GPUI Kit Host Shell + pure-Rust Embedded NSH (`nsh-platform-gpui v0.11.0`, QuickJS disabled) real-window rendering, DirectWrite CJK/Latin fallback (`Segoe UI Variable Text` + `Microsoft YaHei UI` + `Cascadia Mono`, zero tofu/clipping), Track A UI Automation snapshots and `host_post` live round-trips (`Mica · 深色` -> `纯色 · OLED 纯黑` `#080808`/`#0A0A0A`/`#161616` + `OLED 纯黑模式强制不透明` + Settings/About open & close), `1280×800` and `900×600` bounds, release 24 MP dirty-region (`0.07–0.34 ms` median, `2.00×` memory) & 5-page PDF (`181.20 ms` export, `64.20 MiB` cache) benchmarks, and NSIS/MSI zero-`PATH` `pdfium.dll` packaging (`webview2_dependency: false`).
- **Remaining `unverified` host checks**: `150%` DPI live capture (`unverified`, host tested at `125%` DPI), Track B `PresentMon` `<= 1` idle frame / `60 s` hardware capture (`unverified`), and real Windows 10 (`< 22000`) / macOS 26 / 13–15 host-side material captures (`unverified`; Windows 10 / High Contrast / Reduce Transparency fallback tiers are covered by Seam 2 R1 truth-table tests).
- **Upstream `gpui-fast 0.1.24` image-sampling boundary**: `Window::paint_image` exposes `grayscale: bool` without a nearest-neighbor (`Nearest` vs `Linear`) texture-filter parameter; per the no-fork GPUI rule, crisp mosaic blocks rely on source-space integer-block pixelation and zoom-aware PDF re-rendering rather than forking upstream GPUI.
- Offline HTML preview (`assets/reference/native-glass/index.html`) approximates native OS backdrop blur using browser CSS for interactive inspection only.
- Opt-in **HyperGlass** (`DirectComposition` external capture shaders) and macOS/Linux window material targets are explicitly deferred out of scope for this Windows migration.
