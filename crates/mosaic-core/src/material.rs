//! R1 Windows Material Tier priority truth table (`DESIGN.md` & `ADR-0003`).
//!
//! Evaluates unconditional overrides first (High Contrast -> OLED Pure Black -> In-app Reduce
//! Transparency -> System Transparency Off -> Runtime Backdrop/Capture Failure -> OS build < 22621)
//! before applying Windows 11 system backdrops (`Mica`, `MicaAlt`, `Acrylic`) or `Solid`.

use serde::{Deserialize, Serialize};

use crate::theme::{ResolvedAppearance, ThemeMode, ThemeTokens};

/// Minimum Windows 11 22H2 build number supporting `DWMWA_SYSTEMBACKDROP_TYPE` (Mica / Mica Alt).
pub const WIN11_MICA_MIN_BUILD: u32 = 22621;

/// User backdrop preference (`DESIGN.md` / `ADR-0003`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackdropPreference {
    #[default]
    Mica,
    MicaAlt,
    Acrylic,
    Solid,
}

/// Host OS capabilities queried once at startup and refreshed on activation / setting change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OsCapabilities {
    /// Real OS build number via `RtlGetVersion` (`None` on non-Windows or unknown).
    pub windows_build: Option<u32>,
    pub high_contrast: bool,
    pub system_transparency_enabled: bool,
    pub system_dark_mode: bool,
    pub reduce_motion: bool,
}

impl Default for OsCapabilities {
    fn default() -> Self {
        Self {
            windows_build: None,
            high_contrast: false,
            system_transparency_enabled: true,
            system_dark_mode: false,
            reduce_motion: false,
        }
    }
}

/// Inputs to the R1 material resolution truth table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialInput {
    pub theme: ThemeMode,
    pub backdrop: BackdropPreference,
    pub in_app_reduce_transparency: bool,
    /// Set when applying a native backdrop or capture fails at runtime (`TKR-07`).
    pub runtime_backdrop_error: Option<String>,
    pub os: OsCapabilities,
}

/// Resolved effective window backdrop applied to GPUI `WindowBackgroundAppearance`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectiveBackdrop {
    Mica,
    MicaAlt,
    Acrylic,
    Opaque,
}

/// Typed structured reason when R1 unconditionally forces `Opaque` over a translucent backdrop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MaterialOverrideReason {
    HighContrast,
    OledPureBlack,
    InAppReduceTransparency,
    SystemTransparencyOff,
    RuntimeBackdropError(String),
    OsBuildBelowWin11,
}

impl MaterialOverrideReason {
    /// Stable diagnostic identifier for structured logging and tests.
    pub fn code(&self) -> &'static str {
        match self {
            Self::HighContrast => "high-contrast",
            Self::OledPureBlack => "oled-pure-black",
            Self::InAppReduceTransparency => "in-app-reduce-transparency",
            Self::SystemTransparencyOff => "system-transparency-off",
            Self::RuntimeBackdropError(_) => "runtime-backdrop-error",
            Self::OsBuildBelowWin11 => "os-build-below-22621",
        }
    }

    /// User-facing Simplified Chinese explanation for UI status surfaces.
    pub fn display_zh(&self) -> String {
        match self {
            Self::HighContrast => "系统已开启高对比度模式".to_owned(),
            Self::OledPureBlack => "OLED 纯黑模式强制不透明".to_owned(),
            Self::InAppReduceTransparency => "已开启应用内减弱透明效果".to_owned(),
            Self::SystemTransparencyOff => "Windows 系统已关闭透明效果".to_owned(),
            Self::RuntimeBackdropError(err) => format!("窗口材质应用失败（{err}）"),
            Self::OsBuildBelowWin11 => "当前系统版本不支持 Win11 Mica 材质".to_owned(),
        }
    }
}

/// Complete resolved material state driving window backdrop, `RootPlugin`, GPUI theme, and NSH theme.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedMaterial {
    pub appearance: ResolvedAppearance,
    pub backdrop: EffectiveBackdrop,
    /// `true` when `RootPlugin` must paint `transparent_black()`, `false` when it paints solid `window_bg`.
    pub root_transparent: bool,
    pub tokens: ThemeTokens,
    /// Typed reason when a requested translucent material was overridden to `Opaque`.
    pub override_reason: Option<MaterialOverrideReason>,
}

/// Lists honestly supported backdrop choices for the active Windows build (`ADR-0001` / `ADR-0003`).
pub fn supported_backdrops(windows_build: Option<u32>) -> &'static [BackdropPreference] {
    if windows_build.is_some_and(|b| b >= WIN11_MICA_MIN_BUILD) {
        &[
            BackdropPreference::Mica,
            BackdropPreference::MicaAlt,
            BackdropPreference::Acrylic,
            BackdropPreference::Solid,
        ]
    } else {
        &[BackdropPreference::Solid]
    }
}

