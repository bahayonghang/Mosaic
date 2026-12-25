//! GPUI Kit `RootPlugin` applying verified Windows CJK `FontFallbacks`, global `tnum`, desktop
//! `line_height`, and dynamic `transparent_black()` vs opaque `window_bg` root fill (`gpui-windows.md`).

use std::sync::LazyLock;

use gpui_kit::{
    App, Context, Div, Empty, FontFallbacks, FontFeatureTag, FontFeatures, Global, IntoElement,
    Refineable as _, Render, Stateful, StyleRefinement, Styled, Window, base::RootPlugin, relative,
    transparent_black,
};
use mosaic_core::{
    material::ResolvedMaterial,
    theme::{BODY_LINE_HEIGHT, CJK_FONT_FALLBACKS},
};

use crate::theme_bridge::to_gpui_hsla;

/// Global active material & verified CJK fallback state read by [`MosaicRootPlugin`].
#[derive(Clone)]
pub struct ActiveMaterialGlobal {
    pub resolved: ResolvedMaterial,
    pub cjk_fallbacks: Vec<String>,
}

impl Global for ActiveMaterialGlobal {}

/// Presentation plugin mounted on `gpui_kit::base::Root`.
pub struct MosaicRootPlugin;

impl MosaicRootPlugin {
    pub fn build(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self
    }
}

impl Render for MosaicRootPlugin {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl RootPlugin for MosaicRootPlugin {
    fn style(&self, surface: &mut Stateful<Div>, _window: &mut Window, cx: &mut App) {
        static TNUM_FEATURES: LazyLock<FontFeatures> = LazyLock::new(|| {
            FontFeatures::new([(
                FontFeatureTag::new(*b"tnum").expect("valid OpenType tnum tag"),
                1,
            )])
        });

        let mut refinement = StyleRefinement::default().line_height(relative(BODY_LINE_HEIGHT));
        let fallbacks: Vec<String> = if let Some(active) = cx.try_global::<ActiveMaterialGlobal>() {
            let bg = if active.resolved.root_transparent {
                transparent_black()
            } else {
                to_gpui_hsla(active.resolved.tokens.window_bg)
            };
            refinement = refinement
                .bg(bg)
                .text_color(to_gpui_hsla(active.resolved.tokens.ink));
            if active.cjk_fallbacks.is_empty() {
                CJK_FONT_FALLBACKS.iter().map(|s| (*s).to_owned()).collect()
            } else {
                active.cjk_fallbacks.clone()
            }
        } else {
            CJK_FONT_FALLBACKS.iter().map(|s| (*s).to_owned()).collect()
        };

        refinement.text.font_fallbacks = Some(FontFallbacks::from_fonts(fallbacks));
        refinement.text.font_features = Some(TNUM_FEATURES.clone());

        surface.style().refine(&refinement);
    }

    fn has_open_layers(&self, _cx: &App) -> bool {
        false
    }
}
