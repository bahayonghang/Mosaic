//! Mosaic desktop entry point (`gpui-kit` on `gpui-fast` + pure-Rust Embedded NSH).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod export_actions;
mod fonts;
mod import_actions;
mod overlay_guard;
mod page_nav;
mod pixel_mark;
mod root_plugin;
mod shell;
mod shortcuts;
mod sidebar_host;
mod status_bar;
mod theme_bridge;
mod title_bar;
mod toolbar;
mod viewport;

use gpui_kit::{
    AppContext as _, Bounds, Font, Pixels, SharedString, Size, TaskExt as _, TextSystem,
    TitlebarOptions, WindowBounds, WindowOptions,
    base::{LayoutDirection, Root},
    px, size,
};
use mosaic_core::{
    material::{MaterialInput, resolve_material},
    settings::load_settings,
    theme::{
        CJK_FONT_FALLBACKS, DEFAULT_WINDOW_HEIGHT, DEFAULT_WINDOW_WIDTH, MIN_WINDOW_HEIGHT,
        MIN_WINDOW_WIDTH, MONO_FONT_CANDIDATES, UI_FONT_CANDIDATES,
    },
    windows_os::query_os_capabilities,
};

use crate::{
    fonts::UiFonts,
    root_plugin::MosaicRootPlugin,
    shell::{MosaicShell, to_gpui_background_appearance},
};

const APP_ID: &str = "io.mosaic.desktop";

/// Clamps `900×600` minimum window bounds against the primary display's visible work area
/// (`gpui-windows.md` §1) so small or high-DPI monitors never trap the window off-screen.
pub fn resolve_window_min_size(visible_bounds: Option<Bounds<Pixels>>) -> Size<Pixels> {
    clamp_size_to_visible(MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, visible_bounds)
}

/// Clamps `1280×800` initial window bounds against the primary display's visible work area.
pub fn resolve_initial_window_size(visible_bounds: Option<Bounds<Pixels>>) -> Size<Pixels> {
    clamp_size_to_visible(DEFAULT_WINDOW_WIDTH, DEFAULT_WINDOW_HEIGHT, visible_bounds)
}

fn clamp_size_to_visible(
    desired_w: f32,
    desired_h: f32,
    visible_bounds: Option<Bounds<Pixels>>,
) -> Size<Pixels> {
    match visible_bounds {
        Some(bounds) => {
            let max_w: f32 = bounds.size.width.into();
            let max_h: f32 = bounds.size.height.into();
            size(
                px(desired_w.min(max_w.max(320.0))),
                px(desired_h.min(max_h.max(240.0))),
            )
        }
        None => size(px(desired_w), px(desired_h)),
    }
}

/// GPUI returns a fallback ID for unavailable faces. Read back the direct family
/// so diagnostics and both engines start from the same installed name.
fn resolved_family(candidate: &'static str, text_system: &TextSystem) -> SharedString {
    let id = text_system.resolve_font(&Font {
        family: candidate.into(),
        ..Font::default()
    });
    text_system.get_font_for_id(id).unwrap_or_default().family
}

fn probe_installed_font(candidates: &[&'static str], text_system: &TextSystem) -> String {
    let mut family = Font::default().family;
    for &candidate in candidates {
        family = resolved_family(candidate, text_system);
        if family.eq_ignore_ascii_case(candidate) {
            break;
        }
    }
    family.to_string()
}

/// Filters `CJK_FONT_FALLBACKS` against DirectWrite installation checks while preserving
/// Simplified Chinese (`Microsoft YaHei UI`) priority before Japanese/Korean fallbacks.
fn probe_cjk_fallbacks(text_system: &TextSystem) -> Vec<String> {
    CJK_FONT_FALLBACKS
        .iter()
        .copied()
        .filter(|name| resolved_family(name, text_system).eq_ignore_ascii_case(name))
        .map(str::to_owned)
        .collect()
}

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();

    // Register shared `mosaic_nsh` UI sets for pure-Rust embedded NSH surfaces (QuickJS disabled).
    nsh_platform_gpui::set_ui_sets(mosaic_nsh::ui_sets());

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            cx.set_app_identity(APP_ID, "Mosaic");
            gpui_kit::init(cx);
            gpui_kit::base::set_popups_beyond_window(false, cx);
            LayoutDirection::Ltr.set_global(cx);
            Root::register_plugin::<MosaicRootPlugin>(cx, MosaicRootPlugin::build);

            let fonts = UiFonts::new(
                probe_installed_font(UI_FONT_CANDIDATES, cx.text_system()),
                probe_cjk_fallbacks(cx.text_system()),
                probe_installed_font(MONO_FONT_CANDIDATES, cx.text_system()),
            );

            // Seed OS capability + persisted settings + R1 material state before first frame
            let initial_os = query_os_capabilities(false);
            #[cfg(feature = "brush-bench")]
            let benchmark = shell::brush_bench::Config::from_env();
            #[cfg(feature = "brush-bench")]
            let initial_settings = if benchmark.is_some() {
                mosaic_core::settings::AppSettings::default_for_os(initial_os.windows_build)
            } else {
                load_settings(initial_os.windows_build)
            };
            #[cfg(not(feature = "brush-bench"))]
            let initial_settings = load_settings(initial_os.windows_build);
            cx.set_reduce_motion(initial_os.reduce_motion);
            let initial_resolved = resolve_material(&MaterialInput {
                theme: initial_settings.theme,
                backdrop: initial_settings.backdrop,
                in_app_reduce_transparency: initial_settings.reduce_transparency,
                runtime_backdrop_error: None,
                os: initial_os,
            });

            let visible_bounds = cx.primary_display().map(|d| d.visible_bounds());
            let min_size = resolve_window_min_size(visible_bounds);
            let init_size = resolve_initial_window_size(visible_bounds);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, init_size, cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Mosaic".into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_min_size: Some(min_size),
                window_background: to_gpui_background_appearance(initial_resolved.backdrop),
                // Recommended by `nsh-platform-gpui` so embedded NSH views stay smooth while unfocused.
                inactive_frame_interval: None,
                app_id: Some(APP_ID.to_owned()),
                ..WindowOptions::default()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                let shell = cx.new(|cx| MosaicShell::new(fonts, initial_settings, window, cx));
                #[cfg(feature = "brush-bench")]
                if let Some(config) = benchmark {
                    shell::brush_bench::launch(config, shell.clone(), window, cx);
                }
                shell
            })
            .detach_and_log_err(cx);

            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::{resolve_initial_window_size, resolve_window_min_size};

    #[test]
    fn min_size_preserves_900x600_on_standard_desktop_display() {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1920.0), px(1040.0)));
        let min = resolve_window_min_size(Some(bounds));
        assert_eq!(min, size(px(900.0), px(600.0)));
        let init = resolve_initial_window_size(Some(bounds));
        assert_eq!(init, size(px(1280.0), px(800.0)));
    }

    #[test]
    fn min_size_clamps_to_small_or_high_dpi_work_area() {
        let small = Bounds::new(point(px(0.0), px(0.0)), size(px(800.0), px(540.0)));
        let min = resolve_window_min_size(Some(small));
        assert_eq!(min, size(px(800.0), px(540.0)));
        let init = resolve_initial_window_size(Some(small));
        assert_eq!(init, size(px(800.0), px(540.0)));
    }

    #[test]
    fn min_size_uses_defaults_when_display_is_unknown() {
        assert_eq!(resolve_window_min_size(None), size(px(900.0), px(600.0)));
        assert_eq!(
            resolve_initial_window_size(None),
            size(px(1280.0), px(800.0))
        );
    }
}
