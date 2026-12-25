//! GPUI Kit `RootPlugin` applying Windows CJK `FontFallbacks`, global `tnum`, desktop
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

/// Global active material state read by [`MosaicRootPlugin`] on every root render.
#[derive(Clone)]
pub struct ActiveMaterialGlobal(pub ResolvedMaterial);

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
        let mut refinement = StyleRefinement::default().line_height(relative(BODY_LINE_HEIGHT));
        if let Some(active) = cx.try_global::<ActiveMaterialGlobal>() {
            let bg = if active.0.root_transparent {
                transparent_black()
            } else {
                to_gpui_hsla(active.0.tokens.window_bg)
            };
            refinement = refinement
                .bg(bg)
                .text_color(to_gpui_hsla(active.0.tokens.ink));
        }

        static TNUM_FEATURES: LazyLock<FontFeatures> = LazyLock::new(|| {
            FontFeatures::new([(
                FontFeatureTag::new(*b"tnum").expect("valid OpenType tnum tag"),
                1,
            )])
        });

        refinement.text.font_fallbacks = Some(FontFallbacks::from_fonts(
            CJK_FONT_FALLBACKS.iter().map(|s| (*s).to_owned()).collect(),
        ));
        refinement.text.font_features = Some(TNUM_FEATURES.clone());

        surface.style().refine(&refinement);
    }

    fn has_open_layers(&self, _cx: &App) -> bool {
        false
    }
}
