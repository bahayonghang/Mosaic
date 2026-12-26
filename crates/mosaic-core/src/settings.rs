//! Versioned JSON settings persistence and shared export-suffix validation (`#3`).
//!
//! Persists `AppSettings` as `schema_version: 1` JSON under `%APPDATA%\Mosaic\settings.json`
//! resolved dynamically via `directories::BaseDirs` (never hardcoding OS user paths), preserves
//! unknown JSON fields across round-trips, and provides the single authoritative export-suffix
//! validator and filename preview formatter consumed by both Host Shell and Embedded NSH surfaces.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::material::{BackdropPreference, WIN11_MICA_MIN_BUILD};
use crate::theme::ThemeMode;

/// Current persisted settings schema version (`#3` AC1).
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;

/// Logical body and command pixels, before Windows accessibility scaling.
pub const DEFAULT_UI_FONT_SIZE: u8 = crate::theme::BODY_PX as u8;
pub const MIN_UI_FONT_SIZE: u8 = 14;
pub const MAX_UI_FONT_SIZE: u8 = 20;

/// Default filename suffix appended during Non-Overwriting Export (`#3` AC1 / `guide.md`).
pub const DEFAULT_EXPORT_SUFFIX: &str = "_打码版";

/// Maximum permitted export suffix length measured in Unicode scalar values (`chars().count()`).
pub const EXPORT_SUFFIX_MAX_SCALARS: usize = 32;

/// Validation failures returned by [`validate_and_normalize_export_suffix`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExportSuffixError {
    Empty,
    TooLong { len: usize, max: usize },
    ControlChar(char),
    ForbiddenChar(char),
}

impl ExportSuffixError {
    /// User-facing Simplified Chinese validation message for Embedded NSH Settings.
    pub fn message_zh(&self) -> String {
        match self {
            Self::Empty => "导出后缀不能为空，请输入 1～32 个有效字符".to_owned(),
            Self::TooLong { len, max } => {
                format!("导出后缀过长（当前 {len} 个字符，最多 {max} 个字符）")
            }
            Self::ControlChar(ch) => {
                format!("导出后缀不能包含控制字符（U+{:04X}）", *ch as u32)
            }
            Self::ForbiddenChar(ch) => {
                format!("导出后缀不能包含 Windows 文件名保留字符「{ch}」")
            }
        }
    }
}

impl fmt::Display for ExportSuffixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message_zh())
    }
}

impl std::error::Error for ExportSuffixError {}

/// Versioned application settings persisted under `%APPDATA%\Mosaic\settings.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default = "default_export_suffix")]
    pub export_suffix: String,
    #[serde(default)]
    pub theme: ThemeMode,
    #[serde(default)]
    pub backdrop: BackdropPreference,
    #[serde(default)]
    pub reduce_transparency: bool,
    #[serde(
        default = "default_ui_font_size",
        deserialize_with = "read_ui_font_size"
    )]
    pub ui_font_size: u8,
    /// The requested local family, not the current machine's fallback.
    #[serde(
        default,
        deserialize_with = "read_ui_font_family",
        skip_serializing_if = "Option::is_none"
    )]
    pub ui_font_family: Option<String>,
    /// Unknown top-level JSON fields preserved verbatim across load/save round-trips.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

const fn default_schema_version() -> u32 {
    SETTINGS_SCHEMA_VERSION
}

fn default_export_suffix() -> String {
    DEFAULT_EXPORT_SUFFIX.to_owned()
}

const fn default_ui_font_size() -> u8 {
    DEFAULT_UI_FONT_SIZE
}

// Skip wrong-typed structures as a single JSON token. Building a Value first would
// reject all settings on a deep object or a number outside the f64 range.
fn read_ui_font_size<'de, D: serde::Deserializer<'de>>(de: D) -> Result<u8, D::Error> {
    let value = Box::<RawValue>::deserialize(de)?;
    Ok(serde_json::from_str::<u8>(value.get())
        .ok()
        .filter(|px| (MIN_UI_FONT_SIZE..=MAX_UI_FONT_SIZE).contains(px))
        .unwrap_or(DEFAULT_UI_FONT_SIZE))
}

