//! Session-local font choices. Only the requested name belongs in settings;
//! both text engines consume the same resolved primary and ordered fallbacks.

use gpui_kit::{FontWeight, TextSystem, font};
use mosaic_core::settings::normalize_font_family;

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
                direct_write::coverage(&set, name).is_some()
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
    let coverage = direct_write::coverage(&direct_write::local_fonts()?, family)?;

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

#[cfg(windows)]
mod direct_write {
    use windows::{
        Win32::{
            Globalization::GetUserDefaultLocaleName,
            Graphics::DirectWrite::{
                DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_PROPERTY_ID_FAMILY_NAME,
                DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_LOCALITY_LOCAL, DWriteCreateFactory,
                IDWriteFactory3, IDWriteFontSet,
            },
        },
        core::HSTRING,
    };

    use super::{CHINESE, Coverage, LATIN};

    pub(super) fn local_fonts() -> Option<IDWriteFontSet> {
        // SAFETY: the factory owns the collection query and the out pointer
        // lives through the call. Exclude downloadable fonts and forced scans.
        unsafe {
            let factory: IDWriteFactory3 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED).ok()?;
            let mut collection = None;
            factory
                .GetSystemFontCollection(false, &mut collection, false)
                .ok()?;
            collection?.GetFontSet().ok()
        }
    }

    // GPUI accepts the canonical family; NSH first filters its stack by
    // localized installed names. Keep each alias ahead of the next locale.
    pub(super) fn with_localized_names(mut stack: Vec<String>) -> Vec<String> {
        let Some(set) = local_fonts() else {
            return stack;
        };
        let mut locale = [0u16; 85]; // LOCALE_NAME_MAX_LENGTH, including NUL.
        // SAFETY: the binding passes the capacity of this writable slice.
        let len = unsafe { GetUserDefaultLocaleName(&mut locale) };
        if len == 0 {
            return stack;
        }
        let locale = HSTRING::from_wide(&locale[..len as usize - 1]);
        for index in (0..stack.len()).rev() {
            if let Some(alias) = localized_name(&set, &stack[index], &locale)
                && !stack.contains(&alias)
            {
                stack.insert(index + 1, alias);
            }
        }
        stack
    }

    fn localized_name(set: &IDWriteFontSet, family: &str, locale: &HSTRING) -> Option<String> {
        // SAFETY: both names are NUL-terminated through the query. The
        // output slice includes room for the terminator of the first value.
        unsafe {
            let names = set
                .GetMatchingFonts(
                    &HSTRING::from(family),
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                )
                .ok()?
                .GetPropertyValues2(DWRITE_FONT_PROPERTY_ID_FAMILY_NAME, locale)
                .ok()?;
            if names.GetCount() == 0 {
                return None;
            }
            let len = names.GetStringLength(0).ok()? as usize;
            let mut value = vec![0; len + 1];
            names.GetString(0, &mut value).ok()?;
            String::from_utf16(&value[..len]).ok()
        }
    }

    // GPUI's Windows font IDs identify requests rather than physical faces;
    // even a single-weight family gets distinct IDs for 400 and 600. Its
    // glyph lookup can also return Some(.notdef) for a missing character.
    pub(super) fn coverage(set: &IDWriteFontSet, family: &str) -> Option<Coverage> {
        let name = HSTRING::from(family);
        let face = |weight| {
            // SAFETY: the lookup borrows a live set and NUL-terminated name;
            // only the first match in a nonempty, local set is opened.
            unsafe {
                let matches = set
                    .GetMatchingFonts(
                        &name,
                        weight,
                        DWRITE_FONT_STRETCH_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                    )
                    .ok()?;
                if matches.GetFontCount() == 0 {
                    return None;
                }
                let reference = matches.GetFontFaceReference(0).ok()?;
                if reference.GetLocality() != DWRITE_LOCALITY_LOCAL {
                    return None;
                }
                let face = reference.CreateFontFace().ok()?;
                if face.IsSymbolFont().as_bool() {
                    return None;
                }
                let supports = |sample: &str| {
                    sample
                        .chars()
                        .all(|ch| face.HasCharacter(ch as u32).as_bool())
                };
                Some((face.GetWeight(), supports(CHINESE), supports(LATIN)))
            }
        };
        let (normal, chinese, latin) = face(DWRITE_FONT_WEIGHT_NORMAL)?;
        let (emphasis, emphasized_chinese, emphasized_latin) = face(DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        Coverage::usable(
            chinese && emphasized_chinese,
            latin && emphasized_latin,
            normal == emphasis,
        )
    }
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
