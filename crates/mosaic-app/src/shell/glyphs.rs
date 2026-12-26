//! Match real, visible GPUI sprites to their control in the frame under test.
//! GPUI exposes the painted scene but not its atlas lookup. Transparent reference
//! sprites in the same window identify atlas tiles; they never count as evidence.
use std::{
    borrow::Cow,
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex},
};

use gpui_kit::{
    App, Bounds, Context, DevicePixels, Font, FontId, FontMetrics, FontRun, FontWeight, Global,
    GlyphId, Hsla, IntoElement, LineLayout, Pixels, PlatformTextSystem, Render, RenderGlyphParams,
    Result, SUBPIXEL_VARIANTS_X, SUBPIXEL_VARIANTS_Y, ShapedGlyphs, Size, Styled as _,
    TextRenderingMode, Window, base::RootPlugin, canvas, point, px, test::TestWindowExt as _,
};

pub(super) struct Label<'a> {
    text: &'a str,
    em: f32,
    control: Option<&'static str>,
    family: Option<&'a str>,
    readout: Option<FontWeight>,
    visible: bool,
}

pub(super) fn label(text: &str, em: f32) -> Label<'_> {
    Label {
        text,
        em,
        control: None,
        family: None,
        readout: None,
        visible: true,
    }
}

impl<'a> Label<'a> {
    pub(super) fn at(mut self, id: &'static str) -> Self {
        self.control = Some(id);
        self
    }

    pub(super) fn family(mut self, name: &'a str) -> Self {
        self.family = Some(name);
        self
    }

    pub(super) fn readout(mut self, weight: FontWeight) -> Self {
        self.readout = Some(weight);
        self
    }

    pub(super) fn hidden(mut self) -> Self {
        self.visible = false;
        self
    }

    fn matches_font(&self, font: &Font) -> bool {
        self.family.is_none_or(|name| font.family.as_ref() == name)
            && self.readout.is_none_or(|weight| {
                font.weight == weight
                    && font
                        .features
                        .tag_value_list()
                        .iter()
                        .any(|(tag, enabled)| tag.as_ref() == "tnum" && *enabled == 1)
                    && font.fallbacks.as_ref().is_some_and(|f| {
                        f.0.first().is_some_and(|name| name == "Microsoft YaHei UI")
                    })
            })
    }
}

struct Run {
    size: Pixels,
    requested: Box<[FontRun]>,
    glyphs: Range<usize>,
}

impl Run {
    fn matches(&self, label: &Label<'_>, fonts: &HashMap<FontId, Font>) -> bool {
        (self.size - px(label.em)).abs() < px(0.01)
            && self
                .requested
                .iter()
                .all(|run| label.matches_font(&fonts[&run.font_id]))
    }
}

struct Glyph {
    original: GlyphId,
    variants: Vec<RenderGlyphParams>,
}

// Keep the requested face and whole label distinct even when DirectWrite
// resolves multiple controls to the very same CJK fallback glyph. Only GPUI's
// cache key changes; DirectWrite still receives the original glyph and metrics.
const TAG: u32 = 1 << 31;

fn tag(index: usize) -> GlyphId {
    GlyphId(TAG + index as u32)
}

#[derive(Default)]
struct Registry {
    lines: HashMap<String, Vec<Run>>,
    glyphs: Vec<Glyph>,
    fonts: HashMap<FontId, Font>,
}

pub(super) struct Glyphs {
    system: Arc<dyn PlatformTextSystem>,
    registry: Mutex<Registry>,
}

struct References(Vec<RenderGlyphParams>);
impl Global for References {}

pub(super) struct AtlasProbe;
impl RootPlugin for AtlasProbe {}

impl Render for AtlasProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            |_, _, window, cx| {
                let Some(references) = cx.try_global::<References>() else {
                    return;
                };
                for (index, params) in references.0.iter().enumerate() {
                    // Reproduce the exact subpixel key at a safe interior position.
                    let origin = point(
                        px(80. + params.subpixel_variant.x as f32 / SUBPIXEL_VARIANTS_X as f32),
                        px(80. + params.subpixel_variant.y as f32 / SUBPIXEL_VARIANTS_Y as f32),
                    ) / window.scale_factor();
                    // A transparent marker's hue encodes its index, independent
                    // of draw order. The headless renderer retains both fields.
                    let mut marker = Hsla::default().alpha(0.);
                    marker.h = (index + 1) as f32 / 65536.;
                    window
                        .paint_glyph(
                            origin,
                            params.font_id,
                            params.glyph_id,
                            params.font_size,
                            marker,
                        )
                        .unwrap();
                }
            },
        )
        .size_full()
    }
}

