# Thinking Guides

> **Purpose**: Expand architectural thinking across Mosaic's three Rust crates (`mosaic-core`, `mosaic-nsh`, `mosaic-app`) and Windows packaging scripts before coding.

---

## Why Thinking Guides?

Most subtle desktop regressions come from layer-boundary mismatches or duplicated contracts, not isolated function logic:

- Crossing **Host Shell ↔ Embedded NSH `HostChannel` ↔ `mosaic-core`** without a shared typed schema or sync step
- Drifting colour tokens, export-suffix validation, overwrite guards, or PDFium pin constants across two sites
- Forgetting coordinate-space transforms (unrotated source pixels vs rotated viewport display vs zoomed PDF render space)

---

## Available Guides

| Guide | Purpose | When to Use |
|-------|---------|-------------|
| [Cross-Layer Thinking Guide](./cross-layer-thinking-guide.md) | Trace data, focus, theme, coordinate, and packaging boundaries across `mosaic-app` ↔ `mosaic-nsh` ↔ `mosaic-core` | Features touching 2+ crates, `HostChannel`, DWM/theme sync, coordinates, or installers |
| [Code Reuse Thinking Guide](./code-reuse-thinking-guide.md) | Reuse single-source owners and eliminate asymmetric mechanisms | Before adding constants, validators, UI primitives, or export/packaging helpers |
| [Mini-Trellis Memory Layer](./mini-memory.md) | Session memory, recall, and spec promotion rules | Recording confirmed project rules or promoting research into `.trellis/spec/` |

---

## Quick Reference: Thinking Triggers

### When to Think About Cross-Layer Issues

- [ ] Feature spans `mosaic-core`, `mosaic-nsh`, and `mosaic-app`
- [ ] Adding or changing a `HostChannel` event or `host_post` action payload
- [ ] Changing theme tokens, Material Tiers, or DWM dark-mode synchronization
- [ ] Touching canvas coordinates, rotation, zoom, or PDF `200 DPI` scaling
- [ ] Changing `OverlayStack`, keyboard shortcuts, `Space` pan, or `PageNav` focus/blur behavior
- [ ] Modifying `scripts/fetch_pdfium.py`, `scripts/package_windows.py`, or `Packager.toml`

→ Read [Cross-Layer Thinking Guide](./cross-layer-thinking-guide.md)

### When to Think About Code Reuse

- [ ] Adding a colour, radius, spacing, font, or window geometry constant
- [ ] Validating filenames, suffixes, extensions, or canonical Windows paths
- [ ] Adding an NSH control or button style inside `crates/mosaic-nsh`
- [ ] Adding export overwrite protection, temp-file writing, or collision naming
- [ ] Adding a new variant to a domain enum (`MosaicTool`, `DocumentKind`, `ThemeMode`, `OverlayLayer`, `ConfirmDialogKind`)

→ Read [Code Reuse Thinking Guide](./code-reuse-thinking-guide.md)

---

## Pre-Modification Rule

Before changing any shared constant, channel name, element ID, or contract, search the workspace first (`crates/`, `scripts/`, `DESIGN.md`, `.trellis/spec/`) to locate every producer, consumer, and test asserting it.
