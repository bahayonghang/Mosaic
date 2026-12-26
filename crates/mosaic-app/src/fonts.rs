//! Session-local font choices. Only the requested name belongs in settings;
//! both text engines consume the same resolved primary and ordered fallbacks.

use gpui_kit::{FontWeight, TextSystem, font};
use mosaic_core::settings::normalize_font_family;
#[cfg(windows)]
use mosaic_core::windows_os::direct_write;

pub(crate) struct UiFonts {
    system: String,
    cjk: Vec<String>,
    mono: String,
    families: Option<Vec<String>>,
    custom: Option<(String, Vec<String>)>,
    diagnostics: String,
}

const LATIN: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const CHINESE: &str = "设置字体与大小导出中文";

struct Coverage {
    missing_chinese: bool,
    missing_latin: bool,
    single_weight: bool,
}

impl Coverage {
    // GPUI's Windows IDs identify requests, not physical faces. They cannot
    // distinguish a single weight or a missing character mapped to .notdef.
    #[cfg(windows)]
    fn local(set: &direct_write::LocalFonts, family: &str) -> Option<Self> {
        let face = set.coverage(family, CHINESE, LATIN)?;
        Self::usable(face.chinese, face.latin, face.single_weight)
    }

    fn usable(chinese: bool, latin: bool, single_weight: bool) -> Option<Self> {
        (chinese || latin).then_some(Self {
            missing_chinese: !chinese,
            missing_latin: !latin,
            single_weight,
        })
    }
}

impl UiFonts {
    pub(crate) fn new(system: String, cjk: Vec<String>, mono: String) -> Self {
        #[cfg(windows)]
        let cjk = direct_write::with_localized_names(cjk);
        let mut fonts = Self {
            system,
            cjk,
            mono,
            families: None,
            custom: None,
            diagnostics: String::new(),
        };
        fonts.describe(None, None);
        fonts
    }

    pub(crate) fn ui(&self) -> &str {
        self.custom.as_ref().map_or(&self.system, |(name, _)| name)
    }

    pub(crate) fn fallbacks(&self) -> &[String] {
        self.custom.as_ref().map_or(&self.cjk, |(_, stack)| stack)
    }

    pub(crate) fn mono(&self) -> &str {
        &self.mono
    }

    pub(crate) fn diagnostics(&self) -> &str {
        &self.diagnostics
    }

    // Called on the background executor, never on layout, paint or search.
    // Resolve only the selected family through GPUI: resolving every candidate
    // would retain every face in GPUI and log names on a failed lookup.
    pub(crate) fn installed(text: &TextSystem) -> Vec<String> {
        #[cfg(windows)]
        let Some(set) = direct_write::local_fonts() else {
            return Vec::new();
        };
        let mut names = text.all_font_names();
        names.retain(|name| {
            if normalize_font_family(name) != Some(name.as_str()) {
                return false;
            }
            #[cfg(windows)]
            {
                Coverage::local(&set, name).is_some()
            }
            #[cfg(not(windows))]
            {
                probe(text, name).is_some()
            }
        });
        names
    }

    pub(crate) fn cached_families(&self) -> Option<&[String]> {
        self.families.as_deref()
    }

    pub(crate) fn set_families(&mut self, families: Vec<String>) {
        self.families = Some(families);
    }

    pub(crate) fn select(&mut self, requested: Option<&str>, text: &TextSystem) {
        self.select_with(requested, |family| probe(text, family));
    }

    fn select_with(
        &mut self,
        requested: Option<&str>,
        probe: impl FnOnce(&str) -> Option<Coverage>,
    ) {
        let requested = requested.and_then(normalize_font_family);
        self.custom = None;
        let coverage = requested.and_then(|family| {
            // Startup probes only the persisted name. Once the picker has
            // opened, never attempt to resolve a name absent from its list.
            if self
                .cached_families()
                .is_some_and(|names| !names.iter().any(|name| name.eq_ignore_ascii_case(family)))
            {
                return None;
            }
            let coverage = probe(family)?;
            let mut stack = self.cjk.clone();
            stack.retain(|name| !name.eq_ignore_ascii_case(family));
            if !self.system.eq_ignore_ascii_case(family) {
                if coverage.missing_latin {
                    stack.retain(|name| name != &self.system);
                    stack.insert(0, self.system.clone());
                } else if !stack.contains(&self.system) {
                    stack.push(self.system.clone());
                }
            }
            self.custom = Some((family.to_owned(), stack));
            Some(coverage)
        });
        self.describe(requested, coverage);
    }

