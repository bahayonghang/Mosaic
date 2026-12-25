//! Single-source theme projection from `mosaic_core::theme::ThemeTokens` to both GPUI Kit
//! (`gpui_kit::component::Theme`) and Embedded NSH Surfaces (`nsh_platform_gpui::Theme`).

use gpui_kit::{
    App, Hsla,
    component::{Theme as GpuiTheme, ThemeMode as GpuiThemeMode},
    px,
};
use mosaic_core::{
    material::ResolvedMaterial,
    theme::{
        BODY_PX, CODE_PX, RADIUS_CARD, RADIUS_CONTROL, ResolvedAppearance, RgbaColor, ThemeTokens,
    },
};
use nsh_platform_gpui::{AdaptiveColor, Appearance as NshAppearance, Theme as NshTheme};

/// Converts an authoritative `RgbaColor` into GPUI `Hsla`.
pub fn to_gpui_hsla(c: RgbaColor) -> Hsla {
    let [h, s, l, a] = c.to_hsla();
    gpui_kit::Hsla { h, s, l, a }
}

/// Converts an authoritative `RgbaColor` into NSH `Hsla` channel-for-channel.
pub fn to_nsh_hsla(c: RgbaColor) -> nsh_platform_gpui::Hsla {
    let [h, s, l, a] = c.to_hsla();
    nsh_platform_gpui::Hsla { h, s, l, a }
}

/// Maps `ResolvedAppearance` to GPUI Kit's light/dark polarity.
pub fn to_gpui_mode(appearance: ResolvedAppearance) -> GpuiThemeMode {
    if appearance.is_dark() {
        GpuiThemeMode::Dark
    } else {
        GpuiThemeMode::Light
    }
}

/// Maps `ResolvedAppearance` to NSH's light/dark appearance.
pub fn to_nsh_appearance(appearance: ResolvedAppearance) -> NshAppearance {
    if appearance.is_dark() {
        NshAppearance::Dark
    } else {
        NshAppearance::Light
    }
}

/// Installs the resolved `style:native-glass (terracotta)` tokens into GPUI Kit's global `Theme`.
///
/// Mode switching happens first so `Theme::edit`'s mode reload never overwrites custom tokens,
/// followed by `apply_semantic_tokens`, `theme.shadow = false`, and opaque popover overrides.
pub fn apply_to_gpui_theme(
    resolved: &ResolvedMaterial,
    ui_font: &str,
    mono_font: &str,
    cx: &mut App,
) {
    let target_mode = to_gpui_mode(resolved.appearance);
    if GpuiTheme::global(cx).mode != target_mode {
        GpuiTheme::update(cx, |theme| {
            theme.mode = target_mode;
        });
    }

    let t = resolved.tokens;
    let ui_font = ui_font.to_owned();
    let mono_font = mono_font.to_owned();
    GpuiTheme::update(cx, |theme| {
        let mut sem = theme.semantic_tokens();
        sem.colors.background = to_gpui_hsla(t.window_bg);
        sem.colors.foreground = to_gpui_hsla(t.ink);
        sem.colors.surface = to_gpui_hsla(t.flyout_bg);
        sem.colors.surface_foreground = to_gpui_hsla(t.ink);
        sem.colors.primary = to_gpui_hsla(t.accent);
        sem.colors.primary_foreground = to_gpui_hsla(t.on_accent);
        sem.colors.secondary = to_gpui_hsla(t.tile_bg.over(t.window_bg));
        sem.colors.secondary_foreground = to_gpui_hsla(t.ink);
        sem.colors.muted = to_gpui_hsla(t.content_bg.over(t.window_bg));
        sem.colors.muted_foreground = to_gpui_hsla(t.muted);
        sem.colors.accent = to_gpui_hsla(t.hover.over(t.window_bg));
        sem.colors.accent_foreground = to_gpui_hsla(t.ink);
        sem.colors.destructive = to_gpui_hsla(t.danger);
        sem.colors.destructive_foreground = to_gpui_hsla(t.on_accent);
        sem.colors.border = to_gpui_hsla(t.border.over(t.window_bg));
        sem.colors.input = to_gpui_hsla(t.control_edge.over(t.window_bg));
        sem.colors.ring = to_gpui_hsla(t.accent);
        sem.colors.selection = to_gpui_hsla(t.selection);

        sem.radius.md = px(RADIUS_CONTROL);
        sem.radius.lg = px(RADIUS_CARD);
        sem.typography.sans = ui_font.into();
        sem.typography.mono = mono_font.into();
        sem.typography.md.size = px(BODY_PX);
        sem.typography.mono_md.size = px(CODE_PX);
        sem.shadow.sm.clear();
        sem.shadow.md.clear();
        sem.shadow.lg.clear();

        theme.apply_semantic_tokens(&sem);
        theme.shadow = false;
        theme.colors.title_bar = to_gpui_hsla(t.bar_bg);
        theme.colors.title_bar_border = to_gpui_hsla(t.divider);
        theme.colors.popover = to_gpui_hsla(t.flyout_bg);
        theme.colors.popover_foreground = to_gpui_hsla(t.ink);
    });
}

