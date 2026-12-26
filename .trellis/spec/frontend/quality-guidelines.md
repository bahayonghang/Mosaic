# Quality Guidelines

> Three-seam verification strategy, Seam 3 headless GPUI regressions, and Design Atlas Windows Dual-Track QA.

---

## Mandatory Local Gates

```bash
just ci             # fmt, clippy, offline staging of bundled PDFium, Python and Rust tests
just tree-gpui      # verify single gpui-fast instance across gpui-kit and nsh-platform-gpui
just bench-24mp     # release 24 MP (6000x4000) incremental latency/memory + multi-page PDF benchmark
```

All checks in `just ci` and `just tree-gpui` must pass before committing.

## Three Testing Seams

### Seam 1 — Core Domain & PDF (`crates/mosaic-core`)

- Co-located unit tests cover workspace deduplication, recursive import scanning, header-level pixel-cap rejection (`16384×16384`), EXIF orientation normalization, dirty-region mosaic pixel parity against `render_full_reference`, per-page Undo/Redo, direct RGBA export (JPG/PNG/WebP/BMP, EXIF stripping, `same-file` NTFS hard-link rejection, atomic `_2.._9999` collision creation, partial-file cleanup), versioned JSON settings round-trips, and live PDFium + `lopdf` fixture tests verifying **Redacted Page Replacement**.

### Seam 2 — Theme Contrast, R1 Material Table & Static Style Guards

- `crates/mosaic-core/src/theme.rs` enforces unrounded WCAG 2.2 AA contrast thresholds across all 6 token groups plus `alpha == 1.0` on OLED and opaque fallbacks.
- `crates/mosaic-core/src/material.rs` verifies every branch of the R1 priority truth table.
- `crates/mosaic-app/tests/style_guard.rs` statically enforces all 7 Design Atlas Windows GPUI + NSH source rules (see [Component Guidelines](./component-guidelines.md)).

### Seam 3 — Headless GPUI Desktop Regression Suite (`#[gpui_kit::test]`)

`crates/mosaic-app` enables `gpui-kit`'s `test-support` feature strictly in `[dev-dependencies]` and runs real GPUI layout/focus/input/window-close tests inside `just ci` using `TestAppContext`, `TestSupportExt`, and `TestWindowExt`:

- `overlay_guard.rs` and `shell.rs`: test real Settings entry from empty and populated workspaces, suppressed shortcuts and drops, single-level nested `Escape`, session preservation, close and export guards, and reopening via `Enter`/`Space` on the restored launcher.
- `settings_surface.rs` and `shell/tests/suffix_checks.rs`: use mounted focus, composition, submit, Back and all three prompt choices. Include invalid input across category/OS refreshes, queued typing or Enter immediately followed by close, failed writes in both preference orders and document cancellation after resolution. Keep real AppViews inside `seam3_production_workbench_and_settings` (one process-wide executor). Inject `SettingsStore::at` under a temporary directory, verify a fresh load, export before and after an explicit suffix save and compare the original source bytes. Headless composition events are not native Windows IME evidence.
- `sidebar_host.rs`: `0px` collapse/restore, `Ctrl+B` shortcut gating under `overlay_active`, and preserved expanded width (`180..=420px`).
- `shell.rs` and `toolbar.rs`: exercise the production shell at `900×600` and `1280×800` with collapsed, `240px` and `420px` sidebars. Include the `4px` splitter (`656px` and `476px` editor columns at `900px`), full-width status, real PageNav, 14/15/20px text, maximum brush settings, long names, progress and Empty State. Test separate export actions, lockout and keyboard focus across dismiss and reflow. Headless layout is not evidence of native DPI, NSH tooltip placement or caption hit testing.
- Keep mounted NSH checks in `seam3_production_workbench_and_settings`: NSH binds one process-wide executor. The fixture uses the platform text system, not the default headless shaper. Check drawn glyphs in the current frame and control bounds, including 150% simulated text enlargement. A measured label, cached raster, token or accessibility name alone does not prove it was painted. Native DPI, Snap hit-testing and system text changes still need both Windows tracks.
- `status_bar.rs` & `viewport.rs`: `tabular-nums` dimension/zoom formatting, cursor-anchored zoom clamping (`5%–800%`), and rotation display sync.
- `shortcuts.rs`: focus-aware `Space` pan safety (never hijacks buttons/sliders/inputs/popovers), window blur & deactivation reset, and text-input shortcut suppression.
- `import_actions.rs` & `export_actions.rs`: overlay drop gating, opaque toast `"打开文件夹"` reveal wiring, and `simulate_close()` Close Guard confirmation flow.
- `page_nav.rs` & `shell.rs`: activated-window `PageNav` `Escape` draft cancellation without blur-commit jumps, page clamping (`1..=count`), `"本页已打码"` badge, and mixed image/PDF batch export state transitions.

## Continuous brush latency

Agreed on 2026-12-26 in [Spec #18](https://github.com/bahayonghang/Mosaic/issues/18). The instrumentation-only baseline is not a native performance result.

- [#19](https://github.com/bahayonghang/Mosaic/issues/19) identifies the reproducible instrumented baseline. Follow the [brush benchmark protocol](../../../docs/bench-brush.md) for `just bench-brush headless`, `capture` and `compare`. [#25](https://github.com/bahayonghang/Mosaic/issues/25) requires a human to capture both versions on the same Windows machine. Keep captures private and post only sanitized summaries and reproduction details in those issues.
- For the [export interleaving check](https://github.com/bahayonghang/Mosaic/issues/20), freeze every target's version and committed edits at request time, before opening a picker or writing the first file. Later edits must remain unexported.
- On the same 60 Hz Windows host, measure continuous drawing separately at 125 Hz and 500 Hz. Time each coverage-changing input from before UI queuing to the first displayed frame containing its entire stroke prefix. Batching must preserve original timestamps, curves and the final segment. Missing coverage fails.
- Release P95 must be at most 33.3 ms per run for the 1654 × 2339 canonical PDF at 27% and 100% zoom and a fitted 6000 × 4000 image at all four quarter turns. Use block size 23 and radius 47. Debug P95 must be at most 50 ms for the 27% PDF case. Report the other Debug cases separately.
- Use Seam 1 for pixel and export parity, Seam 3 for input and ordering, and foreground Track B for displayed latency. The core benchmark, cursor movement and paint submission cannot prove visible coverage. Mark missing display evidence `unverified`.

## Design Atlas Windows Dual-Track Real-Host Verification

Headless tests verify layout, focus, and state logic, while real Windows GPU composition, DWM backdrop materials, and DPI scaling require host verification per `DESIGN.md`:

- **Track A (Background / Structural)**: Non-activating window capture + `UIAutomationClient` AccessKit tree snapshot using deterministic `accessibility_id`s at `125%` and `150%` DPI, plus opaque fallback verification (High Contrast / Reduce Transparency / OLED Pure Black / Windows 10).
- **Track B (Foreground / Visual & Performance)**: Unobstructed foreground DWM readback, title-bar Mica pixel sampling, Windows 11 Snap Layouts `WM_NCHITTEST` check, `900×600` and `1280×800` narrow-window checks, release 24 MP (`6000×4000`) `< 33 ms` incremental dirty-region and `<= 2.5×` working-memory verification (`just bench-24mp`), zero UI-thread stalls during block-size slider drag, multi-page PDF timing, and PresentMon `60 s` idle `<= 1` frame budget.
- **Honest reporting**: Any host check not executed on the current machine must be marked explicitly as `unverified` in `DESIGN.md` `Known Gaps` or the QA report—never inferred from headless tests.
