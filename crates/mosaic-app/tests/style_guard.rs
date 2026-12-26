//! Automated static style-guard tests enforcing Mosaic's Design Atlas Windows GPUI + NSH rules
//! (`DESIGN.md` & `#2`):
//! 1. Zero `FontWeight::MEDIUM` (Windows DirectWrite two-weight rule: 400 + 600 only).
//! 2. Zero raw colour literals outside `crates/mosaic-core/src/theme.rs` (only `transparent_black()`
//!    in `crates/mosaic-app/src/root_plugin.rs` is exempt; `theme_bridge.rs` is the sole projection
//!    site constructing `Hsla` from `RgbaColor::to_hsla()`).
//! 3. Zero `.dropdown_menu(` usage (use flat opaque `.shadow_none()` `Popover` instead).
//! 4. Zero unguarded `Tooltip::new(` calls.
//! 5. Zero `.cached(` in `crates/mosaic-app/src/title_bar.rs` (breaks Windows 11 Snap Layouts).
//! 6. Zero `PointerEvents::None` inside `.style_when(` in `crates/mosaic-nsh/src/` (UTF-8 safe).
//! 7. Zero `.cursor_pointer(` across all of `crates/mosaic-app/src/` and `crates/mosaic-nsh/src/`,
//!    and zero `Cursor::Pointer` outside `crates/mosaic-nsh/src/ui.rs` (desktop anti-Web-inertia `DA15`).
//! 8. Zero `nsh_base` imports or references outside `crates/mosaic-nsh/src/ui.rs` across
//!    `crates/mosaic-nsh/src/` (narrow UI wrapper boundary).

use std::fs;
use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root two levels above mosaic-app")
        .to_path_buf()
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Returns only production lines (stops at `#[cfg(test)]` and strips `//` line comments).
fn production_lines(content: &str) -> Vec<(usize, String)> {
    let mut result = Vec::new();
    for (idx, raw) in content.lines().enumerate() {
        let trimmed = raw.trim();
        if trimmed.starts_with("#[cfg(test)]") {
            break;
        }
        let code = match raw.find("//") {
            Some(pos) => &raw[..pos],
            None => raw,
        };
        result.push((idx + 1, code.to_owned()));
    }
    result
}

fn contains_hex_color_literal(line: &str) -> bool {
    let bytes = line.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] == b'"' && i + 4 < bytes.len() && bytes[i + 1] == b'#' {
            let tail = &line[i + 2..];
            if let Some(end) = tail.find('"') {
                let hex = &tail[..end];
                if matches!(hex.len(), 3 | 6 | 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    return true;
                }
            }
        }
    }
    false
}

/// UTF-8 safe check for `PointerEvents::None` inside `.style_when(...)` (never slices mid-char).
fn has_style_when_pointer_events_none(source: &str) -> bool {
    let mut rest = source;
    while let Some(pos) = rest.find(".style_when(") {
        let after = &rest[pos..];
        let window: String = after.chars().take(240).collect();
        if window.contains("PointerEvents::None") {
            return true;
        }
        rest = &after[".style_when(".len()..];
    }
    false
}

