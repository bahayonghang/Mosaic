//! Authoritative single-source Design Atlas `style:native-glass` (`terracotta`) token module.
//!
//! All 17 canonical colour roles across all 6 contrast-gated groups (Light, Dark, OLED Pure Black,
//! and their three pre-composited `alpha == 1.0` Opaque fallbacks) are defined exclusively here.
//! No other production file may declare raw colour literals.

use serde::{Deserialize, Serialize};

/// Typography scale constants matching `DESIGN.md` (`style:native-glass`).
pub const DISPLAY_PX: f32 = 24.0;
pub const TITLE_PX: f32 = 17.0;
pub const BODY_PX: f32 = 15.0;
pub const META_PX: f32 = 14.0;
pub const CODE_PX: f32 = 14.0;
pub const DISPLAY_LINE_HEIGHT: f32 = 1.25;
pub const TITLE_LINE_HEIGHT: f32 = 1.4;
pub const BODY_LINE_HEIGHT: f32 = 1.5;
pub const META_LINE_HEIGHT: f32 = 1.4;

/// The Host Shell's rem is the effective body size (preference × OS text scale).
/// NSH uses the logical px values above with its own environment multiplier.
pub const META_REM: f32 = META_PX / BODY_PX;
pub const TITLE_REM: f32 = TITLE_PX / BODY_PX;

/// Corner radius scale (`DESIGN.md`).
pub const RADIUS_CHECK: f32 = 4.0;
pub const RADIUS_CONTROL: f32 = 6.0;
pub const RADIUS_CARD: f32 = 8.0;
pub const RADIUS_PILL: f32 = 999.0;

/// 4px Gestalt spacing scale (`DESIGN.md`).
pub const SPACE_XS: f32 = 4.0;
pub const SPACE_SM: f32 = 8.0;
pub const SPACE_MD: f32 = 12.0;
pub const SPACE_LG: f32 = 16.0;
pub const SPACE_XL: f32 = 24.0;

/// Desktop chrome geometry constants (`DESIGN.md` / `desktop-shell-settings.md`).
pub const TITLEBAR_HEIGHT: f32 = 32.0;
pub const CAPTION_BUTTON_WIDTH: f32 = 46.0;
pub const TOOLBAR_HEIGHT: f32 = 48.0;
pub const STATUSBAR_HEIGHT: f32 = 32.0;
pub const SIDEBAR_SPLITTER_WIDTH: f32 = 4.0;
pub const DEFAULT_WINDOW_WIDTH: f32 = 1280.0;
pub const DEFAULT_WINDOW_HEIGHT: f32 = 800.0;
pub const MIN_WINDOW_WIDTH: f32 = 900.0;
pub const MIN_WINDOW_HEIGHT: f32 = 600.0;
pub const SIDEBAR_DEFAULT_WIDTH: f32 = 240.0;
pub const SIDEBAR_MIN_WIDTH: f32 = 180.0;
pub const SIDEBAR_MAX_WIDTH: f32 = 420.0;
pub const SETTINGS_RAIL_WIDTH: f32 = 232.0;
pub const SETTINGS_RAIL_COLLAPSED_WIDTH: f32 = 54.0;
pub const SETTINGS_RAIL_BREAKPOINT: f32 = 760.0;
pub const SETTING_CARD_MIN_HEIGHT: f32 = 64.0;
pub const SETTING_LABEL_WRAP_MIN_WIDTH: f32 = 120.0;

/// Primary UI font family preference order for Windows DirectWrite.
pub const UI_FONT_CANDIDATES: &[&str] = &[
    "Segoe UI Variable Text",
    "Segoe UI",
    "Microsoft YaHei UI",
    "Microsoft YaHei",
];

/// Primary monospace font family preference order for Windows DirectWrite.
pub const MONO_FONT_CANDIDATES: &[&str] = &["Cascadia Mono", "Cascadia Code", "Consolas"];

/// Explicit locale-grouped CJK fallback chain placing Simplified Chinese (`Microsoft YaHei UI`)
/// ahead of Japanese fallback faces (`Yu Gothic UI`, `Meiryo`).
pub const CJK_FONT_FALLBACKS: &[&str] = &[
    "Microsoft YaHei UI",
    "Microsoft YaHei",
    "Yu Gothic UI",
    "Meiryo",
    "Segoe UI Symbol",
];