/// A preference names one horizontal face, never a comma-separated fallback stack.
/// The host separately verifies availability and usability on the current machine.
pub fn normalize_font_family(raw: &str) -> Option<&str> {
    let name = raw.trim();
    (!name.is_empty()
        && !name.starts_with('@')
        && name.chars().nth(128).is_none()
        && !raw.chars().any(|ch| ch == ',' || ch.is_control()))
    .then_some(name)
}

fn read_ui_font_family<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Option<String>, D::Error> {
    let value = Box::<RawValue>::deserialize(de)?;
    let Ok(raw) = serde_json::from_str::<String>(value.get()) else {
        return Ok(None);
    };
    Ok(match normalize_font_family(&raw) {
        Some(name) if name.len() == raw.len() => Some(raw),
        name => name.map(str::to_owned),
    })
}

impl Default for AppSettings {
    fn default() -> Self {
        Self::default_for_os(None)
    }
}

impl AppSettings {
    /// Constructs default settings tailored to the detected Windows build (`Mica` on Win11
    /// `>= 22621`, opaque `Solid` on Win10 or non-Windows).
    pub fn default_for_os(windows_build: Option<u32>) -> Self {
        Self {
            schema_version: SETTINGS_SCHEMA_VERSION,
            export_suffix: DEFAULT_EXPORT_SUFFIX.to_owned(),
            theme: ThemeMode::System,
            backdrop: default_backdrop_for_os(windows_build),
            reduce_transparency: false,
            ui_font_size: DEFAULT_UI_FONT_SIZE,
            ui_font_family: None,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
struct RawAppSettings {
    schema_version: Option<u32>,
    export_suffix: Option<String>,
    theme: Option<ThemeMode>,
    backdrop: Option<BackdropPreference>,
    reduce_transparency: Option<bool>,
    #[serde(
        default = "default_ui_font_size",
        deserialize_with = "read_ui_font_size"
    )]
    ui_font_size: u8,
    #[serde(default, deserialize_with = "read_ui_font_family")]
    ui_font_family: Option<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

/// Returns the default Material Tier backdrop for the host Windows build (`#3` AC1 / `ADR-0003`).
pub const fn default_backdrop_for_os(windows_build: Option<u32>) -> BackdropPreference {
    match windows_build {
        Some(build) if build >= WIN11_MICA_MIN_BUILD => BackdropPreference::Mica,
        _ => BackdropPreference::Solid,
    }
}

/// Resolves `%APPDATA%\Mosaic\settings.json` dynamically via standard OS directories.
pub fn settings_file_path() -> Option<PathBuf> {
    // Native debug QA must never read or change the desktop user's real preferences.
    #[cfg(debug_assertions)]
    if let Some(root) = std::env::var_os("MOSAIC_QA_CONFIG_DIR") {
        let root = PathBuf::from(root);
        return root
            .is_absolute()
            .then(|| root.join("Mosaic/settings.json"));
    }
    directories::BaseDirs::new().map(|dirs| dirs.config_dir().join("Mosaic").join("settings.json"))
}

/// Loads settings from `path`, falling back gracefully to OS-appropriate defaults whenever the
/// file is missing, unreadable, or corrupt, while preserving unknown JSON fields verbatim.
pub fn load_settings_from(path: &Path, windows_build: Option<u32>) -> AppSettings {
    let Ok(content) = fs::read_to_string(path) else {
        return AppSettings::default_for_os(windows_build);
    };
    let Ok(raw) = serde_json::from_str::<RawAppSettings>(&content) else {
        return AppSettings::default_for_os(windows_build);
    };

    let export_suffix = raw
        .export_suffix
        .as_deref()
        .and_then(|s| validate_and_normalize_export_suffix(s).ok())
        .unwrap_or_else(default_export_suffix);

    AppSettings {
        schema_version: raw.schema_version.unwrap_or(SETTINGS_SCHEMA_VERSION),
        export_suffix,
        theme: raw.theme.unwrap_or(ThemeMode::System),
        backdrop: raw
            .backdrop
            .unwrap_or_else(|| default_backdrop_for_os(windows_build)),
        reduce_transparency: raw.reduce_transparency.unwrap_or(false),
        ui_font_size: raw.ui_font_size,
        ui_font_family: raw.ui_font_family,
        extra: raw.extra,
    }
}

/// Loads settings from the dynamic OS configuration directory.
pub fn load_settings(windows_build: Option<u32>) -> AppSettings {
    match settings_file_path() {
        Some(path) => load_settings_from(&path, windows_build),
        None => AppSettings::default_for_os(windows_build),
    }
}

/// Persists `settings` as formatted JSON to `path`, creating parent directories as needed and
/// preserving all unknown fields in `settings.extra`.
pub fn save_settings_to(path: &Path, settings: &AppSettings) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }

