//! Primary GPUI Kit Host Shell mounting the uncached `32px` custom title bar, opaque workspace
//! stage hosting pure-Rust Embedded NSH Surfaces (`EmptyState`, `FolderTree`, `Settings`, `About`,
//! `ConfirmDialog`), native drag-and-drop, persisted JSON settings, and `28px` status bar.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use gpui_kit::{
    AppContext as _, Context, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, WindowAppearance, WindowBackgroundAppearance, div,
    prelude::FluentBuilder as _, px,
};
use mosaic_core::{
    import_scanner::ImportScanFilter,
    material::{
        BackdropPreference, EffectiveBackdrop, MaterialInput, ResolvedMaterial, resolve_material,
    },
    overlay::ConfirmDialogKind,
    settings::{AppSettings, load_settings, save_settings, validate_and_normalize_export_suffix},
    theme::{BODY_PX, META_PX, RADIUS_CARD, SPACE_SM, STATUSBAR_HEIGHT, TITLE_PX, ThemeMode},
    windows_os::{
        query_os_capabilities, restore_dwm_default_corners, sync_dwm_dark_mode, verify_dwm_backdrop,
    },
    workspace::{RemovalOutcome, ResetOutcome, Workspace},
};
use mosaic_nsh::{
    AboutSurface, ConfirmDialogSurface, EmptyStateSurface, FolderTreeSurface, SettingsSurface,
    about_surface::{
        ABOUT_ACTION_CHANNEL, ABOUT_STATE_EVENT, AboutSurfaceAction, AboutSurfaceState,
    },
    confirm_dialog::{
        CONFIRM_DIALOG_ACTION_CHANNEL, CONFIRM_DIALOG_STATE_EVENT, ConfirmDialogAction,
        ConfirmDialogState,
    },
    empty_state::{EmptyStateAction, WORKSPACE_ACTION_CHANNEL, decode_workspace_action},
    folder_tree::{
        FOLDER_TREE_ACTION_CHANNEL, FOLDER_TREE_STATE_EVENT, FolderTreeAction,
        FolderTreeSurfaceState,
    },
    settings_surface::{
        SETTINGS_ACTION_CHANNEL, SETTINGS_STATE_EVENT, SettingsSurfaceAction, SettingsSurfaceState,
    },
};
use nsh_platform_gpui::{App as NshApp, AppOptions, AppView, Root as NshRoot};

