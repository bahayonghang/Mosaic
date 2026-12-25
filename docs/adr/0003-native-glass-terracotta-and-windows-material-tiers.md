# Native Glass Terracotta Design Contract and Windows Material Tiers

We adopt Design Atlas `style:native-glass` (`terracotta` colourway) as the single visual contract in `DESIGN.md`, resolving Windows **Material Tiers** through the R1 truth table (`High Contrast -> OLED Pure Black -> In-app Reduce Transparency -> System Transparency Off -> Windows 10 < 22621 Opaque -> Windows 11 >= 22621 Mica / Mica Alt / Acrylic / Solid`). The `terracotta` colourway preserves Mosaic's warm-orange identity while fixing light-mode WCAG AA contrast failures across all six token groups (Light, Dark, OLED Pure Black, and three pre-composited Opaque fallbacks).

## Considered Options

- **`style:ink-paper` (`flexoki`) opaque workbench**: Considered for zero wallpaper tint behind chrome, but rejected in favor of Windows 11 native Mica feel while keeping the image/PDF canvas and all popups/menus strictly opaque (`alpha == 1.0`, `.shadow_none()`, `1px` hairline border) so wallpaper tint never interferes with image redaction or causes halo artifacts.
- **Capturing existing CSS tokens (`init --mode capture`)**: Rejected because the existing Tauri palette failed WCAG AA on light primary buttons (~3.3:1), collapsed dark-mode slider/input borders (~1.18:1), lacked an in-app theme switcher, and had flat dark elevation steps.

## Consequences

- `DWMWA_USE_IMMERSIVE_DARK_MODE` must be synced unconditionally at four lifecycle moments (before first frame, on system appearance callback, on window activation, and on settings change) so pinned in-app light/dark modes are not overwritten by OS `WM_SETTINGCHANGE`.
- Windows stock DirectWrite enforces a strict two-weight policy (`NORMAL 400` and `SEMIBOLD 600` only; `FontWeight::MEDIUM 500` banned via static style guard test).
- Settings persist to `%APPDATA%\Mosaic\settings.json` (resolved dynamically via `directories`, never hardcoded), storing export suffix, four-mode theme (`system | light | dark | black`), OS-stratified backdrop, and in-app reduce transparency; legacy WebView2 `localStorage` is not migrated.