    fn describe(&mut self, requested: Option<&str>, coverage: Option<Coverage>) {
        let unavailable = if requested.is_some() && coverage.is_none() {
            "（不可用，已回退）"
        } else {
            ""
        };
        let weight = if coverage.as_ref().is_some_and(|face| face.single_weight) {
            "（正文和强调使用单一字重）"
        } else {
            ""
        };
        let chinese = if coverage.as_ref().is_some_and(|face| face.missing_chinese) {
            "中文缺字回退"
        } else {
            "中文后备"
        };
        self.diagnostics = format!(
            "首选：{}{unavailable} · 实际：{}{weight} · {chinese}：{} · 等宽：{}",
            requested.unwrap_or("系统默认"),
            self.ui(),
            self.cjk
                .iter()
                .find(|name| !name.eq_ignore_ascii_case(self.ui()) && *name != "Segoe UI Symbol")
                .map_or("系统默认", String::as_str),
            self.mono,
        );
        if coverage.is_some_and(|face| face.missing_latin) {
            self.diagnostics.push_str(" · 西文和数字回退：");
            self.diagnostics.push_str(&self.system);
        }
    }
}

fn probe(text: &TextSystem, family: &str) -> Option<Coverage> {
    #[cfg(windows)]
    let coverage = Coverage::local(&direct_write::local_fonts()?, family)?;

    let mut query = font(family.to_owned());
    let normal = text.resolve_font(&query);
    query.weight = FontWeight::SEMIBOLD;
    let emphasis = text.resolve_font(&query);
    for id in [normal, emphasis] {
        if !text
            .get_font_for_id(id)?
            .family
            .eq_ignore_ascii_case(family)
        {
            return None;
        }
    }
    #[cfg(not(windows))]
    let coverage = {
        let supports = |sample: &str| {
            [normal, emphasis].into_iter().all(|id| {
                sample.chars().all(|ch| {
                    text.advance(id, gpui_kit::px(1.0), ch)
                        .is_ok_and(|advance| advance.width > gpui_kit::px(0.0))
                })
            })
        };
        Coverage::usable(supports(CHINESE), supports(LATIN), normal == emphasis)?
    };
    Some(coverage)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system_fonts() -> UiFonts {
        UiFonts::new(
            "Latin".into(),
            vec!["中文".into(), "日本語".into()],
            "Mono".into(),
        )
    }

    #[cfg(windows)]
    #[test]
    fn picker_offers_text_families_not_symbol_fonts() {
        let text = gpui_kit::TextSystem::new(gpui_kit::platform::current_text_system());
        let mut fonts = system_fonts();
        fonts.set_families(UiFonts::installed(&text));
        let families = fonts.cached_families().unwrap();
        assert!(families.iter().any(|name| name == "Arial"));
        assert!(!families.iter().any(|name| name == "Wingdings"));
    }

    #[test]
    fn single_weight_and_missing_glyphs_keep_locale_order_and_reset_without_rescanning() {
        let mut fonts = system_fonts();
        let long = "常用Sans 字体 ".repeat(12);
        let family = long.trim();
        fonts.select_with(Some(family), |_| Coverage::usable(false, true, true));
        assert!(fonts.cached_families().is_none());
        assert_eq!(fonts.ui(), family);
        assert_eq!(fonts.fallbacks(), ["中文", "日本語", "Latin"]);
        assert!(fonts.diagnostics().contains("单一字重"));
        assert!(fonts.diagnostics().contains("中文缺字回退：中文"));
        assert_eq!(fonts.mono(), "Mono");
        fonts.select_with(None, |_| unreachable!());
        assert_eq!(fonts.ui(), "Latin");
        assert_eq!(fonts.fallbacks(), ["中文", "日本語"]);
        assert!(!fonts.diagnostics().contains(family));
        fonts.select_with(Some(family), |_| None);
        assert!(fonts.diagnostics().contains("不可用"));
        assert_eq!(fonts.ui(), "Latin");
    }

    #[test]
    fn chinese_only_family_uses_the_system_latin_and_numeric_face_first() {
        let mut fonts = system_fonts();
        fonts.select_with(Some("中文"), |_| Coverage::usable(true, false, true));
        assert_eq!(fonts.ui(), "中文");
        assert_eq!(fonts.fallbacks(), ["Latin", "日本語"]);
        assert!(fonts.diagnostics().contains("西文和数字回退：Latin"));
    }

    #[test]
    fn invalid_preferences_do_not_probe_or_expose_raw_data() {
        let mut fonts = system_fonts();
        for invalid in ["a,b", "@Vertical", "untrusted\nname", &"界".repeat(129)] {
            fonts.select_with(Some(invalid), |_| panic!("invalid request"));
            assert_eq!(fonts.ui(), "Latin");
            assert!(!fonts.diagnostics().contains(invalid));
        }
    }

    #[test]
    fn failed_inventory_is_cached_but_does_not_disable_reset() {
        let mut fonts = system_fonts();
        fonts.set_families(Vec::new());
        fonts.select_with(Some("Missing"), |_| unreachable!());
        assert_eq!(fonts.ui(), "Latin");
        assert!(fonts.diagnostics().contains("已回退"));
        fonts.select_with(Some("Other"), |_| unreachable!());
        assert_eq!(fonts.cached_families(), Some([].as_slice()));
        assert_eq!(fonts.ui(), "Latin");
        fonts.select_with(None, |_| unreachable!());
        assert!(fonts.diagnostics().contains("系统默认"));
        assert!(!fonts.diagnostics().contains("已回退"));
    }

    #[cfg(windows)]
    #[test]
    fn directwrite_matches_gpui_and_detects_missing_chinese_before_fallback() {
        let text = gpui_kit::TextSystem::new(gpui_kit::platform::current_text_system());
        let mut fonts = system_fonts();
        assert!(fonts.cached_families().is_none());
        fonts.select(Some("Arial"), &text);
        assert_eq!(fonts.ui(), "Arial");
        assert!(fonts.diagnostics().contains("中文缺字回退：中文"));
        assert!(!fonts.diagnostics().contains("单一字重"));
        fonts.select(Some("Wingdings"), &text);
        assert_eq!(fonts.ui(), "Latin");
        assert!(fonts.diagnostics().contains("已回退"));
    }

    #[cfg(windows)]
    #[test]
    fn gpui_shapes_digits_and_simplified_chinese_with_the_projected_fallbacks() {
        use gpui_kit::{FontFallbacks, FontRun, px};

        let platform = gpui_kit::platform::current_text_system();
        let text = TextSystem::new(platform.clone());
        let chinese = "Microsoft YaHei UI";
        let Ok(yahei) = platform.font_id(&font(chinese)) else {
            // The optional Windows Chinese language pack is not installed.
            return;
        };
        let mut fonts = UiFonts::new("Segoe UI".into(), vec![chinese.into()], "Consolas".into());
        fonts.select(Some("Arial"), &text);
        let names = text.all_font_names();
        assert!(
            fonts
                .fallbacks()
                .iter()
                .any(|f| f != "Segoe UI" && names.contains(f))
        );
        let mut query = font(fonts.ui().to_owned());
        query.fallbacks = Some(FontFallbacks::from_fonts(fonts.fallbacks().to_vec()));
        let font_id = text.resolve_font(&query);
        let sample = "Mosaic 0123456789 设置";
        let run = FontRun {
            len: sample.len(),
            font_id,
        };
        let line = platform.layout_line(sample, px(15.), &[run]);
        let mut glyphs = line.runs.iter().flat_map(|run| run.glyphs.iter());
        for ch in sample.chars() {
            let expected = if ch.is_ascii() { font_id } else { yahei };
            let glyph = glyphs.next().expect("mixed-script UI glyph");
            assert_ne!(glyph.id.0, 0);
            assert_eq!(Some(glyph.id), platform.glyph_for_char(expected, ch));
        }
    }

    #[test]
    fn removed_family_shows_the_preference_but_keeps_the_system_stack() {
        let mut fonts = system_fonts();
        fonts.set_families(vec!["Available".into()]);
        fonts.select_with(Some("失效 Sans"), |_| {
            panic!("never resolve a removed family through GPUI's implicit fallback")
        });
        assert_eq!(fonts.ui(), "Latin");
        assert_eq!(fonts.fallbacks(), ["中文", "日本語"]);
        assert_eq!(fonts.mono(), "Mono");
        assert!(fonts.diagnostics().contains("失效 Sans"));
        assert!(fonts.diagnostics().contains("实际：Latin"));
        assert!(fonts.diagnostics().contains("已回退"));
    }
}
