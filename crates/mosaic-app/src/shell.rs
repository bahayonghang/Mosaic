//! Primary GPUI Kit Host Shell mounting the uncached `32px` custom title bar, opaque workspace
//! canvas hosting the live pure-Rust Embedded NSH Surface (`AppView`), and `28px` status bar.

use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, WindowAppearance, WindowBackgroundAppearance, div,
    px,
};
use mosaic_core::{
    material::{
        BackdropPreference, EffectiveBackdrop, MaterialInput, ResolvedMaterial, resolve_material,
    },
    theme::{META_PX, STATUSBAR_HEIGHT, ThemeMode},
    windows_os::{
        query_os_capabilities, restore_dwm_default_corners, sync_dwm_dark_mode, verify_dwm_backdrop,
    },
};
use nsh_platform_gpui::{App as NshApp, AppOptions, AppView, Root as NshRoot};

use crate::{
    root_plugin::ActiveMaterialGlobal,
    theme_bridge::{apply_to_gpui_theme, to_gpui_hsla, to_nsh_appearance, to_nsh_theme},
    title_bar::{TitleBarProps, render_title_bar},
};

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
    material: MaterialInput,
    resolved: ResolvedMaterial,
    last_backdrop: Option<EffectiveBackdrop>,
    ui_font: String,
    cjk_fallbacks: Vec<String>,
    mono_font: String,
    font_probe_summary: String,
    nsh_view: Entity<AppView>,
    _subscriptions: Vec<Subscription>,
}

impl MosaicShell {
    pub fn new(
        ui_font: String,
        cjk_fallbacks: Vec<String>,
        mono_font: String,
        font_probe_summary: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let system_dark = is_window_appearance_dark(window.appearance());
        let material = MaterialInput {
            theme: ThemeMode::System,
            backdrop: BackdropPreference::Mica,
            in_app_reduce_transparency: false,
            runtime_backdrop_error: None,
            os: query_os_capabilities(system_dark),
        };
        let initial_resolved = resolve_material(&material);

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

        // Lifecycle moments 2 & 3: system appearance callbacks and window activation.
        // In `gpui-fast-windows`, `handle_system_theme_changed` invokes our callback BEFORE
        // calling its own `configure_dwm_dark_mode(handle, new_appearance)`, so appearance
        // changes also schedule a deferred post-GPUI DWM dark-mode re-sync to preserve a
        // fixed in-app Light/Dark/OLED polarity.
        let sub_appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.refresh_os_and_sync(window, cx, true);
        });
        let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
            this.refresh_os_and_sync(window, cx, false);
        });

        let mut shell = Self {
            material,
            resolved: initial_resolved,
            last_backdrop: None,
            ui_font,
            cjk_fallbacks,
            mono_font,
            font_probe_summary,
            nsh_view,
            _subscriptions: vec![sub_appearance, sub_activation],
        };

        // Lifecycle moment 1: unconditionally sync before first frame
        shell.sync_visual_state(window, cx);
        shell
    }

    /// Lifecycle moment 4a: user switches theme polarity (`System` / `Light` / `Dark` / `Black`).
    pub fn set_theme_mode(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.material.theme = mode;
        self.sync_visual_state(window, cx);
    }

    /// Lifecycle moment 4b: user switches Windows Material Tier (`Mica` / `MicaAlt` / `Acrylic` / `Solid`).
    pub fn set_backdrop(
        &mut self,
        pref: BackdropPreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.material.backdrop = pref;
        // Clear prior runtime error when the user explicitly selects a backdrop.
        self.material.runtime_backdrop_error = None;
        self.sync_visual_state(window, cx);
    }

    /// Lifecycle moment 4c: user toggles in-app Reduce Transparency.
    pub fn toggle_reduce_transparency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.material.in_app_reduce_transparency = !self.material.in_app_reduce_transparency;
        self.sync_visual_state(window, cx);
    }

    fn refresh_os_and_sync(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        defer_dwm_resync: bool,
    ) {
        self.material.os = query_os_capabilities(is_window_appearance_dark(window.appearance()));
        self.sync_visual_state(window, cx);

        if defer_dwm_resync {
            let expected_dark = self.resolved.appearance.is_dark();
            window.defer(cx, move |window, _| {
                if let Some(hwnd) = window_hwnd(window)
                    && let Err(hr) = sync_dwm_dark_mode(hwnd, expected_dark)
                {
                    log::warn!(
                        "Deferred DWMWA_USE_IMMERSIVE_DARK_MODE re-sync failed (HRESULT=0x{hr:08x})"
                    );
                }
            });
        }
    }

    /// Synchronizes R1 material state, DWM dark mode, real DWM backdrop verification (`TKR-07`),
    /// DWM corners, `RootPlugin`, GPUI theme, reduced motion, and the Embedded NSH Surface atomically.
    fn sync_visual_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut resolved = resolve_material(&self.material);
        let hwnd = window_hwnd(window);

        if let Some(hwnd) = hwnd {
            // Unconditional DWM dark-mode sync at all 4 lifecycle moments (`gpui-windows.md` §1)
            if let Err(hr) = sync_dwm_dark_mode(hwnd, resolved.appearance.is_dark()) {
                log::warn!("DWMWA_USE_IMMERSIVE_DARK_MODE failed (HRESULT=0x{hr:08x})");
                if resolved.root_transparent {
                    self.material.runtime_backdrop_error = Some(format!(
                        "DwmSetWindowAttribute(dark_mode) HRESULT=0x{hr:08x}"
                    ));
                    resolved = resolve_material(&self.material);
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

        // Verify that DWM actually accepted the requested Windows 11 system backdrop (`TKR-07`),
        // since `gpui-fast-windows` logs and discards `DwmSetWindowAttribute` errors internally.
        if resolved.root_transparent
            && let Some(hwnd) = hwnd
            && let Err(err) = verify_dwm_backdrop(hwnd, resolved.backdrop)
        {
            log::warn!("Windows backdrop verification failed, falling back to Opaque: {err}");
            self.material.runtime_backdrop_error = Some(err);
            resolved = resolve_material(&self.material);
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        }

        self.last_backdrop = Some(resolved.backdrop);
        self.resolved = resolved.clone();

        cx.set_reduce_motion(self.material.os.reduce_motion);
        cx.set_global(ActiveMaterialGlobal {
            resolved: resolved.clone(),
            cjk_fallbacks: self.cjk_fallbacks.clone(),
        });
        apply_to_gpui_theme(&resolved, &self.ui_font, &self.mono_font, cx);

        let nsh_theme = to_nsh_theme(
            resolved.tokens,
            &self.ui_font,
            &self.cjk_fallbacks,
            &self.mono_font,
        );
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
                material: &self.material,
                resolved: &self.resolved,
                font_probe_summary: &self.font_probe_summary,
            },
            window,
        );

        let os_summary = match self.material.os.windows_build {
            Some(build) => format!("Win Build {build}"),
            None => "Desktop".to_owned(),
        };
        let motion_summary = if self.material.os.reduce_motion {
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
                    .h(px(STATUSBAR_HEIGHT))
                    .px_3()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .bg(to_gpui_hsla(tokens.bar_bg))
                    .border_t_1()
                    .border_color(to_gpui_hsla(tokens.divider))
                    .text_size(px(META_PX))
                    .text_color(to_gpui_hsla(tokens.muted))
                    .child(format!(
                        "就绪 · 无打开文档 · {os_summary} · {motion_summary}"
                    ))
                    .child(format!("{} · 100%", self.font_probe_summary)),
            )
    }
}