/// Mosaic's canonical 4×4 `PixelMark` opacity grid (`None` = terracotta accent core).
pub const PIXEL_MARK_TILES: [[Option<f32>; 4]; 4] = [
    [Some(0.18), Some(0.32), Some(0.12), Some(0.26)],
    [Some(0.40), None, None, Some(0.20)],
    [Some(0.14), None, None, Some(0.36)],
    [Some(0.30), Some(0.10), Some(0.24), Some(0.16)],
];

/// User-selected theme mode (`DESIGN.md` & `ADR-0003`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
    /// OLED Pure Black (`#000000`, unconditionally opaque `alpha == 1.0`).
    Black,
}

/// Resolved concrete appearance polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResolvedAppearance {
    Light,
    Dark,
    Oled,
}

impl ResolvedAppearance {
    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark | Self::Oled)
    }
}

/// Colour with alpha kept together so translucent washes never drift from their alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RgbaColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: f32,
}

impl RgbaColor {
    pub const fn solid(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as u8,
            g: ((hex >> 8) & 0xFF) as u8,
            b: (hex & 0xFF) as u8,
            a: 1.0,
        }
    }

    pub const fn rgba(hex: u32, a: f32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as u8,
            g: ((hex >> 8) & 0xFF) as u8,
            b: (hex & 0xFF) as u8,
            a,
        }
    }

    /// Standard sRGB source-over compositing onto an opaque background.
    pub fn over(self, bg: RgbaColor) -> RgbaColor {
        let a = self.a.clamp(0.0, 1.0);
        let inv = 1.0 - a;
        let blend = |fg: u8, b: u8| -> u8 {
            ((fg as f32 * a + b as f32 * inv).round()).clamp(0.0, 255.0) as u8
        };
        RgbaColor {
            r: blend(self.r, bg.r),
            g: blend(self.g, bg.g),
            b: blend(self.b, bg.b),
            a: 1.0,
        }
    }

    /// WCAG 2.2 relative luminance (assumes opaque sRGB colour).
    pub fn relative_luminance(self) -> f64 {
        fn linear(channel: u8) -> f64 {
            let s = channel as f64 / 255.0;
            if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// WCAG 2.2 contrast ratio between two opaque colours.
    pub fn contrast_ratio(self, other: RgbaColor) -> f64 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Convert to normalized `[h, s, l, a]` (each in `0.0..=1.0`) for GPUI / NSH `Hsla`.
    pub fn to_hsla(self) -> [f32; 4] {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let l = (max + min) * 0.5;
        let delta = max - min;
        if delta < 1e-6 {
            return [0.0, 0.0, l, self.a];
        }
        let s = if l > 0.5 {
            delta / (2.0 - max - min)
        } else {
            delta / (max + min)
        };
        let mut h = if (max - r).abs() < 1e-6 {
            (g - b) / delta + if g < b { 6.0 } else { 0.0 }
        } else if (max - g).abs() < 1e-6 {
            (b - r) / delta + 2.0
        } else {
            (r - g) / delta + 4.0
        };
        h /= 6.0;
        [
            h.rem_euclid(1.0),
            s.clamp(0.0, 1.0),
            l.clamp(0.0, 1.0),
            self.a,
        ]
    }
}

/// All 17 canonical `style:native-glass (terracotta)` roles plus always-opaque canvas/flyout fills.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    pub window_bg: RgbaColor,
    pub content_bg: RgbaColor,
    pub tile_bg: RgbaColor,
    pub card_bg: RgbaColor,
    pub bar_bg: RgbaColor,
    pub hover: RgbaColor,
    pub pressed: RgbaColor,
    pub selection: RgbaColor,
    pub border: RgbaColor,
    pub divider: RgbaColor,
    pub control_edge: RgbaColor,
    pub ink: RgbaColor,
    pub muted: RgbaColor,
    pub accent: RgbaColor,
    pub accent_text: RgbaColor,
    pub on_accent: RgbaColor,
    pub danger: RgbaColor,
    /// Strictly opaque (`alpha == 1.0`) redaction viewport backdrop (no wallpaper colour bleed).
    pub canvas_bg: RgbaColor,
    /// Strictly opaque (`alpha == 1.0`) menu, popover, and tooltip fill (zero dark-Mica halo).
    pub flyout_bg: RgbaColor,
    /// Strictly opaque (`alpha == 1.0`) hairline stroke for opaque popups and menus.
    pub flyout_border: RgbaColor,
}