/// Resolves active appearance polarity from user `ThemeMode` and OS dark mode.
pub fn resolve_appearance(theme: ThemeMode, system_dark_mode: bool) -> ResolvedAppearance {
    match theme {
        ThemeMode::Light => ResolvedAppearance::Light,
        ThemeMode::Dark => ResolvedAppearance::Dark,
        ThemeMode::Black => ResolvedAppearance::Oled,
        ThemeMode::System => {
            if system_dark_mode {
                ResolvedAppearance::Dark
            } else {
                ResolvedAppearance::Light
            }
        }
    }
}

fn opaque_tokens_for(appearance: ResolvedAppearance) -> ThemeTokens {
    match appearance {
        ResolvedAppearance::Light => ThemeTokens::opaque_light(),
        ResolvedAppearance::Dark => ThemeTokens::opaque_dark(),
        ResolvedAppearance::Oled => ThemeTokens::opaque_oled(),
    }
}

fn translucent_tokens_for(appearance: ResolvedAppearance) -> ThemeTokens {
    match appearance {
        ResolvedAppearance::Light => ThemeTokens::light(),
        ResolvedAppearance::Dark => ThemeTokens::dark(),
        ResolvedAppearance::Oled => ThemeTokens::oled(),
    }
}

fn opaque_fallback(
    appearance: ResolvedAppearance,
    reason: Option<MaterialOverrideReason>,
) -> ResolvedMaterial {
    ResolvedMaterial {
        appearance,
        backdrop: EffectiveBackdrop::Opaque,
        root_transparent: false,
        tokens: opaque_tokens_for(appearance),
        override_reason: reason,
    }
}

