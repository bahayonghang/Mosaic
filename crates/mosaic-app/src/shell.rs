//! Primary GPUI Kit Host Shell mounting the uncached `32px` custom title bar, adaptive `48px`
//! editing toolbar (collapsed in Empty State), opaque workspace stage hosting pure-Rust Embedded
//! NSH Surfaces (`EmptyState`, `FolderTree`, `Settings`, `ConfirmDialog`) + native GPUI
//! redaction viewport, native drag-and-drop, persisted JSON settings, and `32px` status bar.

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, ExternalPaths, FocusHandle, Focusable, FontWeight,
    InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement as _, Pixels, Render, RenderImage, Size,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, WindowAppearance,
    WindowBackgroundAppearance, div, prelude::FluentBuilder as _, px, relative, rems,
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
    overlay::{ConfirmDialogKind, OverlayLayer},
    pdf::{
        PdfCacheKey, PdfDocumentMeta, PdfPageCache, export_pdf_non_overwriting, export_pdf_save_as,
        open_pdf_metadata, render_pdf_page_rgba, scale_block_size_to_render_space,
        scale_op_to_render_space, scale_point_to_render_space, scale_radius_to_render_space,
        zoom_render_dimensions,
    },
    settings::{
        AppSettings, DEFAULT_UI_FONT_SIZE, MAX_UI_FONT_SIZE, MIN_UI_FONT_SIZE, SettingsStore,
        validate_and_normalize_export_suffix,
    },
    theme::{BODY_PX, RADIUS_CARD, SPACE_SM, TITLE_LINE_HEIGHT, TITLE_REM},
    windows_os::{
        query_os_capabilities, query_text_scale, restore_dwm_default_corners, sync_dwm_dark_mode,
        verify_dwm_backdrop,
    },
    workspace::{DocumentKind, RemovalOutcome, ResetOutcome, Workspace},
};
use mosaic_nsh::{
    ConfirmDialogSurface, EmptyStateSurface, FolderTreeSurface, SettingsSurface,
    confirm_dialog::{
        CONFIRM_DIALOG_ACTION_CHANNEL, CONFIRM_DIALOG_STATE_EVENT, ConfirmDialogAction,
        ConfirmDialogState,
    },
    empty_state::{
        EMPTY_STATE_DRAG_EVENT, EmptyStateAction, WORKSPACE_ACTION_CHANNEL, decode_workspace_action,
    },
    folder_tree::{
        FOLDER_TREE_ACTION_CHANNEL, FOLDER_TREE_STATE_EVENT, FolderTreeAction,
        FolderTreeSurfaceState,
    },
    settings_surface::{
        MOSAIC_REPOSITORY_URL, SETTINGS_ACTION_CHANNEL, SETTINGS_EXIT_REQUEST_EVENT,
        SETTINGS_FONTS_EVENT, SETTINGS_STATE_EVENT, SettingsExit, SettingsExitRequest,
        SettingsFonts, SettingsMessage, SettingsSurfaceAction, SettingsSurfaceState,
    },
};
use nsh_core::access::Capabilities as NshCapabilities;
use nsh_platform_gpui::{App as NshApp, AppOptions, AppView, Root as NshRoot};

use crate::{
    export_actions::{
        ShellToast, evaluate_window_close_guard, format_export_pdf_page_progress,
        format_export_progress, pick_save_as_image_path, pick_save_as_pdf_path, render_shell_toast,
        reveal_in_explorer,
    },
    fonts::UiFonts,
    import_actions::{
        ImportToast, accept_drop_paths, can_accept_external_paths, pick_image_files,
        pick_import_folder, render_drop_overlay_banner, spawn_import_scan,
    },
    overlay_guard::{OverlayInputGuard, OverlayKeyHandling},
    page_nav::PageNav,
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
    Settings(SettingsMessage),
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

/// Quantizes continuous viewport zoom into discrete PDF render tiers so wheel zooming avoids
/// thrashing PDFium on every minor step while still re-rendering sharply at high zoom levels.
pub(crate) fn quantize_pdf_render_zoom(zoom: f32) -> f32 {
    const TIERS: &[f32] = &[
        0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0, 6.0, 8.0,
    ];
    let z = if zoom.is_finite() {
        zoom.clamp(0.25, 8.0)
    } else {
        1.0
    };
    for &tier in TIERS {
        if z <= tier + 0.01 {
            return tier;
        }
    }
    8.0
}

struct ActiveBrushStroke {
    doc_id: String,
    page_index: usize,
    points: Vec<SourcePoint>,
    radius: f32,
    block_size: u32,
}

impl ActiveBrushStroke {
    fn to_mosaic_op(&self) -> MosaicOp {
        MosaicOp::Stroke {
            points: self.points.clone(),
            radius: self.radius,
            block_size: self.block_size,
        }
    }
}

struct PdfActivePageSurface {
    key: PdfCacheKey,
    surface: MosaicSurfaceBuffer,
    render_image: Option<Arc<RenderImage>>,
}

struct PdfEditSession {
    source_path: PathBuf,
    meta: PdfDocumentMeta,
    current_page: usize,
    page_redactions: Vec<PageRedactionState>,
    page_cache: PdfPageCache,
    sizes: MosaicSizes,
    default_sizes: MosaicSizes,
    active_surface: Option<PdfActivePageSurface>,
    pending_render_key: Option<PdfCacheKey>,
    page_render_error: Option<String>,
}

impl PdfEditSession {
    fn from_meta(source_path: PathBuf, meta: PdfDocumentMeta) -> Self {
        let page_count = meta.page_count.max(1);
        let default_sizes = meta.default_sizes;
        Self {
            source_path,
            meta,
            current_page: 0,
            page_redactions: vec![PageRedactionState::new(); page_count],
            page_cache: PdfPageCache::default(),
            sizes: default_sizes,
            default_sizes,
            active_surface: None,
            pending_render_key: None,
            page_render_error: None,
        }
    }

    fn page_count(&self) -> usize {
        self.meta.page_count.max(1)
    }

    fn canonical_size(&self, page_index: usize) -> (u32, u32) {
        self.meta.page_size(page_index).unwrap_or((1, 1))
    }

    fn current_canonical_dimensions(&self) -> (u32, u32) {
        self.canonical_size(self.current_page)
    }

    fn current_redaction(&self) -> &PageRedactionState {
        &self.page_redactions[self.current_page]
    }

    fn current_redaction_mut(&mut self) -> &mut PageRedactionState {
        &mut self.page_redactions[self.current_page]
    }

    fn has_any_ops(&self) -> bool {
        self.page_redactions.iter().any(PageRedactionState::has_ops)
    }

    fn page_ops_snapshot(&self) -> Vec<Vec<MosaicOp>> {
        self.page_redactions
            .iter()
            .map(|r| r.ops().to_vec())
            .collect()
    }

    fn is_at_default_sizes(&self) -> bool {
        self.sizes == self.default_sizes
    }

    fn active_render_image(&self) -> Option<Arc<RenderImage>> {
        self.active_surface
            .as_ref()
            .filter(|s| s.key.page_index == self.current_page)
            .and_then(|s| s.render_image.clone())
    }

    fn clear_cache(&mut self) {
        self.page_cache.clear();
        self.active_surface = None;
        self.pending_render_key = None;
    }

    fn install_rendered_page(
        &mut self,
        key: PdfCacheKey,
        base_source: Arc<SourceImage>,
        in_progress_op: Option<&MosaicOp>,
    ) {
        let (cw, ch) = self.canonical_size(key.page_index);
        let (rw, rh) = (base_source.width, base_source.height);
        let mut surface = MosaicSurfaceBuffer::new(base_source);
        let mut scaled_ops = Vec::new();
        if let Some(redaction) = self.page_redactions.get(key.page_index)
            && redaction.has_ops()
        {
            scaled_ops.extend(
                redaction
                    .ops()
                    .iter()
                    .map(|op| scale_op_to_render_space(op, cw, ch, rw, rh)),
            );
        }
        if let Some(op) = in_progress_op {
            scaled_ops.push(scale_op_to_render_space(op, cw, ch, rw, rh));
        }
        if !scaled_ops.is_empty() {
            surface.recompute_full(&scaled_ops, None);
        }
        let render_image = build_gpui_render_image_rotated(rw, rh, surface.composite_rgba(), 0);
        self.active_surface = Some(PdfActivePageSurface {
            key,
            surface,
            render_image,
        });
        self.page_render_error = None;
    }

    fn apply_canonical_op_to_active_surface(&mut self, op: &MosaicOp) {
        let (cw, ch) = self.current_canonical_dimensions();
        let page = self.current_page;
        if let Some(active) = self.active_surface.as_mut()
            && active.key.page_index == page
        {
            let (rw, rh) = (active.surface.width(), active.surface.height());
            let scaled = scale_op_to_render_space(op, cw, ch, rw, rh);
            if active.surface.apply_op(&scaled, None).is_some() {
                active.render_image =
                    build_gpui_render_image_rotated(rw, rh, active.surface.composite_rgba(), 0);
            }
        }
    }

    fn apply_canonical_brush_segment_to_active_surface(
        &mut self,
        from: SourcePoint,
        to: SourcePoint,
        radius: f32,
        block_size: u32,
    ) {
        let (cw, ch) = self.current_canonical_dimensions();
        let page = self.current_page;
        if let Some(active) = self.active_surface.as_mut()
            && active.key.page_index == page
        {
            let (rw, rh) = (active.surface.width(), active.surface.height());
            let s_from = scale_point_to_render_space(from, cw, ch, rw, rh);
            let s_to = scale_point_to_render_space(to, cw, ch, rw, rh);
            let s_radius = scale_radius_to_render_space(radius, cw, ch, rw, rh);
            let s_block = scale_block_size_to_render_space(block_size, cw, ch, rw, rh);
            #[cfg(feature = "brush-bench")]
            let start = brush_bench::now_ns();
            let dirty = active
                .surface
                .apply_brush_segment(s_from, s_to, s_radius, s_block, None);
            #[cfg(feature = "brush-bench")]
            brush_bench::composed(start, dirty);
            if dirty.is_some() {
                active.render_image =
                    build_gpui_render_image_rotated(rw, rh, active.surface.composite_rgba(), 0);
            }
        }
    }

    fn undo_current_page(&mut self) -> bool {
        let (cw, ch) = self.current_canonical_dimensions();
        let page = self.current_page;
        let Some((undone_op, _)) = self.page_redactions[page].undo(cw, ch) else {
            return false;
        };
        if let Some(active) = self.active_surface.as_mut()
            && active.key.page_index == page
        {
            let (rw, rh) = (active.surface.width(), active.surface.height());
            let scaled_undone = scale_op_to_render_space(&undone_op, cw, ch, rw, rh);
            if let Some(dirty) = scaled_undone.dirty_rect(rw, rh) {
                let scaled_remaining: Vec<MosaicOp> = self.page_redactions[page]
                    .ops()
                    .iter()
                    .map(|op| scale_op_to_render_space(op, cw, ch, rw, rh))
                    .collect();
                active
                    .surface
                    .recompute_dirty_rect(dirty, &scaled_remaining, None);
                active.render_image =
                    build_gpui_render_image_rotated(rw, rh, active.surface.composite_rgba(), 0);
            }
        }
        true
    }

    fn redo_current_page(&mut self) -> bool {
        let (cw, ch) = self.current_canonical_dimensions();
        let page = self.current_page;
        let Some((redone_op, _)) = self.page_redactions[page].redo(cw, ch) else {
            return false;
        };
        self.apply_canonical_op_to_active_surface(&redone_op);
        true
    }
}

enum DocLoadState {
    Loading,
    ReadyImage(ImageEditSession),
    ReadyPdf(PdfEditSession),
    Error(String),
}

enum ExportDocPayload {
    Image {
        rotation_quarter_turns: u8,
        loaded_rgba: Option<(Vec<u8>, u32, u32)>,
    },
    Pdf {
        page_ops: Vec<Vec<MosaicOp>>,
    },
}

struct ExportDocSnapshot {
    source_path: PathBuf,
    display_name: String,
    pre_export_version: u64,
    payload: ExportDocPayload,
}

impl ExportDocSnapshot {
    fn is_pdf(&self) -> bool {
        matches!(self.payload, ExportDocPayload::Pdf { .. })
    }

    fn execute_non_overwriting<F>(
        self,
        export_suffix: &str,
        on_pdf_page_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(usize, usize),
    {
        match self.payload {
            ExportDocPayload::Image {
                rotation_quarter_turns,
                loaded_rgba,
            } => {
                let (rgba, width, height) = match loaded_rgba {
                    Some(buf) => buf,
                    None => {
                        let src =
                            load_image_from_path(&self.source_path).map_err(|e| e.to_string())?;
                        (src.rgba.clone(), src.width, src.height)
                    }
                };
                export_image_non_overwriting(
                    &self.source_path,
                    &rgba,
                    width,
                    height,
                    rotation_quarter_turns,
                    export_suffix,
                )
                .map_err(|e| e.to_string())
            }
            ExportDocPayload::Pdf { page_ops } => export_pdf_non_overwriting(
                &self.source_path,
                &page_ops,
                export_suffix,
                on_pdf_page_progress,
            )
            .map_err(|e| e.to_string()),
        }
    }

    fn execute_save_as<F>(
        self,
        target_path: &std::path::Path,
        on_pdf_page_progress: F,
    ) -> Result<PathBuf, String>
    where
        F: FnMut(usize, usize),
    {
        match self.payload {
            ExportDocPayload::Image {
                rotation_quarter_turns,
                loaded_rgba,
            } => {
                let (rgba, width, height) = match loaded_rgba {
                    Some(buf) => buf,
                    None => {
                        let src =
                            load_image_from_path(&self.source_path).map_err(|e| e.to_string())?;
                        (src.rgba.clone(), src.width, src.height)
                    }
                };
                export_image_save_as(
                    &self.source_path,
                    target_path,
                    &rgba,
                    width,
                    height,
                    rotation_quarter_turns,
                )
                .map_err(|e| e.to_string())
            }
            ExportDocPayload::Pdf { page_ops } => export_pdf_save_as(
                &self.source_path,
                target_path,
                &page_ops,
                on_pdf_page_progress,
            )
            .map_err(|e| e.to_string()),
        }
    }
}

fn mosaic_surface_capabilities(host_channel: &str) -> NshCapabilities {
    let mut caps = NshCapabilities::default();
    caps.host.push(host_channel.to_owned());
    caps.clipboard = true;
    caps
}

fn spawn_nsh_surface(
    root: NshRoot,
    host_channel: &str,
    initial_appearance: nsh_platform_gpui::Appearance,
    configure_host: impl FnOnce(&AppView),
    window: &mut Window,
    cx: &mut Context<MosaicShell>,
) -> Entity<AppView> {
    let root = root.capabilities(mosaic_surface_capabilities(host_channel));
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
        configure_host(&view);
        view.load(NshApp::Rust(root));
        view
    })
}