impl ThemeTokens {
    /// Light translucent-reference group (`DESIGN.md` `terracotta`, composited over `#F3F3F3`).
    pub const fn light() -> Self {
        Self {
            window_bg: RgbaColor::solid(0xF3F3F3),
            content_bg: RgbaColor::rgba(0xFFFFFF, 0.50),
            tile_bg: RgbaColor::rgba(0xFFFFFF, 0.65),
            card_bg: RgbaColor::rgba(0xFFFFFF, 0.75),
            bar_bg: RgbaColor::rgba(0xFFFFFF, 0.70),
            hover: RgbaColor::rgba(0x000000, 0.04),
            pressed: RgbaColor::rgba(0x000000, 0.08),
            selection: RgbaColor::rgba(0x9E3E14, 0.12),
            border: RgbaColor::rgba(0x000000, 0.08),
            divider: RgbaColor::rgba(0x000000, 0.06),
            control_edge: RgbaColor::rgba(0x000000, 0.52),
            ink: RgbaColor::solid(0x1A1A1A),
            muted: RgbaColor::solid(0x595959),
            accent: RgbaColor::solid(0x9E3E14),
            accent_text: RgbaColor::solid(0x8C3510),
            on_accent: RgbaColor::solid(0xFFFFFF),
            danger: RgbaColor::solid(0xB91C1C),
            canvas_bg: RgbaColor::solid(0xF0F0F0),
            flyout_bg: RgbaColor::solid(0xFCFCFC),
            flyout_border: RgbaColor::solid(0xD6D6D6),
        }
    }

    /// Dark translucent-reference group (`DESIGN.md` `terracotta`, composited over `#202020`).
    pub const fn dark() -> Self {
        Self {
            window_bg: RgbaColor::solid(0x202020),
            content_bg: RgbaColor::rgba(0xFFFFFF, 0.04),
            tile_bg: RgbaColor::rgba(0xFFFFFF, 0.06),
            card_bg: RgbaColor::rgba(0xFFFFFF, 0.07),
            bar_bg: RgbaColor::rgba(0x262626, 0.70),
            hover: RgbaColor::rgba(0xFFFFFF, 0.08),
            pressed: RgbaColor::rgba(0xFFFFFF, 0.05),
            selection: RgbaColor::rgba(0xF2A072, 0.18),
            border: RgbaColor::rgba(0xFFFFFF, 0.09),
            divider: RgbaColor::rgba(0xFFFFFF, 0.07),
            control_edge: RgbaColor::rgba(0xFFFFFF, 0.55),
            ink: RgbaColor::solid(0xF3F3F3),
            muted: RgbaColor::solid(0xB4B4B4),
            accent: RgbaColor::solid(0xF2A072),
            accent_text: RgbaColor::solid(0xF6B089),
            on_accent: RgbaColor::solid(0x101418),
            danger: RgbaColor::solid(0xFF99A4),
            canvas_bg: RgbaColor::solid(0x1B1B1B),
            flyout_bg: RgbaColor::solid(0x2C2C2C),
            flyout_border: RgbaColor::solid(0x404040),
        }
    }

    /// OLED Pure Black group (`DESIGN.md` `terracotta`, unconditionally opaque `alpha == 1.0`).
    pub const fn oled() -> Self {
        Self {
            window_bg: RgbaColor::solid(0x000000),
            content_bg: RgbaColor::solid(0x0B0B0B),
            tile_bg: RgbaColor::solid(0x121212),
            card_bg: RgbaColor::solid(0x161616),
            bar_bg: RgbaColor::solid(0x0A0A0A),
            hover: RgbaColor::solid(0x1E1E1E),
            pressed: RgbaColor::solid(0x141414),
            selection: RgbaColor::solid(0x35261E),
            border: RgbaColor::solid(0x262626),
            divider: RgbaColor::solid(0x1F1F1F),
            control_edge: RgbaColor::solid(0x8A8A8A),
            ink: RgbaColor::solid(0xF5F5F5),
            muted: RgbaColor::solid(0xADADAD),
            accent: RgbaColor::solid(0xF2A072),
            accent_text: RgbaColor::solid(0xF6B089),
            on_accent: RgbaColor::solid(0x101418),
            danger: RgbaColor::solid(0xFF99A4),
            canvas_bg: RgbaColor::solid(0x080808),
            flyout_bg: RgbaColor::solid(0x161616),
            flyout_border: RgbaColor::solid(0x303030),
        }
    }

