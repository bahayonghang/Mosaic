# Frontend (Desktop UI) Development Guidelines

> Pure-Rust desktop UI conventions across `crates/mosaic-nsh` (Embedded NSH Surfaces) and `crates/mosaic-app` (GPUI Kit Host Shell).

---

## Overview

Mosaic's desktop UI is split cleanly across two pure-Rust crates built on `gpui-kit` (`gpui-fast`) and `nsh-platform-gpui` (with QuickJS disabled), governed by `DESIGN.md` (`style:native-glass` / `terracotta`) and `docs/adr/0001..0003`.

Conventions marked "Established" exist in the repository and are enforced by `just ci` and `crates/mosaic-app/tests/style_guard.rs`.

---

## Guidelines Index

| Guide | Description | Status |
|-------|-------------|--------|
| [Directory Structure](./directory-structure.md) | `mosaic-nsh` & `mosaic-app` module boundaries and layout | Established |
| [Component Guidelines](./component-guidelines.md) | Narrow NSH wrapper, Design Atlas tokens, and `style_guard.rs` rules | Established |
| [Hook Guidelines](./hook-guidelines.md) | GPUI observers, DWM 4-point sync, shortcuts, `OverlayStack`, and NSH signals | Established |
| [State Management](./state-management.md) | Domain workspace, edit sessions, overlay stack, and export lock ownership | Established |
| [Quality Guidelines](./quality-guidelines.md) | 3 testing seams, Seam 3 `#[gpui_kit::test]` regressions, Windows Dual-Track QA and [continuous brush latency](./quality-guidelines.md#continuous-brush-latency) | Established; brush targets pending |
| [Type Safety](./type-safety.md) | Rust Edition 2024 contracts, typed Host ↔ NSH JSON payloads, and safe FFI | Established |

---

**Language**: All documentation should be written in **English**.
