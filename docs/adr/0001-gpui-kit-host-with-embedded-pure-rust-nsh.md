# GPUI Kit Host Shell with Embedded Pure-Rust NSH Surfaces

We are replacing the Tauri 2 + React/WebView2 frontend in place on a migration branch with a pure-Rust Cargo workspace built on a **Host Shell** (`gpui-kit` on `gpui-fast`) embedding pure-Rust Native Shell views (`nsh-platform-gpui`, with the `js`/QuickJS feature disabled). The **Host Shell** owns the Windows window lifecycle, `32px` custom title bar (Snap Layouts), `40px` adaptive toolbar, status bar, native file dialogs (`rfd`), close guard, and high-performance mosaic viewport, while **Embedded NSH Surfaces** own the empty state, **Folder Tree** sidebar, settings page, and about panel behind an app-owned narrow UI wrapper over `nsh/base`.

## Considered Options

- **Keep Tauri 2 + WebView2 and optimize React/Canvas**: Rejected because WebView2 incurs a 120–250 MB multi-process baseline, ~15× IPC upload memory amplification on large image/PDF exports, PNG encode→IPC→decode→re-encode round-trips, and browser-host friction.
- **Standalone NSH on GPUI (`nsh package --target gpui`)**: Rejected because `longbridge/nsh v0.11.0` explicitly scopes `nsh-platform-gpui` as an embedding backend only (`nsh package` refuses `--target gpui`), marks Windows as pending platform verification, and backs `<Canvas>` with CPU `tiny-skia` rather than direct GPU image composition.
- **TSX + QuickJS (`nshm`) inside GPUI**: Rejected to avoid bundling a JS runtime and dual-language boundary for a focused desktop image/PDF tool when pure-Rust NSH eliminates QuickJS cleanly.
- **Pure GPUI Kit without NSH**: Considered as the lowest-risk fallback if Ticket 1's Windows spike uncovers blocking defects in `nsh-platform-gpui`, but rejected as the primary plan because the user specifically chose an NSH-grounded GPUI architecture.

## Consequences

- `gpui-kit` (with feature `gpui-fast`) and `nsh-platform-gpui` must resolve to one shared `gpui-fast` crate version (`cargo tree -i gpui-fast` shows a single instance).
- A single `theme` token module projects active colors, radii, typography, and light/dark appearance into both GPUI Kit and every **Embedded NSH Surface** on every theme change.
- Ticket 1 acts as an early Windows verification spike proving real-window rendering, DirectWrite CJK fallback, and input/focus handoff across the GPUI ↔ NSH boundary before feature tickets fan out.