    let mut payload = serde_json::to_string_pretty(settings)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    payload.push('\n');

    let tmp_name = format!(
        ".{}.tmp.{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("settings.json"),
        std::process::id()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, payload.as_bytes())?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// The host owns live preferences. A retry always writes those values, never a cached draft.
pub struct SettingsStore {
    path: Option<PathBuf>,
}

impl Default for SettingsStore {
    fn default() -> Self {
        Self {
            path: settings_file_path(),
        }
    }
}

impl SettingsStore {
    pub fn at(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    pub fn persist(&self, settings: &AppSettings) -> io::Result<()> {
        let path = self.path.as_deref().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "unable to resolve OS application config directory",
            )
        })?;
        save_settings_to(path, settings)
    }

    /// Only a successful explicit save may change the suffix used by exports and live writes.
    pub fn save_suffix(&self, settings: &mut AppSettings, raw: &str) -> io::Result<()> {
        let normalized = validate_and_normalize_export_suffix(raw)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let saved = std::mem::replace(&mut settings.export_suffix, normalized);
        if let Err(err) = self.persist(settings) {
            settings.export_suffix = saved;
            return Err(err);
        }
        Ok(())
    }
}

const fn is_windows_forbidden_filename_char(ch: char) -> bool {
    matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
}

const fn is_c1_control(ch: char) -> bool {
    matches!(ch, '\u{0080}'..='\u{009F}')
}

/// Validates and normalizes an export filename suffix (`#3` AC3):
/// - Rejects any C1 control (`U+0080..=U+009F`), `U+007F` (DEL), or non-whitespace C0 control
///   anywhere in the input (preventing `U+0085` NEL from silently disappearing under `trim()`).
/// - Applies `trim()` to strip leading and trailing whitespace.
/// - Requires `1..=32` Unicode scalar values (`chars().count()`).
/// - Rejects every remaining `char::is_control()` (e.g. embedded `\t`, `\n`, `\r`) and Windows
///   reserved filename characters `\ / : * ? " < > |`.
pub fn validate_and_normalize_export_suffix(raw: &str) -> Result<String, ExportSuffixError> {
    for ch in raw.chars() {
        if is_c1_control(ch) || ch == '\u{007F}' || (ch.is_control() && !ch.is_whitespace()) {
            return Err(ExportSuffixError::ControlChar(ch));
        }
    }

    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ExportSuffixError::Empty);
    }

    for ch in trimmed.chars() {
        if ch.is_control() {
            return Err(ExportSuffixError::ControlChar(ch));
        }
        if is_windows_forbidden_filename_char(ch) {
            return Err(ExportSuffixError::ForbiddenChar(ch));
        }
    }

    let scalar_count = trimmed.chars().count();
    if scalar_count > EXPORT_SUFFIX_MAX_SCALARS {
        return Err(ExportSuffixError::TooLong {
            len: scalar_count,
            max: EXPORT_SUFFIX_MAX_SCALARS,
        });
    }

    Ok(trimmed.to_owned())
}

