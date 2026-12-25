//! Primary GPUI Kit Host Shell mounting the uncached `32px` custom title bar, opaque workspace
//! canvas hosting the live pure-Rust Embedded NSH Surface (`AppView`), and `28px` status bar.

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, WindowAppearance, WindowBackgroundAppearance, div,
    px,
};
use mosaic_core::{
    material::{
        BackdropPreference, EffectiveBackdrop, MaterialInput, OsCapabilities, ResolvedMaterial,
        resolve_material,
    },
    theme::ThemeMode,
    windows_os::{query_os_capabilities, restore_dwm_default_corners, sync_dwm_dark_mode},
};
use nsh_platform_gpui::{App as NshApp, AppOptions, AppView, Root as NshRoot};

use crate::{
    root_plugin::ActiveMaterialGlobal,
    theme_bridge::{apply_to_gpui_theme, to_gpui_hsla, to_nsh_appearance, to_nsh_theme},
    title_bar::{TitleBarProps, render_title_bar},
};

/// Status bar height (`DESIGN.md` & `ADR-0001`).
const STATUS_BAR_HEIGHT_PX: f32 = 28.0;

/// Maps Mosaic's resolved R1 backdrop to GPUI's platform `WindowBackgroundAppearance`.
pub fn to_gpui_background_appearance(backdrop: EffectiveBackdrop) -> WindowBackgroundAppearance {
    match backdrop {
        EffectiveBackdrop::Mica => WindowBackgroundAppearance::MicaBackdrop,
        EffectiveBackdrop::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
        EffectiveBackdrop::Acrylic => WindowBackgroundAppearance::Blurred,
        EffectiveBackdrop::Opaque => WindowBackgroundAppearance::Opaque,
    }
}

fn is_window_appearance_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

#[cfg(windows)]
fn window_hwnd(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

#[cfg(not(windows))]
fn window_hwnd(_window: &Window) -> Option<isize> {
    None
}

/// Top-level GPUI Host Shell view for Mosaic.
pub struct MosaicShell {
    theme_mode: ThemeMode,
    backdrop_pref: BackdropPreference,
    in_app_reduce_transparency: bool,
    runtime_backdrop_error: Option<String>,
    os: OsCapabilities,
    resolved: ResolvedMaterial,
    last_backdrop: Option<EffectiveBackdrop>,
    ui_font: String,
    mono_font: String,
    font_probe_summary: String,
    nsh_view: Entity<AppView>,
    _subscriptions: Vec<Subscription>,
}

impl MosaicShell {
    pub fn new(
        ui_font: String,
        mono_font: String,
        font_probe_summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let system_dark = is_window_appearance_dark(window.appearance());
        let os = query_os_capabilities(system_dark);
        let runtime_backdrop_error = Self::debug_forced_backdrop_error();
        let theme_mode = ThemeMode::System;
        let backdrop_pref = BackdropPreference::Mica;
        let in_app_reduce_transparency = false;

        let initial_resolved = resolve_material(&MaterialInput {
            theme: theme_mode,
            backdrop: backdrop_pref,
            in_app_reduce_transparency,
            runtime_backdrop_error: runtime_backdrop_error.clone(),
            os,
        });

        let initial_nsh_appearance = to_nsh_appearance(initial_resolved.appearance);
        let nsh_view = cx.new(|cx| {
            let options = AppOptions {
                title: "Mosaic".to_owned(),
                app_id: "io.mosaic.desktop".to_owned(),
                inline_root: true,
                appearance: initial_nsh_appearance,
                transparent: false,
                ..AppOptions::default()
            };
            let view = AppView::new(options, window, cx);
            view.on_error(|err| {
                log::error!("Embedded NSH surface error: {err}");
            });
            view.load(NshApp::Rust(NshRoot::of::<mosaic_nsh::EmptyStateSurface>()));
            view
        });

        // Lifecycle moments 2 & 3: appearance changes and window activation
        let sub_appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.on_window_appearance_changed(window, cx);
        });
        let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
            this.on_window_activation_changed(window, cx);
        });

        let mut shell = Self {
            theme_mode,
            backdrop_pref,
            in_app_reduce_transparency,
            runtime_backdrop_error,
            os,
            resolved: initial_resolved,
            last_backdrop: None,
            ui_font,
            mono_font,
            font_probe_summary,
            nsh_view,
            _subscriptions: vec![sub_appearance, sub_activation],
        };

        // Lifecycle moment 1: unconditionally sync before first frame
        shell.sync_visual_state(window, cx);
        shell
    }

    fn debug_forced_backdrop_error() -> Option<String> {
        if cfg!(debug_assertions)
            && let Ok(val) = std::env::var("MOSAIC_DEBUG_FORCE_BACKDROP_ERROR")
            && !val.trim().is_empty()
        {
            return Some(val);
        }
        None
    }

    fn current_material_input(&self) -> MaterialInput {
        MaterialInput {
            theme: self.theme_mode,
            backdrop: self.backdrop_pref,
            in_app_reduce_transparency: self.in_app_reduce_transparency,
            runtime_backdrop_error: self.runtime_backdrop_error.clone(),
            os: self.os,
        }
    }

    /// Lifecycle moment 4a: user switches theme polarity (`System` / `Light` / `Dark` / `Black`).
    pub fn set_theme_mode(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.theme_mode = mode;
        self.sync_visual_state(window, cx);
    }

    /// Lifecycle moment 4b: user switches Windows Material Tier (`Mica` / `MicaAlt` / `Acrylic` / `Solid`).
    pub fn set_backdrop(
        &mut self,
        pref: BackdropPreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.backdrop_pref = pref;
        // Clear any transient error when user explicitly retries a material.
        self.runtime_backdrop_error = Self::debug_forced_backdrop_error();
        self.sync_visual_state(window, cx);
    }

    /// Lifecycle moment 4c: user toggles in-app Reduce Transparency.
    pub fn toggle_reduce_transparency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_app_reduce_transparency = !self.in_app_reduce_transparency;
        self.sync_visual_state(window, cx);
    }

    fn on_window_appearance_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.os = query_os_capabilities(is_window_appearance_dark(window.appearance()));
        self.sync_visual_state(window, cx);
    }

    fn on_window_activation_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.os = query_os_capabilities(is_window_appearance_dark(window.appearance()));
        self.sync_visual_state(window, cx);
    }

    /// Synchronizes R1 material state, DWM dark mode, DWM corners, `RootPlugin`, GPUI theme,
    /// reduced motion, and the Embedded NSH Surface atomically.
    fn sync_visual_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut resolved = resolve_material(&self.current_material_input());

        if let Some(hwnd) = window_hwnd(window) {
            // Unconditional DWM dark-mode sync at all 4 lifecycle moments (`gpui-windows.md` §1)
            if let Err(hr) = sync_dwm_dark_mode(hwnd, resolved.appearance.is_dark()) {
                log::warn!("DWMWA_USE_IMMERSIVE_DARK_MODE failed (HRESULT=0x{hr:08x})");
                if resolved.root_transparent {
                    self.runtime_backdrop_error = Some(format!(
                        "DwmSetWindowAttribute(dark_mode) HRESULT=0x{hr:08x}"
                    ));
                    resolved = resolve_material(&self.current_material_input());
                }
            }

            // Restore native Windows 11 rounded corners when leaving Acrylic (`gpui-windows.md` §6)
            if self.last_backdrop == Some(EffectiveBackdrop::Acrylic)
                && resolved.backdrop != EffectiveBackdrop::Acrylic
                && let Err(hr) = restore_dwm_default_corners(hwnd)
            {
                log::warn!("DWMWA_WINDOW_CORNER_PREFERENCE restore failed (HRESULT=0x{hr:08x})");
            }
        }

        window.set_background_appearance(to_gpui_background_appearance(resolved.backdrop));
        self.last_backdrop = Some(resolved.backdrop);
        self.resolved = resolved.clone();

        cx.set_reduce_motion(self.os.reduce_motion);
        cx.set_global(ActiveMaterialGlobal(resolved.clone()));
        apply_to_gpui_theme(&resolved, &self.ui_font, &self.mono_font, cx);

        let nsh_theme = to_nsh_theme(resolved.tokens, &self.ui_font, &self.mono_font);
        let nsh_appearance = to_nsh_appearance(resolved.appearance);
        self.nsh_view.update(cx, |view, cx| {
            view.set_theme(Some(nsh_theme), cx);
            view.set_appearance(nsh_appearance, cx);
        });

        cx.notify();
        window.refresh();
    }
}