    /// Pre-composited opaque light fallback (`alpha == 1.0` on every surface).
    pub const fn opaque_light() -> Self {
        Self {
            window_bg: RgbaColor::solid(0xF3F3F3),
            content_bg: RgbaColor::solid(0xF9F9F9),
            tile_bg: RgbaColor::solid(0xFBFBFB),
            card_bg: RgbaColor::solid(0xFCFCFC),
            bar_bg: RgbaColor::solid(0xFBFBFB),
            hover: RgbaColor::solid(0xE9E9E9),
            pressed: RgbaColor::solid(0xE0E0E0),
            selection: RgbaColor::solid(0xEEE3DE),
            border: RgbaColor::solid(0xE0E0E0),
            divider: RgbaColor::solid(0xE4E4E4),
            control_edge: RgbaColor::solid(0x757575),
            ink: RgbaColor::solid(0x1A1A1A),
            muted: RgbaColor::solid(0x595959),
            accent: RgbaColor::solid(0x9E3E14),
            accent_text: RgbaColor::solid(0x8C3510),
            on_accent: RgbaColor::solid(0xFFFFFF),
            danger: RgbaColor::solid(0xB91C1C),
            canvas_bg: RgbaColor::solid(0xF0F0F0),
            flyout_bg: RgbaColor::solid(0xFCFCFC),
            flyout_border: RgbaColor::solid(0xD6D6D6),
        }
    }

    /// Pre-composited opaque dark fallback (`alpha == 1.0` on every surface).
    pub const fn opaque_dark() -> Self {
        Self {
            window_bg: RgbaColor::solid(0x202020),
            content_bg: RgbaColor::solid(0x292929),
            tile_bg: RgbaColor::solid(0x2D2D2D),
            card_bg: RgbaColor::solid(0x303030),
            bar_bg: RgbaColor::solid(0x242424),
            hover: RgbaColor::solid(0x323232),
            pressed: RgbaColor::solid(0x2B2B2B),
            selection: RgbaColor::solid(0x4D3E36),
            border: RgbaColor::solid(0x343434),
            divider: RgbaColor::solid(0x303030),
            control_edge: RgbaColor::solid(0x9B9B9B),
            ink: RgbaColor::solid(0xF3F3F3),
            muted: RgbaColor::solid(0xB4B4B4),
            accent: RgbaColor::solid(0xF2A072),
            accent_text: RgbaColor::solid(0xF6B089),
            on_accent: RgbaColor::solid(0x101418),
            danger: RgbaColor::solid(0xFF99A4),
            canvas_bg: RgbaColor::solid(0x1B1B1B),
            flyout_bg: RgbaColor::solid(0x2C2C2C),
            flyout_border: RgbaColor::solid(0x404040),
        }
    }

    /// Opaque OLED fallback (identical to `oled()`, all surfaces `alpha == 1.0`).
    pub const fn opaque_oled() -> Self {
        Self::oled()
    }

