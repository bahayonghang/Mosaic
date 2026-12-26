//! Primary GPUI Kit Host Shell mounting the uncached `32px` custom title bar, adaptive `40px`
//! editing toolbar (collapsed in Empty State), opaque workspace stage hosting pure-Rust Embedded
//! NSH Surfaces (`EmptyState`, `FolderTree`, `Settings`, `About`, `ConfirmDialog`) + native GPUI
//! redaction viewport, native drag-and-drop, persisted JSON settings, and `28px` status bar.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};

use gpui_kit::{
    AppContext as _, Context, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Render, RenderImage, Styled as _,
    Subscription, Window, WindowAppearance, WindowBackgroundAppearance, div,
    prelude::FluentBuilder as _, px,
};
use mosaic_core::{
    export::{export_image_non_overwriting, export_image_save_as},
    image_loader::{SourceImage, load_image_from_path},
    import_scanner::ImportScanFilter,
    material::{
        BackdropPreference, EffectiveBackdrop, MaterialInput, ResolvedMaterial, resolve_material,
    },
    mosaic::{MosaicSurfaceBuffer, PageRedactionState, RenderGeneration},
    mosaic_types::{
        BLOCK_SIZE_MAX, BLOCK_SIZE_MIN, BRUSH_RADIUS_MAX, BRUSH_RADIUS_MIN, DirtyRect, MosaicOp,
        MosaicSizes, MosaicTool, SourcePoint, default_mosaic_sizes, step_brush_radius,
    },
    overlay::ConfirmDialogKind,
    settings::{AppSettings, load_settings, save_settings, validate_and_normalize_export_suffix},
    theme::{BODY_PX, RADIUS_CARD, SPACE_SM, TITLE_PX, ThemeMode},
    windows_os::{
        query_os_capabilities, restore_dwm_default_corners, sync_dwm_dark_mode, verify_dwm_backdrop,
    },
    workspace::{DocumentKind, RemovalOutcome, ResetOutcome, Workspace},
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
    export_actions::{
        ShellToast, evaluate_window_close_guard, format_export_progress, pick_save_as_image_path,
        render_shell_toast, reveal_in_explorer,
    },
    import_actions::{
        ImportToast, accept_drop_paths, can_accept_external_paths, pick_image_files,
        pick_import_folder, render_drop_overlay_banner, spawn_import_scan,
    },
    overlay_guard::{OverlayInputGuard, OverlayKeyHandling},
    root_plugin::ActiveMaterialGlobal,
    shortcuts::{
        ShortcutContext, ShortcutDecision, SpacePanState, WorkspaceShortcut, route_key_down,
    },
    sidebar_host::{SidebarHostState, render_sidebar_container, render_sidebar_resize_handle},
    status_bar::{StatusBarCallbacks, StatusBarProps, render_status_bar},
    theme_bridge::{apply_to_gpui_theme, to_gpui_hsla, to_nsh_appearance, to_nsh_theme},
    title_bar::{TitleBarProps, render_title_bar},
    toolbar::{ToolbarCallbacks, ToolbarProps, ToolbarSessionCache, render_toolbar},
    viewport::{
        ViewportCallbacks, ViewportRenderProps, ViewportSessionCache, ViewportState,
        build_gpui_render_image_rotated, render_viewport, should_start_pan,
    },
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

struct ImageEditSession {
    surface: MosaicSurfaceBuffer,
    redaction: PageRedactionState,
    sizes: MosaicSizes,
    default_sizes: MosaicSizes,
    render_image: Option<Arc<RenderImage>>,
}

impl ImageEditSession {
    fn from_source(source: Arc<SourceImage>, rotation_quarter_turns: u8) -> Self {
        let default_sizes = default_mosaic_sizes(source.width, source.height);
        let surface = MosaicSurfaceBuffer::new(source);
        let render_image = build_gpui_render_image_rotated(
            surface.width(),
            surface.height(),
            surface.composite_rgba(),
            rotation_quarter_turns,
        );
        Self {
            surface,
            redaction: PageRedactionState::new(),
            sizes: default_sizes,
            default_sizes,
            render_image,
        }
    }

    fn rebuild_render_image(&mut self, rotation_quarter_turns: u8) {
        self.render_image = build_gpui_render_image_rotated(
            self.surface.width(),
            self.surface.height(),
            self.surface.composite_rgba(),
            rotation_quarter_turns,
        );
    }

    fn is_at_default_sizes(&self) -> bool {
        self.sizes == self.default_sizes
    }

    /// Incrementally undoes the most recent **Mosaic Operation** strictly inside its
    /// **Dirty Region** (never full-page replay) and rebuilds the display-rotated `RenderImage`
    /// (`#6` AC1).
    fn undo_incremental(&mut self, rotation_quarter_turns: u8) -> Option<Option<DirtyRect>> {
        let (w, h) = (self.surface.width(), self.surface.height());
        let (_op, dirty) = self.redaction.undo(w, h)?;
        if let Some(rect) = dirty {
            self.surface
                .recompute_dirty_rect(rect, self.redaction.ops(), None);
        }
        self.rebuild_render_image(rotation_quarter_turns);
        Some(dirty)
    }

    /// Incrementally redoes the next undone **Mosaic Operation** strictly inside its
    /// **Dirty Region** (never full-page replay) and rebuilds the display-rotated `RenderImage`
    /// (`#6` AC1).
    fn redo_incremental(&mut self, rotation_quarter_turns: u8) -> Option<Option<DirtyRect>> {
        let (w, h) = (self.surface.width(), self.surface.height());
        let (_op, dirty) = self.redaction.redo(w, h)?;
        if let Some(rect) = dirty {
            self.surface
                .recompute_dirty_rect(rect, self.redaction.ops(), None);
        }
        self.rebuild_render_image(rotation_quarter_turns);
        Some(dirty)
    }
}

enum DocLoadState {
    Loading,
    Ready(ImageEditSession),
    Error(String),
}

struct ExportDocSnapshot {
    source_path: PathBuf,
    display_name: String,
    kind: DocumentKind,
    rotation_quarter_turns: u8,
    pre_export_version: u64,
    loaded_rgba: Option<(Vec<u8>, u32, u32)>,
}

impl ExportDocSnapshot {
    fn into_rgba(self) -> Result<(PathBuf, u8, Vec<u8>, u32, u32), String> {
        let source_path = self.source_path;
        let rotation = self.rotation_quarter_turns;
        let (rgba, width, height) = match self.loaded_rgba {
            Some(buf) => buf,
            None => {
                let src = load_image_from_path(&source_path).map_err(|e| e.to_string())?;
                (src.rgba.clone(), src.width, src.height)
            }
        };
        Ok((source_path, rotation, rgba, width, height))
    }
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
    doc_sessions: HashMap<String, DocLoadState>,
    active_tool: MosaicTool,
    viewport: ViewportState,
    viewport_cache: ViewportSessionCache,
    toolbar_cache: ToolbarSessionCache,
    render_gen: RenderGeneration,
    space_pan: SpacePanState,
    pointer_vp: Option<(f32, f32)>,
    rect_drag_start_vp: Option<(f32, f32)>,
    rect_preview: Option<DirtyRect>,
    active_brush_stroke: Option<Vec<SourcePoint>>,
    overlay_guard: OverlayInputGuard,
    sidebar: SidebarHostState,
    resizing_sidebar: bool,
    resize_origin_x: f32,
    resize_origin_width: f32,
    export_in_progress: bool,
    export_progress: Option<String>,
    allow_confirmed_close: bool,
    toast: Option<ShellToast>,
    root_focus: FocusHandle,
    viewport_focus: FocusHandle,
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
        let viewport_focus = cx.focus_handle();
        let toolbar_cache =
            ToolbarSessionCache::with_focus_handles(cx.focus_handle(), cx.focus_handle());
        let settings_trigger_focus = cx.focus_handle();
        let overlay_guard = OverlayInputGuard::new(settings_trigger_focus);

        let sub_appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.refresh_os_and_sync(window, cx, true);
        });
        let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.reset_transient_interaction();
            }
            this.refresh_os_and_sync(window, cx, false);
        });
        let viewport_for_root_blur = viewport_focus.clone();
        let sub_root_blur = cx.on_blur(&root_focus, window, move |this, window, cx| {
            if !viewport_for_root_blur.is_focused(window) && this.space_pan.reset() {
                this.viewport_cache.reset_pan();
                cx.notify();
            }
        });
        let root_for_viewport_blur = root_focus.clone();
        let sub_viewport_blur = cx.on_blur(&viewport_focus, window, move |this, window, cx| {
            if !root_for_viewport_blur.is_focused(window) && this.space_pan.reset() {
                this.viewport_cache.reset_pan();
                cx.notify();
            }
        });

        let weak_close = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak_close
                .update(cx, |shell, cx| shell.handle_window_should_close(window, cx))
                .unwrap_or(true)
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
            doc_sessions: HashMap::new(),
            active_tool: MosaicTool::Rect,
            viewport: ViewportState::default(),
            viewport_cache: ViewportSessionCache::new(),
            toolbar_cache,
            render_gen: RenderGeneration::new(),
            space_pan: SpacePanState::new(),
            pointer_vp: None,
            rect_drag_start_vp: None,
            rect_preview: None,
            active_brush_stroke: None,
            overlay_guard,
            sidebar: SidebarHostState::new(),
            resizing_sidebar: false,
            resize_origin_x: 0.0,
            resize_origin_width: 0.0,
            export_in_progress: false,
            export_progress: None,
            allow_confirmed_close: false,
            toast: None,
            root_focus,
            viewport_focus,
            empty_state_view,
            folder_tree_view,
            settings_view,
            about_view,
            confirm_dialog_view,
            _subscriptions: vec![
                sub_appearance,
                sub_activation,
                sub_root_blur,
                sub_viewport_blur,
            ],
        };

        shell.root_focus.focus(window, cx);
        shell.sync_visual_state(window, cx);
        shell.push_all_surface_states(cx);
        shell
    }

    fn reset_transient_interaction(&mut self) {
        self.space_pan.reset();
        self.rect_drag_start_vp = None;
        self.rect_preview = None;
        self.active_brush_stroke = None;
        self.viewport_cache.reset_pan();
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
        self.reset_transient_interaction();
        self.overlay_guard.open_settings();
        self.push_settings_surface_state(cx);
        cx.notify();
    }

    pub fn open_about(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.reset_transient_interaction();
        self.overlay_guard.open_about();
        self.push_about_surface_state(cx);
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.toggle();
        cx.notify();
    }

    fn active_doc_id_owned(&self) -> Option<String> {
        self.workspace.active_document_id().map(str::to_owned)
    }

    fn active_session(&self) -> Option<&ImageEditSession> {
        let id = self.workspace.active_document_id()?;
        match self.doc_sessions.get(id) {
            Some(DocLoadState::Ready(session)) => Some(session),
            _ => None,
        }
    }

    fn active_sizes(&self) -> MosaicSizes {
        self.active_session()
            .map(|s| s.sizes)
            .unwrap_or_else(|| MosaicSizes::clamped(16, 32))
    }

    fn ensure_active_document_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_transient_interaction();
        let Some(doc) = self.workspace.active_document() else {
            self.viewport.set_document(0, 0, 0);
            return;
        };
        let doc_id = doc.id.clone();
        let source_path = doc.source_path.clone();
        let doc_kind = doc.kind;
        let rotation = doc.rotation_quarter_turns;

        match self.doc_sessions.get(&doc_id) {
            Some(DocLoadState::Ready(session)) => {
                self.viewport.set_document(
                    session.surface.width(),
                    session.surface.height(),
                    rotation,
                );
                return;
            }
            Some(DocLoadState::Loading) => return,
            Some(DocLoadState::Error(_)) => {
                self.viewport.set_document(0, 0, 0);
                return;
            }
            None => {}
        }

        if doc_kind != DocumentKind::Image {
            self.doc_sessions.insert(
                doc_id,
                DocLoadState::Error("PDF 渲染引擎将在工单 #8 接入".to_owned()),
            );
            self.viewport.set_document(0, 0, 0);
            return;
        }

        self.doc_sessions
            .insert(doc_id.clone(), DocLoadState::Loading);
        let load_task = cx
            .background_executor()
            .spawn(async move { load_image_from_path(&source_path) });
        cx.spawn_in(window, async move |weak, cx| {
            let result = load_task.await;
            let _ = weak.update_in(cx, |shell, _window, cx| {
                // Only populate if the document still exists in the Workspace.
                let Some(doc) = shell.workspace.document(&doc_id) else {
                    shell.doc_sessions.remove(&doc_id);
                    return;
                };
                let rot = doc.rotation_quarter_turns;
                match result {
                    Ok(source) => {
                        let w = source.width;
                        let h = source.height;
                        let session = ImageEditSession::from_source(source, rot);
                        shell
                            .doc_sessions
                            .insert(doc_id.clone(), DocLoadState::Ready(session));
                        if shell.workspace.active_document_id() == Some(doc_id.as_str()) {
                            shell.viewport.set_document(w, h, rot);
                        }
                    }
                    Err(err) => {
                        let msg = err.to_string();
                        shell
                            .doc_sessions
                            .insert(doc_id.clone(), DocLoadState::Error(msg.clone()));
                        shell.toast = Some(ShellToast::export_error(msg));
                        if shell.workspace.active_document_id() == Some(doc_id.as_str()) {
                            shell.viewport.set_document(0, 0, 0);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn set_active_tool(&mut self, tool: MosaicTool, cx: &mut Context<Self>) {
        self.active_tool = tool;
        self.rect_drag_start_vp = None;
        self.rect_preview = None;
        self.active_brush_stroke = None;
        cx.notify();
    }

    fn set_block_size(&mut self, value: u32, cx: &mut Context<Self>) {
        let clamped = value.clamp(BLOCK_SIZE_MIN, BLOCK_SIZE_MAX);
        if let Some(id) = self.active_doc_id_owned()
            && let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&id)
        {
            session.sizes.block_size = clamped;
            self.render_gen.cancel_all();
            cx.notify();
        }
    }

    fn set_brush_radius(&mut self, value: u32, cx: &mut Context<Self>) {
        let clamped = value.clamp(BRUSH_RADIUS_MIN, BRUSH_RADIUS_MAX);
        if let Some(id) = self.active_doc_id_owned()
            && let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&id)
        {
            session.sizes.brush_radius = clamped;
            cx.notify();
        }
    }

    fn reset_active_sizes(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active_doc_id_owned()
            && let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&id)
        {
            session.sizes = session.default_sizes;
            cx.notify();
        }
    }

    fn step_active_brush_radius(&mut self, increase: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.active_doc_id_owned()
            && let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&id)
        {
            session.sizes.brush_radius = step_brush_radius(session.sizes.brush_radius, increase);
            cx.notify();
        }
    }

    /// Incrementally undoes the top **Mosaic Operation** on the active page using only its
    /// **Dirty Region**, updates document `version` / **Unexported State**, and syncs Folder Tree
    /// & toolbar enabled states (`#6` AC1).
    pub fn undo_active_page(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return false;
        };
        let rotation = self
            .workspace
            .document(&doc_id)
            .map(|d| d.rotation_quarter_turns)
            .unwrap_or(0);
        let has_ops = {
            let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id) else {
                return false;
            };
            self.rect_drag_start_vp = None;
            self.rect_preview = None;
            self.active_brush_stroke = None;
            self.render_gen.cancel_all();
            if session.undo_incremental(rotation).is_none() {
                return false;
            }
            session.redaction.has_ops()
        };
        if let Some(doc) = self.workspace.document_mut(&doc_id) {
            doc.set_has_ops(has_ops);
        }
        self.push_folder_tree_state(cx);
        cx.notify();
        true
    }

    /// Incrementally redoes the next undone **Mosaic Operation** on the active page using only
    /// its **Dirty Region**, updates document `version` / **Unexported State**, and syncs Folder
    /// Tree & toolbar enabled states (`#6` AC1).
    pub fn redo_active_page(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return false;
        };
        let rotation = self
            .workspace
            .document(&doc_id)
            .map(|d| d.rotation_quarter_turns)
            .unwrap_or(0);
        let has_ops = {
            let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id) else {
                return false;
            };
            self.rect_drag_start_vp = None;
            self.rect_preview = None;
            self.active_brush_stroke = None;
            self.render_gen.cancel_all();
            if session.redo_incremental(rotation).is_none() {
                return false;
            }
            session.redaction.has_ops()
        };
        if let Some(doc) = self.workspace.document_mut(&doc_id) {
            doc.set_has_ops(has_ops);
        }
        self.push_folder_tree_state(cx);
        cx.notify();
        true
    }

    /// Rotates an active image document in 90° steps (`delta = -1` CCW, `+1` CW).
    ///
    /// Strictly disabled for PDFs, excluded from undo/redo history, preserves stored unrotated
    /// **Mosaic Operations**, increments `version` / `has_edits`, and immediately updates canvas
    /// rendering, pointer inverse-mapping, rect previews, and status-bar `W × H` dimensions
    /// (`#6` AC2).
    pub fn rotate_active_image(&mut self, delta: i8, cx: &mut Context<Self>) -> bool {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return false;
        };
        if !matches!(self.doc_sessions.get(&doc_id), Some(DocLoadState::Ready(_))) {
            return false;
        }
        let new_rotation = {
            let Some(doc) = self.workspace.document_mut(&doc_id) else {
                return false;
            };
            if !doc.can_rotate() {
                return false;
            }
            let prev_version = doc.version;
            doc.rotate_quarter_turns(delta);
            if doc.version == prev_version {
                return false;
            }
            doc.rotation_quarter_turns
        };
        self.rect_drag_start_vp = None;
        self.rect_preview = None;
        self.active_brush_stroke = None;
        self.render_gen.cancel_all();
        if let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id) {
            session.rebuild_render_image(new_rotation);
        }
        self.viewport.set_rotation_quarter_turns(new_rotation);
        self.push_folder_tree_state(cx);
        cx.notify();
        true
    }

    /// Evaluates the Window Close Guard (`#7` AC5): intercepts close when any document is in
    /// **Unexported State** and displays `ConfirmDialogKind::CloseWindow { unexported_count }`.
    pub fn handle_window_should_close(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let allow = evaluate_window_close_guard(
            self.allow_confirmed_close,
            &self.workspace,
            self.overlay_guard.stack_mut(),
        );
        if !allow {
            self.reset_transient_interaction();
            self.push_confirm_dialog_state(cx);
            cx.notify();
        }
        allow
    }

    fn set_export_lock(
        &mut self,
        in_progress: bool,
        progress: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.export_in_progress = in_progress;
        self.export_progress = progress;
        self.push_folder_tree_state(cx);
        cx.notify();
    }

    fn snapshot_doc_for_export(&self, doc_id: &str) -> Option<ExportDocSnapshot> {
        let doc = self.workspace.document(doc_id)?;
        let loaded_rgba = match self.doc_sessions.get(doc_id) {
            Some(DocLoadState::Ready(session)) => Some((
                session.surface.composite_rgba().to_vec(),
                session.surface.width(),
                session.surface.height(),
            )),
            _ => None,
        };
        Some(ExportDocSnapshot {
            source_path: doc.source_path.clone(),
            display_name: doc.display_name.clone(),
            kind: doc.kind,
            rotation_quarter_turns: doc.rotation_quarter_turns,
            pre_export_version: doc.version,
            loaded_rgba,
        })
    }

    /// Export Current (`Ctrl+S` + toolbar Export): snapshots pre-export `version`, writes a
    /// collision-safe non-overwriting file on a background thread, records `mark_exported_version`,
    /// and displays a completion toast with clickable `"打开文件夹"` action (`#7` AC1, AC2).
    fn trigger_export_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export_in_progress || self.overlay_guard.is_overlay_active() {
            return;
        }
        let Some(doc_id) = self.active_doc_id_owned() else {
            return;
        };
        if self
            .workspace
            .document(&doc_id)
            .is_none_or(|doc| !doc.has_effective_edits())
        {
            return;
        }
        let export_suffix = match validate_and_normalize_export_suffix(&self.settings.export_suffix)
        {
            Ok(valid) => valid,
            Err(err) => {
                self.toast = Some(ShellToast::export_error(err.message_zh()));
                cx.notify();
                return;
            }
        };
        let Some(snapshot) = self.snapshot_doc_for_export(&doc_id) else {
            return;
        };
        if snapshot.kind != DocumentKind::Image {
            self.toast = Some(ShellToast::export_error("PDF 导出将在工单 #8 接入"));
            cx.notify();
            return;
        }

        let pre_export_version = snapshot.pre_export_version;
        self.set_export_lock(true, Some("正在导出…".to_owned()), cx);
        let task = cx.background_executor().spawn(async move {
            let (source_path, rotation, rgba, width, height) = snapshot.into_rgba()?;
            export_image_non_overwriting(
                &source_path,
                &rgba,
                width,
                height,
                rotation,
                &export_suffix,
            )
            .map_err(|e| e.to_string())
        });

        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await;
            let _ = weak.update_in(cx, |shell, _window, cx| {
                match result {
                    Ok(dest_path) => {
                        shell
                            .workspace
                            .mark_exported_version(&doc_id, pre_export_version);
                        shell.toast = Some(ShellToast::export_success(dest_path));
                    }
                    Err(err) => {
                        shell.toast = Some(ShellToast::export_error(err));
                    }
                }
                shell.set_export_lock(false, None, cx);
            });
        })
        .detach();
    }

    /// Save As (toolbar Save As): opens native Save As dialog defaulting to `<stem><suffix>.<ext>`
    /// with source format prioritized, enforces OS file-identity protection against hard-link /
    /// source overwrites, encodes on a background thread, and marks `pre_export_version` (`#7` AC3).
    fn trigger_save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export_in_progress || self.overlay_guard.is_overlay_active() {
            return;
        }
        let Some(doc_id) = self.active_doc_id_owned() else {
            return;
        };
        let Some(doc) = self.workspace.document(&doc_id) else {
            return;
        };
        if !doc.has_effective_edits() {
            return;
        }
        if doc.kind != DocumentKind::Image {
            self.toast = Some(ShellToast::export_error("PDF 导出将在工单 #8 接入"));
            cx.notify();
            return;
        }

        let source_path = doc.source_path.clone();
        let export_suffix = self.settings.export_suffix.clone();
        self.set_export_lock(true, Some("正在选择保存位置…".to_owned()), cx);

        cx.spawn_in(window, async move |weak, cx| {
            let Some(target_path) =
                pick_save_as_image_path(source_path.clone(), export_suffix).await
            else {
                let _ = weak.update_in(cx, |shell, _window, cx| {
                    shell.set_export_lock(false, None, cx);
                });
                return;
            };

            let snapshot = weak
                .update_in(cx, |shell, _window, cx| {
                    shell.export_progress = Some("正在另存为…".to_owned());
                    cx.notify();
                    shell.snapshot_doc_for_export(&doc_id)
                })
                .ok()
                .flatten();

            let Some(snapshot) = snapshot else {
                let _ = weak.update_in(cx, |shell, _window, cx| {
                    shell.set_export_lock(false, None, cx);
                });
                return;
            };

            if snapshot.kind != DocumentKind::Image {
                let _ = weak.update_in(cx, |shell, _window, cx| {
                    shell.toast = Some(ShellToast::export_error("PDF 导出将在工单 #8 接入"));
                    shell.set_export_lock(false, None, cx);
                });
                return;
            }

            let pre_export_version = snapshot.pre_export_version;
            let encode_task = cx.background_executor().spawn(async move {
                let (latest_source, rotation, rgba, width, height) = snapshot.into_rgba()?;
                export_image_save_as(&latest_source, &target_path, &rgba, width, height, rotation)
                    .map_err(|e| e.to_string())
            });

            let result = encode_task.await;
            let _ = weak.update_in(cx, |shell, _window, cx| {
                match result {
                    Ok(dest_path) => {
                        shell
                            .workspace
                            .mark_exported_version(&doc_id, pre_export_version);
                        shell.toast = Some(ShellToast::export_success(dest_path));
                    }
                    Err(err) => {
                        shell.toast = Some(ShellToast::export_error(err));
                    }
                }
                shell.set_export_lock(false, None, cx);
            });
        })
        .detach();
    }

    /// Export All (toolbar Export All): sequentially exports every edited `MosaicDocument` under
    /// the global export lock, updating `"正在导出 {i}/{total}…"` progress, recording per-document
    /// `mark_exported_version`, aggregating partial errors, and providing an `"打开文件夹"` toast
    /// action for the last succeeded export (`#7` AC4).
    fn trigger_export_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.export_in_progress || self.overlay_guard.is_overlay_active() {
            return;
        }
        let doc_ids = self.workspace.edited_document_ids();
        if doc_ids.is_empty() {
            return;
        }
        let export_suffix = match validate_and_normalize_export_suffix(&self.settings.export_suffix)
        {
            Ok(valid) => valid,
            Err(err) => {
                self.toast = Some(ShellToast::export_error(err.message_zh()));
                cx.notify();
                return;
            }
        };

        let total = doc_ids.len();
        self.set_export_lock(true, Some(format_export_progress(1, total)), cx);

        cx.spawn_in(window, async move |weak, cx| {
            let mut succeeded = 0usize;
            let mut errors: Vec<String> = Vec::new();
            let mut last_succeeded: Option<PathBuf> = None;

            for (idx, doc_id) in doc_ids.into_iter().enumerate() {
                let progress_text = format_export_progress(idx + 1, total);
                let snapshot = weak
                    .update_in(cx, |shell, _window, cx| {
                        shell.export_progress = Some(progress_text);
                        cx.notify();
                        shell.snapshot_doc_for_export(&doc_id)
                    })
                    .ok()
                    .flatten();

                let Some(snapshot) = snapshot else {
                    continue;
                };

                let display_name = snapshot.display_name.clone();
                let pre_export_version = snapshot.pre_export_version;
                if snapshot.kind != DocumentKind::Image {
                    errors.push(format!("{display_name}：PDF 导出将在工单 #8 接入"));
                    continue;
                }

                let suffix_clone = export_suffix.clone();
                let doc_result = cx
                    .background_executor()
                    .spawn(async move {
                        let (source_path, rotation, rgba, width, height) = snapshot.into_rgba()?;
                        export_image_non_overwriting(
                            &source_path,
                            &rgba,
                            width,
                            height,
                            rotation,
                            &suffix_clone,
                        )
                        .map_err(|e| e.to_string())
                    })
                    .await;

                match doc_result {
                    Ok(dest_path) => {
                        succeeded += 1;
                        last_succeeded = Some(dest_path);
                        let _ = weak.update_in(cx, |shell, _window, cx| {
                            shell
                                .workspace
                                .mark_exported_version(&doc_id, pre_export_version);
                            shell.push_folder_tree_state(cx);
                            cx.notify();
                        });
                    }
                    Err(err) => {
                        errors.push(format!("{display_name}：{err}"));
                    }
                }
            }

            let _ = weak.update_in(cx, |shell, _window, cx| {
                shell.toast = Some(ShellToast::from_export_all(
                    total,
                    succeeded,
                    &errors,
                    last_succeeded,
                ));
                shell.set_export_lock(false, None, cx);
            });
        })
        .detach();
    }

    /// Entry point for `PageUp` / `PageDown` multi-page PDF navigation (lands in `#8`).
    fn navigate_active_page(&mut self, _delta: i32, _cx: &mut Context<Self>) {}

    fn handle_viewport_pointer_down(
        &mut self,
        button: MouseButton,
        pos_vp: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        if self.overlay_guard.is_overlay_active() {
            return;
        }
        self.pointer_vp = Some(pos_vp);

        if should_start_pan(button, self.active_tool, self.space_pan.space_pressed) {
            self.space_pan.is_panning = true;
            cx.notify();
            return;
        }
        if button != MouseButton::Left {
            return;
        }

        match self.active_tool {
            MosaicTool::Rect => {
                self.rect_drag_start_vp = Some(pos_vp);
                self.rect_preview = None;
                cx.notify();
            }
            MosaicTool::Brush => {
                let pt = self.viewport.viewport_to_source(pos_vp.0, pos_vp.1);
                let Some(doc_id) = self.active_doc_id_owned() else {
                    return;
                };
                let rotation = self
                    .workspace
                    .document(&doc_id)
                    .map(|d| d.rotation_quarter_turns)
                    .unwrap_or(0);
                if let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id) {
                    let radius = session.sizes.brush_radius as f32;
                    let block_size = session.sizes.block_size;
                    if session
                        .surface
                        .apply_brush_segment(pt, pt, radius, block_size, None)
                        .is_some()
                    {
                        session.rebuild_render_image(rotation);
                    }
                    self.active_brush_stroke = Some(vec![pt]);
                    cx.notify();
                }
            }
            MosaicTool::Hand => {}
        }
    }

    fn handle_viewport_pointer_move(&mut self, pos_vp: (f32, f32), cx: &mut Context<Self>) {
        if self.overlay_guard.is_overlay_active() {
            return;
        }
        self.pointer_vp = Some(pos_vp);

        if self.space_pan.is_panning {
            return;
        }

        if let Some(start_vp) = self.rect_drag_start_vp {
            let block_size = self.active_sizes().block_size;
            self.rect_preview = self
                .viewport
                .rect_preview_source(start_vp, pos_vp, block_size);
            cx.notify();
            return;
        }

        if let Some(points) = self.active_brush_stroke.as_mut() {
            let pt = self.viewport.viewport_to_source(pos_vp.0, pos_vp.1);
            let prev = points.last().copied().unwrap_or(pt);
            points.push(pt);

            if let Some(doc_id) = self.active_doc_id_owned() {
                let rotation = self
                    .workspace
                    .document(&doc_id)
                    .map(|d| d.rotation_quarter_turns)
                    .unwrap_or(0);
                if let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id) {
                    let radius = session.sizes.brush_radius as f32;
                    let block_size = session.sizes.block_size;
                    if session
                        .surface
                        .apply_brush_segment(prev, pt, radius, block_size, None)
                        .is_some()
                    {
                        session.rebuild_render_image(rotation);
                    }
                }
            }
            cx.notify();
        } else if self.active_tool == MosaicTool::Brush {
            cx.notify();
        }
    }

    fn handle_viewport_pointer_up(
        &mut self,
        _button: MouseButton,
        pos_vp: (f32, f32),
        cx: &mut Context<Self>,
    ) {
        self.pointer_vp = Some(pos_vp);
        if self.space_pan.is_panning {
            self.space_pan.is_panning = false;
            cx.notify();
            return;
        }

        if let Some(start_vp) = self.rect_drag_start_vp.take() {
            let block_size = self.active_sizes().block_size;
            let snapped = self
                .viewport
                .rect_preview_source(start_vp, pos_vp, block_size);
            self.rect_preview = None;

            if let Some(dirty) = snapped
                && let Some(doc_id) = self.active_doc_id_owned()
            {
                let rotation = self
                    .workspace
                    .document(&doc_id)
                    .map(|d| d.rotation_quarter_turns)
                    .unwrap_or(0);
                let op = MosaicOp::Rect {
                    x: dirty.x as f32,
                    y: dirty.y as f32,
                    width: dirty.width as f32,
                    height: dirty.height as f32,
                    block_size,
                };
                if let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id)
                    && session.surface.apply_op(&op, None).is_some()
                {
                    session.redaction.push_op(op);
                    session.rebuild_render_image(rotation);
                    if let Some(doc) = self.workspace.document_mut(&doc_id) {
                        doc.record_edit();
                    }
                    self.push_folder_tree_state(cx);
                }
            }
            cx.notify();
            return;
        }

        if let Some(points) = self.active_brush_stroke.take()
            && !points.is_empty()
            && let Some(doc_id) = self.active_doc_id_owned()
        {
            // Brush segments were already composited incrementally during pointer move —
            // commit the recorded Stroke op WITHOUT replaying the full page (`#5` AC3).
            if let Some(DocLoadState::Ready(session)) = self.doc_sessions.get_mut(&doc_id) {
                let op = MosaicOp::Stroke {
                    points,
                    radius: session.sizes.brush_radius as f32,
                    block_size: session.sizes.block_size,
                };
                session.redaction.push_op(op);
                if let Some(doc) = self.workspace.document_mut(&doc_id) {
                    doc.record_edit();
                }
                self.push_folder_tree_state(cx);
            }
            cx.notify();
        }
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
        let snapshot = FolderTreeSurfaceState::from_workspace_with_export_busy(
            &self.workspace,
            self.export_in_progress,
        );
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
            let _ = weak.update_in(cx, |shell, window, cx| {
                let batch_outcome = shell.workspace.import_batch(scan_result.documents.clone());
                shell.toast = Some(ShellToast::from(ImportToast::from_import(
                    &batch_outcome,
                    &scan_result,
                )));
                shell.ensure_active_document_loaded(window, cx);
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
                    self.ensure_active_document_loaded(window, cx);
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
                    if self.export_in_progress {
                        return;
                    }
                    match self.workspace.request_remove_document(&doc_id) {
                        RemovalOutcome::Removed { .. } => {
                            self.doc_sessions.remove(&doc_id);
                            self.ensure_active_document_loaded(window, cx);
                            self.push_folder_tree_state(cx);
                            cx.notify();
                        }
                        RemovalOutcome::NotFound => {}
                        RemovalOutcome::NeedsConfirm { doc_id, file_name } => {
                            self.reset_transient_interaction();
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
                    if self.export_in_progress {
                        return;
                    }
                    match self.workspace.request_reset_workspace() {
                        ResetOutcome::AlreadyEmpty => {}
                        ResetOutcome::Cleared { .. } => {
                            self.doc_sessions.clear();
                            self.viewport.set_document(0, 0, 0);
                            self.push_folder_tree_state(cx);
                            cx.notify();
                        }
                        ResetOutcome::NeedsConfirm {
                            total_count,
                            unexported_count,
                        } => {
                            self.reset_transient_interaction();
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
                            self.doc_sessions.remove(&doc_id);
                            self.ensure_active_document_loaded(window, cx);
                        }
                        ConfirmDialogKind::ResetWorkspace { .. } => {
                            self.workspace.confirm_reset_workspace();
                            self.doc_sessions.clear();
                            self.viewport.set_document(0, 0, 0);
                        }
                        ConfirmDialogKind::CloseWindow { .. } => {
                            self.allow_confirmed_close = true;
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

        let decision = route_key_down(
            event,
            ShortcutContext {
                overlay_active: self.overlay_guard.is_overlay_active(),
                has_open_documents: !self.workspace.is_empty(),
                root_focus: &self.root_focus,
                canvas_focus: &self.viewport_focus,
            },
            window,
            cx,
        );

        let ShortcutDecision::Execute(shortcut) = decision else {
            return;
        };

        cx.stop_propagation();
        match shortcut {
            WorkspaceShortcut::OpenFiles => self.trigger_open_files(window, cx),
            WorkspaceShortcut::ExportCurrent => self.trigger_export_current(window, cx),
            WorkspaceShortcut::Undo => {
                self.undo_active_page(cx);
            }
            WorkspaceShortcut::Redo => {
                self.redo_active_page(cx);
            }
            WorkspaceShortcut::ZoomIn => {
                self.viewport.zoom_in_step();
                cx.notify();
            }
            WorkspaceShortcut::ZoomOut => {
                self.viewport.zoom_out_step();
                cx.notify();
            }
            WorkspaceShortcut::ZoomFit => {
                let (w, h) = (self.viewport.viewport_width, self.viewport.viewport_height);
                self.viewport.fit_to_viewport(w, h);
                cx.notify();
            }
            WorkspaceShortcut::SelectTool(tool) => self.set_active_tool(tool, cx),
            WorkspaceShortcut::DecreaseBrushRadius => self.step_active_brush_radius(false, cx),
            WorkspaceShortcut::IncreaseBrushRadius => self.step_active_brush_radius(true, cx),
            WorkspaceShortcut::PreviousPage => self.navigate_active_page(-1, cx),
            WorkspaceShortcut::NextPage => self.navigate_active_page(1, cx),
            WorkspaceShortcut::EngageSpacePan => {
                if self.space_pan.engage() {
                    cx.notify();
                }
            }
            WorkspaceShortcut::ToggleSidebar => self.toggle_sidebar(cx),
            WorkspaceShortcut::OpenSettings => self.open_settings(window, cx),
        }
    }

    fn handle_key_up(&mut self, event: &KeyUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if self.space_pan.release_if_space(event) {
            self.viewport_cache.reset_pan();
            cx.notify();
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
        let active_doc_name = active_doc.map(|doc| doc.display_name.clone());
        let active_doc_title =
            active_doc.map(|doc| (doc.display_name.as_str(), doc.is_unexported()));
        let window_width = f32::from(window.viewport_size().width);
        let editor_pane_width = (window_width - self.sidebar.effective_width()).max(320.0);

        let title_bar = render_title_bar(
            TitleBarProps {
                shell: shell_weak.clone(),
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

        let overlays_snapshot = self.overlay_guard.stack().clone();
        let overlays_for_drop = overlays_snapshot.clone();
        let top_overlay = overlays_snapshot.top().cloned();
        let overlay_active = overlays_snapshot.is_active();
        let show_settings = overlays_snapshot.contains_settings();
        let show_about = overlays_snapshot.contains_about();
        let show_confirm = overlays_snapshot.confirm_dialog().is_some();

        let (active_sizes, at_default_sizes, can_undo, can_redo, active_render_image, load_status) =
            match self
                .workspace
                .active_document_id()
                .and_then(|id| self.doc_sessions.get(id))
            {
                Some(DocLoadState::Ready(session)) => (
                    session.sizes,
                    session.is_at_default_sizes(),
                    !session.redaction.ops.is_empty(),
                    !session.redaction.redo_stack.is_empty(),
                    session.render_image.clone(),
                    None,
                ),
                Some(DocLoadState::Loading) => (
                    MosaicSizes::clamped(16, 32),
                    true,
                    false,
                    false,
                    None,
                    Some("正在解码图片…".to_owned()),
                ),
                Some(DocLoadState::Error(msg)) => (
                    MosaicSizes::clamped(16, 32),
                    true,
                    false,
                    false,
                    None,
                    Some(msg.clone()),
                ),
                None => (MosaicSizes::clamped(16, 32), true, false, false, None, None),
            };

        let display_dims = if active_render_image.is_some() {
            Some(self.viewport.display_dimensions())
        } else {
            None
        };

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

            let sw_tool = shell_weak.clone();
            let sw_block = shell_weak.clone();
            let sw_brush = shell_weak.clone();
            let sw_reset = shell_weak.clone();
            let sw_undo = shell_weak.clone();
            let sw_redo = shell_weak.clone();
            let sw_rot_ccw = shell_weak.clone();
            let sw_rot_cw = shell_weak.clone();
            let sw_export = shell_weak.clone();
            let sw_save_as = shell_weak.clone();
            let sw_export_all = shell_weak.clone();
            let toolbar = render_toolbar(
                ToolbarProps {
                    available_width: editor_pane_width,
                    tool: self.active_tool,
                    block_size: active_sizes.block_size,
                    brush_radius: active_sizes.brush_radius,
                    at_default_sizes,
                    has_active_doc: active_render_image.is_some(),
                    can_undo,
                    can_redo,
                    can_rotate: active_doc.is_some_and(|d| d.can_rotate())
                        && active_render_image.is_some(),
                    can_export: active_doc.is_some_and(|d| d.has_effective_edits())
                        && !self.export_in_progress,
                    can_export_all: self.workspace.has_edited_documents()
                        && !self.export_in_progress,
                    export_in_progress: self.export_in_progress,
                    tokens: &tokens,
                },
                ToolbarCallbacks {
                    session_cache: self.toolbar_cache.clone(),
                    on_select_tool: Some(Rc::new(move |tool, _, cx| {
                        let _ = sw_tool.update(cx, |s, cx| s.set_active_tool(tool, cx));
                    })),
                    on_change_block_size: Some(Rc::new(move |val, _, cx| {
                        let _ = sw_block.update(cx, |s, cx| s.set_block_size(val, cx));
                    })),
                    on_change_brush_radius: Some(Rc::new(move |val, _, cx| {
                        let _ = sw_brush.update(cx, |s, cx| s.set_brush_radius(val, cx));
                    })),
                    on_reset_sizes: Some(Rc::new(move |_, cx| {
                        let _ = sw_reset.update(cx, |s, cx| s.reset_active_sizes(cx));
                    })),
                    on_undo: Some(Rc::new(move |_, cx| {
                        let _ = sw_undo.update(cx, |s, cx| {
                            s.undo_active_page(cx);
                        });
                    })),
                    on_redo: Some(Rc::new(move |_, cx| {
                        let _ = sw_redo.update(cx, |s, cx| {
                            s.redo_active_page(cx);
                        });
                    })),
                    on_rotate_ccw: Some(Rc::new(move |_, cx| {
                        let _ = sw_rot_ccw.update(cx, |s, cx| {
                            s.rotate_active_image(-1, cx);
                        });
                    })),
                    on_rotate_cw: Some(Rc::new(move |_, cx| {
                        let _ = sw_rot_cw.update(cx, |s, cx| {
                            s.rotate_active_image(1, cx);
                        });
                    })),
                    on_export: Some(Rc::new(move |window, cx| {
                        let _ = sw_export.update(cx, |s, cx| {
                            s.trigger_export_current(window, cx);
                        });
                    })),
                    on_save_as: Some(Rc::new(move |window, cx| {
                        let _ = sw_save_as.update(cx, |s, cx| {
                            s.trigger_save_as(window, cx);
                        });
                    })),
                    on_export_all: Some(Rc::new(move |window, cx| {
                        let _ = sw_export_all.update(cx, |s, cx| {
                            s.trigger_export_all(window, cx);
                        });
                    })),
                },
            );

            let editor_body = if let Some(msg) = load_status {
                div()
                    .id("mosaic-doc-load-status")
                    .flex_1()
                    .min_h_0()
                    .w_full()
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
                            .child(active_doc_name.clone().unwrap_or_else(|| "文档".to_owned())),
                    )
                    .child(
                        div()
                            .text_size(px(BODY_PX))
                            .text_color(to_gpui_hsla(tokens.muted))
                            .child(msg),
                    )
                    .into_any_element()
            } else {
                let sw_resize = shell_weak.clone();
                let sw_wheel = shell_weak.clone();
                let sw_pan = shell_weak.clone();
                let sw_down = shell_weak.clone();
                let sw_move = shell_weak.clone();
                let sw_up = shell_weak.clone();
                render_viewport(
                    ViewportRenderProps {
                        state: &self.viewport,
                        image: active_render_image.clone(),
                        tool: self.active_tool,
                        block_size: active_sizes.block_size,
                        brush_radius: active_sizes.brush_radius,
                        space_pressed: self.space_pan.space_pressed,
                        is_panning: self.space_pan.is_panning,
                        pointer_vp: self.pointer_vp,
                        rect_preview: self.rect_preview,
                        tokens: &tokens,
                        overlay_active,
                    },
                    ViewportCallbacks {
                        session_cache: self.viewport_cache.clone(),
                        focus_handle: Some(self.viewport_focus.clone()),
                        on_resize: Some(Rc::new(move |w, h, _, cx| {
                            let _ = sw_resize.update(cx, |s, cx| {
                                s.viewport.on_viewport_resize(w, h);
                                cx.notify();
                            });
                        })),
                        on_wheel_zoom: Some(Rc::new(move |factor, vx, vy, _, cx| {
                            let _ = sw_wheel.update(cx, |s, cx| {
                                let target = s.viewport.zoom * factor;
                                s.viewport.zoom_at_cursor(target, vx, vy);
                                cx.notify();
                            });
                        })),
                        on_pan_delta: Some(Rc::new(move |dx, dy, _, cx| {
                            let _ = sw_pan.update(cx, |s, cx| {
                                s.viewport.pan_by(dx, dy);
                                cx.notify();
                            });
                        })),
                        on_pointer_down: Some(Rc::new(move |btn, pos, _, _, cx| {
                            let _ = sw_down.update(cx, |s, cx| {
                                s.handle_viewport_pointer_down(btn, pos, cx);
                            });
                        })),
                        on_pointer_move: Some(Rc::new(move |pos, _, _, _, cx| {
                            let _ = sw_move.update(cx, |s, cx| {
                                s.handle_viewport_pointer_move(pos, cx);
                            });
                        })),
                        on_pointer_up: Some(Rc::new(move |btn, pos, _, cx| {
                            let _ = sw_up.update(cx, |s, cx| {
                                s.handle_viewport_pointer_up(btn, pos, cx);
                            });
                        })),
                    },
                )
            };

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
                        .id("mosaic-editor-column")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .bg(to_gpui_hsla(tokens.canvas_bg))
                        .child(toolbar)
                        .child(editor_body),
                )
                .into_any_element()
        };

        let sw_zout = shell_weak.clone();
        let sw_zin = shell_weak.clone();
        let sw_zfit = shell_weak.clone();
        let sw_toast_reveal = shell_weak.clone();
        let sw_toast_dismiss = shell_weak;
        let status_bar = render_status_bar(
            StatusBarProps {
                active_doc_name: active_doc_name.as_deref(),
                doc_count: self.workspace.len(),
                display_dimensions: display_dims,
                zoom: self.viewport.zoom,
                is_fitted: self.viewport.is_fitted,
                has_active_doc: active_render_image.is_some(),
                os_summary: &os_summary,
                motion_summary,
                font_probe_summary: &self.font_probe_summary,
                pdf_page_nav: None,
                export_progress: self.export_progress.as_deref(),
            },
            &tokens,
            StatusBarCallbacks {
                on_zoom_out: Some(Rc::new(move |_, cx| {
                    let _ = sw_zout.update(cx, |s, cx| {
                        s.viewport.zoom_out_step();
                        cx.notify();
                    });
                })),
                on_zoom_in: Some(Rc::new(move |_, cx| {
                    let _ = sw_zin.update(cx, |s, cx| {
                        s.viewport.zoom_in_step();
                        cx.notify();
                    });
                })),
                on_fit: Some(Rc::new(move |_, cx| {
                    let _ = sw_zfit.update(cx, |s, cx| {
                        let (w, h) = (s.viewport.viewport_width, s.viewport.viewport_height);
                        s.viewport.fit_to_viewport(w, h);
                        cx.notify();
                    });
                })),
            },
        );

        div()
            .id("mosaic-host-shell")
            .track_focus(&self.root_focus)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .text_color(to_gpui_hsla(tokens.ink))
            .capture_key_down(cx.listener(Self::handle_key_down))
            .capture_key_up(cx.listener(Self::handle_key_up))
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
                        let sw_rev = sw_toast_reveal.clone();
                        let sw_dis = sw_toast_dismiss.clone();
                        this.child(
                            div()
                                .id("mosaic-toast-anchor")
                                .absolute()
                                .right_4()
                                .bottom_4()
                                .child(render_shell_toast(
                                    toast,
                                    &tokens,
                                    Some(Rc::new(move |path, _, cx| {
                                        if let Err(err) = reveal_in_explorer(&path) {
                                            log::warn!(
                                                "Failed to reveal `{}` in explorer: {err}",
                                                path.display()
                                            );
                                            let _ = sw_rev.update(cx, |shell, cx| {
                                                shell.toast = Some(ShellToast::export_error(
                                                    format!("无法打开文件夹：{err}"),
                                                ));
                                                cx.notify();
                                            });
                                        }
                                    })),
                                    Some(Rc::new(move |_, cx| {
                                        let _ = sw_dis.update(cx, |shell, cx| {
                                            shell.toast = None;
                                            cx.notify();
                                        });
                                    })),
                                )),
                        )
                    }),
            )
            .child(status_bar)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent,
        ParentElement as _, Render, Styled as _, TestAppContext, Window, base::Root, div, px, size,
        test::TestWindowExt as _,
    };
    use mosaic_core::{
        image_loader::SourceImage,
        mosaic::render_full_reference,
        mosaic_types::{DirtyRect, MosaicOp, MosaicTool, SourcePoint},
        theme::ThemeTokens,
        workspace::{DocumentKind, ImportDocumentInput, Workspace},
    };

    use crate::{
        shortcuts::{ShortcutContext, ShortcutDecision, WorkspaceShortcut, route_key_down},
        status_bar::{
            STATUS_DIMENSIONS_ID, StatusBarCallbacks, StatusBarProps, format_dimensions,
            render_status_bar,
        },
        toolbar::{
            TOOLBAR_EXPORT_ID, TOOLBAR_REDO_ID, TOOLBAR_ROTATE_CCW_ID, TOOLBAR_ROTATE_CW_ID,
            TOOLBAR_UNDO_ID, ToolbarCallbacks, ToolbarProps, ToolbarSessionCache, render_toolbar,
        },
        viewport::{
            ViewportCallbacks, ViewportRenderProps, ViewportSessionCache, ViewportState,
            render_viewport,
        },
    };

    use super::ImageEditSession;

    fn make_asymmetric_source(width: u32, height: u32) -> Arc<SourceImage> {
        let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[
                    ((x * 5 + y * 11) % 256) as u8,
                    ((x * 13 + y * 3 + 40) % 256) as u8,
                    ((x * 7 + y * 17 + 90) % 256) as u8,
                    255,
                ]);
            }
        }
        Arc::new(SourceImage {
            width,
            height,
            rgba,
        })
    }

    #[test]
    fn undo_redo_incremental_and_rotation_preserve_pixels_ops_and_unexported_state() {
        let source = make_asymmetric_source(64, 32);
        let mut ws = Workspace::new();
        ws.import_batch(vec![
            ImportDocumentInput::from_path(r"D:\sample.png", DocumentKind::Image),
            ImportDocumentInput::from_path(r"D:\doc.pdf", DocumentKind::Pdf),
        ]);
        let img_id = ws.documents()[0].id.clone();
        let pdf_id = ws.documents()[1].id.clone();

        let mut session = ImageEditSession::from_source(Arc::clone(&source), 0);
        let mut vp = ViewportState::new(64, 32);
        vp.fit_to_viewport(600.0, 400.0);

        let rect_op = MosaicOp::Rect {
            x: 8.0,
            y: 8.0,
            width: 16.0,
            height: 8.0,
            block_size: 8,
        };
        let stroke_op = MosaicOp::Stroke {
            points: vec![SourcePoint::new(40.0, 12.0), SourcePoint::new(52.0, 20.0)],
            radius: 4.0,
            block_size: 8,
        };

        // Commit rect + stroke
        assert!(session.surface.apply_op(&rect_op, None).is_some());
        session.redaction.push_op(rect_op.clone());
        session.rebuild_render_image(0);
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(session.redaction.has_ops());

        assert!(session.surface.apply_op(&stroke_op, None).is_some());
        session.redaction.push_op(stroke_op.clone());
        session.rebuild_render_image(0);
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(session.redaction.has_ops());

        assert_eq!(
            session.surface.composite_rgba(),
            render_full_reference(&source, session.redaction.ops()).as_slice()
        );
        assert!(session.redaction.can_undo());
        assert!(!session.redaction.can_redo());

        // Incremental undo of stroke_op recomputes ONLY its dirty rect (< full image)
        let dirty = session.undo_incremental(0).expect("undo stroke").unwrap();
        assert!(dirty.width < 64 || dirty.height < 32);
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(session.redaction.has_ops());
        assert_eq!(
            session.surface.composite_rgba(),
            render_full_reference(&source, session.redaction.ops()).as_slice()
        );
        assert!(session.redaction.can_undo());
        assert!(session.redaction.can_redo());

        // Incremental redo restores exact pixels
        assert!(session.redo_incremental(0).is_some());
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(session.redaction.has_ops());
        assert_eq!(
            session.surface.composite_rgba(),
            render_full_reference(&source, session.redaction.ops()).as_slice()
        );

        // Undo once, then apply a new op -> clears redo_stack
        assert!(session.undo_incremental(0).is_some());
        assert!(session.redaction.can_redo());
        let rect_op_2 = MosaicOp::Rect {
            x: 32.0,
            y: 16.0,
            width: 16.0,
            height: 8.0,
            block_size: 8,
        };
        assert!(session.surface.apply_op(&rect_op_2, None).is_some());
        session.redaction.push_op(rect_op_2.clone());
        assert!(!session.redaction.can_redo());
        let stored_ops = session.redaction.ops().to_vec();

        // Rotate 90° CW -> swaps RenderImage & viewport display dimensions, keeps stored ops unrotated
        assert!(ws.document_mut(&img_id).unwrap().rotate_cw());
        let rot = ws.document(&img_id).unwrap().rotation_quarter_turns;
        session.rebuild_render_image(rot);
        vp.set_rotation_quarter_turns(rot);

        let img_90 = session.render_image.as_ref().expect("rotated render image");
        assert_eq!((img_90.size(0).width.0, img_90.size(0).height.0), (32, 64));
        assert_eq!(vp.display_dimensions(), (32, 64));
        assert_eq!(session.redaction.ops(), stored_ops.as_slice());

        // Undo both ops while rotated 90° CW -> rotation stays 90° (excluded from undo)
        assert!(session.undo_incremental(rot).is_some());
        assert!(session.undo_incremental(rot).is_some());
        ws.document_mut(&img_id)
            .unwrap()
            .set_has_ops(session.redaction.has_ops());
        assert!(!session.redaction.has_ops());
        assert!(session.redaction.can_redo());
        assert_eq!(ws.document(&img_id).unwrap().rotation_quarter_turns, 1);
        assert!(ws.document(&img_id).unwrap().has_edits);
        assert!(ws.document(&img_id).unwrap().is_unexported());

        // AC2(a): Rotated export clears Unexported State
        ws.document_mut(&img_id).unwrap().mark_exported();
        assert!(!ws.document(&img_id).unwrap().is_unexported());

        // AC2(b): Subsequent rotation re-marks Unexported State without clearing redo_stack
        assert!(ws.document_mut(&img_id).unwrap().rotate_cw());
        assert!(ws.document(&img_id).unwrap().is_unexported());
        assert!(session.redaction.can_redo());

        // AC2(c): Rotating back to 0° with zero ops clears BOTH has_edits and Unexported State
        assert!(ws.document_mut(&img_id).unwrap().rotate_ccw());
        assert!(ws.document_mut(&img_id).unwrap().rotate_ccw());
        let doc = ws.document(&img_id).unwrap();
        assert_eq!(doc.rotation_quarter_turns, 0);
        assert!(!doc.has_edits);
        assert!(!doc.has_effective_edits());
        assert!(!doc.is_unexported());

        // PDF rotation remains disabled
        assert!(!ws.document(&pdf_id).unwrap().can_rotate());
        assert!(!ws.document_mut(&pdf_id).unwrap().rotate_cw());
    }

    struct EditingWorkbenchHarness {
        workspace: Workspace,
        session: ImageEditSession,
        viewport: ViewportState,
        viewport_cache: ViewportSessionCache,
        toolbar_cache: ToolbarSessionCache,
        root_focus: FocusHandle,
        canvas_focus: FocusHandle,
        tool: MosaicTool,
    }

    impl EditingWorkbenchHarness {
        fn new(cx: &mut Context<Self>) -> Self {
            let source = make_asymmetric_source(64, 32);
            let mut workspace = Workspace::new();
            workspace.import_batch(vec![
                ImportDocumentInput::from_path(r"D:\photo.png", DocumentKind::Image),
                ImportDocumentInput::from_path(r"D:\spec.pdf", DocumentKind::Pdf),
            ]);
            let session = ImageEditSession::from_source(source, 0);
            let mut viewport = ViewportState::new(64, 32);
            viewport.fit_to_viewport(800.0, 500.0);
            Self {
                workspace,
                session,
                viewport,
                viewport_cache: ViewportSessionCache::new(),
                toolbar_cache: ToolbarSessionCache::with_focus_handles(
                    cx.focus_handle(),
                    cx.focus_handle(),
                ),
                root_focus: cx.focus_handle(),
                canvas_focus: cx.focus_handle(),
                tool: MosaicTool::Rect,
            }
        }

        fn active_rotation(&self) -> u8 {
            self.workspace
                .active_document()
                .map(|d| d.rotation_quarter_turns)
                .unwrap_or(0)
        }

        fn apply_rect_op(&mut self, op: MosaicOp, cx: &mut Context<Self>) {
            let rot = self.active_rotation();
            if self.session.surface.apply_op(&op, None).is_some() {
                self.session.redaction.push_op(op);
                self.session.rebuild_render_image(rot);
                if let Some(id) = self.workspace.active_document_id().map(str::to_owned)
                    && let Some(doc) = self.workspace.document_mut(&id)
                {
                    doc.set_has_ops(self.session.redaction.has_ops());
                }
                cx.notify();
            }
        }

        fn undo(&mut self, cx: &mut Context<Self>) {
            let rot = self.active_rotation();
            if self.session.undo_incremental(rot).is_some() {
                if let Some(id) = self.workspace.active_document_id().map(str::to_owned)
                    && let Some(doc) = self.workspace.document_mut(&id)
                {
                    doc.set_has_ops(self.session.redaction.has_ops());
                }
                cx.notify();
            }
        }

        fn redo(&mut self, cx: &mut Context<Self>) {
            let rot = self.active_rotation();
            if self.session.redo_incremental(rot).is_some() {
                if let Some(id) = self.workspace.active_document_id().map(str::to_owned)
                    && let Some(doc) = self.workspace.document_mut(&id)
                {
                    doc.set_has_ops(self.session.redaction.has_ops());
                }
                cx.notify();
            }
        }

        fn rotate(&mut self, delta: i8, cx: &mut Context<Self>) {
            let Some(id) = self.workspace.active_document_id().map(str::to_owned) else {
                return;
            };
            let new_rot = {
                let Some(doc) = self.workspace.document_mut(&id) else {
                    return;
                };
                if !doc.can_rotate() {
                    return;
                }
                doc.rotate_quarter_turns(delta);
                doc.rotation_quarter_turns
            };
            self.session.rebuild_render_image(new_rot);
            self.viewport.set_rotation_quarter_turns(new_rot);
            cx.notify();
        }
    }

    impl Render for EditingWorkbenchHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let tokens = ThemeTokens::light();
            let active_doc = self.workspace.active_document();
            let can_rotate = active_doc.is_some_and(|d| d.can_rotate());
            let can_export = active_doc.is_some_and(|d| d.has_effective_edits());
            let can_export_all = self.workspace.has_unexported();
            let weak_undo = cx.weak_entity();
            let weak_redo = cx.weak_entity();
            let weak_ccw = cx.weak_entity();
            let weak_cw = cx.weak_entity();

            div()
                .id("editing-workbench-root")
                .size_full()
                .flex()
                .flex_col()
                .track_focus(&self.root_focus)
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    let decision = route_key_down(
                        event,
                        ShortcutContext {
                            overlay_active: false,
                            has_open_documents: !this.workspace.is_empty(),
                            root_focus: &this.root_focus,
                            canvas_focus: &this.canvas_focus,
                        },
                        window,
                        cx,
                    );
                    if let ShortcutDecision::Execute(shortcut) = decision {
                        cx.stop_propagation();
                        match shortcut {
                            WorkspaceShortcut::Undo => this.undo(cx),
                            WorkspaceShortcut::Redo => this.redo(cx),
                            WorkspaceShortcut::SelectTool(t) => {
                                this.tool = t;
                                cx.notify();
                            }
                            _ => {}
                        }
                    }
                }))
                .child(render_toolbar(
                    ToolbarProps {
                        available_width: 1100.0,
                        tool: self.tool,
                        block_size: self.session.sizes.block_size,
                        brush_radius: self.session.sizes.brush_radius,
                        at_default_sizes: self.session.is_at_default_sizes(),
                        has_active_doc: true,
                        can_undo: self.session.redaction.can_undo(),
                        can_redo: self.session.redaction.can_redo(),
                        can_rotate,
                        can_export,
                        can_export_all,
                        export_in_progress: false,
                        tokens: &tokens,
                    },
                    ToolbarCallbacks {
                        session_cache: self.toolbar_cache.clone(),
                        on_undo: Some(Rc::new(move |_, cx| {
                            let _ = weak_undo.update(cx, |s, cx| s.undo(cx));
                        })),
                        on_redo: Some(Rc::new(move |_, cx| {
                            let _ = weak_redo.update(cx, |s, cx| s.redo(cx));
                        })),
                        on_rotate_ccw: Some(Rc::new(move |_, cx| {
                            let _ = weak_ccw.update(cx, |s, cx| s.rotate(-1, cx));
                        })),
                        on_rotate_cw: Some(Rc::new(move |_, cx| {
                            let _ = weak_cw.update(cx, |s, cx| s.rotate(1, cx));
                        })),
                        ..ToolbarCallbacks::default()
                    },
                ))
                .child(div().flex_1().min_h_0().w_full().child(render_viewport(
                    ViewportRenderProps {
                        state: &self.viewport,
                        image: self.session.render_image.clone(),
                        tool: self.tool,
                        block_size: self.session.sizes.block_size,
                        brush_radius: self.session.sizes.brush_radius,
                        space_pressed: false,
                        is_panning: false,
                        pointer_vp: None,
                        rect_preview: None,
                        tokens: &tokens,
                        overlay_active: false,
                    },
                    ViewportCallbacks {
                        session_cache: self.viewport_cache.clone(),
                        focus_handle: Some(self.canvas_focus.clone()),
                        ..ViewportCallbacks::default()
                    },
                )))
                .child(render_status_bar(
                    StatusBarProps {
                        active_doc_name: active_doc.map(|d| d.display_name.as_str()),
                        doc_count: self.workspace.len(),
                        display_dimensions: Some(self.viewport.display_dimensions()),
                        zoom: self.viewport.zoom,
                        is_fitted: self.viewport.is_fitted,
                        has_active_doc: true,
                        os_summary: "Win Build 26100",
                        motion_summary: "标准动效",
                        font_probe_summary: "字体: Segoe UI",
                        pdf_page_nav: None,
                        export_progress: None,
                    },
                    &tokens,
                    StatusBarCallbacks::default(),
                ))
        }
    }

    #[gpui_kit::test]
    fn seam3_editing_undo_redo_rotation_syncs_toolbar_status_bar_and_rotated_pointer_mapping(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let mut harness_entity = None;
        let window_handle = cx.open_window(size(px(1100.0), px(640.0)), |window, cx| {
            let view = cx.new(EditingWorkbenchHarness::new);
            harness_entity = Some(view.clone());
            Root::new(view, window, cx)
        });
        let harness = harness_entity.expect("editing workbench mounted");

        cx.update_window(window_handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let canvas_focus = harness.read(cx).canvas_focus.clone();
            canvas_focus.focus(window, cx);
            window.render_frame(cx);

            // Initial state: 64 × 32, undo/redo/export disabled, rotate enabled.
            assert_eq!(
                format_dimensions(Some(harness.read(cx).viewport.display_dimensions())),
                Some("64 × 32".to_owned())
            );
            assert!(window.find(STATUS_DIMENSIONS_ID).visible());
            assert_eq!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_REDO_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));
            assert_ne!(window.find(TOOLBAR_ROTATE_CW_ID).disabled(), Some(true));

            // Commit one MosaicOp -> Undo & Export enable, Redo stays disabled.
            harness.update(cx, |this, cx| {
                this.apply_rect_op(
                    MosaicOp::Rect {
                        x: 8.0,
                        y: 8.0,
                        width: 16.0,
                        height: 8.0,
                        block_size: 8,
                    },
                    cx,
                );
            });
            window.render_frame(cx);
            assert_ne!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_REDO_ID).disabled(), Some(true));
            assert_ne!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));

            // Ctrl+Z undoes to 0 ops -> Undo & Export disable, Redo enables.
            window.press("ctrl-z", cx);
            assert_eq!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
            assert_ne!(window.find(TOOLBAR_REDO_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));

            // Ctrl+Shift+Z redoes -> Undo & Export re-enable.
            window.press("ctrl-shift-z", cx);
            assert_ne!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_REDO_ID).disabled(), Some(true));
            assert_ne!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));

            // Ctrl+Z then Ctrl+Y also redoes cleanly.
            window.press("ctrl-z", cx);
            assert_ne!(window.find(TOOLBAR_REDO_ID).disabled(), Some(true));
            window.press("ctrl-y", cx);
            assert_ne!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_REDO_ID).disabled(), Some(true));

            // Click Rotate CW -> dimensions swap to 32 × 64 and rotated pointer mapping aligns!
            window.click(TOOLBAR_ROTATE_CW_ID, cx);
            assert_eq!(harness.read(cx).viewport.display_dimensions(), (32, 64));
            assert_eq!(
                format_dimensions(Some(harness.read(cx).viewport.display_dimensions())),
                Some("32 × 64".to_owned())
            );
            let vp = harness.read(cx).viewport.clone();
            let p0 = vp.source_to_viewport(8.0, 8.0);
            let p1 = vp.source_to_viewport(24.0, 16.0);
            assert_eq!(
                vp.rect_preview_source(p0, p1, 8),
                Some(DirtyRect::new(8, 8, 16, 8)),
                "rect preview in 90° rotated viewport must inverse-map back to unrotated source grid"
            );

            // Undo while rotated reverts ONLY the op; rotation remains 90° and Export stays enabled!
            window.press("ctrl-z", cx);
            assert_eq!(harness.read(cx).viewport.display_dimensions(), (32, 64));
            assert_eq!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
            assert_ne!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));

            // Rotate CCW back to 0° with zero ops -> Export disables & dimensions return to 64 × 32.
            window.click(TOOLBAR_ROTATE_CCW_ID, cx);
            assert_eq!(harness.read(cx).viewport.display_dimensions(), (64, 32));
            assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));

            // Switch to PDF document -> rotation buttons become strictly disabled and inert.
            let pdf_id = harness.read(cx).workspace.documents()[1].id.clone();
            harness.update(cx, |this, cx| {
                this.workspace.select_document(&pdf_id);
                cx.notify();
            });
            window.render_frame(cx);
            assert_eq!(window.find(TOOLBAR_ROTATE_CW_ID).disabled(), Some(true));
            assert_eq!(window.find(TOOLBAR_ROTATE_CCW_ID).disabled(), Some(true));
            window.click(TOOLBAR_ROTATE_CW_ID, cx);
            assert_eq!(
                harness
                    .read(cx)
                    .workspace
                    .active_document()
                    .unwrap()
                    .rotation_quarter_turns,
                0
            );
        })
        .unwrap();
    }

    #[test]
    fn export_doc_snapshot_handles_loaded_and_unloaded_rotated_images() {
        let dir = tempfile::tempdir().unwrap();
        let src_path = dir.path().join("unloaded.png");
        let source = make_asymmetric_source(12, 8);
        let mut png_bytes = Vec::new();
        mosaic_core::export::encode_rgba_to_writer(
            &mut png_bytes,
            &source.rgba,
            source.width,
            source.height,
            mosaic_core::export::ExportImageFormat::Png,
        )
        .unwrap();
        std::fs::write(&src_path, &png_bytes).unwrap();

        // Unloaded snapshot falls back cleanly to load_image_from_path and preserves rotation
        let unloaded = super::ExportDocSnapshot {
            source_path: src_path.clone(),
            display_name: "unloaded.png".to_owned(),
            kind: DocumentKind::Image,
            rotation_quarter_turns: 1,
            pre_export_version: 2,
            loaded_rgba: None,
        };
        let (path, rot, rgba, w, h) = unloaded.into_rgba().unwrap();
        assert_eq!(path, src_path);
        assert_eq!(rot, 1);
        assert_eq!((w, h), (12, 8));
        assert_eq!(rgba, source.rgba);

        let exported = super::export_image_non_overwriting(
            &path,
            &rgba,
            w,
            h,
            rot,
            mosaic_core::settings::DEFAULT_EXPORT_SUFFIX,
        )
        .unwrap();
        let decoded = image::open(&exported).unwrap().into_rgba8();
        assert_eq!(decoded.dimensions(), (8, 12));

        // Loaded snapshot returns in-memory redacted RGBA buffer without re-reading disk
        let custom_rgba = vec![99u8; 4 * 4 * 4];
        let loaded = super::ExportDocSnapshot {
            source_path: dir.path().join("does_not_need_disk_read.png"),
            display_name: "loaded.png".to_owned(),
            kind: DocumentKind::Image,
            rotation_quarter_turns: 0,
            pre_export_version: 5,
            loaded_rgba: Some((custom_rgba.clone(), 4, 4)),
        };
        let (_, _, loaded_bytes, lw, lh) = loaded.into_rgba().unwrap();
        assert_eq!((lw, lh), (4, 4));
        assert_eq!(loaded_bytes, custom_rgba);
    }
}