/// Formats the live filename preview shown in Settings (e.g. `证书.jpg → 证书_打码版.jpg`).
pub fn format_export_filename_preview(stem: &str, ext: &str, raw_suffix: &str) -> String {
    let preview_suffix = match validate_and_normalize_export_suffix(raw_suffix) {
        Ok(normalized) => normalized,
        Err(_) => raw_suffix
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .collect(),
    };
    if ext.is_empty() {
        format!("{stem} → {stem}{preview_suffix}")
    } else {
        format!("{stem}.{ext} → {stem}{preview_suffix}.{ext}")
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use tempfile::tempdir;

    use super::{
        AppSettings, DEFAULT_EXPORT_SUFFIX, EXPORT_SUFFIX_MAX_SCALARS, ExportSuffixError,
        SETTINGS_SCHEMA_VERSION, default_backdrop_for_os, format_export_filename_preview,
        load_settings_from, save_settings_to, settings_file_path,
        validate_and_normalize_export_suffix,
    };
    use crate::material::{BackdropPreference, WIN11_MICA_MIN_BUILD};
    use crate::theme::ThemeMode;

    #[test]
    fn settings_file_path_resolves_dynamically_under_mosaic_dir() {
        let path = settings_file_path().expect("base config directory should resolve");
        assert_eq!(
            path.file_name().and_then(|s| s.to_str()),
            Some("settings.json")
        );
        assert_eq!(
            path.parent()
                .and_then(|p| p.file_name())
                .and_then(|s| s.to_str()),
            Some("Mosaic")
        );
    }

    #[test]
    fn malformed_typography_cannot_discard_siblings_at_json_depth_or_number_limits() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for key in ["ui_font_family", "ui_font_size"] {
            for bad in [
                format!("{}0{}", "[".repeat(140), "]".repeat(140)),
                "1e999".into(),
            ] {
                let input = format!(
                    r#"{{"{key}":{bad},"theme":"dark","export_suffix":"_保留","future":42}}"#
                );
                fs::write(&path, input).unwrap();
                let settings = load_settings_from(&path, None);
                assert_eq!(settings.theme, ThemeMode::Dark);
                assert_eq!(settings.export_suffix, "_保留");
                assert_eq!(settings.extra["future"], 42);
                assert_eq!(settings.ui_font_family, None);
                assert_eq!(settings.ui_font_size, 15);
            }
        }
    }

    #[test]
    fn font_family_round_trips_one_local_name_without_resetting_other_settings() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = super::SettingsStore::at(path.clone());
        let mut input = json!({
            "ui_font_size": 19, "theme": "black", "backdrop": "acrylic",
            "export_suffix": "_私有", "future": {"unknown": ["保留"]}
        });
        let long = "文A".repeat(64);
        let bad = [
            json!(null),
            json!(true),
            json!(18),
            json!(["Demo"]),
            json!({"family": "Demo"}),
            json!(" 　"),
            json!("ab\u{0}cd"),
            json!("A,B"),
            json!(" @Vertical "),
            json!("字".repeat(129)),
        ];
        for (raw, expected) in bad.into_iter().map(|value| (value, None)).chain([
            (json!("  示例 Sans 2　"), Some("示例 Sans 2")),
            (json!(long), Some(long.as_str())),
        ]) {
            input["ui_font_family"] = raw;
            fs::write(&path, input.to_string()).unwrap();
            let live = load_settings_from(&path, None);
            store.persist(&live).unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(
                saved.get("ui_font_family"),
                expected.map(serde_json::Value::from).as_ref()
            );
            for key in [
                "ui_font_size",
                "theme",
                "backdrop",
                "export_suffix",
                "future",
            ] {
                assert_eq!(saved[key], input[key], "{key}");
            }
            assert_eq!(load_settings_from(&path, None), live);
        }
    }

    #[test]
    fn font_size_repairs_only_the_invalid_preference_on_next_write() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original = json!({
            "schema_version": 1, "export_suffix": "_正式", "theme": "dark",
            "backdrop": "mica_alt", "reduce_transparency": true,
            "unknown": {"next": [true, "文"]}
        });
        let mut input = original.clone();
        let malformed = [
            json!(null),
            json!("20"),
            json!(19.5),
            json!(-1),
            json!(13),
            json!(21),
            json!(256),
            json!(false),
            json!([18]),
            json!({"px": 16}),
        ];
        for (candidate, expected_size) in std::iter::once((None, 15))
            .chain(malformed.into_iter().map(|bad| (Some(bad), 15)))
            .chain((14..=20).map(|px| (Some(json!(px)), px)))
        {
            if let Some(value) = candidate {
                input["ui_font_size"] = value;
            }
            fs::write(&path, input.to_string()).unwrap();
            let live = load_settings_from(&path, None);
            super::SettingsStore::at(path.clone())
                .persist(&live)
                .unwrap();
            let saved: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            let mut expected = original.clone();
            expected["ui_font_size"] = json!(expected_size);
            assert_eq!(saved, expected, "input: {input}");
            assert_eq!(load_settings_from(&path, None), live);
        }
    }

    #[test]
    fn retry_persists_latest_live_choices_but_not_a_failed_suffix() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = super::SettingsStore::at(path.clone());
        let mut settings = AppSettings::default();
        settings.extra.insert("future".into(), json!({"v": 3}));
        store.save_suffix(&mut settings, "  _原有  ").unwrap();

        // An interrupted replace must not change the suffix used by an export or a retry.
        let previous = dir.path().join("previous.json");
        fs::rename(&path, &previous).unwrap();
        fs::create_dir(&path).unwrap();
        settings.theme = ThemeMode::Light;
        settings.ui_font_size = 14;
        assert!(store.persist(&settings).is_err());
        assert!(store.save_suffix(&mut settings, "_草稿").is_err());
        assert_eq!(settings.export_suffix, "_原有");
        settings.theme = ThemeMode::Dark;
        settings.backdrop = BackdropPreference::MicaAlt;
        settings.reduce_transparency = true;
        settings.ui_font_size = 20;
        settings.ui_font_family = Some("示例 Sans".to_owned());
        assert!(store.persist(&settings).is_err());

        fs::remove_dir(&path).unwrap();
        fs::rename(previous, &path).unwrap();
        store.persist(&settings).unwrap();
        assert_eq!(load_settings_from(&path, None), settings);
        assert!(store.save_suffix(&mut settings, "非法/").is_err());
        assert_eq!(load_settings_from(&path, None).export_suffix, "_原有");
        store.save_suffix(&mut settings, " _最终 ").unwrap();
        assert_eq!(settings.export_suffix, "_最终");
        assert_eq!(load_settings_from(&path, None), settings);
    }

    #[test]
    fn suffix_commit_keeps_live_preferences_and_rejects_invalid_replacements() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let store = super::SettingsStore::at(path.clone());
        let mut live = AppSettings::default_for_os(Some(22621));
        live.theme = ThemeMode::Black;
        live.backdrop = BackdropPreference::Acrylic;
        live.reduce_transparency = true;
        live.extra.insert("future".into(), json!({"zoom": 2}));

        fs::create_dir(&path).unwrap();
        assert!(store.persist(&live).is_err());
        fs::remove_dir(&path).unwrap();
        store.save_suffix(&mut live, "  𠀀  ").unwrap();
        assert_eq!(live.export_suffix, "𠀀");
        assert_eq!(load_settings_from(&path, Some(22621)), live);

        let mixed = "中A9𠀀".repeat(8);
        store
            .save_suffix(&mut live, &format!("  {mixed}  "))
            .unwrap();
        assert_eq!(live.export_suffix, mixed);
        let saved = live.clone();
        for invalid in ["　", "_副:本", "AB\n录", &format!("{mixed}X")] {
            let err = store.save_suffix(&mut live, invalid).unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
            assert_eq!(live, saved);
            assert_eq!(load_settings_from(&path, Some(22621)), saved);
        }
    }

    #[test]
    fn default_backdrop_matches_windows_build_capability() {
        assert_eq!(
            default_backdrop_for_os(Some(WIN11_MICA_MIN_BUILD)),
            BackdropPreference::Mica
        );
        assert_eq!(
            default_backdrop_for_os(Some(26100)),
            BackdropPreference::Mica
        );
        assert_eq!(
            default_backdrop_for_os(Some(19045)),
            BackdropPreference::Solid
        );
        assert_eq!(
            default_backdrop_for_os(Some(22000)),
            BackdropPreference::Solid
        );
        assert_eq!(default_backdrop_for_os(None), BackdropPreference::Solid);
    }

    #[test]
    fn missing_file_falls_back_to_os_appropriate_defaults() {
        let dir = tempdir().expect("tempdir");
        let missing = dir.path().join("Mosaic").join("settings.json");

        let win11 = load_settings_from(&missing, Some(WIN11_MICA_MIN_BUILD));
        assert_eq!(
            win11,
            AppSettings::default_for_os(Some(WIN11_MICA_MIN_BUILD))
        );
        assert_eq!(win11.schema_version, SETTINGS_SCHEMA_VERSION);
        assert_eq!(win11.export_suffix, DEFAULT_EXPORT_SUFFIX);
        assert_eq!(win11.theme, ThemeMode::System);
        assert_eq!(win11.backdrop, BackdropPreference::Mica);
        assert!(!win11.reduce_transparency);
        assert!(win11.extra.is_empty());

        let win10 = load_settings_from(&missing, Some(19045));
        assert_eq!(win10.backdrop, BackdropPreference::Solid);
        assert_eq!(win10.export_suffix, DEFAULT_EXPORT_SUFFIX);
        assert_eq!(win10.theme, ThemeMode::System);
        assert!(!win10.reduce_transparency);
    }

    #[test]
    fn corrupt_or_non_object_json_falls_back_gracefully_to_defaults() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");

        for bad in [
            "{not valid json",
            "",
            "[]",
            "\"just a string\"",
            "42",
            "null",
        ] {
            fs::write(&path, bad).expect("write corrupt json");
            let loaded = load_settings_from(&path, Some(19045));
            assert_eq!(loaded.schema_version, SETTINGS_SCHEMA_VERSION);
            assert_eq!(loaded.export_suffix, DEFAULT_EXPORT_SUFFIX);
            assert_eq!(loaded.theme, ThemeMode::System);
            assert_eq!(loaded.backdrop, BackdropPreference::Solid);
            assert!(!loaded.reduce_transparency);
        }
    }

    #[test]
    fn round_trip_saves_and_preserves_unknown_fields_verbatim() {
        let dir = tempdir().expect("tempdir");
        let path = dir
            .path()
            .join("nested")
            .join("Mosaic")
            .join("settings.json");

        let initial_json = json!({
            "schema_version": 1,
            "export_suffix": "_已脱敏",
            "theme": "black",
            "backdrop": "mica_alt",
            "reduce_transparency": true,
            "future_flag": true,
            "future_nested": { "alpha": 42, "tags": ["a", "b"] },
            "future_null": null
        });
        fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
        fs::write(&path, serde_json::to_string_pretty(&initial_json).unwrap()).expect("write");

        let mut loaded = load_settings_from(&path, Some(WIN11_MICA_MIN_BUILD));
        assert_eq!(loaded.schema_version, 1);
        assert_eq!(loaded.export_suffix, "_已脱敏");
        assert_eq!(loaded.theme, ThemeMode::Black);
        assert_eq!(loaded.backdrop, BackdropPreference::MicaAlt);
        assert!(loaded.reduce_transparency);
        assert_eq!(loaded.extra.get("future_flag"), Some(&json!(true)));
        assert_eq!(
            loaded.extra.get("future_nested"),
            Some(&json!({ "alpha": 42, "tags": ["a", "b"] }))
        );
        assert_eq!(loaded.extra.get("future_null"), Some(&json!(null)));

        // Modify a known field and save back
        loaded.export_suffix = "_redacted".to_owned();
        loaded.theme = ThemeMode::Dark;
        save_settings_to(&path, &loaded).expect("save settings");

        let reloaded = load_settings_from(&path, Some(WIN11_MICA_MIN_BUILD));
        assert_eq!(reloaded, loaded);

        // Verify JSON on disk preserves unknown keys verbatim at top level
        let raw_value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw_value["schema_version"], json!(1));
        assert_eq!(raw_value["export_suffix"], json!("_redacted"));
        assert_eq!(raw_value["theme"], json!("dark"));
        assert_eq!(raw_value["future_flag"], json!(true));
        assert_eq!(
            raw_value["future_nested"],
            json!({ "alpha": 42, "tags": ["a", "b"] })
        );
        assert_eq!(raw_value["future_null"], json!(null));
    }

    #[test]
    fn partial_json_omitting_backdrop_defaults_per_windows_build() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"schema_version": 1, "export_suffix": "_ok"}"#).expect("write");

        let win10 = load_settings_from(&path, Some(19045));
        assert_eq!(win10.export_suffix, "_ok");
        assert_eq!(win10.backdrop, BackdropPreference::Solid);

        let win11 = load_settings_from(&path, Some(WIN11_MICA_MIN_BUILD));
        assert_eq!(win11.export_suffix, "_ok");
        assert_eq!(win11.backdrop, BackdropPreference::Mica);
    }

    #[test]
    fn invalid_suffix_in_persisted_json_falls_back_to_default_suffix() {
        let dir = tempdir().expect("tempdir");
        let path = dir.path().join("settings.json");
        fs::write(
            &path,
            r#"{"schema_version": 1, "export_suffix": "bad/name", "theme": "dark"}"#,
        )
        .expect("write");

        let loaded = load_settings_from(&path, Some(WIN11_MICA_MIN_BUILD));
        assert_eq!(loaded.export_suffix, DEFAULT_EXPORT_SUFFIX);
        assert_eq!(loaded.theme, ThemeMode::Dark);
    }

    #[test]
    fn export_suffix_trims_leading_and_trailing_whitespace_and_rejects_empty() {
        assert_eq!(
            validate_and_normalize_export_suffix("  _打码版  "),
            Ok("_打码版".to_owned())
        );
        assert_eq!(
            validate_and_normalize_export_suffix("\u{3000}_masked\u{3000}"),
            Ok("_masked".to_owned())
        );
        assert_eq!(
            validate_and_normalize_export_suffix(""),
            Err(ExportSuffixError::Empty)
        );
        assert_eq!(
            validate_and_normalize_export_suffix("   \t\r\n  "),
            Err(ExportSuffixError::Empty)
        );
    }

    #[test]
    fn export_suffix_rejects_all_control_characters_including_del_and_c1() {
        // C0 controls (< 0x20)
        assert_eq!(
            validate_and_normalize_export_suffix("_a\0b"),
            Err(ExportSuffixError::ControlChar('\0'))
        );
        assert_eq!(
            validate_and_normalize_export_suffix("_a\u{0007}b"),
            Err(ExportSuffixError::ControlChar('\u{0007}'))
        );
        assert_eq!(
            validate_and_normalize_export_suffix("_a\nb"),
            Err(ExportSuffixError::ControlChar('\n'))
        );
        assert_eq!(
            validate_and_normalize_export_suffix("_a\u{001F}b"),
            Err(ExportSuffixError::ControlChar('\u{001F}'))
        );

        // U+007F DEL
        assert_eq!(
            validate_and_normalize_export_suffix("_ok\u{007F}"),
            Err(ExportSuffixError::ControlChar('\u{007F}'))
        );
        assert_eq!(
            validate_and_normalize_export_suffix("\u{007F}_ok"),
            Err(ExportSuffixError::ControlChar('\u{007F}'))
        );

        // C1 controls U+0080..=U+009F (including U+0085 NEL even at edges!)
        for code in 0x0080_u32..=0x009F_u32 {
            let ch = char::from_u32(code).unwrap();
            let mid = format!("_a{ch}b");
            assert_eq!(
                validate_and_normalize_export_suffix(&mid),
                Err(ExportSuffixError::ControlChar(ch)),
                "expected C1 control U+{code:04X} to be rejected in middle"
            );
            let edge = format!("_ok{ch}");
            assert_eq!(
                validate_and_normalize_export_suffix(&edge),
                Err(ExportSuffixError::ControlChar(ch)),
                "expected C1 control U+{code:04X} to be rejected at edge"
            );
        }
    }

    #[test]
    fn export_suffix_rejects_windows_reserved_filename_characters() {
        for forbidden in ['\\', '/', ':', '*', '?', '"', '<', '>', '|'] {
            let candidate = format!("_ok{forbidden}end");
            assert_eq!(
                validate_and_normalize_export_suffix(&candidate),
                Err(ExportSuffixError::ForbiddenChar(forbidden)),
                "expected `{forbidden}` to be rejected"
            );
        }
    }

    #[test]
    fn export_suffix_counts_unicode_scalar_values_including_non_bmp_boundary() {
        // 32 non-BMP Unicode scalar values (128 UTF-8 bytes, 64 UTF-16 code units) => allowed!
        let exactly_32: String = "😀".repeat(EXPORT_SUFFIX_MAX_SCALARS);
        assert_eq!(exactly_32.chars().count(), 32);
        assert_eq!(exactly_32.len(), 128);
        assert_eq!(
            validate_and_normalize_export_suffix(&format!("  {exactly_32}  ")),
            Ok(exactly_32)
        );

        // 33 non-BMP scalar values => rejected!
        let thirty_three: String = "😀".repeat(EXPORT_SUFFIX_MAX_SCALARS + 1);
        assert_eq!(
            validate_and_normalize_export_suffix(&thirty_three),
            Err(ExportSuffixError::TooLong { len: 33, max: 32 })
        );

        // 32 CJK ideographs (96 UTF-8 bytes) => allowed; 33 => rejected!
        let cjk_32: String = "码".repeat(32);
        assert_eq!(validate_and_normalize_export_suffix(&cjk_32), Ok(cjk_32));
        let cjk_33: String = "码".repeat(33);
        assert_eq!(
            validate_and_normalize_export_suffix(&cjk_33),
            Err(ExportSuffixError::TooLong { len: 33, max: 32 })
        );
    }

    #[test]
    fn format_export_filename_preview_formats_default_and_custom_suffixes() {
        assert_eq!(
            format_export_filename_preview("证书", "jpg", DEFAULT_EXPORT_SUFFIX),
            "证书.jpg → 证书_打码版.jpg"
        );
        assert_eq!(
            format_export_filename_preview("证书", "jpg", "  _脱敏  "),
            "证书.jpg → 证书_脱敏.jpg"
        );
        assert_eq!(
            format_export_filename_preview("证书", "jpg", ""),
            "证书.jpg → 证书.jpg"
        );
    }
}