impl Render for MosaicShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.resolved.tokens;
        let shell_weak = cx.weak_entity();

        let title_bar = render_title_bar(
            TitleBarProps {
                shell: shell_weak,
                theme_mode: self.theme_mode,
                backdrop_pref: self.backdrop_pref,
                in_app_reduce_transparency: self.in_app_reduce_transparency,
                os: &self.os,
                resolved: &self.resolved,
                font_probe_summary: &self.font_probe_summary,
            },
            window,
        );

        let os_summary = match self.os.windows_build {
            Some(build) => format!("Win Build {build}"),
            None => "Desktop".to_owned(),
        };
        let motion_summary = if self.os.reduce_motion {
            "减弱动效"
        } else {
            "标准动效"
        };

        div()
            .id("mosaic-host-shell")
            .size_full()
            .flex()
            .flex_col()
            .text_color(to_gpui_hsla(tokens.ink))
            .child(title_bar)
            .child(
                // Opaque workspace surface separating canvas/content from Mica window chrome
                div()
                    .id("mosaic-workspace-stage")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .bg(to_gpui_hsla(tokens.canvas_bg))
                    .child(
                        div()
                            .id("mosaic-nsh-host")
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .child(self.nsh_view.clone()),
                    ),
            )
            .child(
                // 28px status bar (`DESIGN.md` & `ADR-0001`)
                div()
                    .id("mosaic-status-bar")
                    .w_full()
                    .h(px(STATUS_BAR_HEIGHT_PX))
                    .px_3()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .bg(to_gpui_hsla(tokens.bar_bg))
                    .border_t_1()
                    .border_color(to_gpui_hsla(tokens.divider))
                    .text_size(px(11.0))
                    .text_color(to_gpui_hsla(tokens.muted))
                    .child(format!(
                        "就绪 · 无打开文档 · {os_summary} · {motion_summary}"
                    ))
                    .child(format!("{} · 100%", self.font_probe_summary)),
            )
    }
}