/// Projects `ThemeTokens` into an `nsh_platform_gpui::Theme` so every Embedded NSH Surface
/// renders channel-for-channel identical colours, radii, and fonts to the GPUI Kit host.
pub fn to_nsh_theme(tokens: ThemeTokens, ui_font: &str, mono_font: &str) -> NshTheme {
    let mut nsh = NshTheme::default();
    let card = tokens.card_bg.over(tokens.window_bg);
    let tile = tokens.tile_bg.over(tokens.window_bg);
    let content = tokens.content_bg.over(tokens.window_bg);
    let hover = tokens.hover.over(tokens.window_bg);
    let border = tokens.border.over(tokens.window_bg);
    let control_edge = tokens.control_edge.over(tokens.window_bg);

    for (name, c) in [
        ("background", tokens.canvas_bg),
        ("foreground", tokens.ink),
        ("card", card),
        ("card-foreground", tokens.ink),
        ("popover", tokens.flyout_bg),
        ("popover-foreground", tokens.ink),
        ("primary", tokens.accent),
        ("primary-foreground", tokens.on_accent),
        ("secondary", tile),
        ("secondary-foreground", tokens.ink),
        ("muted", content),
        ("muted-foreground", tokens.muted),
        ("accent", hover),
        ("accent-foreground", tokens.ink),
        ("destructive", tokens.danger),
        ("border", border),
        ("input", control_edge),
        ("ring", tokens.accent),
        ("sidebar", tokens.bar_bg.over(tokens.window_bg)),
        ("sidebar-foreground", tokens.ink),
        ("sidebar-primary", tokens.accent),
        ("sidebar-primary-foreground", tokens.on_accent),
        ("sidebar-accent", tokens.selection.over(tokens.window_bg)),
        ("sidebar-accent-foreground", tokens.ink),
        ("sidebar-border", tokens.divider.over(tokens.window_bg)),
        ("sidebar-ring", tokens.accent),
    ] {
        nsh.set_color(name, AdaptiveColor::from(to_nsh_hsla(c)));
    }
    nsh.set_number("radius", RADIUS_CONTROL);
    nsh.set_font(nsh_core::element::FONT_SANS, ui_font.to_owned());
    nsh.set_font(nsh_core::element::FONT_MONO, mono_font.to_owned());
    nsh
}

#[cfg(test)]
mod tests {
    use super::{to_gpui_hsla, to_nsh_hsla, to_nsh_theme};
    use mosaic_core::theme::{ThemeTokens, UI_FONT_CANDIDATES};

    #[test]
    fn gpui_and_nsh_hsla_channels_match_identically_across_all_six_groups() {
        for tokens in [
            ThemeTokens::light(),
            ThemeTokens::dark(),
            ThemeTokens::oled(),
            ThemeTokens::opaque_light(),
            ThemeTokens::opaque_dark(),
            ThemeTokens::opaque_oled(),
        ] {
            for role in [
                tokens.window_bg,
                tokens.canvas_bg,
                tokens.flyout_bg,
                tokens.ink,
                tokens.muted,
                tokens.accent,
                tokens.on_accent,
                tokens.danger,
            ] {
                let g = to_gpui_hsla(role);
                let n = to_nsh_hsla(role);
                assert!((g.h - n.h).abs() < 1e-6);
                assert!((g.s - n.s).abs() < 1e-6);
                assert!((g.l - n.l).abs() < 1e-6);
                assert!((g.a - n.a).abs() < 1e-6);
            }

            let nsh = to_nsh_theme(tokens, UI_FONT_CANDIDATES[0], "Consolas");
            assert_eq!(nsh.primary.light, to_nsh_hsla(tokens.accent));
            assert_eq!(nsh.foreground.light, to_nsh_hsla(tokens.ink));
            assert_eq!(nsh.background.light, to_nsh_hsla(tokens.canvas_bg));
            assert_eq!(nsh.popover.light, to_nsh_hsla(tokens.flyout_bg));
        }
    }
}