    /// Returns every token role for exhaustive opacity verification on OLED/Opaque groups.
    pub fn all_tokens(self) -> [(&'static str, RgbaColor); 20] {
        [
            ("window_bg", self.window_bg),
            ("content_bg", self.content_bg),
            ("tile_bg", self.tile_bg),
            ("card_bg", self.card_bg),
            ("bar_bg", self.bar_bg),
            ("hover", self.hover),
            ("pressed", self.pressed),
            ("selection", self.selection),
            ("border", self.border),
            ("divider", self.divider),
            ("control_edge", self.control_edge),
            ("ink", self.ink),
            ("muted", self.muted),
            ("accent", self.accent),
            ("accent_text", self.accent_text),
            ("on_accent", self.on_accent),
            ("danger", self.danger),
            ("canvas_bg", self.canvas_bg),
            ("flyout_bg", self.flyout_bg),
            ("flyout_border", self.flyout_border),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::{CJK_FONT_FALLBACKS, ThemeTokens};

    fn check_contrast_group(name: &str, t: ThemeTokens, require_all_opaque: bool) {
        // Canvas and flyout MUST be opaque in every group (no wallpaper bleed or popup halo).
        assert!(
            (t.canvas_bg.a - 1.0).abs() < f32::EPSILON,
            "{name}: canvas_bg must be opaque"
        );
        assert!(
            (t.flyout_bg.a - 1.0).abs() < f32::EPSILON,
            "{name}: flyout_bg must be opaque"
        );

        if require_all_opaque {
            for (role, color) in t.all_tokens() {
                assert!(
                    (color.a - 1.0).abs() < f32::EPSILON,
                    "{name}: opaque group token `{role}` had alpha {}",
                    color.a
                );
            }
        }

        let painted_surfaces = [
            ("window_bg", t.window_bg),
            ("content_bg", t.content_bg.over(t.window_bg)),
            ("tile_bg", t.tile_bg.over(t.window_bg)),
            ("card_bg", t.card_bg.over(t.window_bg)),
            ("bar_bg", t.bar_bg.over(t.window_bg)),
            ("hover", t.hover.over(t.window_bg)),
            ("pressed", t.pressed.over(t.window_bg)),
            ("selection", t.selection.over(t.window_bg)),
            ("canvas_bg", t.canvas_bg),
            ("flyout_bg", t.flyout_bg),
        ];

        // Normal text roles >= 4.5:1 across all painted surfaces including canvas_bg.
        for (surf_name, bg) in painted_surfaces {
            for (fg_name, fg) in [
                ("ink", t.ink),
                ("muted", t.muted),
                ("accent_text", t.accent_text),
            ] {
                let ratio = fg.over(bg).contrast_ratio(bg);
                assert!(
                    ratio >= 4.5,
                    "{name}: {fg_name} on {surf_name} contrast {ratio:.2} < 4.5"
                );
            }
        }

        // Danger text on primary surfaces + canvas_bg >= 4.5:1.
        for (surf_name, bg) in [
            ("window_bg", t.window_bg),
            ("content_bg", t.content_bg.over(t.window_bg)),
            ("tile_bg", t.tile_bg.over(t.window_bg)),
            ("card_bg", t.card_bg.over(t.window_bg)),
            ("bar_bg", t.bar_bg.over(t.window_bg)),
            ("canvas_bg", t.canvas_bg),
            ("flyout_bg", t.flyout_bg),
        ] {
            let ratio = t.danger.over(bg).contrast_ratio(bg);
            assert!(
                ratio >= 4.5,
                "{name}: danger on {surf_name} contrast {ratio:.2} < 4.5"
            );
        }

        // on_accent over accent >= 4.5:1.
        let on_accent_ratio = t.on_accent.contrast_ratio(t.accent);
        assert!(
            on_accent_ratio >= 4.5,
            "{name}: on_accent on accent contrast {on_accent_ratio:.2} < 4.5"
        );

        // control_edge and accent focus ring >= 3.0:1 across all interactive surfaces (incl. hover, pressed, canvas_bg).
        for (surf_name, bg) in [
            ("window_bg", t.window_bg),
            ("content_bg", t.content_bg.over(t.window_bg)),
            ("tile_bg", t.tile_bg.over(t.window_bg)),
            ("card_bg", t.card_bg.over(t.window_bg)),
            ("bar_bg", t.bar_bg.over(t.window_bg)),
            ("hover", t.hover.over(t.window_bg)),
            ("pressed", t.pressed.over(t.window_bg)),
            ("canvas_bg", t.canvas_bg),
            ("flyout_bg", t.flyout_bg),
        ] {
            let edge_ratio = t.control_edge.over(bg).contrast_ratio(bg);
            assert!(
                edge_ratio >= 3.0,
                "{name}: control_edge on {surf_name} contrast {edge_ratio:.2} < 3.0"
            );
            let focus_ratio = t.accent.over(bg).contrast_ratio(bg);
            assert!(
                focus_ratio >= 3.0,
                "{name}: accent focus on {surf_name} contrast {focus_ratio:.2} < 3.0"
            );
        }
    }

    #[test]
    fn dual_chain_wcag_aa_contrast_across_all_six_terracotta_groups() {
        check_contrast_group("light", ThemeTokens::light(), false);
        check_contrast_group("dark", ThemeTokens::dark(), false);
        check_contrast_group("oled", ThemeTokens::oled(), true);
        check_contrast_group("opaque_light", ThemeTokens::opaque_light(), true);
        check_contrast_group("opaque_dark", ThemeTokens::opaque_dark(), true);
        check_contrast_group("opaque_oled", ThemeTokens::opaque_oled(), true);
    }

    #[test]
    fn simplified_chinese_fallback_precedes_japanese_faces() {
        let zh = CJK_FONT_FALLBACKS
            .iter()
            .position(|f| *f == "Microsoft YaHei UI")
            .expect("Microsoft YaHei UI must be present");
        let jp = CJK_FONT_FALLBACKS
            .iter()
            .position(|f| *f == "Yu Gothic UI")
            .expect("Yu Gothic UI must be present");
        assert!(zh < jp, "Microsoft YaHei UI must precede Yu Gothic UI");
    }
}