use crate::{
    import_actions::{
        ImportToast, accept_drop_paths, can_accept_external_paths, pick_image_files,
        pick_import_folder, render_drop_overlay_banner, render_import_toast, spawn_import_scan,
    },
    overlay_guard::{OverlayInputGuard, OverlayKeyHandling},
    root_plugin::ActiveMaterialGlobal,
    sidebar_host::{SidebarHostState, render_sidebar_container, render_sidebar_resize_handle},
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

enum NshShellEvent {
    EmptyState(EmptyStateAction),
    FolderTree(FolderTreeAction),
    Settings(SettingsSurfaceAction),
    About(AboutSurfaceAction),
    ConfirmDialog(ConfirmDialogAction),
}

fn spawn_nsh_surface(
    root: NshRoot,
    initial_appearance: nsh_platform_gpui::Appearance,
    window: &mut Window,
    cx: &mut Context<MosaicShell>,
) -> Entity<AppView> {
    cx.new(|cx| {
        let options = AppOptions {
            title: "Mosaic".to_owned(),
            app_id: "io.mosaic.desktop".to_owned(),
            inline_root: true,
            appearance: initial_appearance,
            transparent: false,
            ..AppOptions::default()
        };
        let view = AppView::new(options, window, cx);
        view.on_error(|err| {
            log::error!("Embedded NSH surface error: {err}");
        });
        view.load(NshApp::Rust(root));
        view
    })
}

/// Top-level GPUI Host Shell view for Mosaic.
pub struct MosaicShell {
    settings: AppSettings,
    material: MaterialInput,
    resolved: ResolvedMaterial,
    last_backdrop: Option<EffectiveBackdrop>,
    ui_font: String,
    cjk_fallbacks: Vec<String>,
    mono_font: String,
    font_probe_summary: String,
    workspace: Workspace,
    overlay_guard: OverlayInputGuard,
    sidebar: SidebarHostState,
    resizing_sidebar: bool,
    resize_origin_x: f32,
    resize_origin_width: f32,
    toast: Option<ImportToast>,
    root_focus: FocusHandle,
    empty_state_view: Entity<AppView>,
    folder_tree_view: Entity<AppView>,
    settings_view: Entity<AppView>,
    about_view: Entity<AppView>,
    confirm_dialog_view: Entity<AppView>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for MosaicShell {
    fn focus_handle(&self, _cx: &gpui_kit::App) -> FocusHandle {
        self.root_focus.clone()
    }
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
        let os = query_os_capabilities(system_dark);
        let settings = load_settings(os.windows_build);

        let material = MaterialInput {
            theme: settings.theme,
            backdrop: settings.backdrop,
            in_app_reduce_transparency: settings.reduce_transparency,
            runtime_backdrop_error: None,
            os,
        };
        let initial_resolved = resolve_material(&material);
        let initial_nsh_appearance = to_nsh_appearance(initial_resolved.appearance);

        let (nsh_tx, nsh_rx) = mpsc::channel::<NshShellEvent>();
        let nsh_tx = Arc::new(Mutex::new(nsh_tx));

        let empty_state_view = spawn_nsh_surface(
            NshRoot::of::<EmptyStateSurface>(),
            initial_nsh_appearance,
            window,
            cx,
        );
        let folder_tree_view = spawn_nsh_surface(
            NshRoot::of::<FolderTreeSurface>(),
            initial_nsh_appearance,
            window,
            cx,
        );
        let settings_view = spawn_nsh_surface(
            NshRoot::of::<SettingsSurface>(),
            initial_nsh_appearance,
            window,
            cx,
        );
        let about_view = spawn_nsh_surface(
            NshRoot::of::<AboutSurface>(),
            initial_nsh_appearance,
            window,
            cx,
        );
        let confirm_dialog_view = spawn_nsh_surface(
            NshRoot::of::<ConfirmDialogSurface>(),
            initial_nsh_appearance,
            window,
            cx,
        );

        {
            let tx = nsh_tx.clone();
            empty_state_view
                .read(cx)
                .host()
                .handle(WORKSPACE_ACTION_CHANNEL, move |mut call| {
                    if let Some(action) = decode_workspace_action(&call.take_data())
                        && let Ok(guard) = tx.lock()
                    {
                        let _ = guard.send(NshShellEvent::EmptyState(action));
                    }
                });
        }
        {
            let tx = nsh_tx.clone();
            folder_tree_view
                .read(cx)
                .host()
                .handle(FOLDER_TREE_ACTION_CHANNEL, move |mut call| {
                    if let Ok(action) = serde_json::from_value::<FolderTreeAction>(call.take_data())
                        && let Ok(guard) = tx.lock()
                    {
                        let _ = guard.send(NshShellEvent::FolderTree(action));
                    }
                });
        }
        {
            let tx = nsh_tx.clone();
            settings_view
                .read(cx)
                .host()
                .handle(SETTINGS_ACTION_CHANNEL, move |mut call| {
                    if let Ok(action) =
                        serde_json::from_value::<SettingsSurfaceAction>(call.take_data())
                        && let Ok(guard) = tx.lock()
                    {
                        let _ = guard.send(NshShellEvent::Settings(action));
                    }
                });
        }
        {
            let tx = nsh_tx.clone();
            let about_host = about_view.read(cx).host();
            about_host.handle(ABOUT_ACTION_CHANNEL, move |mut call| {
                if let Ok(action) = serde_json::from_value::<AboutSurfaceAction>(call.take_data())
                    && let Ok(guard) = tx.lock()
                {
                    let _ = guard.send(NshShellEvent::About(action));
                }
            });
            about_host.handle_open_url(|req| {
                let url = req.url().to_owned();
                if let Err(err) = open::that(&url) {
                    log::warn!("Failed to open URL `{url}`: {err}");
                }
                req.handled();
            });
        }
        {
            let tx = nsh_tx.clone();
            confirm_dialog_view.read(cx).host().handle(
                CONFIRM_DIALOG_ACTION_CHANNEL,
                move |mut call| {
                    if let Ok(action) =
                        serde_json::from_value::<ConfirmDialogAction>(call.take_data())
                        && let Ok(guard) = tx.lock()
                    {
                        let _ = guard.send(NshShellEvent::ConfirmDialog(action));
                    }
                },
            );
        }

        let shared_rx = Arc::new(Mutex::new(nsh_rx));
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                let rx_clone = shared_rx.clone();
                let next_event = cx
                    .background_executor()
                    .spawn(async move {
                        let guard = rx_clone.lock().ok()?;
                        guard.recv().ok()
                    })
                    .await;
                let Some(event) = next_event else {
                    break;
                };
                if weak
                    .update_in(cx, |shell, window, cx| {
                        shell.handle_nsh_event(event, window, cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let root_focus = cx.focus_handle();
        let settings_trigger_focus = cx.focus_handle();
        let overlay_guard = OverlayInputGuard::new(settings_trigger_focus);

        let sub_appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.refresh_os_and_sync(window, cx, true);
        });
        let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
            this.refresh_os_and_sync(window, cx, false);
        });

        let mut shell = Self {
            settings,
            material,
            resolved: initial_resolved,
            last_backdrop: None,
            ui_font,
            cjk_fallbacks,
            mono_font,
            font_probe_summary,
            workspace: Workspace::new(),
            overlay_guard,
            sidebar: SidebarHostState::new(),
            resizing_sidebar: false,
            resize_origin_x: 0.0,
            resize_origin_width: 0.0,
            toast: None,
            root_focus,
            empty_state_view,
            folder_tree_view,
            settings_view,
            about_view,
            confirm_dialog_view,
            _subscriptions: vec![sub_appearance, sub_activation],
        };

        shell.sync_visual_state(window, cx);
        shell.push_all_surface_states(cx);
        shell
    }

    fn persist_settings(&self) {
        if let Err(err) = save_settings(&self.settings) {
            log::warn!("Failed to persist settings.json: {err}");
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = mode;
        self.material.theme = mode;
        self.persist_settings();
        self.sync_visual_state(window, cx);
        self.push_settings_surface_state(cx);
    }

    pub fn set_backdrop(
        &mut self,
        pref: BackdropPreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.backdrop = pref;
        self.material.backdrop = pref;
        self.material.runtime_backdrop_error = None;
        self.persist_settings();
        self.sync_visual_state(window, cx);
        self.push_settings_surface_state(cx);
    }

    pub fn toggle_reduce_transparency(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_reduce_transparency(!self.material.in_app_reduce_transparency, window, cx);
    }

    pub fn set_reduce_transparency(
        &mut self,
        enabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.reduce_transparency = enabled;
        self.material.in_app_reduce_transparency = enabled;
        self.persist_settings();
        self.sync_visual_state(window, cx);
        self.push_settings_surface_state(cx);
    }

    pub fn open_settings(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_guard.open_settings();
        self.push_settings_surface_state(cx);
        cx.notify();
    }

    pub fn open_about(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.overlay_guard.open_about();
        self.push_about_surface_state(cx);
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.toggle();
        cx.notify();
    }

    fn push_all_surface_states(&self, cx: &gpui_kit::App) {
        self.push_settings_surface_state(cx);
        self.push_about_surface_state(cx);
        self.push_folder_tree_state(cx);
        self.push_confirm_dialog_state(cx);
    }

    fn push_settings_surface_state(&self, cx: &gpui_kit::App) {
        let override_note = self
            .resolved
            .override_reason
            .as_ref()
            .map(|r| r.display_zh());
        let snapshot = SettingsSurfaceState::from_settings(
            &self.settings,
            self.material.os.windows_build,
            override_note,
        );
        if let Ok(payload) = serde_json::to_value(snapshot) {
            let _ = self
                .settings_view
                .read(cx)
                .host()
                .send(SETTINGS_STATE_EVENT, payload);
        }
    }

    fn push_about_surface_state(&self, cx: &gpui_kit::App) {
        let snapshot = AboutSurfaceState::default();
        if let Ok(payload) = serde_json::to_value(snapshot) {
            let _ = self
                .about_view
                .read(cx)
                .host()
                .send(ABOUT_STATE_EVENT, payload);
        }
    }

    fn push_folder_tree_state(&self, cx: &gpui_kit::App) {
        let snapshot = FolderTreeSurfaceState::from_workspace(&self.workspace);
        if let Ok(payload) = serde_json::to_value(snapshot) {
            let _ = self
                .folder_tree_view
                .read(cx)
                .host()
                .send(FOLDER_TREE_STATE_EVENT, payload);
        }
    }

    fn push_confirm_dialog_state(&self, cx: &gpui_kit::App) {
        let snapshot = ConfirmDialogState {
            dialog: self.overlay_guard.stack().confirm_dialog().cloned(),
        };
        if let Ok(payload) = serde_json::to_value(snapshot) {
            let _ = self
                .confirm_dialog_view
                .read(cx)
                .host()
                .send(CONFIRM_DIALOG_STATE_EVENT, payload);
        }
    }

    fn trigger_open_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_guard.is_overlay_active() {
            return;
        }
        cx.spawn_in(window, async move |weak, cx| {
            let Some(paths) = pick_image_files(None).await else {
                return;
            };
            let _ = weak.update_in(cx, |shell, window, cx| {
                shell.import_paths_async(paths, window, cx);
            });
        })
        .detach();
    }

    fn trigger_open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_guard.is_overlay_active() {
            return;
        }
        cx.spawn_in(window, async move |weak, cx| {
            let Some(folder) = pick_import_folder(None).await else {
                return;
            };
            let _ = weak.update_in(cx, |shell, window, cx| {
                shell.import_paths_async(vec![folder], window, cx);
            });
        })
        .detach();
    }

    fn import_paths_async(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() || self.overlay_guard.is_overlay_active() {
            return;
        }
        let scan_task = spawn_import_scan(paths, ImportScanFilter::ImagesOnly, cx);
        cx.spawn_in(window, async move |weak, cx| {
            let scan_result = scan_task.await;
            let _ = weak.update_in(cx, |shell, _window, cx| {
                let batch_outcome = shell.workspace.import_batch(scan_result.documents.clone());
                shell.toast = Some(ImportToast::from_import(&batch_outcome, &scan_result));
                shell.push_folder_tree_state(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn handle_nsh_event(
        &mut self,
        event: NshShellEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            NshShellEvent::EmptyState(action) => match action {
                EmptyStateAction::OpenFiles => self.trigger_open_files(window, cx),
                EmptyStateAction::OpenFolder => self.trigger_open_folder(window, cx),
            },
            NshShellEvent::FolderTree(action) => match action {
                FolderTreeAction::SelectDocument { doc_id } => {
                    self.workspace.select_document(&doc_id);
                    self.push_folder_tree_state(cx);
                    cx.notify();
                }
                FolderTreeAction::ToggleFolder { folder_key } => {
                    self.workspace.toggle_folder(&folder_key);
                    self.push_folder_tree_state(cx);
                    cx.notify();
                }
                FolderTreeAction::ExpandAll => {
                    self.workspace.expand_all_folders();
                    self.push_folder_tree_state(cx);
                    cx.notify();
                }
                FolderTreeAction::CollapseAll => {
                    self.workspace.collapse_all_folders();
                    self.push_folder_tree_state(cx);
                    cx.notify();
                }
                FolderTreeAction::RequestRemoveDocument { doc_id } => {
                    match self.workspace.request_remove_document(&doc_id) {
                        RemovalOutcome::Removed { .. } | RemovalOutcome::NotFound => {
                            self.push_folder_tree_state(cx);
                            cx.notify();
                        }
                        RemovalOutcome::NeedsConfirm { doc_id, file_name } => {
                            self.overlay_guard
                                .open_confirm(ConfirmDialogKind::RemoveDocument {
                                    doc_id,
                                    file_name,
                                });
                            self.push_confirm_dialog_state(cx);
                            cx.notify();
                        }
                    }
                }
                FolderTreeAction::RequestResetWorkspace => {
                    match self.workspace.request_reset_workspace() {
                        ResetOutcome::AlreadyEmpty | ResetOutcome::Cleared { .. } => {
                            self.push_folder_tree_state(cx);
                            cx.notify();
                        }
                        ResetOutcome::NeedsConfirm {
                            total_count,
                            unexported_count,
                        } => {
                            self.overlay_guard
                                .open_confirm(ConfirmDialogKind::ResetWorkspace {
                                    total_count,
                                    unexported_count,
                                });
                            self.push_confirm_dialog_state(cx);
                            cx.notify();
                        }
                    }
                }
            },
            NshShellEvent::Settings(action) => match action {
                SettingsSurfaceAction::SaveExportSuffix { export_suffix } => {
                    if let Ok(normalized) = validate_and_normalize_export_suffix(&export_suffix) {
                        self.settings.export_suffix = normalized;
                        self.persist_settings();
                        self.push_settings_surface_state(cx);
                        cx.notify();
                    }
                }
                SettingsSurfaceAction::SetTheme { theme } => {
                    self.set_theme_mode(theme, window, cx);
                }
                SettingsSurfaceAction::SetBackdrop { backdrop } => {
                    self.set_backdrop(backdrop, window, cx);
                }
                SettingsSurfaceAction::SetReduceTransparency { enabled } => {
                    self.set_reduce_transparency(enabled, window, cx);
                }
                SettingsSurfaceAction::Close => {
                    self.overlay_guard
                        .close_settings_and_restore_focus(window, cx);
                    self.push_settings_surface_state(cx);
                    cx.notify();
                }
            },
            NshShellEvent::About(action) => match action {
                AboutSurfaceAction::OpenRepository { url } => {
                    if let Err(err) = open::that(&url) {
                        log::warn!("Failed to open repository URL `{url}`: {err}");
                    }
                }
                AboutSurfaceAction::Close => {
                    self.overlay_guard.stack_mut().close_about();
                    if !self.overlay_guard.is_overlay_active() {
                        self.overlay_guard
                            .settings_trigger_focus()
                            .focus(window, cx);
                    }
                    cx.notify();
                }
            },
            NshShellEvent::ConfirmDialog(action) => {
                let pending = self.overlay_guard.stack_mut().close_confirm();
                if matches!(action, ConfirmDialogAction::Confirm)
                    && let Some(kind) = pending
                {
                    match kind {
                        ConfirmDialogKind::RemoveDocument { doc_id, .. } => {
                            self.workspace.confirm_remove_document(&doc_id);
                        }
                        ConfirmDialogKind::ResetWorkspace { .. } => {
                            self.workspace.confirm_reset_workspace();
                        }
                        ConfirmDialogKind::CloseWindow { .. } => {
                            window.remove_window();
                        }
                    }
                }
                self.push_confirm_dialog_state(cx);
                self.push_folder_tree_state(cx);
                cx.notify();
            }
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.overlay_guard.handle_key_down(event, window, cx) {
            OverlayKeyHandling::Dismissed(_) => {
                self.push_confirm_dialog_state(cx);
                self.push_settings_surface_state(cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            OverlayKeyHandling::Suppressed => {
                return;
            }
            OverlayKeyHandling::PassThrough => {}
        }

        if self
            .sidebar
            .handle_key_down(event, self.overlay_guard.is_overlay_active())
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }

        let ks = &event.keystroke;
        if ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.shift {
            if ks.key.eq_ignore_ascii_case("o") {
                cx.stop_propagation();
                self.trigger_open_files(window, cx);
            } else if ks.key == "," {
                cx.stop_propagation();
                self.open_settings(window, cx);
            }
        }
    }

    fn refresh_os_and_sync(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        defer_dwm_resync: bool,
    ) {
        self.material.os = query_os_capabilities(is_window_appearance_dark(window.appearance()));
        self.sync_visual_state(window, cx);
        self.push_settings_surface_state(cx);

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

    fn sync_visual_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut resolved = resolve_material(&self.material);
        let hwnd = window_hwnd(window);

        if let Some(hwnd) = hwnd {
            if let Err(hr) = sync_dwm_dark_mode(hwnd, resolved.appearance.is_dark()) {
                log::warn!("DWMWA_USE_IMMERSIVE_DARK_MODE failed (HRESULT=0x{hr:08x})");
                if resolved.root_transparent {
                    self.material.runtime_backdrop_error = Some(format!(
                        "DwmSetWindowAttribute(dark_mode) HRESULT=0x{hr:08x}"
                    ));
                    resolved = resolve_material(&self.material);
                }
            }

            if self.last_backdrop == Some(EffectiveBackdrop::Acrylic)
                && resolved.backdrop != EffectiveBackdrop::Acrylic
                && let Err(hr) = restore_dwm_default_corners(hwnd)
            {
                log::warn!("DWMWA_WINDOW_CORNER_PREFERENCE restore failed (HRESULT=0x{hr:08x})");
            }
        }

        window.set_background_appearance(to_gpui_background_appearance(resolved.backdrop));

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
        for surface in [
            &self.empty_state_view,
            &self.folder_tree_view,
            &self.settings_view,
            &self.about_view,
            &self.confirm_dialog_view,
        ] {
            let theme_clone = nsh_theme.clone();
            surface.update(cx, |view, cx| {
                view.set_theme(Some(theme_clone), cx);
                view.set_appearance(nsh_appearance, cx);
            });
        }

        cx.notify();
        window.refresh();
    }
}

impl Render for MosaicShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.resolved.tokens;
        let shell_weak = cx.weak_entity();
        let has_open_documents = !self.workspace.is_empty();
        let active_doc = self.workspace.active_document();
        let active_doc_title =
            active_doc.map(|doc| (doc.display_name.as_str(), doc.is_unexported()));

        let title_bar = render_title_bar(
            TitleBarProps {
                shell: shell_weak,
                material: &self.material,
                resolved: &self.resolved,
                font_probe_summary: &self.font_probe_summary,
                settings_trigger_focus: self.overlay_guard.settings_trigger_focus().clone(),
                has_open_documents,
                sidebar_collapsed: self.sidebar.is_collapsed(),
                active_doc_title,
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
        let status_left = match active_doc {
            Some(doc) => format!(
                "{} · 共 {} 个文档 · {os_summary}",
                doc.display_name,
                self.workspace.len()
            ),
            None => format!("就绪 · 无打开文档 · {os_summary} · {motion_summary}"),
        };

        let overlays_snapshot = self.overlay_guard.stack().clone();
        let overlays_for_drop = overlays_snapshot.clone();
        let top_overlay = overlays_snapshot.top().cloned();
        let show_settings = overlays_snapshot.contains_settings();
        let show_about = overlays_snapshot.contains_about();
        let show_confirm = overlays_snapshot.confirm_dialog().is_some();

        let main_stage = if !has_open_documents {
            // Empty State: 40px editing toolbar remains collapsed out of view (`#4` AC1)
            div()
                .id("mosaic-nsh-empty-host")
                .flex_1()
                .min_h_0()
                .w_full()
                .child(self.empty_state_view.clone())
                .into_any_element()
        } else {
            let sidebar_panel = render_sidebar_container(
                &self.sidebar,
                &tokens,
                self.folder_tree_view.clone().into_any_element(),
            );
            let active_summary = active_doc
                .map(|doc| {
                    format!(
                        "{}（{}）",
                        doc.display_name,
                        doc.source_path.to_string_lossy()
                    )
                })
                .unwrap_or_else(|| "未选中文档".to_owned());

            div()
                .id("mosaic-workspace-split")
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_row()
                .child(sidebar_panel)
                .when(!self.sidebar.is_collapsed(), |this| {
                    this.child(
                        div()
                            .h_full()
                            .flex()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                                    this.resizing_sidebar = true;
                                    this.resize_origin_x = f32::from(event.position.x);
                                    this.resize_origin_width = this.sidebar.expanded_width();
                                    cx.notify();
                                }),
                            )
                            .child(render_sidebar_resize_handle(&tokens)),
                    )
                })
                .child(
                    div()
                        .id("mosaic-active-doc-stage")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(SPACE_SM))
                        .p_6()
                        .bg(to_gpui_hsla(tokens.canvas_bg))
                        .child(
                            div()
                                .text_size(px(TITLE_PX))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(to_gpui_hsla(tokens.ink))
                                .child("已载入文档"),
                        )
                        .child(
                            div()
                                .text_size(px(BODY_PX))
                                .text_color(to_gpui_hsla(tokens.muted))
                                .child(active_summary),
                        ),
                )
                .into_any_element()
        };

        div()
            .id("mosaic-host-shell")
            .track_focus(&self.root_focus)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .text_color(to_gpui_hsla(tokens.ink))
            .capture_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if this.resizing_sidebar {
                    let delta = f32::from(event.position.x) - this.resize_origin_x;
                    this.sidebar.set_width(this.resize_origin_width + delta);
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event: &MouseUpEvent, _window, cx| {
                    if this.resizing_sidebar {
                        this.resizing_sidebar = false;
                        cx.notify();
                    }
                }),
            )
            .can_drop(move |dragged, _, _| can_accept_external_paths(dragged, &overlays_snapshot))
            .drag_over::<ExternalPaths>(move |style, _, _, _| {
                style.border_2().border_color(to_gpui_hsla(tokens.accent))
            })
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                if let Some(accepted) = accept_drop_paths(paths, &overlays_for_drop) {
                    this.import_paths_async(accepted, window, cx);
                }
            }))
            .child(title_bar)
            .child(
                // Opaque workspace surface separating canvas/content from Mica window chrome
                div()
                    .id("mosaic-workspace-stage")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .bg(to_gpui_hsla(tokens.canvas_bg))
                    .child(main_stage)
                    .when(show_settings, |this| {
                        this.child(
                            div()
                                .id("mosaic-overlay-settings")
                                .absolute()
                                .inset_0()
                                .bg(to_gpui_hsla(tokens.canvas_bg))
                                .child(self.settings_view.clone()),
                        )
                    })
                    .when(show_about, |this| {
                        this.child(
                            div()
                                .id("mosaic-overlay-about")
                                .absolute()
                                .inset_0()
                                .bg(to_gpui_hsla(tokens.canvas_bg))
                                .child(self.about_view.clone()),
                        )
                    })
                    .when(show_confirm, |this| {
                        this.child(
                            div()
                                .id("mosaic-overlay-confirm")
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(to_gpui_hsla(tokens.canvas_bg))
                                .child(
                                    div()
                                        .w(px(460.0))
                                        .h(px(280.0))
                                        .rounded(px(RADIUS_CARD))
                                        .shadow_none()
                                        .border_1()
                                        .border_color(to_gpui_hsla(tokens.flyout_border))
                                        .bg(to_gpui_hsla(tokens.flyout_bg))
                                        .child(self.confirm_dialog_view.clone()),
                                ),
                        )
                    })
                    .when(
                        top_overlay.is_none() && has_open_documents && self.resizing_sidebar,
                        |this| {
                            let _ = render_drop_overlay_banner(&tokens, false);
                            this
                        },
                    )
                    .when_some(self.toast.as_ref(), |this, toast| {
                        this.child(
                            div()
                                .id("mosaic-toast-anchor")
                                .absolute()
                                .right_4()
                                .bottom_4()
                                .on_click(cx.listener(|shell, _, _, cx| {
                                    shell.toast = None;
                                    cx.notify();
                                }))
                                .child(render_import_toast(toast, &tokens)),
                        )
                    }),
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
                    .child(status_left)
                    .child(format!("{} · 100%", self.font_probe_summary)),
            )
    }
}