/// Evaluates the R1 priority truth table (first match wins).
pub fn resolve_material(input: &MaterialInput) -> ResolvedMaterial {
    let appearance = resolve_appearance(input.theme, input.os.system_dark_mode);

    // Priority 1: High Contrast unconditionally forces opaque Solid.
    if input.os.high_contrast {
        return opaque_fallback(appearance, Some(MaterialOverrideReason::HighContrast));
    }

    // Priority 2: OLED Pure Black unconditionally forces opaque Solid (#000000).
    if appearance == ResolvedAppearance::Oled {
        return opaque_fallback(appearance, Some(MaterialOverrideReason::OledPureBlack));
    }

    // Priority 3: In-app Reduce Transparency unconditionally forces opaque Solid.
    if input.in_app_reduce_transparency {
        return opaque_fallback(
            appearance,
            Some(MaterialOverrideReason::InAppReduceTransparency),
        );
    }

    // Priority 4: OS transparency effects disabled forces opaque Solid.
    if !input.os.system_transparency_enabled {
        return opaque_fallback(
            appearance,
            Some(MaterialOverrideReason::SystemTransparencyOff),
        );
    }

    // Priority 5: Runtime backdrop or capture application failure forces opaque Solid (`TKR-07`).
    if let Some(err) = &input.runtime_backdrop_error {
        return opaque_fallback(
            appearance,
            Some(MaterialOverrideReason::RuntimeBackdropError(err.clone())),
        );
    }

    // Priority 6: Windows 10 (< 22621) or non-Windows forces opaque Solid.
    if !input
        .os
        .windows_build
        .is_some_and(|build| build >= WIN11_MICA_MIN_BUILD)
    {
        return opaque_fallback(appearance, Some(MaterialOverrideReason::OsBuildBelowWin11));
    }

    // Priority 7: Windows 11 >= 22621 selected backdrop.
    match input.backdrop {
        BackdropPreference::Solid => opaque_fallback(appearance, None),
        BackdropPreference::Mica => ResolvedMaterial {
            appearance,
            backdrop: EffectiveBackdrop::Mica,
            root_transparent: true,
            tokens: translucent_tokens_for(appearance),
            override_reason: None,
        },
        BackdropPreference::MicaAlt => ResolvedMaterial {
            appearance,
            backdrop: EffectiveBackdrop::MicaAlt,
            root_transparent: true,
            tokens: translucent_tokens_for(appearance),
            override_reason: None,
        },
        BackdropPreference::Acrylic => ResolvedMaterial {
            appearance,
            backdrop: EffectiveBackdrop::Acrylic,
            root_transparent: true,
            tokens: translucent_tokens_for(appearance),
            override_reason: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BackdropPreference, EffectiveBackdrop, MaterialInput, MaterialOverrideReason,
        OsCapabilities, WIN11_MICA_MIN_BUILD, resolve_material, supported_backdrops,
    };
    use crate::theme::{ResolvedAppearance, ThemeMode, ThemeTokens};

    fn win11_input() -> MaterialInput {
        MaterialInput {
            theme: ThemeMode::Light,
            backdrop: BackdropPreference::Mica,
            in_app_reduce_transparency: false,
            runtime_backdrop_error: None,
            os: OsCapabilities {
                windows_build: Some(WIN11_MICA_MIN_BUILD),
                high_contrast: false,
                system_transparency_enabled: true,
                system_dark_mode: false,
                reduce_motion: false,
            },
        }
    }

    #[test]
    fn win11_resolves_mica_mica_alt_acrylic_and_solid() {
        let base = win11_input();
        let mica = resolve_material(&base);
        assert_eq!(mica.backdrop, EffectiveBackdrop::Mica);
        assert!(mica.root_transparent);
        assert_eq!(mica.tokens, ThemeTokens::light());
        assert_eq!(mica.override_reason, None);

        let mut alt = base.clone();
        alt.backdrop = BackdropPreference::MicaAlt;
        assert_eq!(resolve_material(&alt).backdrop, EffectiveBackdrop::MicaAlt);

        let mut acrylic = base.clone();
        acrylic.backdrop = BackdropPreference::Acrylic;
        assert_eq!(
            resolve_material(&acrylic).backdrop,
            EffectiveBackdrop::Acrylic
        );

        let mut solid = base;
        solid.backdrop = BackdropPreference::Solid;
        let res = resolve_material(&solid);
        assert_eq!(res.backdrop, EffectiveBackdrop::Opaque);
        assert!(!res.root_transparent);
        assert_eq!(res.tokens, ThemeTokens::opaque_light());
        assert_eq!(res.override_reason, None);
    }

    #[test]
    fn high_contrast_wins_over_everything() {
        let mut input = win11_input();
        input.theme = ThemeMode::Black;
        input.os.high_contrast = true;
        let res = resolve_material(&input);
        assert_eq!(res.backdrop, EffectiveBackdrop::Opaque);
        assert!(!res.root_transparent);
        assert_eq!(
            res.override_reason,
            Some(MaterialOverrideReason::HighContrast)
        );
    }

    #[test]
    fn oled_pure_black_forces_opaque_black() {
        let mut input = win11_input();
        input.theme = ThemeMode::Black;
        let res = resolve_material(&input);
        assert_eq!(res.appearance, ResolvedAppearance::Oled);
        assert_eq!(res.backdrop, EffectiveBackdrop::Opaque);
        assert!(!res.root_transparent);
        assert_eq!(res.tokens, ThemeTokens::opaque_oled());
        assert_eq!(
            res.override_reason,
            Some(MaterialOverrideReason::OledPureBlack)
        );
    }

    #[test]
    fn in_app_and_system_reduce_transparency_force_opaque() {
        let mut in_app = win11_input();
        in_app.in_app_reduce_transparency = true;
        let r1 = resolve_material(&in_app);
        assert_eq!(r1.backdrop, EffectiveBackdrop::Opaque);
        assert!(!r1.root_transparent);
        assert_eq!(
            r1.override_reason,
            Some(MaterialOverrideReason::InAppReduceTransparency)
        );

        let mut sys = win11_input();
        sys.os.system_transparency_enabled = false;
        let r2 = resolve_material(&sys);
        assert_eq!(r2.backdrop, EffectiveBackdrop::Opaque);
        assert!(!r2.root_transparent);
        assert_eq!(
            r2.override_reason,
            Some(MaterialOverrideReason::SystemTransparencyOff)
        );
    }

    #[test]
    fn runtime_backdrop_error_falls_back_to_opaque_with_matching_tokens() {
        let mut input = win11_input();
        input.theme = ThemeMode::Dark;
        input.runtime_backdrop_error = Some("DwmSetWindowAttribute E_INVALIDARG".to_owned());
        let res = resolve_material(&input);
        assert_eq!(res.appearance, ResolvedAppearance::Dark);
        assert_eq!(res.backdrop, EffectiveBackdrop::Opaque);
        assert!(!res.root_transparent);
        assert_eq!(res.tokens, ThemeTokens::opaque_dark());
        assert_eq!(
            res.override_reason,
            Some(MaterialOverrideReason::RuntimeBackdropError(
                "DwmSetWindowAttribute E_INVALIDARG".to_owned()
            ))
        );
        for (_, color) in res.tokens.all_tokens() {
            assert!((color.a - 1.0).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn windows_10_below_22621_forces_opaque_and_hides_win11_backdrops() {
        let mut input = win11_input();
        input.os.windows_build = Some(19045);
        let res = resolve_material(&input);
        assert_eq!(res.backdrop, EffectiveBackdrop::Opaque);
        assert!(!res.root_transparent);
        assert_eq!(
            res.override_reason,
            Some(MaterialOverrideReason::OsBuildBelowWin11)
        );
        assert_eq!(
            supported_backdrops(Some(19045)),
            &[BackdropPreference::Solid]
        );
        assert_eq!(supported_backdrops(Some(22621)).len(), 4);
    }
}
