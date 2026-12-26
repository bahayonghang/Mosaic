//! Observe actual platform shaping AND glyph rasterization. A width probe alone
//! or an accessible name on an icon cannot satisfy these assertions.
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

use gpui_kit::{
    Bounds, DevicePixels, Font, FontId, FontMetrics, FontRun, GlyphId, Hsla, LineLayout, Pixels,
    PlatformTextSystem, RenderGlyphParams, Result, Size, TextRenderingMode, px,
};

struct Run {
    text: String,
    size: Pixels,
    glyphs: Vec<(FontId, GlyphId)>,
    requested: FontId,
}

pub(super) struct Glyphs {
    system: Arc<dyn PlatformTextSystem>,
    lines: Mutex<Vec<Run>>,
    fonts: Mutex<HashMap<FontId, Font>>,
    painted: Mutex<HashSet<(Pixels, FontId, GlyphId)>>,
}

impl Glyphs {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            system: gpui_kit::platform::current_text_system(),
            lines: Mutex::default(),
            fonts: Mutex::default(),
            painted: Mutex::default(),
        })
    }

    #[track_caller]
    pub(super) fn assert_readout_font(
        &self,
        text: &str,
        family: &str,
        weight: gpui_kit::FontWeight,
    ) {
        let lines = self.lines.lock().unwrap();
        let fonts = self.fonts.lock().unwrap();
        let found = lines.iter().filter(|line| line.text == text).any(|line| {
            let font = &fonts[&line.requested];
            font.weight == weight
                && font.family.as_ref() == family
                && font
                    .features
                    .tag_value_list()
                    .iter()
                    .any(|(tag, enabled)| tag.as_ref() == "tnum" && *enabled == 1)
                && font
                    .fallbacks
                    .as_ref()
                    .is_some_and(|f| f.0.first().is_some_and(|name| name == "Microsoft YaHei UI"))
        });
        drop(fonts);
        drop(lines);
        assert!(found, "missing tabular {text} in the {family}/CJK stack");
    }

    #[track_caller]
    pub(super) fn assert_painted(&self, text: &str, em: f32) {
        self.assert_painted_in(text, em, None);
    }

    #[track_caller]
    pub(super) fn assert_painted_in(&self, text: &str, em: f32, family: Option<&str>) {
        let sizes = {
            let lines = self.lines.lock().unwrap();
            let fonts = self.fonts.lock().unwrap();
            let painted = self.painted.lock().unwrap();
            let matching = lines.iter().filter(|line| {
                line.text == text
                    && family.is_none_or(|name| fonts[&line.requested].family.as_ref() == name)
            });
            if matching.clone().any(|line| {
                (line.size - px(em)).abs() < px(0.01)
                    && !line.glyphs.is_empty()
                    && line
                        .glyphs
                        .iter()
                        .all(|&(font, glyph)| painted.contains(&(line.size, font, glyph)))
            }) {
                return;
            }
            matching.map(|line| line.size).collect::<Vec<_>>()
        };
        panic!("missing glyphs for {text} in {family:?} at {em}px; shaped sizes: {sizes:?}");
    }
}

impl PlatformTextSystem for Glyphs {
    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        let line = self.system.layout_line(text, size, runs);
        let glyphs = line
            .runs
            .iter()
            .flat_map(|r| {
                // Spaces advance the pen but produce no raster request.
                r.glyphs
                    .iter()
                    .filter(|g| !text.as_bytes()[g.index].is_ascii_whitespace())
                    .map(|g| (r.font_id, g.id))
            })
            .collect();
        if let Some(first) = runs.first() {
            self.lines.lock().unwrap().push(Run {
                text: text.to_owned(),
                size,
                glyphs,
                requested: first.font_id,
            });
        }
        line
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        let result = self.system.rasterize_glyph(params, bounds)?;
        self.painted
            .lock()
            .unwrap()
            .insert((params.font_size, params.font_id, params.glyph_id));
        Ok(result)
    }

    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> Result<()> {
        self.system.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        // Bound discovery to a fixed Windows fixture; keep real shaping and rasterization.
        ["Segoe UI", "Microsoft YaHei UI", "Arial", "Consolas"]
            .map(String::from)
            .into()
    }
    fn font_id(&self, font: &Font) -> Result<FontId> {
        let id = self.system.font_id(font)?;
        self.fonts.lock().unwrap().insert(id, font.clone());
        Ok(id)
    }
    fn font_metrics(&self, font: FontId) -> FontMetrics {
        self.system.font_metrics(font)
    }
    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> Result<Bounds<f32>> {
        self.system.typographic_bounds(font, glyph)
    }
    fn advance(&self, font: FontId, glyph: GlyphId) -> Result<Size<f32>> {
        self.system.advance(font, glyph)
    }
    fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
        self.system.glyph_for_char(font, ch)
    }
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        self.system.glyph_raster_bounds(params)
    }
    fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
        self.system.recommended_rendering_mode(font, size)
    }
    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.system.glyph_dilation_for_color(color)
    }
}