impl Glyphs {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self {
            system: gpui_kit::platform::current_text_system(),
            registry: Mutex::default(),
        })
    }

    #[track_caller]
    pub(super) fn surface(&self, vcx: &mut gpui_kit::VisualTestContext, labels: &[Label<'_>]) {
        vcx.update(|window, cx| self.check(window, cx, labels));
    }

    #[track_caller]
    pub(super) fn check(&self, window: &mut Window, cx: &mut App, labels: &[Label<'_>]) {
        let mut references = Vec::new();
        {
            let registry = self.registry.lock().unwrap();
            for label in labels {
                for run in registry.lines.get(label.text).into_iter().flatten() {
                    if run.matches(label, &registry.fonts) {
                        for glyph in &registry.glyphs[run.glyphs.clone()] {
                            references.extend(
                                glyph
                                    .variants
                                    .iter()
                                    .filter(|p| p.font_size == run.size && glyph.original.0 != 0)
                                    .cloned(),
                            );
                        }
                    }
                }
            }
        }
        // Snapshot the production frame *before* calibration, including the
        // current masks and control positions. No reference can satisfy a check.
        let scene = window.painted_scene();
        let painted: Vec<_> = scene
            .monochrome_sprites
            .iter()
            .map(|s| (s.tile, s.color, s.bounds, s.content_mask.bounds))
            .chain(
                scene
                    .subpixel_sprites
                    .iter()
                    .map(|s| (s.tile, s.color, s.bounds, s.content_mask.bounds)),
            )
            .filter(|(_, color, bounds, mask)| color.a > 0. && mask.contains(&bounds.center()))
            .map(|(tile, _, bounds, _)| ((tile.texture_id, tile.tile_id.0), bounds.center()))
            .collect();
        let regions: Vec<_> = labels
            .iter()
            .map(|label| {
                label
                    .control
                    .map(|id| window.find(id).bounds())
                    .unwrap_or_else(|| Bounds::new(Default::default(), window.viewport_size()))
                    .scale(window.scale_factor())
            })
            .collect();
        cx.set_global(References(references));
        window.render_frame(cx);
        let references = cx.remove_global::<References>().0;
        let scene = window.painted_scene();
        let mut tiles = HashMap::new();
        for (tile, color) in scene
            .monochrome_sprites
            .iter()
            .map(|s| (s.tile, s.color))
            .chain(scene.subpixel_sprites.iter().map(|s| (s.tile, s.color)))
        {
            let index = (color.h * 65536.) as usize;
            if color.a == 0. && (1..=references.len()).contains(&index) {
                tiles.insert(
                    (tile.texture_id, tile.tile_id.0),
                    references[index - 1].glyph_id,
                );
            }
        }
        for (label, bounds) in labels.iter().zip(regions) {
            let registry = self.registry.lock().unwrap();
            let found = registry
                .lines
                .get(label.text)
                .into_iter()
                .flatten()
                .any(|run| {
                    run.matches(label, &registry.fonts)
                        && !run.glyphs.is_empty()
                        && run.glyphs.clone().all(|index| {
                            painted.iter().any(|(tile, center)| {
                                bounds.contains(center) && tiles.get(tile) == Some(&tag(index))
                            })
                        })
                });
            drop(registry);
            assert_eq!(
                found,
                label.visible,
                "{} at {}px in {:?}, family {:?}, bounds {bounds:?}; {} reference tiles",
                label.text,
                label.em,
                label.control,
                label.family,
                tiles.len()
            );
        }
    }

    fn original(&self, id: GlyphId) -> GlyphId {
        if id.0 < TAG {
            id
        } else {
            self.registry.lock().unwrap().glyphs[(id.0 - TAG) as usize].original
        }
    }
}

impl PlatformTextSystem for Glyphs {
    fn layout_line(&self, text: &str, size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut line = self.system.layout_line(text, size, runs);
        if runs.is_empty() {
            return line;
        }
        let mut registry = self.registry.lock().unwrap();
        let Registry { lines, glyphs, .. } = &mut *registry;
        // Reuse tags across reflows so a warm atlas and a cold atlas exercise
        // exactly the same path. Spaces advance the pen without painting ink.
        let cached = lines.get(text).and_then(|candidates| {
            candidates
                .iter()
                .find(|run| run.size == size && run.requested.as_ref() == runs)
        });
        let start = cached.map_or(glyphs.len(), |run| run.glyphs.start);
        let mut index = start;
        for run in &mut line.runs {
            let mut shaped = std::mem::take(&mut run.glyphs).into_vec();
            for g in &mut shaped {
                if text.as_bytes()[g.index].is_ascii_whitespace() {
                    continue;
                }
                if cached.is_none() {
                    glyphs.push(Glyph {
                        original: g.id,
                        variants: Vec::new(),
                    });
                } else {
                    assert_eq!(glyphs[index].original, g.id);
                }
                g.id = tag(index);
                index += 1;
            }
            run.glyphs = ShapedGlyphs::from_vec(shaped);
        }
        if cached.is_none() {
            lines.entry(text.to_owned()).or_default().push(Run {
                size,
                requested: runs.into(),
                glyphs: start..index,
            });
        }
        line
    }

    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> Result<(Size<DevicePixels>, Vec<u8>)> {
        let mut real = params.clone();
        if params.glyph_id.0 >= TAG {
            let mut registry = self.registry.lock().unwrap();
            let glyph = &mut registry.glyphs[(params.glyph_id.0 - TAG) as usize];
            real.glyph_id = glyph.original;
            if !glyph.variants.contains(params) {
                glyph.variants.push(params.clone());
            }
        }
        self.system.rasterize_glyph(&real, bounds)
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
        self.registry.lock().unwrap().fonts.insert(id, font.clone());
        Ok(id)
    }
    fn font_metrics(&self, font: FontId) -> FontMetrics {
        self.system.font_metrics(font)
    }
    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> Result<Bounds<f32>> {
        self.system.typographic_bounds(font, self.original(glyph))
    }
    fn advance(&self, font: FontId, glyph: GlyphId) -> Result<Size<f32>> {
        self.system.advance(font, self.original(glyph))
    }
    fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
        self.system.glyph_for_char(font, ch)
    }
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> Result<Bounds<DevicePixels>> {
        let mut real = params.clone();
        real.glyph_id = self.original(params.glyph_id);
        self.system.glyph_raster_bounds(&real)
    }
    fn recommended_rendering_mode(&self, font: FontId, size: Pixels) -> TextRenderingMode {
        self.system.recommended_rendering_mode(font, size)
    }
    fn glyph_dilation_for_color(&self, color: Hsla) -> u8 {
        self.system.glyph_dilation_for_color(color)
    }
}