/// Checks whether a line of production code references the `nsh_base` crate identifier
/// (word-boundary safe so identifiers like `my_nsh_base_wrapper` wouldn't false-positive).
fn contains_nsh_base_reference(line: &str) -> bool {
    let bytes = line.as_bytes();
    let needle = b"nsh_base";
    let mut i = 0;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle {
            let before_ok =
                i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            let after_idx = i + needle.len();
            let after_ok = after_idx == bytes.len()
                || !(bytes[after_idx].is_ascii_alphanumeric() || bytes[after_idx] == b'_');
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn relative_unix(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[test]
fn enforce_design_atlas_windows_gpui_and_nsh_style_guards() {
    let root = workspace_root();
    let mut files = Vec::new();
    for crate_name in ["mosaic-core", "mosaic-nsh", "mosaic-app"] {
        collect_rs_files(
            &root.join("crates").join(crate_name).join("src"),
            &mut files,
        );
    }
    assert!(
        !files.is_empty(),
        "expected workspace Rust sources under crates/*/src"
    );

    let mut violations = Vec::new();

    for path in files {
        let rel = relative_unix(&root, &path);
        let content = fs::read_to_string(&path).expect("read source file");
        let lines = production_lines(&content);

        let is_theme_source = rel == "crates/mosaic-core/src/theme.rs";
        let is_theme_bridge = rel == "crates/mosaic-app/src/theme_bridge.rs";
        let is_root_plugin = rel == "crates/mosaic-app/src/root_plugin.rs";
        let is_title_bar = rel == "crates/mosaic-app/src/title_bar.rs";
        let is_app_crate = rel.starts_with("crates/mosaic-app/src/");
        let is_nsh_crate = rel.starts_with("crates/mosaic-nsh/src/");
        let is_nsh_ui_wrapper = rel == "crates/mosaic-nsh/src/ui.rs";

        for (line_no, code) in &lines {
            // 1. DirectWrite two-weight rule (400 + 600 only)
            if code.contains("FontWeight::MEDIUM") {
                violations.push(format!("{rel}:{line_no}: forbidden FontWeight::MEDIUM"));
            }

            // 2. No raw colour literals outside `mosaic-core/src/theme.rs`
            if !is_theme_source {
                for pattern in [
                    "RgbaColor::solid(",
                    "RgbaColor::rgba(",
                    "AdaptiveColor::new(",
                    "AdaptiveColor::rgb(",
                    "gpui_kit::black(",
                    "gpui_kit::white(",
                    "gpui_kit::rgb(",
                    "gpui_kit::rgba(",
                    "gpui_kit::hsla(",
                    " rgb(",
                    " rgba(",
                    " hsla(",
                    "(rgb(",
                    "(rgba(",
                    "(hsla(",
                ] {
                    if code.contains(pattern) {
                        violations.push(format!(
                            "{rel}:{line_no}: raw colour literal `{pattern}` outside mosaic-core/src/theme.rs"
                        ));
                    }
                }
                if !is_theme_bridge && code.contains("Hsla {") {
                    violations.push(format!(
                        "{rel}:{line_no}: direct `Hsla {{` construction outside theme_bridge.rs"
                    ));
                }
                if contains_hex_color_literal(code) {
                    violations.push(format!(
                        "{rel}:{line_no}: hex colour string literal outside mosaic-core/src/theme.rs"
                    ));
                }
                if !is_root_plugin && code.contains("transparent_black(") {
                    violations.push(format!(
                        "{rel}:{line_no}: transparent_black() is restricted to root_plugin.rs"
                    ));
                }
            }

            // 3. No `.dropdown_menu(` (hardcodes shadows causing dark Mica halos)
            if code.contains(".dropdown_menu(") {
                violations.push(format!(
                    "{rel}:{line_no}: forbidden `.dropdown_menu(`; use flat `.shadow_none()` Popover"
                ));
            }

            // 4. No unguarded `Tooltip::new(`
            if code.contains("Tooltip::new(") {
                violations.push(format!(
                    "{rel}:{line_no}: forbidden unguarded `Tooltip::new(`"
                ));
            }

            // 5. Title bar must never be cached (breaks Windows 11 Snap Layouts)
            if is_title_bar && code.contains(".cached(") {
                violations.push(format!(
                    "{rel}:{line_no}: forbidden `.cached(` in title_bar.rs"
                ));
            }

            // 7. Desktop anti-Web-inertia (`DA15`): zero `.cursor_pointer(` across all UI crates,
            //    and `Cursor::Pointer` is restricted strictly to `crates/mosaic-nsh/src/ui.rs` (`ui_external_link`).
            if (is_app_crate || is_nsh_crate) && code.contains(".cursor_pointer(") {
                violations.push(format!(
                    "{rel}:{line_no}: forbidden `.cursor_pointer(` on desktop control (DA15)"
                ));
            }
            if is_nsh_crate && !is_nsh_ui_wrapper && code.contains("Cursor::Pointer") {
                violations.push(format!(
                    "{rel}:{line_no}: `Cursor::Pointer` is restricted to ui_external_link in crates/mosaic-nsh/src/ui.rs"
                ));
            }

            // 8. NSH narrow UI wrapper boundary: zero `nsh_base` imports/references outside `ui.rs`
            if is_nsh_crate && !is_nsh_ui_wrapper && contains_nsh_base_reference(code) {
                violations.push(format!(
                    "{rel}:{line_no}: direct `nsh_base` usage outside crates/mosaic-nsh/src/ui.rs"
                ));
            }
        }

        // 6. Ban `PointerEvents::None` inside `.style_when(` in `mosaic-nsh`
        if is_nsh_crate {
            let joined: String = lines
                .iter()
                .map(|(_, l)| l.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if has_style_when_pointer_events_none(&joined) {
                violations.push(format!(
                    "{rel}: forbidden `PointerEvents::None` inside `.style_when(...)` (NSH footgun)"
                ));
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Design Atlas style guard failed:\n{}",
        violations.join("\n")
    );
}

#[test]
fn style_when_guard_handles_multibyte_chinese_text_without_panicking() {
    let safe_chinese = "view().child(text(\"支持 JPG、PNG、WebP、BMP、PDF；导出到新文件\")).style_when(active, |s| s.opacity(0.5))";
    assert!(!has_style_when_pointer_events_none(safe_chinese));

    let bad_chinese = "view().child(text(\"支持中文标题\")).style_when(disabled, |s| s.pointer_events(PointerEvents::None))";
    assert!(has_style_when_pointer_events_none(bad_chinese));
}

#[test]
fn nsh_base_boundary_guard_matches_direct_imports_and_paths() {
    assert!(contains_nsh_base_reference(
        "use nsh_base::{button, theme};"
    ));
    assert!(contains_nsh_base_reference("vec![nsh_base::registry()]"));
    assert!(contains_nsh_base_reference("let b = nsh_base::button();"));
    assert!(!contains_nsh_base_reference("use crate::ui::ui_button;"));
    assert!(!contains_nsh_base_reference("let my_nsh_base_token = 1;"));
}