/// Top-level GPUI Host Shell view for Mosaic.
pub struct MosaicShell {
    settings: AppSettings,
    settings_store: SettingsStore,
    settings_session_id: u64,
    write_failed: bool,
    suffix_write_failed: bool,
    material: MaterialInput,
    resolved: ResolvedMaterial,
    last_backdrop: Option<EffectiveBackdrop>,
    fonts: UiFonts,
    waiting_font_session: Option<u64>,
    workspace: Workspace,
    doc_sessions: HashMap<String, DocLoadState>,
    active_tool: MosaicTool,
    viewport: ViewportState,
    viewport_cache: ViewportSessionCache,
    last_editor_layout: Option<(Size<Pixels>, Pixels, gpui_kit::SharedString)>,
    toolbar_cache: ToolbarSessionCache,
    render_gen: RenderGeneration,
    space_pan: SpacePanState,
    pointer_vp: Option<(f32, f32)>,
    rect_drag_start_vp: Option<(f32, f32)>,
    rect_preview: Option<DirtyRect>,
    active_brush_stroke: Option<ActiveBrushStroke>,
    dragging_external_files: bool,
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
    page_nav: Entity<PageNav>,
    empty_state_view: Entity<AppView>,
    folder_tree_view: Entity<AppView>,
    settings_view: Entity<AppView>,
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
        mut fonts: UiFonts,
        settings: AppSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg(windows)]
        let sub_icons = {
            let mut icons = None;
            let mut apply = move |window: &Window| {
                let Some(hwnd) = window_hwnd(window) else {
                    return;
                };
                match mosaic_core::windows_os::set_window_icons(hwnd) {
                    Ok(pair) => drop(icons.replace(pair)),
                    Err(error) => log::warn!("无法设置窗口图标：{error}"),
                }
            };
            apply(window);
            let mut scale = window.scale_factor();
            cx.observe_window_bounds(window, move |shell, window, cx| {
                if window.scale_factor() != scale {
                    scale = window.scale_factor();
                    apply(window);
                    shell.refresh_visual_state(window, cx);
                }
            })
        };
        let system_dark = is_window_appearance_dark(window.appearance());
        let os = query_os_capabilities(system_dark);
        fonts.select(settings.ui_font_family.as_deref(), cx.text_system());

        let material = MaterialInput {
            theme: settings.theme,
            backdrop: settings.backdrop,
            in_app_reduce_transparency: settings.reduce_transparency,
            runtime_backdrop_error: None,
            os,
        };
        let initial_resolved = resolve_material(&material);
        let initial_nsh_appearance = to_nsh_appearance(initial_resolved.appearance);

        let (nsh_tx, nsh_rx) = async_channel::unbounded::<NshShellEvent>();

        let empty_state_view = {
            let tx = nsh_tx.clone();
            spawn_nsh_surface(
                NshRoot::of::<EmptyStateSurface>(),
                WORKSPACE_ACTION_CHANNEL,
                initial_nsh_appearance,
                move |view| {
                    view.host()
                        .handle(WORKSPACE_ACTION_CHANNEL, move |mut call| {
                            if let Some(action) = decode_workspace_action(&call.take_data()) {
                                let _ = tx.try_send(NshShellEvent::EmptyState(action));
                            }
                        });
                },
                window,
                cx,
            )
        };
        let folder_tree_view = {
            let tx = nsh_tx.clone();
            spawn_nsh_surface(
                NshRoot::of::<FolderTreeSurface>(),
                FOLDER_TREE_ACTION_CHANNEL,
                initial_nsh_appearance,
                move |view| {
                    view.host()
                        .handle(FOLDER_TREE_ACTION_CHANNEL, move |mut call| {
                            if let Ok(action) =
                                serde_json::from_value::<FolderTreeAction>(call.take_data())
                            {
                                let _ = tx.try_send(NshShellEvent::FolderTree(action));
                            }
                        });
                },
                window,
                cx,
            )
        };
        let settings_view = {
            let tx = nsh_tx.clone();
            spawn_nsh_surface(
                NshRoot::of::<SettingsSurface>(),
                SETTINGS_ACTION_CHANNEL,
                initial_nsh_appearance,
                move |view| {
                    view.host()
                        .handle(SETTINGS_ACTION_CHANNEL, move |mut call| {
                            if let Ok(action) =
                                serde_json::from_value::<SettingsMessage>(call.take_data())
                            {
                                let _ = tx.try_send(NshShellEvent::Settings(action));
                            }
                        });
                },
                window,
                cx,
            )
        };
        let confirm_dialog_view = {
            let tx = nsh_tx;
            spawn_nsh_surface(
                NshRoot::of::<ConfirmDialogSurface>(),
                CONFIRM_DIALOG_ACTION_CHANNEL,
                initial_nsh_appearance,
                move |view| {
                    view.host()
                        .handle(CONFIRM_DIALOG_ACTION_CHANNEL, move |mut call| {
                            if let Ok(action) =
                                serde_json::from_value::<ConfirmDialogAction>(call.take_data())
                            {
                                let _ = tx.try_send(NshShellEvent::ConfirmDialog(action));
                            }
                        });
                },
                window,
                cx,
            )
        };

        cx.spawn_in(window, async move |weak, cx| {
            while let Ok(event) = nsh_rx.recv().await {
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
        let weak_page_nav = cx.weak_entity();
        let focus_for_page_nav = viewport_focus.clone();
        let page_nav = cx.new(|cx| {
            let mut nav = PageNav::new(window, cx);
            nav.set_restore_focus(focus_for_page_nav);
            nav.set_on_navigate(Rc::new(move |page_1based, window, cx| {
                let _ = weak_page_nav.update(cx, |shell, cx| {
                    shell.go_to_active_pdf_page(page_1based.saturating_sub(1), window, cx);
                });
            }));
            nav
        });
        let toolbar_cache =
            ToolbarSessionCache::with_focus_handles(cx.focus_handle(), cx.focus_handle());
        let settings_trigger_focus = cx.focus_handle();
        let overlay_guard = OverlayInputGuard::new(settings_trigger_focus);

        let sub_appearance = cx.observe_window_appearance(window, |this, window, cx| {
            this.refresh_os_and_sync(window, cx, true);
        });
        let sub_activation = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.finish_active_brush(window, cx);
                this.reset_transient_interaction(cx);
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
            settings_store: SettingsStore::default(),
            settings_session_id: 0,
            write_failed: false,
            suffix_write_failed: false,
            material,
            resolved: initial_resolved,
            last_backdrop: None,
            fonts,
            waiting_font_session: None,
            workspace: Workspace::new(),
            doc_sessions: HashMap::new(),
            active_tool: MosaicTool::Rect,
            viewport: ViewportState::default(),
            viewport_cache: ViewportSessionCache::new(),
            last_editor_layout: None,
            toolbar_cache,
            render_gen: RenderGeneration::new(),
            space_pan: SpacePanState::new(),
            pointer_vp: None,
            rect_drag_start_vp: None,
            rect_preview: None,
            active_brush_stroke: None,
            dragging_external_files: false,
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
            page_nav,
            empty_state_view,
            folder_tree_view,
            settings_view,
            confirm_dialog_view,
            _subscriptions: vec![
                #[cfg(windows)]
                sub_icons,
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

    fn reset_transient_interaction(&mut self, cx: &gpui_kit::App) {
        self.space_pan.reset();
        self.resizing_sidebar = false;
        self.rect_drag_start_vp = None;
        self.rect_preview = None;
        self.active_brush_stroke = None;
        self.viewport_cache.reset_pan();
        if self.dragging_external_files {
            self.dragging_external_files = false;
            self.push_empty_state_drag(false, cx);
        }
    }

    fn push_empty_state_drag(&self, dragging: bool, cx: &gpui_kit::App) {
        let _ = self
            .empty_state_view
            .read(cx)
            .host()
            .send(EMPTY_STATE_DRAG_EVENT, serde_json::json!(dragging));
    }

    fn set_dragging_external_files(&mut self, active: bool, cx: &mut Context<Self>) {
        let effective = active && !self.overlay_guard.is_overlay_active();
        if self.dragging_external_files == effective {
            return;
        }
        self.dragging_external_files = effective;
        self.push_empty_state_drag(effective && self.workspace.is_empty(), cx);
        cx.notify();
    }

    fn active_brush_op_for_pdf_page(&self, doc_id: &str, page_index: usize) -> Option<MosaicOp> {
        self.active_brush_stroke
            .as_ref()
            .filter(|s| s.doc_id == doc_id && s.page_index == page_index && !s.points.is_empty())
            .map(ActiveBrushStroke::to_mosaic_op)
    }

    fn persist_settings(&mut self, cx: &gpui_kit::App) {
        self.write_failed = self
            .settings_store
            .persist(&self.settings)
            .inspect_err(|err| log::warn!("无法保存设置：{:?}", err.kind()))
            .is_err();
        self.push_settings_surface_state(cx);
    }

    fn apply_live_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.material.theme = self.settings.theme;
        self.material.backdrop = self.settings.backdrop;
        self.material.in_app_reduce_transparency = self.settings.reduce_transparency;
        self.sync_visual_state(window, cx);
        self.persist_settings(cx);
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_guard.is_overlay_active() {
            return;
        }
        self.finish_active_brush(window, cx);
        self.reset_transient_interaction(cx);
        self.overlay_guard.open_settings();
        self.settings_session_id += 1;
        self.suffix_write_failed = false;
        self.push_settings_surface_state(cx);
        self.settings_view.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn focus_after_confirmation(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_guard.stack().contains_settings() {
            self.settings_view.focus_handle(cx).focus(window, cx);
        } else {
            self.root_focus.focus(window, cx);
        }
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar.toggle();
        cx.notify();
    }

    fn active_doc_id_owned(&self) -> Option<String> {
        self.workspace.active_document_id().map(str::to_owned)
    }

    fn active_sizes(&self) -> MosaicSizes {
        let Some(id) = self.workspace.active_document_id() else {
            return MosaicSizes::clamped(16, 32);
        };
        match self.doc_sessions.get(id) {
            Some(DocLoadState::ReadyImage(session)) => session.sizes,
            Some(DocLoadState::ReadyPdf(session)) => session.sizes,
            _ => MosaicSizes::clamped(16, 32),
        }
    }

    fn remove_doc_session(&mut self, doc_id: &str) {
        if let Some(DocLoadState::ReadyPdf(mut pdf)) = self.doc_sessions.remove(doc_id) {
            pdf.clear_cache();
            drop(pdf);
        }
    }

    fn clear_all_doc_sessions(&mut self) {
        for (_, state) in self.doc_sessions.drain() {
            if let DocLoadState::ReadyPdf(mut pdf) = state {
                pdf.clear_cache();
                drop(pdf);
            }
        }
    }

    fn sync_page_nav(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc_id) = self.workspace.active_document_id() else {
            return;
        };
        if let Some(DocLoadState::ReadyPdf(pdf)) = self.doc_sessions.get(doc_id) {
            let page_1based = pdf.current_page + 1;
            let page_count = pdf.page_count();
            let has_ops = pdf.current_redaction().has_ops();
            let tokens = self.resolved.tokens;
            self.page_nav.update(cx, |nav, cx| {
                nav.sync_state(page_1based, page_count, has_ops, tokens, window, cx);
            });
        }
    }

    fn ensure_active_document_loaded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_transient_interaction(cx);
        self.last_editor_layout = None;
        let Some(doc) = self.workspace.active_document() else {
            self.viewport.set_document(0, 0, 0);
            return;
        };
        let doc_id = doc.id.clone();
        let source_path = doc.source_path.clone();
        let doc_kind = doc.kind;
        let rotation = doc.rotation_quarter_turns;

        match self.doc_sessions.get(&doc_id) {
            Some(DocLoadState::ReadyImage(session)) => {
                self.viewport.set_document(
                    session.surface.width(),
                    session.surface.height(),
                    rotation,
                );
                return;
            }
            Some(DocLoadState::ReadyPdf(session)) => {
                let (cw, ch) = session.current_canonical_dimensions();
                self.viewport.set_document(cw, ch, 0);
                self.sync_page_nav(window, cx);
                self.maybe_render_active_pdf_page(window, cx);
                return;
            }
            Some(DocLoadState::Loading) => return,
            Some(DocLoadState::Error(_)) => {
                self.viewport.set_document(0, 0, 0);
                return;
            }
            None => {}
        }

        self.doc_sessions
            .insert(doc_id.clone(), DocLoadState::Loading);

        match doc_kind {
            DocumentKind::Image => {
                let load_task = cx
                    .background_executor()
                    .spawn(async move { load_image_from_path(&source_path) });
                cx.spawn_in(window, async move |weak, cx| {
                    let result = load_task.await;
                    let _ = weak.update_in(cx, |shell, _window, cx| {
                        let Some(doc) = shell.workspace.document(&doc_id) else {
                            shell.remove_doc_session(&doc_id);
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
                                    .insert(doc_id.clone(), DocLoadState::ReadyImage(session));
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
            DocumentKind::Pdf => {
                let path_for_meta = source_path.clone();
                let meta_task = cx
                    .background_executor()
                    .spawn(async move { open_pdf_metadata(&path_for_meta) });
                cx.spawn_in(window, async move |weak, cx| {
                    let result = meta_task.await;
                    let _ = weak.update_in(cx, |shell, window, cx| {
                        if shell.workspace.document(&doc_id).is_none() {
                            shell.remove_doc_session(&doc_id);
                            return;
                        }
                        match result {
                            Ok(meta) => {
                                let session = PdfEditSession::from_meta(source_path, meta);
                                let (cw, ch) = session.current_canonical_dimensions();
                                shell
                                    .doc_sessions
                                    .insert(doc_id.clone(), DocLoadState::ReadyPdf(session));
                                if shell.workspace.active_document_id() == Some(doc_id.as_str()) {
                                    shell.viewport.set_document(cw, ch, 0);
                                    shell.sync_page_nav(window, cx);
                                    shell.maybe_render_active_pdf_page(window, cx);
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
        }
    }

    /// Renders the currently visible PDF page on demand at zoom-appropriate resolution (within
    /// `8192px` cap), serving instant LRU cache hits and discarding superseded/removed renders.
    fn maybe_render_active_pdf_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return;
        };
        let render_zoom = quantize_pdf_render_zoom(self.viewport.zoom);
        let active_page = match self.doc_sessions.get(&doc_id) {
            Some(DocLoadState::ReadyPdf(pdf)) => pdf.current_page,
            _ => return,
        };
        let in_progress_op = self.active_brush_op_for_pdf_page(&doc_id, active_page);
        let Some((source_path, key)) = ({
            let Some(DocLoadState::ReadyPdf(pdf)) = self.doc_sessions.get_mut(&doc_id) else {
                return;
            };
            let page_index = pdf.current_page;
            let (cw, ch) = pdf.current_canonical_dimensions();
            let (rw, rh) = zoom_render_dimensions(cw, ch, render_zoom);
            let key = PdfCacheKey::new(page_index, rw, rh);

            if pdf
                .active_surface
                .as_ref()
                .is_some_and(|surface| surface.key == key)
            {
                pdf.pending_render_key = None;
                return;
            }
            if let Some(cached) = pdf.page_cache.get(key) {
                pdf.install_rendered_page(key, cached, in_progress_op.as_ref());
                pdf.pending_render_key = None;
                cx.notify();
                return;
            }
            if pdf.pending_render_key == Some(key) {
                return;
            }
            if pdf
                .active_surface
                .as_ref()
                .is_some_and(|surface| surface.key.page_index != page_index)
            {
                if let Some((fallback_key, fallback_img)) =
                    pdf.page_cache.get_latest_for_page(page_index)
                {
                    pdf.install_rendered_page(fallback_key, fallback_img, in_progress_op.as_ref());
                } else {
                    pdf.active_surface = None;
                }
            }
            pdf.pending_render_key = Some(key);
            pdf.page_render_error = None;
            Some((pdf.source_path.clone(), key))
        }) else {
            return;
        };

        let render_task = cx.background_executor().spawn(async move {
            render_pdf_page_rgba(&source_path, key.page_index, key.render_w, key.render_h)
        });
        cx.spawn_in(window, async move |weak, cx| {
            let result = render_task.await;
            let _ = weak.update_in(cx, |shell, _window, cx| {
                if shell.workspace.document(&doc_id).is_none() {
                    shell.remove_doc_session(&doc_id);
                    return;
                }
                let live_in_progress_op =
                    shell.active_brush_op_for_pdf_page(&doc_id, key.page_index);
                let Some(DocLoadState::ReadyPdf(pdf)) = shell.doc_sessions.get_mut(&doc_id) else {
                    return;
                };
                match result {
                    Ok(source) => {
                        let actual_key =
                            PdfCacheKey::new(key.page_index, source.width, source.height);
                        pdf.page_cache.insert(actual_key, Arc::clone(&source));
                        if pdf.current_page == key.page_index && pdf.pending_render_key == Some(key)
                        {
                            pdf.pending_render_key = None;
                            pdf.install_rendered_page(
                                actual_key,
                                source,
                                live_in_progress_op.as_ref(),
                            );
                        }
                    }
                    Err(err) => {
                        if pdf.pending_render_key == Some(key) {
                            pdf.pending_render_key = None;
                            let msg = err.to_string();
                            pdf.page_render_error = Some(msg.clone());
                            shell.toast = Some(ShellToast::export_error(msg));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn go_to_active_pdf_page(
        &mut self,
        target_page_0based: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return;
        };
        let next_dims = {
            let Some(DocLoadState::ReadyPdf(pdf)) = self.doc_sessions.get_mut(&doc_id) else {
                return;
            };
            let clamped = target_page_0based.min(pdf.page_count().saturating_sub(1));
            if clamped == pdf.current_page {
                None
            } else {
                pdf.current_page = clamped;
                pdf.page_render_error = None;
                Some(pdf.current_canonical_dimensions())
            }
        };
        if let Some((cw, ch)) = next_dims {
            self.reset_transient_interaction(cx);
            self.render_gen.cancel_all();
            self.viewport.set_document(cw, ch, 0);
            self.sync_page_nav(window, cx);
            self.maybe_render_active_pdf_page(window, cx);
            cx.notify();
        }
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
        if let Some(id) = self.active_doc_id_owned() {
            match self.doc_sessions.get_mut(&id) {
                Some(DocLoadState::ReadyImage(session)) => {
                    session.sizes.block_size = clamped;
                    self.render_gen.cancel_all();
                    cx.notify();
                }
                Some(DocLoadState::ReadyPdf(session)) => {
                    session.sizes.block_size = clamped;
                    self.render_gen.cancel_all();
                    cx.notify();
                }
                _ => {}
            }
        }
    }

    fn set_brush_radius(&mut self, value: u32, cx: &mut Context<Self>) {
        let clamped = value.clamp(BRUSH_RADIUS_MIN, BRUSH_RADIUS_MAX);
        if let Some(id) = self.active_doc_id_owned() {
            match self.doc_sessions.get_mut(&id) {
                Some(DocLoadState::ReadyImage(session)) => {
                    session.sizes.brush_radius = clamped;
                    cx.notify();
                }
                Some(DocLoadState::ReadyPdf(session)) => {
                    session.sizes.brush_radius = clamped;
                    cx.notify();
                }
                _ => {}
            }
        }
    }

    fn reset_active_sizes(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.active_doc_id_owned() {
            match self.doc_sessions.get_mut(&id) {
                Some(DocLoadState::ReadyImage(session)) => {
                    session.sizes = session.default_sizes;
                    cx.notify();
                }
                Some(DocLoadState::ReadyPdf(session)) => {
                    session.sizes = session.default_sizes;
                    cx.notify();
                }
                _ => {}
            }
        }
    }

    fn step_active_brush_radius(&mut self, increase: bool, cx: &mut Context<Self>) {
        if let Some(id) = self.active_doc_id_owned() {
            match self.doc_sessions.get_mut(&id) {
                Some(DocLoadState::ReadyImage(session)) => {
                    session.sizes.brush_radius =
                        step_brush_radius(session.sizes.brush_radius, increase);
                    cx.notify();
                }
                Some(DocLoadState::ReadyPdf(session)) => {
                    session.sizes.brush_radius =
                        step_brush_radius(session.sizes.brush_radius, increase);
                    cx.notify();
                }
                _ => {}
            }
        }
    }

    /// Incrementally undoes the top **Mosaic Operation** on the active page using only its
    /// **Dirty Region**, updates document `version` / **Unexported State**, and syncs Folder Tree,
    /// `PageNav` badge, & toolbar enabled states (`#6` AC1, `#8` AC2/AC3).
    pub fn undo_active_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return false;
        };
        let rotation = self
            .workspace
            .document(&doc_id)
            .map(|d| d.rotation_quarter_turns)
            .unwrap_or(0);
        self.rect_drag_start_vp = None;
        self.rect_preview = None;
        self.active_brush_stroke = None;
        self.render_gen.cancel_all();

        let (has_ops, is_pdf) = match self.doc_sessions.get_mut(&doc_id) {
            Some(DocLoadState::ReadyImage(session)) => {
                if session.undo_incremental(rotation).is_none() {
                    return false;
                }
                (session.redaction.has_ops(), false)
            }
            Some(DocLoadState::ReadyPdf(pdf)) => {
                if !pdf.undo_current_page() {
                    return false;
                }
                (pdf.has_any_ops(), true)
            }
            _ => return false,
        };
        if let Some(doc) = self.workspace.document_mut(&doc_id) {
            doc.set_has_ops(has_ops);
        }
        if is_pdf {
            self.sync_page_nav(window, cx);
        }
        self.push_folder_tree_state(cx);
        cx.notify();
        true
    }

    /// Incrementally redoes the next undone **Mosaic Operation** on the active page using only
    /// its **Dirty Region**, updates document `version` / **Unexported State**, and syncs Folder
    /// Tree, `PageNav` badge, & toolbar enabled states (`#6` AC1, `#8` AC2/AC3).
    pub fn redo_active_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return false;
        };
        let rotation = self
            .workspace
            .document(&doc_id)
            .map(|d| d.rotation_quarter_turns)
            .unwrap_or(0);
        self.rect_drag_start_vp = None;
        self.rect_preview = None;
        self.active_brush_stroke = None;
        self.render_gen.cancel_all();

        let (has_ops, is_pdf) = match self.doc_sessions.get_mut(&doc_id) {
            Some(DocLoadState::ReadyImage(session)) => {
                if session.redo_incremental(rotation).is_none() {
                    return false;
                }
                (session.redaction.has_ops(), false)
            }
            Some(DocLoadState::ReadyPdf(pdf)) => {
                if !pdf.redo_current_page() {
                    return false;
                }
                (pdf.has_any_ops(), true)
            }
            _ => return false,
        };
        if let Some(doc) = self.workspace.document_mut(&doc_id) {
            doc.set_has_ops(has_ops);
        }
        if is_pdf {
            self.sync_page_nav(window, cx);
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
        if !matches!(
            self.doc_sessions.get(&doc_id),
            Some(DocLoadState::ReadyImage(_))
        ) {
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
        if let Some(DocLoadState::ReadyImage(session)) = self.doc_sessions.get_mut(&doc_id) {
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.overlay_guard.stack().confirm_dialog().is_some() {
            return false;
        }
        if self.overlay_guard.stack().contains_settings() {
            self.request_settings_exit(SettingsExit::Window, window, cx);
            return false;
        }
        self.finish_active_brush(window, cx);
        self.can_close_workspace(window, cx)
    }

    /// The engine owns the raw draft. Its exit reply shares the FIFO with preference writes.
    fn request_settings_exit(
        &self,
        intent: SettingsExit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use gpui_kit::EntityInputHandler as _;

        self.settings_view.update(cx, |view, cx| {
            let composing = view.marked_text_range(window, cx).is_some();
            if intent == SettingsExit::Workbench {
                // NSH's native Escape drops text buffered during focus handoff. Forward
                // field Escape through the engine instead. Leave IME and nested controls alone.
                if composing || view.selected_text_range(false, window, cx).is_none() {
                    return false;
                }
            } else if composing {
                // Unmount drops marked text. Finish it into the draft, never into preferences.
                view.unmark_text(window, cx);
            }
            let request = SettingsExitRequest {
                session_id: self.settings_session_id,
                intent,
            };
            let payload = serde_json::to_value(request).expect("serializable Settings exit");
            view.host()
                .send(SETTINGS_EXIT_REQUEST_EVENT, payload)
                .is_ok()
        })
    }

    fn can_close_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let allow = evaluate_window_close_guard(
            self.allow_confirmed_close,
            &self.workspace,
            self.overlay_guard.stack_mut(),
        );
        if !allow {
            self.reset_transient_interaction(cx);
            self.push_confirm_dialog_state(cx);
            self.confirm_dialog_view.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
        allow && !self.export_in_progress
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
        self.push_settings_surface_state(cx);
        cx.notify();
    }

    fn snapshot_doc_for_export(&self, doc_id: &str) -> Option<ExportDocSnapshot> {
        let doc = self.workspace.document(doc_id)?;
        let payload = match doc.kind {
            DocumentKind::Image => {
                let loaded_rgba = match self.doc_sessions.get(doc_id) {
                    Some(DocLoadState::ReadyImage(session)) => Some((
                        session.surface.composite_rgba().to_vec(),
                        session.surface.width(),
                        session.surface.height(),
                    )),
                    _ => None,
                };
                ExportDocPayload::Image {
                    rotation_quarter_turns: doc.rotation_quarter_turns,
                    loaded_rgba,
                }
            }
            DocumentKind::Pdf => {
                let page_ops = match self.doc_sessions.get(doc_id) {
                    Some(DocLoadState::ReadyPdf(pdf)) => pdf.page_ops_snapshot(),
                    _ => Vec::new(),
                };
                ExportDocPayload::Pdf { page_ops }
            }
        };
        Some(ExportDocSnapshot {
            source_path: doc.source_path.clone(),
            display_name: doc.display_name.clone(),
            pre_export_version: doc.version,
            payload,
        })
    }

    fn spawn_pdf_progress_forwarder(
        &self,
        rx: mpsc::Receiver<(usize, usize)>,
        doc_index: usize,
        doc_total: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shared_rx = Arc::new(Mutex::new(rx));
        cx.spawn_in(window, async move |weak, cx| {
            loop {
                let rx_clone = shared_rx.clone();
                let next = cx
                    .background_executor()
                    .spawn(async move {
                        let guard = rx_clone.lock().ok()?;
                        guard.recv().ok()
                    })
                    .await;
                let Some((page_cur, page_total)) = next else {
                    break;
                };
                let label =
                    format_export_pdf_page_progress(doc_index, doc_total, page_cur, page_total);
                if weak
                    .update_in(cx, |shell, _window, cx| {
                        if shell.export_in_progress {
                            shell.export_progress = Some(label);
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Export Current (`Ctrl+S` + toolbar Export): snapshots pre-export `version`, writes a
    /// collision-safe non-overwriting image or **Redacted Page Replacement** PDF on a background
    /// thread, records `mark_exported_version`, and displays a completion toast with clickable
    /// `"打开文件夹"` action (`#7` AC1/2, `#8` AC4/6).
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

        let pre_export_version = snapshot.pre_export_version;
        let is_pdf = snapshot.is_pdf();
        self.set_export_lock(true, Some("正在导出…".to_owned()), cx);

        let prog_tx = if is_pdf {
            let (tx, rx) = mpsc::channel::<(usize, usize)>();
            self.spawn_pdf_progress_forwarder(rx, 1, 1, window, cx);
            Some(tx)
        } else {
            None
        };

        let task = cx.background_executor().spawn(async move {
            snapshot.execute_non_overwriting(&export_suffix, move |cur, total| {
                if let Some(ref tx) = prog_tx {
                    let _ = tx.send((cur, total));
                }
            })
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
    /// (source-format-prioritized for images, strict PDF-only filter for PDFs), enforces OS
    /// file-identity protection against hard-link / source overwrites, writes on a background
    /// thread, and marks `pre_export_version` (`#7` AC3, `#8` AC6).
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

        let source_path = doc.source_path.clone();
        let doc_kind = doc.kind;
        let export_suffix = self.settings.export_suffix.clone();
        self.set_export_lock(true, Some("正在选择保存位置…".to_owned()), cx);

        cx.spawn_in(window, async move |weak, cx| {
            let picked = match doc_kind {
                DocumentKind::Image => {
                    pick_save_as_image_path(source_path.clone(), export_suffix).await
                }
                DocumentKind::Pdf => {
                    pick_save_as_pdf_path(source_path.clone(), export_suffix).await
                }
            };
            let Some(target_path) = picked else {
                let _ = weak.update_in(cx, |shell, _window, cx| {
                    shell.set_export_lock(false, None, cx);
                });
                return;
            };

            let (snapshot, prog_tx) = weak
                .update_in(cx, |shell, window, cx| {
                    shell.export_progress = Some("正在另存为…".to_owned());
                    cx.notify();
                    let snap = shell.snapshot_doc_for_export(&doc_id);
                    let tx = if snap.as_ref().is_some_and(ExportDocSnapshot::is_pdf) {
                        let (tx, rx) = mpsc::channel::<(usize, usize)>();
                        shell.spawn_pdf_progress_forwarder(rx, 1, 1, window, cx);
                        Some(tx)
                    } else {
                        None
                    };
                    (snap, tx)
                })
                .unwrap_or((None, None));

            let Some(snapshot) = snapshot else {
                let _ = weak.update_in(cx, |shell, _window, cx| {
                    shell.set_export_lock(false, None, cx);
                });
                return;
            };

            let pre_export_version = snapshot.pre_export_version;
            let encode_task = cx.background_executor().spawn(async move {
                snapshot.execute_save_as(&target_path, move |cur, total| {
                    if let Some(ref tx) = prog_tx {
                        let _ = tx.send((cur, total));
                    }
                })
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

    /// Export All (toolbar Export All): sequentially exports every edited image and PDF
    /// `MosaicDocument` under the global export lock, updating `"正在导出 {i}/{total}…"` and
    /// per-page `"正在导出 {i}/{total}（第 {p}/{n} 页）…"` progress, recording per-document
    /// `mark_exported_version` snapshots, aggregating partial errors, and providing an
    /// `"打开文件夹"` toast action for the last succeeded export (`#7` AC4, `#8` AC6).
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
                let doc_num = idx + 1;
                let progress_text = format_export_progress(doc_num, total);
                let (snapshot, prog_tx) = weak
                    .update_in(cx, |shell, window, cx| {
                        shell.export_progress = Some(progress_text);
                        cx.notify();
                        let snap = shell.snapshot_doc_for_export(&doc_id);
                        let tx = if snap.as_ref().is_some_and(ExportDocSnapshot::is_pdf) {
                            let (tx, rx) = mpsc::channel::<(usize, usize)>();
                            shell.spawn_pdf_progress_forwarder(rx, doc_num, total, window, cx);
                            Some(tx)
                        } else {
                            None
                        };
                        (snap, tx)
                    })
                    .unwrap_or((None, None));

                let Some(snapshot) = snapshot else {
                    continue;
                };

                let display_name = snapshot.display_name.clone();
                let pre_export_version = snapshot.pre_export_version;
                let suffix_clone = export_suffix.clone();
                let doc_result = cx
                    .background_executor()
                    .spawn(async move {
                        snapshot.execute_non_overwriting(&suffix_clone, move |cur, page_total| {
                            if let Some(ref tx) = prog_tx {
                                let _ = tx.send((cur, page_total));
                            }
                        })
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

    /// Entry point for `PageUp` / `PageDown` multi-page PDF navigation (`#8` AC3).
    fn navigate_active_page(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(doc_id) = self.active_doc_id_owned() else {
            return;
        };
        let target = match self.doc_sessions.get(&doc_id) {
            Some(DocLoadState::ReadyPdf(pdf)) => {
                let max_idx = pdf.page_count().saturating_sub(1) as isize;
                (pdf.current_page as isize + delta as isize).clamp(0, max_idx) as usize
            }
            _ => return,
        };
        self.go_to_active_pdf_page(target, window, cx);
    }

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
                match self.doc_sessions.get_mut(&doc_id) {
                    Some(DocLoadState::ReadyImage(session)) => {
                        let radius = session.sizes.brush_radius as f32;
                        let block_size = session.sizes.block_size;
                        #[cfg(feature = "brush-bench")]
                        let start = brush_bench::now_ns();
                        let dirty = session
                            .surface
                            .apply_brush_segment(pt, pt, radius, block_size, None);
                        #[cfg(feature = "brush-bench")]
                        brush_bench::composed(start, dirty);
                        if dirty.is_some() {
                            session.rebuild_render_image(rotation);
                        }
                        self.active_brush_stroke = Some(ActiveBrushStroke {
                            doc_id,
                            page_index: 0,
                            points: vec![pt],
                            radius,
                            block_size,
                        });
                        cx.notify();
                    }
                    Some(DocLoadState::ReadyPdf(pdf)) => {
                        let radius = pdf.sizes.brush_radius as f32;
                        let block_size = pdf.sizes.block_size;
                        let page_index = pdf.current_page;
                        pdf.apply_canonical_brush_segment_to_active_surface(
                            pt, pt, radius, block_size,
                        );
                        self.active_brush_stroke = Some(ActiveBrushStroke {
                            doc_id,
                            page_index,
                            points: vec![pt],
                            radius,
                            block_size,
                        });
                        cx.notify();
                    }
                    _ => {}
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

        if let Some(stroke) = self.active_brush_stroke.as_mut() {
            let pt = self.viewport.viewport_to_source(pos_vp.0, pos_vp.1);
            let prev = stroke.points.last().copied().unwrap_or(pt);
            stroke.points.push(pt);
            let doc_id = stroke.doc_id.clone();
            let stroke_page = stroke.page_index;
            let radius = stroke.radius;
            let block_size = stroke.block_size;

            let rotation = self
                .workspace
                .document(&doc_id)
                .map(|d| d.rotation_quarter_turns)
                .unwrap_or(0);
            match self.doc_sessions.get_mut(&doc_id) {
                Some(DocLoadState::ReadyImage(session)) => {
                    #[cfg(feature = "brush-bench")]
                    let start = brush_bench::now_ns();
                    let dirty = session
                        .surface
                        .apply_brush_segment(prev, pt, radius, block_size, None);
                    #[cfg(feature = "brush-bench")]
                    brush_bench::composed(start, dirty);
                    if dirty.is_some() {
                        session.rebuild_render_image(rotation);
                    }
                }
                Some(DocLoadState::ReadyPdf(pdf)) if pdf.current_page == stroke_page => {
                    pdf.apply_canonical_brush_segment_to_active_surface(
                        prev, pt, radius, block_size,
                    );
                }
                _ => {}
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
        window: &mut Window,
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
                match self.doc_sessions.get_mut(&doc_id) {
                    Some(DocLoadState::ReadyImage(session)) => {
                        if session.surface.apply_op(&op, None).is_some() {
                            session.redaction.push_op(op);
                            session.rebuild_render_image(rotation);
                            if let Some(doc) = self.workspace.document_mut(&doc_id) {
                                doc.record_edit();
                            }
                            self.push_folder_tree_state(cx);
                        }
                    }
                    Some(DocLoadState::ReadyPdf(pdf)) => {
                        pdf.apply_canonical_op_to_active_surface(&op);
                        pdf.current_redaction_mut().push_op(op);
                        if let Some(doc) = self.workspace.document_mut(&doc_id) {
                            doc.record_edit();
                        }
                        self.sync_page_nav(window, cx);
                        self.push_folder_tree_state(cx);
                    }
                    _ => {}
                }
            }
            cx.notify();
            return;
        }

        self.finish_active_brush(window, cx);
    }

    // Brush segments are painted on pointer-down/move. If Settings takes over before
    // pointer-up, the visible edit must still participate in undo, export and close.
    fn finish_active_brush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(stroke) = self.active_brush_stroke.take()
            && !stroke.points.is_empty()
        {
            let doc_id = stroke.doc_id.clone();
            let op = stroke.to_mosaic_op();
            // Brush segments were already composited incrementally during pointer move —
            // commit the recorded Stroke op WITHOUT replaying the full page (`#5` AC3).
            match self.doc_sessions.get_mut(&doc_id) {
                Some(DocLoadState::ReadyImage(session)) => {
                    session.redaction.push_op(op);
                    if let Some(doc) = self.workspace.document_mut(&doc_id) {
                        doc.record_edit();
                    }
                    self.push_folder_tree_state(cx);
                }
                Some(DocLoadState::ReadyPdf(pdf)) => {
                    if let Some(redaction) = pdf.page_redactions.get_mut(stroke.page_index) {
                        redaction.push_op(op);
                    }
                    if let Some(doc) = self.workspace.document_mut(&doc_id) {
                        doc.record_edit();
                    }
                    self.sync_page_nav(window, cx);
                    self.push_folder_tree_state(cx);
                }
                _ => {}
            }
            cx.notify();
        }
    }

    fn push_all_surface_states(&self, cx: &gpui_kit::App) {
        self.push_folder_tree_state(cx);
        self.push_confirm_dialog_state(cx);
    }

    fn push_settings_surface_state(&self, cx: &gpui_kit::App) {
        self.send_settings_snapshot(false, cx);
    }

    fn send_settings_snapshot(&self, suffix_save_completed: bool, cx: &gpui_kit::App) {
        if !self.overlay_guard.stack().contains_settings() {
            return;
        }
        let override_note = self
            .resolved
            .override_reason
            .as_ref()
            .map(|r| r.display_zh());
        let mut snapshot = SettingsSurfaceState::from_settings(
            &self.settings,
            self.material.os.windows_build,
            override_note,
        );
        snapshot.effective_material = Some(match self.resolved.backdrop {
            EffectiveBackdrop::Mica => BackdropPreference::Mica,
            EffectiveBackdrop::MicaAlt => BackdropPreference::MicaAlt,
            EffectiveBackdrop::Acrylic => BackdropPreference::Acrylic,
            EffectiveBackdrop::Opaque => BackdropPreference::Solid,
        });
        snapshot.font_diagnostics = self.fonts.diagnostics().to_owned();
        snapshot.session_id = self.settings_session_id;
        snapshot.write_failed = self.write_failed;
        snapshot.suffix_write_failed = self.suffix_write_failed;
        snapshot.suffix_save_completed = suffix_save_completed;
        snapshot.export_busy = self.export_in_progress;
        if let Ok(payload) = serde_json::to_value(snapshot) {
            let _ = self
                .settings_view
                .read(cx)
                .host()
                .send(SETTINGS_STATE_EVENT, payload);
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
        let scan_task = spawn_import_scan(paths, ImportScanFilter::ImagesAndPdf, cx);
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
        // Messages can be queued by the NSH engine before a different page takes focus.
        let top = self.overlay_guard.stack().top();
        let allowed = match &event {
            NshShellEvent::EmptyState(_) | NshShellEvent::FolderTree(_) => top.is_none(),
            NshShellEvent::ConfirmDialog(_) => matches!(top, Some(OverlayLayer::ConfirmDialog(_))),
            NshShellEvent::Settings(message) => {
                top == Some(&OverlayLayer::Settings)
                    && message.session_id == self.settings_session_id
            }
        };
        if !allowed {
            return;
        }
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
                            self.remove_doc_session(&doc_id);
                            self.ensure_active_document_loaded(window, cx);
                            self.push_folder_tree_state(cx);
                            cx.notify();
                        }
                        RemovalOutcome::NotFound => {}
                        RemovalOutcome::NeedsConfirm { doc_id, file_name } => {
                            self.reset_transient_interaction(cx);
                            self.overlay_guard
                                .open_confirm(ConfirmDialogKind::RemoveDocument {
                                    doc_id,
                                    file_name,
                                });
                            self.push_confirm_dialog_state(cx);
                            self.confirm_dialog_view.focus_handle(cx).focus(window, cx);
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
                            self.clear_all_doc_sessions();
                            self.viewport.set_document(0, 0, 0);
                            self.push_folder_tree_state(cx);
                            cx.notify();
                        }
                        ResetOutcome::NeedsConfirm {
                            total_count,
                            unexported_count,
                        } => {
                            self.reset_transient_interaction(cx);
                            self.overlay_guard
                                .open_confirm(ConfirmDialogKind::ResetWorkspace {
                                    total_count,
                                    unexported_count,
                                });
                            self.push_confirm_dialog_state(cx);
                            self.confirm_dialog_view.focus_handle(cx).focus(window, cx);
                            cx.notify();
                        }
                    }
                }
            },
            NshShellEvent::Settings(message) => match message.action {
                SettingsSurfaceAction::SaveExportSuffix { export_suffix } => {
                    self.suffix_write_failed = self
                        .settings_store
                        .save_suffix(&mut self.settings, &export_suffix)
                        .inspect_err(|err| log::warn!("无法保存导出后缀：{:?}", err.kind()))
                        .is_err();
                    if !self.suffix_write_failed {
                        self.write_failed = false;
                    }
                    self.send_settings_snapshot(true, cx);
                }
                SettingsSurfaceAction::SetTheme { theme } => {
                    self.settings.theme = theme;
                    self.apply_live_settings(window, cx);
                }
                SettingsSurfaceAction::SetBackdrop { backdrop } => {
                    self.settings.backdrop = backdrop;
                    self.material.runtime_backdrop_error = None;
                    self.apply_live_settings(window, cx);
                }
                SettingsSurfaceAction::SetReduceTransparency { enabled } => {
                    self.settings.reduce_transparency = enabled;
                    self.apply_live_settings(window, cx);
                }
                SettingsSurfaceAction::StepFontSize { delta } => {
                    let size = self.settings.ui_font_size.saturating_add_signed(delta);
                    if matches!(delta, -1 | 1)
                        && (MIN_UI_FONT_SIZE..=MAX_UI_FONT_SIZE).contains(&size)
                    {
                        self.settings.ui_font_size = size;
                        self.apply_live_settings(window, cx);
                    } else {
                        self.push_settings_surface_state(cx);
                    }
                }
                SettingsSurfaceAction::RequestFontFamilies => {
                    self.request_font_families(window, cx);
                }
                SettingsSurfaceAction::SetFontFamily { family } => {
                    if let Some(name) = &family
                        && !self
                            .fonts
                            .cached_families()
                            .is_some_and(|names| names.contains(name))
                    {
                        return;
                    }
                    self.set_font_family(family, window, cx);
                }
                SettingsSurfaceAction::ResetTypography => {
                    self.settings.ui_font_size = DEFAULT_UI_FONT_SIZE;
                    self.set_font_family(None, window, cx);
                }
                SettingsSurfaceAction::Retry => self.persist_settings(cx),
                SettingsSurfaceAction::OpenRepository => cx.open_url(MOSAIC_REPOSITORY_URL),
                SettingsSurfaceAction::Exit { intent } => {
                    self.suffix_write_failed = false;
                    match intent {
                        SettingsExit::Workbench => self
                            .overlay_guard
                            .close_settings_and_restore_focus(window, cx),
                        SettingsExit::Window => {
                            self.push_settings_surface_state(cx);
                            if self.can_close_workspace(window, cx) {
                                window.remove_window();
                            }
                        }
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
                            self.remove_doc_session(&doc_id);
                            self.ensure_active_document_loaded(window, cx);
                        }
                        ConfirmDialogKind::ResetWorkspace { .. } => {
                            self.workspace.confirm_reset_workspace();
                            self.clear_all_doc_sessions();
                            self.viewport.set_document(0, 0, 0);
                        }
                        ConfirmDialogKind::CloseWindow { .. } => {
                            if !self.export_in_progress {
                                self.allow_confirmed_close = true;
                                window.remove_window();
                                return;
                            }
                        }
                    }
                }
                self.focus_after_confirmation(window, cx);
                self.push_confirm_dialog_state(cx);
                self.push_folder_tree_state(cx);
                cx.notify();
            }
        }
    }

    fn request_font_families(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(families) = self.fonts.cached_families() {
            self.send_font_families(families, cx);
            return;
        }
        // A new Settings session can open before the first scan finishes.
        // Share that scan, but only answer the latest session that requested it.
        if self
            .waiting_font_session
            .replace(self.settings_session_id)
            .is_some()
        {
            return;
        }
        let text = cx.text_system().clone();
        let task = cx
            .background_executor()
            .spawn(async move { UiFonts::installed(&text) });
        cx.spawn_in(window, async move |weak, cx| {
            let families = task.await;
            let _ = weak.update_in(cx, |shell, _, cx| {
                if shell.waiting_font_session.take() == Some(shell.settings_session_id)
                    && shell.overlay_guard.stack().contains_settings()
                {
                    shell.send_font_families(&families, cx);
                }
                shell.fonts.set_families(families);
            });
        })
        .detach();
    }

    fn send_font_families(&self, families: &[String], cx: &gpui_kit::App) {
        let reply = SettingsFonts {
            session_id: self.settings_session_id,
            families: families.into(),
        };
        let payload = serde_json::to_value(reply).expect("serializable font families");
        let _ = self
            .settings_view
            .read(cx)
            .host()
            .send(SETTINGS_FONTS_EVENT, payload);
    }

    fn set_font_family(
        &mut self,
        family: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.fonts.select(family.as_deref(), cx.text_system());
        self.settings.ui_font_family = family;
        self.apply_live_settings(window, cx);
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.overlay_guard.handle_key_down(event) {
            OverlayKeyHandling::Dismissed(_) => {
                self.push_confirm_dialog_state(cx);
                self.focus_after_confirmation(window, cx);
                cx.stop_propagation();
                cx.notify();
                return;
            }
            OverlayKeyHandling::Suppressed => {
                if !event.is_held
                    && event.keystroke.key == "escape"
                    && event.keystroke.modifiers == Default::default()
                    && self.overlay_guard.stack().top() == Some(&OverlayLayer::Settings)
                    && self.request_settings_exit(SettingsExit::Workbench, window, cx)
                {
                    cx.stop_propagation();
                }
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
                self.undo_active_page(window, cx);
            }
            WorkspaceShortcut::Redo => {
                self.redo_active_page(window, cx);
            }
            WorkspaceShortcut::ZoomIn => {
                self.viewport.zoom_in_step();
                self.maybe_render_active_pdf_page(window, cx);
                cx.notify();
            }
            WorkspaceShortcut::ZoomOut => {
                self.viewport.zoom_out_step();
                self.maybe_render_active_pdf_page(window, cx);
                cx.notify();
            }
            WorkspaceShortcut::ZoomFit => {
                let (w, h) = (self.viewport.viewport_width, self.viewport.viewport_height);
                self.viewport.fit_to_viewport(w, h);
                self.maybe_render_active_pdf_page(window, cx);
                cx.notify();
            }
            WorkspaceShortcut::SelectTool(tool) => self.set_active_tool(tool, cx),
            WorkspaceShortcut::DecreaseBrushRadius => self.step_active_brush_radius(false, cx),
            WorkspaceShortcut::IncreaseBrushRadius => self.step_active_brush_radius(true, cx),
            WorkspaceShortcut::PreviousPage => self.navigate_active_page(-1, window, cx),
            WorkspaceShortcut::NextPage => self.navigate_active_page(1, window, cx),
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
        self.refresh_visual_state(window, cx);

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

    fn refresh_visual_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync_visual_state(window, cx);
        self.push_settings_surface_state(cx);
    }

    fn sync_visual_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut resolved = resolve_material(&self.material);
        let hwnd = window_hwnd(window);

        if let Some(hwnd) = hwnd
            && let Err(hr) = sync_dwm_dark_mode(hwnd, resolved.appearance.is_dark())
        {
            log::warn!("DWMWA_USE_IMMERSIVE_DARK_MODE failed (HRESULT=0x{hr:08x})");
            if resolved.root_transparent {
                self.material.runtime_backdrop_error = Some(format!(
                    "DwmSetWindowAttribute(dark_mode) HRESULT=0x{hr:08x}"
                ));
                resolved = resolve_material(&self.material);
            }
        }

        let attempted = resolved.backdrop;
        window.set_background_appearance(to_gpui_background_appearance(attempted));

        if resolved.root_transparent
            && let Some(hwnd) = hwnd
            && let Err(err) = verify_dwm_backdrop(hwnd, resolved.backdrop)
        {
            log::warn!("Windows backdrop verification failed, falling back to Opaque: {err}");
            self.material.runtime_backdrop_error = Some(err);
            resolved = resolve_material(&self.material);
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
        }

        // GPUI may have changed the corners even if applying Acrylic failed.
        if resolved.backdrop != EffectiveBackdrop::Acrylic
            && (attempted == EffectiveBackdrop::Acrylic
                || self.last_backdrop == Some(EffectiveBackdrop::Acrylic))
            && let Some(hwnd) = hwnd
            && let Err(hr) = restore_dwm_default_corners(hwnd)
        {
            log::warn!("DWMWA_WINDOW_CORNER_PREFERENCE restore failed (HRESULT=0x{hr:08x})");
        }

        self.last_backdrop = Some(resolved.backdrop);
        self.resolved = resolved;

        cx.set_reduce_motion(self.material.os.reduce_motion);
        self.sync_typography(query_text_scale(), window, cx);
    }

    /// The native window converts logical coordinates to device pixels. Only
    /// combine text preferences here; never feed DPI or document zoom into rem.
    fn sync_typography(&self, os_scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        let resolved = &self.resolved;
        let effective_body = f32::from(self.settings.ui_font_size) * os_scale;
        let fonts = &self.fonts;
        cx.set_global(ActiveMaterialGlobal {
            resolved: resolved.clone(),
            fallbacks: gpui_kit::FontFallbacks::from_fonts(fonts.fallbacks().to_vec()),
        });
        apply_to_gpui_theme(resolved, fonts.ui(), fonts.mono(), effective_body, cx);

        let nsh_theme = to_nsh_theme(resolved.tokens, fonts.ui(), fonts.fallbacks(), fonts.mono());
        let nsh_appearance = to_nsh_appearance(resolved.appearance);
        for surface in [
            &self.empty_state_view,
            &self.folder_tree_view,
            &self.settings_view,
            &self.confirm_dialog_view,
        ] {
            let theme_clone = nsh_theme.clone();
            surface.update(cx, |view, cx| {
                view.set_theme(Some(theme_clone), cx);
                view.set_appearance(nsh_appearance, cx);
                // Replaces, rather than compounds, NSH's system text scale.
                view.set_font_scale(Some(effective_body / BODY_PX), cx);
            });
        }

        self.sync_page_nav(window, cx);
        cx.notify();
        window.refresh();
    }
}

impl Render for MosaicShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.dragging_external_files
            && (!cx.has_active_drag() || self.overlay_guard.is_overlay_active())
        {
            self.dragging_external_files = false;
            self.push_empty_state_drag(false, cx);
        }
        let tokens = self.resolved.tokens;
        let shell_weak = cx.weak_entity();
        let has_open_documents = !self.workspace.is_empty();
        let active_doc = self.workspace.active_document();
        let overlay_active = self.overlay_guard.is_overlay_active();
        let active_doc_title = active_doc
            .filter(|_| !overlay_active)
            .map(|doc| (doc.display_name.as_str(), doc.is_unexported()));

        let title_bar = render_title_bar(
            TitleBarProps {
                shell: shell_weak.clone(),
                resolved: &self.resolved,
                overlay_active,
                settings_trigger_focus: self.overlay_guard.settings_trigger_focus().clone(),
                has_open_documents: has_open_documents && !overlay_active,
                sidebar_collapsed: self.sidebar.is_collapsed(),
                active_doc_title,
            },
            window,
            cx,
        );

        let host = div()
            .id("mosaic-host-shell")
            .track_focus(&self.root_focus)
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .text_color(to_gpui_hsla(tokens.ink))
            .capture_key_down(cx.listener(Self::handle_key_down))
            .capture_key_up(cx.listener(Self::handle_key_up))
            .child(title_bar);

        // Mount only the active surface below the native caption strip. Hidden controls,
        // including the splitter and status bar, never enter hit-testing or the Tab order.
        if let Some(layer) = self.overlay_guard.stack().top() {
            let stage = div()
                .w_full()
                .flex_1()
                .min_h_0()
                .bg(to_gpui_hsla(tokens.canvas_bg));
            let scale = f32::from(window.rem_size()) / BODY_PX;
            return host.child(match layer {
                OverlayLayer::Settings => stage
                    .id("mosaic-overlay-settings")
                    .child(self.settings_view.clone()),
                OverlayLayer::ConfirmDialog(_) => stage
                    .id("mosaic-overlay-confirm")
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .id("mosaic-confirm-frame")
                            .w(px(460.0 * scale))
                            .h(px(300.0 * scale))
                            .max_w(window.viewport_size().width - px(32.0))
                            .max_h(
                                window.viewport_size().height
                                    - px(mosaic_core::theme::TITLEBAR_HEIGHT + 32.0),
                            )
                            .rounded(px(RADIUS_CARD))
                            .shadow_none()
                            .border_1()
                            .border_color(to_gpui_hsla(tokens.flyout_border))
                            .bg(to_gpui_hsla(tokens.flyout_bg))
                            .child(self.confirm_dialog_view.clone())
                            .test_support(),
                    ),
            });
        }

        let window_width = f32::from(window.viewport_size().width);
        let sidebar = self.sidebar.for_window(window_width);
        let editor_pane_width = sidebar.editor_width(window_width);
        let overlays_snapshot = self.overlay_guard.stack().clone();

        let (
            active_sizes,
            at_default_sizes,
            can_undo,
            can_redo,
            active_render_image,
            load_status,
            is_active_pdf_ready,
        ) = match self
            .workspace
            .active_document_id()
            .and_then(|id| self.doc_sessions.get(id))
        {
            Some(DocLoadState::ReadyImage(session)) => (
                session.sizes,
                session.is_at_default_sizes(),
                !session.redaction.ops.is_empty(),
                !session.redaction.redo_stack.is_empty(),
                session.render_image.clone(),
                None,
                false,
            ),
            Some(DocLoadState::ReadyPdf(pdf)) => {
                let redaction = pdf.current_redaction();
                let img = pdf.active_render_image();
                let status = if img.is_some() {
                    None
                } else if let Some(ref err) = pdf.page_render_error {
                    Some(err.clone())
                } else {
                    Some(format!(
                        "正在渲染第 {}/{} 页…",
                        pdf.current_page + 1,
                        pdf.page_count()
                    ))
                };
                (
                    pdf.sizes,
                    pdf.is_at_default_sizes(),
                    redaction.can_undo(),
                    redaction.can_redo(),
                    img,
                    status,
                    true,
                )
            }
            Some(DocLoadState::Loading) => {
                let loading_msg = if active_doc.is_some_and(|d| d.kind == DocumentKind::Pdf) {
                    "正在打开 PDF 文档…"
                } else {
                    "正在解码图片…"
                };
                (
                    MosaicSizes::clamped(16, 32),
                    true,
                    false,
                    false,
                    None,
                    Some(loading_msg.to_owned()),
                    false,
                )
            }
            Some(DocLoadState::Error(msg)) => (
                MosaicSizes::clamped(16, 32),
                true,
                false,
                false,
                None,
                Some(msg.clone()),
                false,
            ),
            None => (
                MosaicSizes::clamped(16, 32),
                true,
                false,
                false,
                None,
                None,
                false,
            ),
        };

        let display_dims = if active_render_image.is_some() || is_active_pdf_ready {
            Some(self.viewport.display_dimensions())
        } else {
            None
        };

        let main_stage = if !has_open_documents {
            // Empty State has no editing commands.
            div()
                .id("mosaic-nsh-empty-host")
                .flex_1()
                .min_h_0()
                .w_full()
                .child(self.empty_state_view.clone())
                .into_any_element()
        } else {
            let sidebar_panel = render_sidebar_container(
                &sidebar,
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
                    on_undo: Some(Rc::new(move |window, cx| {
                        let _ = sw_undo.update(cx, |s, cx| {
                            s.undo_active_page(window, cx);
                        });
                    })),
                    on_redo: Some(Rc::new(move |window, cx| {
                        let _ = sw_redo.update(cx, |s, cx| {
                            s.redo_active_page(window, cx);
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
                window,
                cx,
            );

            let editor_body = if let Some(msg) = load_status {
                div()
                    .id("mosaic-doc-load-status")
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(div().flex_1().min_h_0())
                    .gap(px(SPACE_SM))
                    .p_6()
                    .bg(to_gpui_hsla(tokens.canvas_bg))
                    .child(
                        div()
                            .text_size(rems(TITLE_REM))
                            .line_height(relative(TITLE_LINE_HEIGHT))
                            .flex_shrink_0()
                            .max_w_full()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(to_gpui_hsla(tokens.ink))
                            .child(
                                active_doc
                                    .map_or("文档", |doc| doc.display_name.as_str())
                                    .to_owned(),
                            ),
                    )
                    .child(
                        div()
                            .text_size(rems(1.0))
                            .flex_shrink_0()
                            .max_w_full()
                            .text_color(to_gpui_hsla(tokens.muted))
                            .child(msg),
                    )
                    .child(div().flex_1().min_h_0())
                    .into_any_element()
            } else {
                // A family or size change can wrap the status row on return from Settings.
                // Only an actual window resize should refit the document in that case.
                let size = window.viewport_size();
                let rem = window.rem_size();
                let family = &gpui_kit::component::Theme::global(cx).font_family;
                let text_reflow = self
                    .last_editor_layout
                    .replace((size, rem, family.clone()))
                    .is_some_and(|(old_size, old_rem, old_family)| {
                        old_size == size && (old_rem != rem || old_family != *family)
                    });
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
                        on_resize: Some(Rc::new(move |w, h, window, cx| {
                            let _ = sw_resize.update(cx, |s, cx| {
                                if text_reflow {
                                    s.viewport.update_extents(w, h);
                                } else {
                                    s.viewport.on_viewport_resize(w, h);
                                    s.maybe_render_active_pdf_page(window, cx);
                                }
                                cx.notify();
                            });
                        })),
                        on_wheel_zoom: Some(Rc::new(move |factor, vx, vy, window, cx| {
                            let _ = sw_wheel.update(cx, |s, cx| {
                                let target = s.viewport.zoom * factor;
                                s.viewport.zoom_at_cursor(target, vx, vy);
                                s.maybe_render_active_pdf_page(window, cx);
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
                            #[cfg(feature = "brush-bench")]
                            brush_bench::delivered();
                            let _ = sw_down.update(cx, |s, cx| {
                                s.handle_viewport_pointer_down(btn, pos, cx);
                            });
                        })),
                        on_pointer_move: Some(Rc::new(move |pos, _, _, _, cx| {
                            #[cfg(feature = "brush-bench")]
                            brush_bench::delivered();
                            let _ = sw_move.update(cx, |s, cx| {
                                s.handle_viewport_pointer_move(pos, cx);
                            });
                        })),
                        on_pointer_up: Some(Rc::new(move |btn, pos, window, cx| {
                            #[cfg(feature = "brush-bench")]
                            brush_bench::delivered();
                            let _ = sw_up.update(cx, |s, cx| {
                                s.handle_viewport_pointer_up(btn, pos, window, cx);
                            });
                        })),
                    },
                )
            };

            let displayed_width = sidebar.expanded_width();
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
                                cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                                    this.resizing_sidebar = true;
                                    this.resize_origin_x = f32::from(event.position.x);
                                    this.resize_origin_width = displayed_width;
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
                display_dimensions: display_dims,
                zoom: self.viewport.zoom,
                is_fitted: self.viewport.is_fitted,
                has_active_doc: active_render_image.is_some() || is_active_pdf_ready,
                pdf_page_nav: is_active_pdf_ready.then(|| self.page_nav.clone().into_any_element()),
                export_progress: self.export_progress.as_deref(),
            },
            &tokens,
            StatusBarCallbacks {
                on_zoom_out: Some(Rc::new(move |window, cx| {
                    let _ = sw_zout.update(cx, |s, cx| {
                        s.viewport.zoom_out_step();
                        s.maybe_render_active_pdf_page(window, cx);
                        cx.notify();
                    });
                })),
                on_zoom_in: Some(Rc::new(move |window, cx| {
                    let _ = sw_zin.update(cx, |s, cx| {
                        s.viewport.zoom_in_step();
                        s.maybe_render_active_pdf_page(window, cx);
                        cx.notify();
                    });
                })),
                on_fit: Some(Rc::new(move |window, cx| {
                    let _ = sw_zfit.update(cx, |s, cx| {
                        let (w, h) = (s.viewport.viewport_width, s.viewport.viewport_height);
                        s.viewport.fit_to_viewport(w, h);
                        s.maybe_render_active_pdf_page(window, cx);
                        cx.notify();
                    });
                })),
            },
            window,
        );

        host.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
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
        .on_drag_move::<ExternalPaths>(cx.listener(|this, _event, _window, cx| {
            this.set_dragging_external_files(true, cx);
        }))
        .on_file_drop_exit(cx.listener(|this, _event, _window, cx| {
            this.set_dragging_external_files(false, cx);
        }))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
            this.set_dragging_external_files(false, cx);
            if let Some(accepted) = accept_drop_paths(paths, this.overlay_guard.stack()) {
                this.import_paths_async(accepted, window, cx);
            }
        }))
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
                .when_some(
                    self.dragging_external_files
                        .then(|| render_drop_overlay_banner(&tokens, has_open_documents))
                        .flatten(),
                    |this, banner| this.child(banner),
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
                                            shell.toast = Some(ShellToast::export_error(format!(
                                                "无法打开文件夹：{err}"
                                            )));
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

#[cfg(feature = "brush-bench")]
pub(crate) mod brush_bench;

#[cfg(test)]
mod glyphs;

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

    use super::{
        ImageEditSession,
        glyphs::{AtlasProbe, Glyphs, label},
    };

    mod suffix_checks;

    // Embedded NSH commits from a separate engine thread. Synchronize on the
    // actual accessible surface, not an arbitrary number of GPUI frames.
    #[track_caller]
    fn wait_for_surface(vcx: &mut gpui_kit::VisualTestContext, expected: &[&str], absent: &[&str]) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        loop {
            vcx.run_until_parked();
            let tree = vcx.update(|window, cx| {
                window.render_frame(cx);
                window
                    .debug_a11y_tree_json()
                    .expect("active accessibility tree")
            });
            if expected.iter().all(|text| tree.contains(text))
                && absent.iter().all(|text| !tree.contains(text))
            {
                return;
            }
            if std::time::Instant::now() >= deadline {
                let missing: Vec<_> = expected
                    .iter()
                    .filter(|text| !tree.contains(**text))
                    .collect();
                let unexpected: Vec<_> =
                    absent.iter().filter(|text| tree.contains(**text)).collect();
                panic!("missing {missing:?}, unexpected {unexpected:?}");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    fn workbench_window(
        cx: &mut TestAppContext,
        path: std::path::PathBuf,
        width: f32,
        height: f32,
    ) -> (
        gpui_kit::Entity<super::MosaicShell>,
        gpui_kit::VisualTestContext,
    ) {
        let mut entity = None;
        let handle = cx.open_window(size(px(width), px(height)), |window, cx| {
            let shell = cx.new(|cx| {
                let fonts = super::UiFonts::new(
                    "Segoe UI".into(),
                    vec!["Microsoft YaHei UI".into()],
                    "Consolas".into(),
                );
                let build = super::query_os_capabilities(false).windows_build;
                let settings = mosaic_core::settings::load_settings_from(&path, build);
                let mut shell = super::MosaicShell::new(fonts, settings, window, cx);
                shell.settings_store = super::SettingsStore::at(path);
                shell
            });
            entity = Some(shell.clone());
            Root::new(shell, window, cx)
        });
        let mut vcx = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
        vcx.simulate_accessibility_activation();
        wait_for_surface(&mut vcx, &["拖入图片、PDF 或文件夹"], &[]);
        (entity.unwrap(), vcx)
    }

    fn keys(vcx: &mut gpui_kit::VisualTestContext, keys: &[&str]) {
        vcx.update(|window, cx| {
            for key in keys {
                window.press(key, cx);
            }
        });
    }

    fn check_typography_restart(cx: &mut TestAppContext, glyphs: &super::glyphs::Glyphs) {
        use mosaic_core::settings::load_settings_from;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        std::fs::write(&path, r#"{"ui_font_size":20,"ui_font_family":"Arial"}"#).unwrap();
        let scale = super::query_text_scale();
        let open = |vcx: &mut gpui_kit::VisualTestContext, size: u8| {
            keys(vcx, &["ctrl-,"]);
            wait_for_surface(vcx, &["跟随系统"], &[]);
            keys(vcx, &["down"]);
            wait_for_surface(
                vcx,
                &["减小字号", "增大字号", "恢复默认", &format!("{size} px")],
                &["跟随系统"],
            );
        };
        let (shell, mut vcx) = workbench_window(cx, path.clone(), 900., 600.);
        vcx.update(|window, _| assert_eq!(window.rem_size(), px(20. * scale)));
        glyphs.surface(
            &mut vcx,
            &[label("打开文件夹", 20. * scale).family("Arial")],
        );
        // Re-enter at the lower boundary. Tab must skip Decrease.
        for (start, steps) in [
            (20, [19, 18, 17, 16, 15, 14]),
            (14, [15, 16, 17, 18, 19, 20]),
        ] {
            open(&mut vcx, start);
            keys(&mut vcx, &["tab"]);
            for size in steps {
                keys(&mut vcx, &["enter"]);
                wait_for_surface(&mut vcx, &[&format!("{size} px")], &["重试"]);
                assert_eq!(load_settings_from(&path, None).ui_font_size, size);
                vcx.update(|window, _| {
                    assert_eq!(window.rem_size(), px(f32::from(size) * scale));
                });
            }
            keys(&mut vcx, &["escape"]);
            wait_for_surface(&mut vcx, &["打开文件夹"], &["返回工作台"]);
            glyphs.surface(
                &mut vcx,
                &[label("打开文件夹", f32::from(steps[5]) * scale).family("Arial")],
            );
        }
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| s.refresh_os_and_sync(window, cx, false));
            window.render_frame(cx);
            assert_eq!(window.rem_size(), px(20. * scale));
        });
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| s.sync_typography(1.5, window, cx));
            window.render_frame(cx);
            assert_eq!(window.rem_size(), px(30.));
        });
        open(&mut vcx, 20);
        wait_for_surface(
            &mut vcx,
            &["PDF 第 3 页，共 12 页", "报告_Q2_2026.pdf"],
            &[],
        );
        glyphs.surface(
            &mut vcx,
            &[
                label("字体与大小", 48.),
                label("PDF 第 3 页，共 12 页", 30.).family("Arial"),
                label("报告_Q2_2026.pdf", 28.).family("Arial"),
            ],
        );
        // At the upper boundary the second Tab must skip Increase and reach the picker.
        keys(&mut vcx, &["tab", "tab", "space"]);
        wait_for_surface(&mut vcx, &["搜索本机字体", "Arial", "Consolas"], &[]);
        keys(&mut vcx, &["escape"]);
        wait_for_surface(&mut vcx, &["界面字体", "20 px"], &["搜索本机字体"]);
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                for (session_id, family) in [
                    (s.settings_session_id, "不在目录的字体"),
                    (s.settings_session_id - 1, "Consolas"),
                ] {
                    let message = super::SettingsMessage {
                        session_id,
                        action: super::SettingsSurfaceAction::SetFontFamily {
                            family: Some(family.into()),
                        },
                    };
                    s.handle_nsh_event(super::NshShellEvent::Settings(message), window, cx);
                }
            });
        });
        assert_eq!(
            load_settings_from(&path, None).ui_font_family.as_deref(),
            Some("Arial")
        );
        keys(&mut vcx, &["tab", "space"]);
        wait_for_surface(&mut vcx, &["15 px"], &["重试"]);
        vcx.update(|window, _| assert_eq!(window.rem_size(), px(15. * scale)));
        let (_, mut restarted) = workbench_window(cx, path.clone(), 900., 600.);
        restarted.update(|window, _| assert_eq!(window.rem_size(), px(15. * scale)));
        glyphs.surface(
            &mut restarted,
            &[label("打开文件夹", 15. * scale).family("Segoe UI")],
        );
        open(&mut restarted, 15);
        wait_for_surface(&mut restarted, &["系统默认"], &["Arial"]);

        std::fs::write(
            &path,
            r#"{"ui_font_size":17,"ui_font_family":"Removed 宋体"}"#,
        )
        .unwrap();
        let (_, mut missing) = workbench_window(cx, path.clone(), 900., 600.);
        glyphs.surface(
            &mut missing,
            &[label("打开文件夹", 17. * scale).family("Segoe UI")],
        );
        open(&mut missing, 17);
        keys(&mut missing, &["down", "down"]);
        wait_for_surface(
            &mut missing,
            &["首选：Removed 宋体", "回退", "实际：Segoe UI"],
            &[],
        );
        keys(&mut missing, &["up", "up"]);
        wait_for_surface(&mut missing, &["17 px", "Removed 宋体"], &["系统信息"]);
        keys(&mut missing, &["tab", "tab", "tab", "enter"]);
        wait_for_surface(&mut missing, &["搜索本机字体", "系统默认"], &[]);
        keys(&mut missing, &["down", "enter"]);
        wait_for_surface(
            &mut missing,
            &["17 px", "系统默认"],
            &["搜索本机字体", "Removed 宋体"],
        );
        let saved = load_settings_from(&path, None);
        assert_eq!(saved.ui_font_family, None);
        assert_eq!(saved.ui_font_size, 17);
    }

    fn check_settings_launcher(
        shell: &gpui_kit::Entity<super::MosaicShell>,
        vcx: &mut gpui_kit::VisualTestContext,
    ) {
        for key in ["click", "enter", "space", "ctrl-,"] {
            vcx.update(|window, cx| {
                if key == "click" {
                    window.click("titlebar-settings-trigger", cx);
                } else {
                    window.press(key, cx);
                }
                assert!(shell.read(cx).overlay_guard.stack().contains_settings());
                assert!(
                    window
                        .try_find(crate::status_bar::STATUS_BAR_CONTAINER_ID)
                        .is_none()
                );
                assert_eq!(
                    window.find("caption-close").bounds().size,
                    size(px(46.), px(32.))
                );
            });
            wait_for_surface(vcx, &["跟随系统", "返回工作台"], &["打开文件夹"]);
            if key == "ctrl-," {
                vcx.update(|window, cx| {
                    window.press("shift-tab", cx);
                    window.press("enter", cx);
                });
            } else {
                vcx.update(|window, cx| window.press("escape", cx));
            }
            wait_for_surface(vcx, &["打开文件夹"], &["返回工作台"]);
            vcx.update(|window, _| {
                assert_eq!(
                    window.find("titlebar-settings-trigger").focused(),
                    Some(true)
                );
            });
        }
    }

    fn check_settings_appearance(cx: &mut TestAppContext) {
        use gpui_kit::component::Theme;
        use mosaic_core::{
            material::{BackdropPreference, OsCapabilities},
            settings::load_settings_from,
            theme::ThemeMode,
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (shell, mut vcx) = workbench_window(cx, path.clone(), 900., 600.);
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.material.os = OsCapabilities {
                    windows_build: Some(22621),
                    ..OsCapabilities::default()
                };
                s.settings.backdrop = BackdropPreference::Mica;
                s.material.backdrop = s.settings.backdrop;
                s.sync_visual_state(window, cx);
            });
            window.press("ctrl-,", cx);
        });
        wait_for_surface(&mut vcx, &["当前生效：Mica", "Acrylic"], &["重试"]);
        // Tab changes the NSH keymap asynchronously. Exercise a capability update
        // while each group has focus and wait for its rendered acknowledgment.
        vcx.update(|window, cx| {
            window.press("tab", cx);
            shell.update(cx, |s, cx| {
                s.material.os.high_contrast = true;
                s.refresh_visual_state(window, cx);
            });
        });
        wait_for_surface(&mut vcx, &["系统已开启高对比度模式"], &[]);
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.material.os.high_contrast = false;
                s.refresh_visual_state(window, cx);
            });
            window.press("left", cx);
        });
        wait_for_surface(
            &mut vcx,
            &["当前生效：纯色", "OLED 纯黑模式强制不透明"],
            &[],
        );
        let saved = load_settings_from(&path, Some(22621));
        assert_eq!(saved.theme, ThemeMode::Black);
        assert_eq!(saved.backdrop, BackdropPreference::Mica);
        vcx.update(|window, cx| {
            assert_eq!(
                Theme::global(cx).colors.title_bar,
                super::to_gpui_hsla(ThemeTokens::opaque_oled().bar_bg)
            );
            window.press("left", cx);
        });
        wait_for_surface(&mut vcx, &["当前生效：Mica"], &["强制不透明"]);
        vcx.update(|window, cx| {
            window.press("tab", cx);
            shell.update(cx, |s, cx| {
                s.material.os.system_transparency_enabled = false;
                s.refresh_visual_state(window, cx);
            });
        });
        wait_for_surface(&mut vcx, &["Windows 系统已关闭透明效果"], &[]);
        vcx.update(|window, cx| window.press("right", cx));
        wait_for_surface(&mut vcx, &["当前生效：纯色", "首选：Mica Alt"], &[]);
        vcx.update(|window, cx| {
            window.press("tab", cx);
            shell.update(cx, |s, cx| {
                s.material.os.system_transparency_enabled = true;
                s.refresh_visual_state(window, cx);
            });
        });
        wait_for_surface(&mut vcx, &["当前生效：Mica Alt"], &["系统已关闭透明效果"]);
        vcx.update(|window, cx| window.press("space", cx));
        wait_for_surface(
            &mut vcx,
            &["当前生效：纯色", "已开启应用内减弱透明效果"],
            &[],
        );
        let requested = load_settings_from(&path, Some(22621));
        assert_eq!(requested.backdrop, BackdropPreference::MicaAlt);
        assert!(requested.reduce_transparency);
        vcx.update(|window, cx| window.press("space", cx));
        wait_for_surface(
            &mut vcx,
            &["当前生效：Mica Alt"],
            &["已开启应用内减弱透明效果"],
        );

        for (build, failure, note) in [
            (None, None, "当前系统版本不支持"),
            (Some(22621), Some("DWM"), "窗口材质应用失败"),
        ] {
            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    s.material.os.windows_build = build;
                    s.material.runtime_backdrop_error = failure.map(String::from);
                    s.refresh_visual_state(window, cx);
                    assert_eq!(s.resolved.tokens, ThemeTokens::opaque_dark());
                });
            });
            wait_for_surface(&mut vcx, &["当前生效：纯色", "首选：Mica Alt", note], &[]);
        }
        assert_eq!(
            load_settings_from(&path, None).backdrop,
            BackdropPreference::MicaAlt
        );
    }

    fn check_settings_retry(cx: &mut TestAppContext) {
        use super::{NshShellEvent, SettingsSurfaceAction as Action};
        use mosaic_core::{
            material::BackdropPreference, settings::load_settings_from, theme::ThemeMode,
        };

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (shell, mut vcx) = workbench_window(cx, path.clone(), 900., 600.);
        vcx.update(|window, cx| window.press("ctrl-,", cx));
        let send = |vcx: &mut gpui_kit::VisualTestContext, action| {
            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    let message = super::SettingsMessage {
                        session_id: s.settings_session_id,
                        action,
                    };
                    s.handle_nsh_event(NshShellEvent::Settings(message), window, cx);
                });
            });
        };
        for delta in [1, 1, 1, 0, 2] {
            send(&mut vcx, Action::StepFontSize { delta });
        }
        assert_eq!(load_settings_from(&path, None).ui_font_size, 18);
        for _ in 0..3 {
            send(&mut vcx, Action::StepFontSize { delta: -1 });
        }
        assert_eq!(load_settings_from(&path, None).ui_font_size, 15);
        send(
            &mut vcx,
            Action::SaveExportSuffix {
                export_suffix: " _已保存 ".into(),
            },
        );
        assert_eq!(load_settings_from(&path, None).export_suffix, "_已保存");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        wait_for_surface(&mut vcx, &["跟随系统"], &[]);
        keys(&mut vcx, &["down", "down"]);
        wait_for_surface(&mut vcx, &["证书_已保存.jpg"], &[]);
        vcx.update(|window, cx| {
            window.press("tab", cx);
            window.press("ctrl-a", cx);
            window.input("_draft", cx);
        });
        wait_for_surface(&mut vcx, &["证书_draft.jpg"], &["未能保存后缀"]);
        send(
            &mut vcx,
            Action::SetTheme {
                theme: ThemeMode::Dark,
            },
        );
        wait_for_surface(
            &mut vcx,
            &["证书_draft.jpg", "未能保存到本机"],
            &["未能保存后缀"],
        );
        vcx.update(|window, cx| window.press("enter", cx));
        wait_for_surface(&mut vcx, &["证书_draft.jpg", "未能保存后缀"], &[]);
        send(
            &mut vcx,
            Action::SetBackdrop {
                backdrop: BackdropPreference::Acrylic,
            },
        );
        send(
            &mut vcx,
            Action::SetTheme {
                theme: ThemeMode::Black,
            },
        );
        cx.update(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.resolved.tokens, ThemeTokens::opaque_oled());
            assert!(s.write_failed && s.suffix_write_failed);
            assert_eq!(s.settings.export_suffix, "_已保存");
        });
        wait_for_surface(&mut vcx, &["证书_draft.jpg", "未能保存到本机", "重试"], &[]);
        std::fs::remove_dir(&path).unwrap();
        vcx.update(|window, cx| {
            // Enter submits and blurs the field. Tab through Back and the rail to Retry.
            for _ in 0..3 {
                window.press("tab", cx);
            }
            window.press("enter", cx);
        });
        wait_for_surface(
            &mut vcx,
            &["证书_draft.jpg", "未能保存后缀"],
            &["未能保存到本机", "重试"],
        );
        let restarted = load_settings_from(&path, Some(22621));
        assert_eq!(restarted.theme, ThemeMode::Black);
        assert_eq!(restarted.backdrop, BackdropPreference::Acrylic);
        assert_eq!(restarted.export_suffix, "_已保存");
        cx.update(|cx| {
            let s = shell.read(cx);
            assert!(!s.write_failed && s.suffix_write_failed);
        });
        vcx.update(|window, cx| {
            // Retry disappeared. Shift+Tab reaches the last action, Save.
            window.press("shift-tab", cx);
            window.press("enter", cx);
        });
        wait_for_surface(&mut vcx, &["证书_draft.jpg"], &["未能保存后缀"]);
        assert_eq!(load_settings_from(&path, None).export_suffix, "_draft");
        cx.update(|cx| assert!(!shell.read(cx).suffix_write_failed));
    }

    fn check_settings_navigation(
        shell: &gpui_kit::Entity<super::MosaicShell>,
        vcx: &mut gpui_kit::VisualTestContext,
        cx: &mut TestAppContext,
    ) {
        use super::{NshShellEvent, SettingsSurfaceAction};

        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.handle_nsh_event(
                    NshShellEvent::Settings(super::SettingsMessage {
                        session_id: s.settings_session_id,
                        action: SettingsSurfaceAction::OpenRepository,
                    }),
                    window,
                    cx,
                );
            });
            window.press("ctrl-,", cx);
        });
        assert_eq!(cx.opened_url(), None);
        wait_for_surface(vcx, &["跟随系统"], &["导出文件名后缀"]);
        keys(vcx, &["down"]);
        wait_for_surface(vcx, &["字体与大小", "15 px"], &["跟随系统"]);
        keys(vcx, &["down"]);
        wait_for_surface(vcx, &["导出文件名后缀", "恢复默认"], &["15 px"]);
        vcx.update(|window, cx| window.press("down", cx));
        wait_for_surface(
            vcx,
            &["Segoe UI", "Windows 版本号", "在浏览器中打开 Mosaic 项目"],
            &["恢复默认"],
        );
        vcx.update(|window, cx| {
            window.press("tab", cx);
            window.press("enter", cx);
        });
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while cx.opened_url().is_none() && std::time::Instant::now() < deadline {
            vcx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(
            cx.opened_url().as_deref(),
            Some("https://github.com/bahayonghang/Mosaic")
        );
        vcx.update(|window, cx| window.press("escape", cx));
        wait_for_surface(vcx, &["打开文件夹"], &["返回工作台"]);
    }

    // NSH's GPUI runtime owns one process-wide executor. Exercise all embedded
    // windows on this TestAppContext so pending UI jobs keep the same executor.
    #[gpui_kit::test]
    fn seam3_production_workbench_and_settings(cx: &mut TestAppContext) {
        use super::{
            DocLoadState, MosaicShell, MosaicSizes, PdfCacheKey, PdfDocumentMeta, PdfEditSession,
        };
        use crate::{
            page_nav::{PAGE_NAV_CONTAINER_ID, PAGE_NAV_REDACTED_BADGE_ID},
            root_plugin::MosaicRootPlugin,
            status_bar::{
                STATUS_BAR_CONTAINER_ID, STATUS_EXPORT_PROGRESS_ID, STATUS_ZOOM_FIT_ID,
                STATUS_ZOOM_OUT_ID,
            },
            toolbar::{
                TOOLBAR_BLOCK_TRACK_ID, TOOLBAR_BRUSH_TRACK_ID, TOOLBAR_CONTAINER_ID,
                TOOLBAR_EXPORT_MENU_ID, TOOLBAR_OVERFLOW_TRIGGER_ID, TOOLBAR_TOOL_BRUSH_ID,
            },
        };
        use gpui_kit::{App, Entity, VisualTestContext};

        // The default headless shaper emits no glyph sprites. Use the real platform
        // text system without creating a native window or another NSH executor.
        let glyphs = super::glyphs::Glyphs::new();
        *cx = TestAppContext::build_with_text_system(
            cx.dispatcher.clone(),
            Some("seam3_production_workbench_and_settings"),
            glyphs.clone(),
        );

        fn seed_documents(shell: &Entity<MosaicShell>, cx: &mut App) -> String {
            let long_name = format!("{} 2026.pdf", "合成测试文件名与页码-A".repeat(20));
            shell.update(cx, |s, cx| {
                s.workspace.import_batch(vec![
                    ImportDocumentInput::from_path("folder/sub/image.png", DocumentKind::Image)
                        .with_folder("folder", vec!["sub".into()]),
                    ImportDocumentInput::from_path(&long_name, DocumentKind::Pdf),
                ]);
                let source = make_asymmetric_source(80, 64);
                let mut image = ImageEditSession::from_source(source.clone(), 0);
                image.sizes = MosaicSizes::clamped(96, 400);
                let image_id = s.workspace.documents()[0].id.clone();
                let pdf_id = s.workspace.documents()[1].id.clone();
                s.workspace
                    .document_mut(&image_id)
                    .unwrap()
                    .rotate_quarter_turns(1);
                s.workspace.document_mut(&pdf_id).unwrap().set_has_ops(true);
                s.doc_sessions
                    .insert(image_id, DocLoadState::ReadyImage(image));
                let mut pdf = PdfEditSession::from_meta(
                    (&long_name).into(),
                    PdfDocumentMeta {
                        page_count: 12,
                        page_dimensions: vec![(8192, 6144); 12],
                        default_sizes: MosaicSizes::clamped(16, 32),
                    },
                );
                pdf.sizes = MosaicSizes::clamped(96, 400);
                pdf.current_page = 1;
                pdf.current_redaction_mut().push_op(MosaicOp::Stroke {
                    points: vec![SourcePoint::new(40., 30.)],
                    radius: 12.,
                    block_size: 8,
                });
                pdf.install_rendered_page(PdfCacheKey::new(1, 80, 64), source, None);
                s.doc_sessions.insert(pdf_id, DocLoadState::ReadyPdf(pdf));
                s.active_tool = MosaicTool::Brush;
                s.push_folder_tree_state(cx);
                cx.notify();
            });
            long_name
        }

        fn check_family_reflow(cx: &mut TestAppContext) {
            let dir = tempfile::tempdir().unwrap();
            let (shell, mut vcx) =
                workbench_window(cx, dir.path().join("settings.json"), 900., 600.);
            vcx.update(|window, cx| {
                seed_documents(&shell, cx);
                shell.update(cx, |s, cx| {
                    let id = s.workspace.documents()[1].id.clone();
                    s.workspace.select_document(&id);
                    s.viewport = ViewportState::new(6144, 8192);
                    s.sync_page_nav(window, cx);
                    s.set_export_lock(true, Some("iii ".repeat(36)), cx);
                    s.sync_typography(1., window, cx);
                    cx.notify();
                });
                window.render_frame(cx);
            });
            vcx.run_until_parked();
            let before = vcx.update(|_, cx| shell.read(cx).viewport.clone());
            assert!(before.is_fitted);
            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    s.fonts.set_families(vec!["Consolas".into()]);
                    s.set_font_family(Some("Consolas".into()), window, cx);
                    s.sync_typography(1., window, cx);
                });
                window.render_frame(cx);
            });
            vcx.run_until_parked();
            vcx.update(|_, cx| {
                let after = &shell.read(cx).viewport;
                assert_ne!(
                    before.viewport_height, after.viewport_height,
                    "progress must wrap"
                );
                assert!(after.is_fitted);
                assert_eq!(
                    (before.zoom, before.pan_x, before.pan_y),
                    (after.zoom, after.pan_x, after.pan_y)
                );
            });
        }

        fn check_title(
            shell: &Entity<MosaicShell>,
            window: &mut Window,
            cx: &mut App,
            sidebar: f32,
            em: f32,
            pdf_name: Option<&str>,
        ) {
            assert_eq!(window.rem_size(), px(em));
            for id in ["caption-minimize", "caption-maximize", "caption-close"] {
                assert_eq!(window.find(id).bounds().size, size(px(46.), px(32.)));
            }
            let drag = window.find("titlebar-drag-strip").bounds();
            assert!(drag.size.width >= px(96.));
            assert!(window.find("titlebar-unexported").visible());
            assert_eq!(
                window.find("titlebar-settings-trigger").label(),
                Some("设置")
            );
            for id in [
                "titlebar-settings-trigger",
                crate::sidebar_host::SIDEBAR_TOGGLE_BUTTON_ID,
            ] {
                let target = window.find(id).bounds();
                assert!(target.bottom() <= px(32.));
                if em >= 20. {
                    assert_eq!(target.size.width, px(32.));
                } else {
                    assert!(target.size.width > px(32.));
                }
            }
            if let Some(name) = pdf_name
                && sidebar == 420.
            {
                shell.read(cx).root_focus.clone().focus(window, cx);
                for _ in 0..6 {
                    window.focus_next(cx);
                    window.render_frame(cx);
                    if window.try_find("titlebar-full-name").is_some() {
                        break;
                    }
                }
                assert_eq!(window.find("titlebar-full-name").label(), Some(name));
                let revealed = window.find("titlebar-full-name").bounds();
                let commands_bottom = window.find(TOOLBAR_CONTAINER_ID).bounds().bottom();
                assert!(
                    revealed.top() >= commands_bottom
                        && revealed.bottom() <= window.viewport_size().height,
                    "name at {em}: {revealed:?}"
                );
                if em == 45. && window.viewport_size().width == px(900.) {
                    let top = window.find("titlebar-name-text").bounds().top();
                    window.press("down", cx);
                    assert!(window.find("titlebar-name-text").bounds().top() < top);
                }
                window.focus_next(cx);
                window.render_frame(cx);
                assert!(window.try_find("titlebar-full-name").is_none());
                let tip = window.find(("titlebar-settings-trigger", 1usize)).bounds();
                assert!(
                    tip.top() >= commands_bottom,
                    "launcher hint covers tools at {em}: {tip:?}"
                );
            }
        }

        fn check_chrome(
            shell: &Entity<MosaicShell>,
            window: &mut Window,
            cx: &mut App,
            glyphs: &Glyphs,
            sidebar: f32,
            (em, meta, family): (f32, f32, &str),
            pdf: bool,
        ) {
            let width = f32::from(window.viewport_size().width);
            let pane = window.find(TOOLBAR_CONTAINER_ID).bounds();
            let status = window.find(STATUS_BAR_CONTAINER_ID).bounds();
            assert_eq!(
                pane.left(),
                px(if sidebar == 0. { 0. } else { sidebar + 4. })
            );
            assert_eq!(pane.right(), px(width));
            assert_eq!(status.size.width, px(width));
            if em <= 15. {
                assert_eq!(pane.size.height, px(48.));
            }
            let export = window.find(TOOLBAR_EXPORT_ID).bounds();
            let menu = window.find(TOOLBAR_EXPORT_MENU_ID).bounds();
            assert!(
                export.right() <= menu.left() && menu.right() <= pane.right(),
                "{width}/{sidebar}/{em} PDF={pdf}: {export:?}, menu {menu:?}, pane {pane:?}, brush {:?}, overflow {}",
                window.find(TOOLBAR_TOOL_BRUSH_ID).bounds(),
                window.try_find(TOOLBAR_OVERFLOW_TRIGGER_ID).is_some(),
            );
            assert!(window.find(TOOLBAR_TOOL_BRUSH_ID).visible());
            let zoom = window.find(STATUS_ZOOM_OUT_ID).bounds();
            assert_eq!(
                window.find(crate::status_bar::STATUS_ZOOM_IN_ID).disabled(),
                Some(true)
            );
            assert_eq!(
                window
                    .find(crate::sidebar_host::SIDEBAR_TOGGLE_BUTTON_ID)
                    .label(),
                Some(if sidebar == 0. {
                    "展开侧边栏"
                } else {
                    "收起侧边栏"
                })
            );
            assert!(window.find(STATUS_ZOOM_FIT_ID).bounds().right() <= status.right());
            if pdf {
                let nav = window.find(PAGE_NAV_CONTAINER_ID).bounds();
                let badge = window.find(PAGE_NAV_REDACTED_BADGE_ID).bounds();
                let progress = window.find(STATUS_EXPORT_PROGRESS_ID).bounds();
                let dims = window.find(STATUS_DIMENSIONS_ID).bounds();
                assert!(dims.right() <= nav.left() || dims.bottom() <= nav.top());
                assert!(badge.right() <= nav.right() && nav.right() <= zoom.left());
                assert!(
                    progress.right() <= zoom.left() && progress.bottom() <= status.bottom(),
                    "{width}/{em} {progress:?}, zoom {zoom:?}, status {status:?}"
                );
                assert_eq!(window.find(TOOLBAR_EXPORT_MENU_ID).disabled(), Some(true));
            } else {
                assert!(window.try_find(PAGE_NAV_CONTAINER_ID).is_none());
                if em <= 15. {
                    assert_eq!(status.size.height, px(32.));
                }
                assert_ne!(window.find(TOOLBAR_EXPORT_MENU_ID).disabled(), Some(true));
                let center = export.center().scale(window.scale_factor());
                let fill = super::to_gpui_hsla(shell.read(cx).resolved.tokens.accent);
                assert!(
                    window.painted_quads().iter().any(|quad| {
                        quad.bounds.contains(&center)
                            && quad.content_mask.bounds.contains(&center)
                            && quad.background == fill.into()
                    }),
                    "the enabled Export button must paint the same primary as Settings"
                );
            }
            let tool = shell.read(cx).active_tool;
            let overflow = window.try_find(TOOLBAR_OVERFLOW_TRIGGER_ID).is_some();
            if tool == MosaicTool::Brush {
                let settings = label("设置", em).at("titlebar-settings-trigger");
                let mut commands = smallvec::SmallVec::<[_; 6]>::from_iter([
                    label("导出", em).at(TOOLBAR_EXPORT_ID).family(family),
                    label("适应", em).at(STATUS_ZOOM_FIT_ID).family(family),
                    if em >= 20. {
                        settings.hidden()
                    } else {
                        settings
                    },
                    label("800%", meta)
                        .at(crate::status_bar::STATUS_ZOOM_PERCENT_ID)
                        .family(family)
                        .readout(gpui_kit::FontWeight::NORMAL),
                ]);
                if pdf {
                    commands.extend([
                        label("本页已打码", meta).at(PAGE_NAV_REDACTED_BADGE_ID),
                        label("2", meta).at(crate::page_nav::PAGE_NAV_INPUT_ID),
                    ]);
                }
                glyphs.check(window, cx, &commands);
            }
            if overflow {
                window.click(TOOLBAR_OVERFLOW_TRIGGER_ID, cx);
            }
            if tool == MosaicTool::Brush {
                let sizes = if overflow {
                    crate::toolbar::TOOLBAR_OVERFLOW_PANEL_ID
                } else {
                    TOOLBAR_CONTAINER_ID
                };
                let mut controls = smallvec::SmallVec::<[_; 4]>::from_iter([
                    label("400", meta)
                        .at(sizes)
                        .family(family)
                        .readout(gpui_kit::FontWeight::SEMIBOLD),
                    label("96", meta).at(sizes).family(family),
                ]);
                let reset = |text| label(text, em).at(crate::toolbar::TOOLBAR_RESET_SIZES_ID);
                if overflow {
                    controls.push(reset("重置大小"));
                } else if width == 1280. && em == 15. && !pdf {
                    match sidebar {
                        240. => controls.extend([reset("重置"), reset("重置大小").hidden()]),
                        0. => controls.extend([reset("重置大小"), reset("重置").hidden()]),
                        _ => {}
                    }
                }
                glyphs.check(window, cx, &controls);
            }
            for (slider, increase, expected) in [
                (
                    TOOLBAR_BLOCK_TRACK_ID,
                    crate::toolbar::TOOLBAR_BLOCK_INC_ID,
                    tool != MosaicTool::Hand,
                ),
                (
                    TOOLBAR_BRUSH_TRACK_ID,
                    crate::toolbar::TOOLBAR_BRUSH_INC_ID,
                    tool == MosaicTool::Brush,
                ),
            ] {
                if !expected {
                    assert!(window.try_find(slider).is_none());
                    continue;
                }
                assert!(window.find(slider).visible());
                let b = window.find(slider).bounds();
                assert!(b.left() >= pane.left() && b.right() <= pane.right());
                assert_eq!(window.find(increase).disabled(), Some(true));
            }
            assert_eq!(shell.read(cx).active_sizes(), MosaicSizes::clamped(96, 400));
            if tool == MosaicTool::Brush && !pdf && width == 900. && sidebar == 420. && em == 15. {
                check_keyboard_reflow(shell, window, cx);
            } else if overflow {
                window.press("escape", cx);
            }
        }

        fn check_keyboard_reflow(shell: &Entity<MosaicShell>, window: &mut Window, cx: &mut App) {
            assert_eq!(window.find(TOOLBAR_BLOCK_TRACK_ID).focused(), Some(true));
            window.press("left", cx);
            for _ in 0..6 {
                window.focus_next(cx);
                window.render_frame(cx);
                if window.find(TOOLBAR_BRUSH_TRACK_ID).focused() == Some(true) {
                    break;
                }
            }
            assert_eq!(window.find(TOOLBAR_BRUSH_TRACK_ID).focused(), Some(true));
            window.press("down", cx);
            assert_eq!(shell.read(cx).active_sizes(), MosaicSizes::clamped(95, 360));
            window.press("escape", cx);
            assert_eq!(
                window.find(TOOLBAR_OVERFLOW_TRIGGER_ID).focused(),
                Some(true)
            );
            window.press("ctrl-b", cx);
            assert_eq!(
                window.find(TOOLBAR_CONTAINER_ID).bounds().size.width,
                px(900.)
            );
            assert!(window.find(TOOLBAR_BRUSH_TRACK_ID).visible());
            assert_eq!(shell.read(cx).active_tool, MosaicTool::Brush);
            assert_eq!(shell.read(cx).active_sizes(), MosaicSizes::clamped(95, 360));
            assert_eq!(window.find(TOOLBAR_BLOCK_TRACK_ID).focused(), Some(true));
            window.press("ctrl-b", cx);
            assert!(!shell.read(cx).sidebar.is_collapsed());
            assert_eq!(
                window.find(TOOLBAR_CONTAINER_ID).bounds().size.width,
                px(476.)
            );
            window.click(TOOLBAR_OVERFLOW_TRIGGER_ID, cx);
            window.click(crate::toolbar::TOOLBAR_RESET_SIZES_ID, cx);
            assert_eq!(
                shell.read(cx).active_sizes(),
                mosaic_core::mosaic_types::default_mosaic_sizes(80, 64)
            );
            shell.update(cx, |s, cx| {
                s.set_block_size(96, cx);
                s.set_brush_radius(400, cx);
            });
        }

        fn check_tree_roundtrip(vcx: &mut VisualTestContext, shell: &Entity<MosaicShell>) {
            let children = ["文件夹 sub", "移除 image.png", "展开", "收起", "重置"];
            wait_for_surface(vcx, &children, &[]);
            // Hit the root disclosure row, below the fixed header and above
            // the indented subfolder, and wait for the actual NSH round trip.
            let root = gpui_kit::point(px(44.), px(32. + 48. + 4. + 16.));
            vcx.simulate_click(root, Default::default());
            wait_for_surface(vcx, &["文件夹 folder"], &["文件夹 sub", "移除 image.png"]);
            assert!(vcx.update(|_, cx| {
                super::FolderTreeSurfaceState::from_workspace(&shell.read(cx).workspace)
                    .can_expand_all()
            }));
            vcx.simulate_click(root, Default::default());
            wait_for_surface(vcx, &children, &[]);
        }

        fn check_settings_over_pdf(
            vcx: &mut VisualTestContext,
            shell: &Entity<MosaicShell>,
            glyphs: &Glyphs,
            drop_path: std::path::PathBuf,
        ) {
            use gpui_kit::{ExternalPaths, FileDropEvent, Focusable as _, InputEvent as _, point};

            let (workspace, history, pan) = vcx.update(|window, cx| {
                let session = shell.update(cx, |s, _| {
                    let id = s.workspace.active_document_id().unwrap();
                    let Some(DocLoadState::ReadyPdf(pdf)) = s.doc_sessions.get_mut(id) else {
                        panic!("active PDF");
                    };
                    let edits = pdf.current_redaction_mut();
                    edits.push_op(MosaicOp::Stroke {
                        points: vec![SourcePoint::new(11., 12.)],
                        radius: 3.,
                        block_size: 4,
                    });
                    edits.undo(8192, 6144).unwrap();
                    s.viewport.pan_by(34., -21.);
                    (
                        s.workspace.clone(),
                        edits.clone(),
                        (s.viewport.pan_x, s.viewport.pan_y),
                    )
                });
                window.click("titlebar-settings-trigger", cx);
                session
            });
            wait_for_surface(
                vcx,
                &["跟随系统", "返回工作台"],
                &["本页已打码", "适应窗口"],
            );
            vcx.update(|window, cx| {
                for id in [
                    TOOLBAR_CONTAINER_ID,
                    PAGE_NAV_CONTAINER_ID,
                    STATUS_BAR_CONTAINER_ID,
                    crate::sidebar_host::SIDEBAR_TOGGLE_BUTTON_ID,
                ] {
                    assert!(window.try_find(id).is_none(), "{id}");
                }
                assert!(
                    shell
                        .read(cx)
                        .settings_view
                        .focus_handle(cx)
                        .is_focused(window)
                );
                for key in ["ctrl-b", "ctrl-s", "ctrl-z", "ctrl-0", "pageup", "r", "["] {
                    window.press(key, cx);
                }
                let position = point(px(400.), px(400.));
                for event in [
                    FileDropEvent::Entered {
                        position,
                        paths: ExternalPaths(vec![drop_path].into()),
                    },
                    FileDropEvent::Submit { position },
                    FileDropEvent::Ended,
                ] {
                    window.dispatch_event(event.to_platform_input(), cx);
                    window.render_frame(cx);
                    assert!(!shell.read(cx).dragging_external_files);
                }
                window.press("down", cx);
            });
            wait_for_surface(vcx, &["19 px"], &["跟随系统"]);
            keys(vcx, &["tab", "tab"]);
            suffix_checks::choose_font(vcx, "conSo", "Consolas");
            keys(vcx, &["shift-tab", "enter"]);
            wait_for_surface(vcx, &["20 px", "Consolas"], &["19 px"]);
            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| s.sync_typography(1.5, window, cx));
                window.render_frame(cx);
                assert_eq!(window.rem_size(), px(30.));
            });
            keys(vcx, &["escape"]);
            wait_for_surface(vcx, &["本页已打码"], &["返回工作台"]);
            keys(vcx, &["ctrl-,"]);
            wait_for_surface(vcx, &["跟随系统"], &["本页已打码"]);
            keys(vcx, &["down", "down"]);
            wait_for_surface(vcx, &["导出文件名后缀"], &["跟随系统"]);
            glyphs.surface(
                vcx,
                &[
                    label("导出", 48.).family("Consolas"),
                    label("_打码版", 30.).family("Consolas"),
                ],
            );
            assert!(!vcx.simulate_close());
            wait_for_surface(vcx, &["退出 Mosaic？", "取消", "仍然退出"], &["返回工作台"]);
            glyphs.surface(
                vcx,
                &[label("仍然退出", 30.)
                    .at("mosaic-confirm-frame")
                    .family("Consolas")],
            );
            vcx.update(|window, cx| {
                let frame = window.find("mosaic-confirm-frame").bounds();
                assert_eq!(
                    frame.size.width,
                    (window.viewport_size().width - px(32.)).min(px(920.))
                );
                assert_eq!(
                    frame.size.height,
                    (window.viewport_size().height - px(64.)).min(px(600.))
                );
                assert!(
                    shell
                        .read(cx)
                        .confirm_dialog_view
                        .focus_handle(cx)
                        .is_focused(window)
                );
                window.press("escape", cx);
            });
            wait_for_surface(vcx, &["导出文件名后缀"], &["退出 Mosaic？"]);
            vcx.update(|window, cx| {
                assert!(
                    shell
                        .read(cx)
                        .settings_view
                        .focus_handle(cx)
                        .is_focused(window)
                );
                window.press("escape", cx);
            });
            wait_for_surface(vcx, &["本页已打码"], &["返回工作台"]);
            vcx.update(|window, cx| {
                assert_eq!(
                    window.find("titlebar-settings-trigger").focused(),
                    Some(true)
                );
                let s = shell.read(cx);
                assert_eq!(s.workspace, workspace);
                let id = s.workspace.active_document_id().unwrap();
                let DocLoadState::ReadyPdf(pdf) = &s.doc_sessions[id] else {
                    panic!("lost active PDF");
                };
                assert_eq!(pdf.current_page, 1);
                assert_eq!(pdf.current_redaction(), &history);
                assert_eq!(s.viewport.zoom, 8.);
                assert_eq!((s.viewport.pan_x, s.viewport.pan_y), pan);
                assert_eq!(s.active_tool, MosaicTool::Brush);
                assert_eq!(s.active_sizes(), MosaicSizes::clamped(96, 400));
                assert_eq!(s.sidebar.effective_width(), 420.);
                assert!(s.export_in_progress);
                assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));
                assert_eq!(window.find(TOOLBAR_EXPORT_MENU_ID).disabled(), Some(true));
                window.press("enter", cx);
            });
            wait_for_surface(vcx, &["跟随系统"], &["导出文件名后缀"]);
            vcx.update(|window, cx| window.press("escape", cx));
            wait_for_surface(vcx, &["本页已打码"], &["返回工作台"]);
        }

        fn check_interrupted_brush(vcx: &mut VisualTestContext, shell: &Entity<MosaicShell>) {
            use gpui_kit::MouseButton;

            let center = vcx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    s.viewport.set_document(80, 64, 0);
                    s.set_active_tool(MosaicTool::Brush, cx);
                });
                window.render_frame(cx);
                window
                    .find(crate::viewport::VIEWPORT_CONTAINER_ID)
                    .bounds()
                    .center()
            });
            vcx.simulate_mouse_down(center, MouseButton::Left, Default::default());
            vcx.update(|window, cx| window.press("ctrl-,", cx));
            wait_for_surface(vcx, &["返回工作台"], &["本页已打码"]);
            vcx.simulate_mouse_up(center, MouseButton::Left, Default::default());
            vcx.update(|window, cx| window.press("escape", cx));
            wait_for_surface(vcx, &["移除 image.png"], &["返回工作台"]);
            vcx.update(|window, cx| {
                assert!(
                    shell
                        .read(cx)
                        .workspace
                        .active_document()
                        .unwrap()
                        .is_unexported()
                );
                assert_ne!(window.find(TOOLBAR_UNDO_ID).disabled(), Some(true));
                window.press("ctrl-z", cx);
                assert!(
                    !shell
                        .read(cx)
                        .workspace
                        .active_document()
                        .unwrap()
                        .is_unexported()
                );
            });
        }

        fn check_batch_only_export(vcx: &mut VisualTestContext, shell: &Entity<MosaicShell>) {
            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    let image = s.workspace.documents()[0].id.clone();
                    s.workspace.select_document(&image);
                    s.workspace
                        .document_mut(&image)
                        .unwrap()
                        .rotate_quarter_turns(-1);
                    s.viewport.zoom = mosaic_core::mosaic_types::ZOOM_MIN;
                    s.set_export_lock(false, None, cx);
                    cx.notify();
                });
                window.render_frame(cx);
                assert_eq!(window.find(STATUS_ZOOM_OUT_ID).disabled(), Some(true));
                assert_eq!(window.find(TOOLBAR_EXPORT_ID).disabled(), Some(true));
                window.click(TOOLBAR_EXPORT_MENU_ID, cx);
                assert_eq!(
                    window.find(crate::toolbar::TOOLBAR_SAVE_AS_ID).disabled(),
                    Some(true)
                );
                assert_eq!(
                    window.find(crate::toolbar::TOOLBAR_EXPORT_ALL_ID).focused(),
                    Some(true)
                );
                window.press("escape", cx);
                assert_eq!(window.find(TOOLBAR_EXPORT_MENU_ID).focused(), Some(true));
                assert!(!shell.read(cx).export_in_progress);
            });
        }

        // nsh-platform-gpui 0.11 uses a process-wide queue bound to the first GPUI
        // executor. Every real AppView test must share this one TestAppContext.
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::base::set_popups_beyond_window(false, cx);
            Root::register_plugin::<MosaicRootPlugin>(cx, MosaicRootPlugin::build);
            Root::register_plugin::<AtlasProbe>(cx, |_, _| AtlasProbe);
        });
        {
            let dir = tempfile::tempdir().unwrap();
            let (shell, mut vcx) =
                workbench_window(cx, dir.path().join("settings.json"), 400., 540.);
            vcx.update(|window, cx| {
                let name = seed_documents(&shell, cx);
                shell.update(cx, |s, cx| {
                    let id = s.workspace.documents()[1].id.clone();
                    s.workspace.select_document(&id);
                    s.sidebar.set_width(420.);
                    s.settings.ui_font_size = 20;
                    s.sync_typography(1., window, cx);
                    s.sync_page_nav(window, cx);
                    cx.notify();
                });
                window.render_frame(cx);
                check_title(&shell, window, cx, 420., 20., Some(&name));
            });
        }
        check_family_reflow(cx);
        check_typography_restart(cx, &glyphs);
        for (width, height) in [(900., 600.), (1280., 800.)] {
            let dir = tempfile::tempdir().unwrap();
            let (shell, mut vcx) =
                workbench_window(cx, dir.path().join("settings.json"), width, height);
            wait_for_surface(
                &mut vcx,
                &[
                    "打开文件夹",
                    "拖入图片、PDF 或文件夹",
                    "导出到新文件，不覆盖原文件",
                ],
                &["打码工具栏", "适应窗口"],
            );
            if width == 900. {
                check_settings_navigation(&shell, &mut vcx, cx);
            }
            check_settings_launcher(&shell, &mut vcx);
            let long_name = vcx.update(|window, cx| {
                shell.update(cx, |s, cx| s.sync_typography(1., window, cx));
                window.render_frame(cx);
                assert_eq!(window.rem_size(), px(15.));
                assert!(window.find("titlebar-settings-trigger").visible());
                glyphs.check(
                    window,
                    cx,
                    &[
                        label("设置", 15.).at("titlebar-settings-trigger"),
                        label("打开文件夹", 15.),
                    ],
                );
                assert!(window.try_find(TOOLBAR_CONTAINER_ID).is_none());
                assert!(window.try_find(STATUS_ZOOM_FIT_ID).is_none());
                let long_name = seed_documents(&shell, cx);
                for index in [0, 1] {
                    shell.update(cx, |s, cx| {
                        let id = s.workspace.documents()[index].id.clone();
                        s.workspace.select_document(&id);
                        s.viewport = ViewportState::new(8192, 6144);
                        s.viewport.zoom = 8.;
                        s.viewport.is_fitted = false;
                        s.sync_page_nav(window, cx);
                        s.set_export_lock(
                            index == 1,
                            (index == 1).then(|| {
                                super::format_export_pdf_page_progress(18, 24, 1024, 2456)
                            }),
                            cx,
                        );
                        cx.notify();
                    });
                    for (body, os, em, meta) in [
                        (14, 1., 14., 13.066667),
                        (15, 1., 15., 14.),
                        (20, 1., 20., 18.666667),
                        (15, 1.5, 22.5, 21.),
                        (20, 2.25, 45., 42.),
                        (20, 1.5, 30., 28.),
                    ] {
                        shell.update(cx, |s, cx| {
                            s.settings.ui_font_size = body;
                            s.sync_typography(os, window, cx);
                        });
                        for sidebar in [0., 240., 420.] {
                            shell.update(cx, |s, cx| {
                                if sidebar == 0. {
                                    s.sidebar.collapse();
                                } else {
                                    s.sidebar.restore();
                                    s.sidebar.set_width(sidebar);
                                }
                                cx.notify();
                            });
                            window.render_frame(cx);
                            let pdf = index == 1;
                            check_title(
                                &shell,
                                window,
                                cx,
                                sidebar,
                                em,
                                pdf.then_some(long_name.as_str()),
                            );
                            if pdf && sidebar == 420. && em >= 20. {
                                // The title always measures 设置. The focused icon's
                                // hint paints it too, but not inside the launcher.
                                glyphs.check(
                                    window,
                                    cx,
                                    &[
                                        label("设置", em),
                                        label("设置", em).at("titlebar-settings-trigger").hidden(),
                                    ],
                                );
                            }
                            for (id, tool) in [
                                (crate::toolbar::TOOLBAR_TOOL_RECT_ID, MosaicTool::Rect),
                                (crate::toolbar::TOOLBAR_TOOL_HAND_ID, MosaicTool::Hand),
                                (TOOLBAR_TOOL_BRUSH_ID, MosaicTool::Brush),
                            ] {
                                window.click(id, cx);
                                assert_eq!(shell.read(cx).active_tool, tool);
                                check_chrome(
                                    &shell,
                                    window,
                                    cx,
                                    &glyphs,
                                    sidebar,
                                    (em, meta, "Segoe UI"),
                                    pdf,
                                );
                            }
                            if !pdf && sidebar == 420. {
                                use crate::toolbar::{TOOLBAR_EXPORT_ALL_ID, TOOLBAR_SAVE_AS_ID};
                                window.click(TOOLBAR_EXPORT_MENU_ID, cx);
                                assert!(window.find(TOOLBAR_SAVE_AS_ID).visible());
                                assert!(window.find(TOOLBAR_EXPORT_ALL_ID).visible());
                                glyphs.check(
                                    window,
                                    cx,
                                    &[
                                        label("另存为…", em).at(TOOLBAR_SAVE_AS_ID),
                                        label("全部导出", em).at(TOOLBAR_EXPORT_ALL_ID),
                                        label("全部导出", em).at(TOOLBAR_SAVE_AS_ID).hidden(),
                                    ],
                                );
                                window.press("escape", cx);
                                assert!(window.try_find(TOOLBAR_SAVE_AS_ID).is_none());
                                // The measured menu labels and their cached tiles survive dismissal.
                                glyphs.check(window, cx, &[label("另存为…", em).hidden()]);
                            }
                        }
                    }
                }
                long_name
            });
            for (body, os, em) in [(15, 1., 15.), (20, 1.5, 30.), (19, 1., 19.)] {
                vcx.update(|window, cx| {
                    shell.update(cx, |s, cx| {
                        s.settings.ui_font_size = body;
                        s.sync_typography(os, window, cx);
                        s.toast = Some(super::ShellToast::export_success("合成示例.jpg".into()));
                        cx.notify();
                    });
                    window.render_frame(cx);
                    let toast = window.find(crate::export_actions::EXPORT_TOAST_ID).bounds();
                    let reveal = window
                        .find(crate::export_actions::EXPORT_TOAST_OPEN_FOLDER_ID)
                        .bounds();
                    assert!(toast.left() >= px(0.) && toast.right() <= px(width));
                    assert!(toast.bottom() <= window.find(STATUS_BAR_CONTAINER_ID).bounds().top());
                    assert!(reveal.size.height >= px(em * 1.5));
                    glyphs.check(
                        window,
                        cx,
                        &[
                            label("打开文件夹", em)
                                .at(crate::export_actions::EXPORT_TOAST_OPEN_FOLDER_ID),
                            label("已导出：合成示例.jpg", em)
                                .at(crate::export_actions::EXPORT_TOAST_ID),
                        ],
                    );
                    window.click(crate::export_actions::EXPORT_TOAST_DISMISS_ID, cx);
                    assert!(
                        window
                            .try_find(crate::export_actions::EXPORT_TOAST_ID)
                            .is_none()
                    );
                    assert!(
                        shell.read(cx).active_brush_stroke.is_none(),
                        "toast dismissal reached brush at {em}px"
                    );
                });
            }
            let drop_path = dir.path().join("dropped.png");
            image::RgbaImage::new(1, 1).save(&drop_path).unwrap();
            check_settings_over_pdf(&mut vcx, &shell, &glyphs, drop_path);
            vcx.update(|window, cx| {
                check_title(&shell, window, cx, 420., 30., Some(&long_name));
                check_chrome(
                    &shell,
                    window,
                    cx,
                    &glyphs,
                    420.,
                    (30., 28., "Consolas"),
                    true,
                );
            });
            check_tree_roundtrip(&mut vcx, &shell);
            glyphs.surface(&mut vcx, &[label("文件", 34.).family("Consolas")]);
            check_batch_only_export(&mut vcx, &shell);
            check_interrupted_brush(&mut vcx, &shell);
        }
        check_settings_appearance(cx);
        check_settings_retry(cx);
        suffix_checks::window_exit(cx);
        suffix_checks::guard_and_refresh(cx);
        suffix_checks::ime(cx);
        suffix_checks::retry_exports(cx);
        suffix_checks::typography_retry(cx);
        suffix_checks::typography_and_export(cx, &glyphs);
    }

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
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                    window,
                    cx,
                ))
                .child(div().flex_1().min_h_0().w_full().child(render_viewport(
                    ViewportRenderProps {
                        state: &self.viewport,
                        image: self.session.render_image.clone(),
                        tool: self.tool,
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
                        display_dimensions: Some(self.viewport.display_dimensions()),
                        zoom: self.viewport.zoom,
                        is_fitted: self.viewport.is_fitted,
                        has_active_doc: true,
                        pdf_page_nav: None,
                        export_progress: None,
                    },
                    &tokens,
                    StatusBarCallbacks::default(),
                    window,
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

            // Rotation is image-only and must not take up space on a PDF.
            let pdf_id = harness.read(cx).workspace.documents()[1].id.clone();
            harness.update(cx, |this, cx| {
                this.workspace.select_document(&pdf_id);
                cx.notify();
            });
            window.render_frame(cx);
            assert!(window.try_find(TOOLBAR_ROTATE_CW_ID).is_none());
            assert!(window.try_find(TOOLBAR_ROTATE_CCW_ID).is_none());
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
    fn export_doc_snapshot_handles_loaded_unloaded_images_and_mixed_pdf_batch_export() {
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

        // 1. Unloaded image snapshot loads from disk and applies CW rotation
        let unloaded = super::ExportDocSnapshot {
            source_path: src_path.clone(),
            display_name: "unloaded.png".to_owned(),
            pre_export_version: 2,
            payload: super::ExportDocPayload::Image {
                rotation_quarter_turns: 1,
                loaded_rgba: None,
            },
        };
        let exported = unloaded
            .execute_non_overwriting(mosaic_core::settings::DEFAULT_EXPORT_SUFFIX, |_, _| {})
            .unwrap();
        let decoded = image::open(&exported).unwrap().into_rgba8();
        assert_eq!(decoded.dimensions(), (8, 12));

        // 2. Loaded image snapshot writes in-memory redacted RGBA buffer without re-reading disk
        let custom_rgba = vec![99u8; 4 * 4 * 4];
        let loaded_src = dir.path().join("loaded.png");
        let loaded = super::ExportDocSnapshot {
            source_path: loaded_src,
            display_name: "loaded.png".to_owned(),
            pre_export_version: 5,
            payload: super::ExportDocPayload::Image {
                rotation_quarter_turns: 0,
                loaded_rgba: Some((custom_rgba.clone(), 4, 4)),
            },
        };
        let loaded_out = loaded
            .execute_non_overwriting(mosaic_core::settings::DEFAULT_EXPORT_SUFFIX, |_, _| {})
            .unwrap();
        let loaded_decoded = image::open(&loaded_out).unwrap().into_rgba8();
        assert_eq!(loaded_decoded.dimensions(), (4, 4));
        assert_eq!(loaded_decoded.as_raw(), &custom_rgba);

        // 3. Minimal 2-page PDF fixture -> verify PdfEditSession + mixed Image/PDF batch export
        //    with per-page progress, partial failure aggregation, and per-doc exported_version!
        let pdf_path = dir.path().join("brief.pdf");
        let minimal_two_page_pdf = concat!(
            "%PDF-1.4\n",
            "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n",
            "2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >> endobj\n",
            "3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 288 216] >> endobj\n",
            "4 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 288 216] >> endobj\n",
            "xref\n0 5\n",
            "0000000000 65535 f \n",
            "0000000009 00000 n \n",
            "0000000058 00000 n \n",
            "0000000123 00000 n \n",
            "0000000192 00000 n \n",
            "trailer << /Size 5 /Root 1 0 R >>\n",
            "startxref\n261\n%%EOF\n"
        );
        std::fs::write(&pdf_path, minimal_two_page_pdf).unwrap();

        let meta = mosaic_core::pdf::open_pdf_metadata(&pdf_path).expect("open 2-page PDF");
        assert_eq!(meta.page_count, 2);
        let mut pdf_session = super::PdfEditSession::from_meta(pdf_path.clone(), meta);
        assert_eq!(super::quantize_pdf_render_zoom(0.5), 0.5);
        assert_eq!(super::quantize_pdf_render_zoom(2.5), 2.5);
        assert_eq!(super::quantize_pdf_render_zoom(0.05), 0.25);

        let page0_img = mosaic_core::pdf::render_pdf_page_rgba(&pdf_path, 0, 400, 300).unwrap();
        let k0 = mosaic_core::pdf::PdfCacheKey::new(0, 400, 300);
        pdf_session.page_cache.insert(k0, Arc::clone(&page0_img));
        pdf_session.install_rendered_page(k0, page0_img, None);
        assert!(pdf_session.active_render_image().is_some());

        let op = MosaicOp::Rect {
            x: 32.0,
            y: 32.0,
            width: 96.0,
            height: 64.0,
            block_size: 16,
        };
        pdf_session.apply_canonical_op_to_active_surface(&op);
        pdf_session.current_redaction_mut().push_op(op);
        assert!(pdf_session.has_any_ops());

        // Switching to page 1 leaves page 0 ops intact; has_any_ops stays true across pages
        pdf_session.current_page = 1;
        assert!(!pdf_session.current_redaction().has_ops());
        assert!(pdf_session.has_any_ops());

        let mut ws = Workspace::new();
        let bad_pdf = dir.path().join("corrupt.pdf");
        std::fs::write(&bad_pdf, b"not-a-pdf").unwrap();
        ws.import_batch(vec![
            ImportDocumentInput::from_path(&src_path, DocumentKind::Image),
            ImportDocumentInput::from_path(&pdf_path, DocumentKind::Pdf),
            ImportDocumentInput::from_path(&bad_pdf, DocumentKind::Pdf),
        ]);
        let id_img = ws.documents()[0].id.clone();
        let id_pdf = ws.documents()[1].id.clone();
        let id_bad = ws.documents()[2].id.clone();
        ws.document_mut(&id_img).unwrap().record_edit();
        ws.document_mut(&id_pdf).unwrap().record_edit();
        ws.document_mut(&id_bad).unwrap().record_edit();

        let mut page_progress = Vec::new();
        let pdf_snap = super::ExportDocSnapshot {
            source_path: pdf_path.clone(),
            display_name: "brief.pdf".to_owned(),
            pre_export_version: ws.document(&id_pdf).unwrap().version,
            payload: super::ExportDocPayload::Pdf {
                page_ops: pdf_session.page_ops_snapshot(),
            },
        };
        let pdf_ver = pdf_snap.pre_export_version;
        let pdf_out = pdf_snap
            .execute_non_overwriting(mosaic_core::settings::DEFAULT_EXPORT_SUFFIX, |cur, tot| {
                page_progress.push((cur, tot));
            })
            .expect("PDF snapshot export succeeds");
        assert_eq!(page_progress, vec![(1, 2), (2, 2)]);
        assert!(pdf_out.is_file());
        ws.mark_exported_version(&id_pdf, pdf_ver);
        assert!(!ws.document(&id_pdf).unwrap().is_unexported());

        // Corrupt PDF fails cleanly without corrupting workspace export tracking of other docs
        let bad_snap = super::ExportDocSnapshot {
            source_path: bad_pdf,
            display_name: "corrupt.pdf".to_owned(),
            pre_export_version: ws.document(&id_bad).unwrap().version,
            payload: super::ExportDocPayload::Pdf { page_ops: vec![] },
        };
        assert!(
            bad_snap
                .execute_non_overwriting(mosaic_core::settings::DEFAULT_EXPORT_SUFFIX, |_, _| {})
                .is_err()
        );
        assert!(ws.document(&id_bad).unwrap().is_unexported());

        // Deterministic cache cleanup
        pdf_session.clear_cache();
        assert!(pdf_session.page_cache.is_empty());
        assert!(pdf_session.active_render_image().is_none());
    }

    /// Regression Test (`#8` async zoom race):
    /// Verifies that if a background PDF zoom re-render completes while a brush stroke is still
    /// in progress (before `pointer_up` pushes `MosaicOp::Stroke` into `page_redactions`),
    /// `install_rendered_page` replays the active stroke onto the newly rendered high-res surface
    /// with exact reference-engine parity instead of dropping the stroke.
    #[test]
    fn pdf_install_rendered_page_preserves_in_progress_brush_stroke_across_zoom_rerender() {
        let meta = mosaic_core::pdf::PdfDocumentMeta {
            page_count: 1,
            page_dimensions: vec![(100, 80)],
            default_sizes: mosaic_core::mosaic_types::default_mosaic_sizes(100, 80),
        };
        let mut pdf_session =
            super::PdfEditSession::from_meta(std::path::PathBuf::from("mock.pdf"), meta);

        // Initial 1x render installed
        let lo_res = make_asymmetric_source(100, 80);
        let k_lo = mosaic_core::pdf::PdfCacheKey::new(0, 100, 80);
        pdf_session.install_rendered_page(k_lo, lo_res, None);

        // User starts dragging a brush stroke (not yet pushed to `page_redactions`)
        let in_progress = MosaicOp::Stroke {
            points: vec![SourcePoint::new(20.0, 20.0), SourcePoint::new(70.0, 50.0)],
            radius: 12.0,
            block_size: 8,
        };
        pdf_session.apply_canonical_brush_segment_to_active_surface(
            SourcePoint::new(20.0, 20.0),
            SourcePoint::new(70.0, 50.0),
            12.0,
            8,
        );
        assert!(!pdf_session.current_redaction().has_ops());

        // Background 2x zoom render finishes mid-stroke
        let hi_res = make_asymmetric_source(200, 160);
        let k_hi = mosaic_core::pdf::PdfCacheKey::new(0, 200, 160);
        pdf_session.install_rendered_page(k_hi, Arc::clone(&hi_res), Some(&in_progress));

        let scaled_expected =
            mosaic_core::pdf::scale_op_to_render_space(&in_progress, 100, 80, 200, 160);
        let expected_rgba = render_full_reference(&hi_res, &[scaled_expected]);
        let active_rgba = pdf_session
            .active_surface
            .as_ref()
            .expect("active surface installed")
            .surface
            .composite_rgba();
        assert_ne!(
            active_rgba,
            hi_res.rgba.as_slice(),
            "in-progress brush stroke must visibly redact the newly installed 2x surface"
        );
        assert_eq!(
            active_rgba,
            expected_rgba.as_slice(),
            "replayed in-progress stroke must match deterministic reference engine at 2x zoom"
        );

        // Without an in-progress stroke, clean page stays unredacted
        pdf_session.install_rendered_page(k_hi, Arc::clone(&hi_res), None);
        assert_eq!(
            pdf_session
                .active_surface
                .as_ref()
                .unwrap()
                .surface
                .composite_rgba(),
            hi_res.rgba.as_slice()
        );
    }

    /// Regression Test (live Windows QA NSH `host_post` grant):
    #[test]
    fn embedded_surfaces_allow_only_their_channel_and_never_direct_url_access() {
        use nsh_core::access::Access;

        let channels = [
            super::WORKSPACE_ACTION_CHANNEL,
            super::FOLDER_TREE_ACTION_CHANNEL,
            super::SETTINGS_ACTION_CHANNEL,
            super::CONFIRM_DIALOG_ACTION_CHANNEL,
        ];
        for channel in channels {
            let access = Access {
                declared: super::mosaic_surface_capabilities(channel),
                granted: None,
            };
            for other in channels
                .into_iter()
                .chain(["about_action", "unrelated_channel"])
            {
                assert_eq!(access.allows_host(other), other == channel);
            }
            assert!(access.declared.clipboard);
            assert!(!access.allows_open_url("https://github.com/bahayonghang/Mosaic"));
            assert!(!access.allows_open_url("https://example.org/"));
            assert!(
                !access.allows_open_url("javascript:alert(1)"),
                "surface `{channel}` must never grant javascript: URLs"
            );
            assert!(
                !access.allows_open_url("file:///C:/Windows/win.ini"),
                "surface `{channel}` must never grant file: URLs"
            );
        }
    }
}
