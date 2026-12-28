//! In-tree `gpui_wgpu` + `gpui_web` renderer provider for page-owned canvases.
//!
//! Connects [`crate::host::ForeignRenderer`] to GPUI's `Platform` and
//! `PlatformWindow` traits using `gpui_wgpu::WgpuContext::new_web`,
//! `gpui_wgpu::WgpuRenderer::new_from_surface`, `gpui_wgpu::CosmicTextSystem`,
//! and `gpui_web`'s `WebDispatcher`, `WebDisplay`, and `WebKeyboardLayout`.
//!
//! Graphics initialization runs asynchronously via
//! `wasm_bindgen_futures::spawn_local` (no blocking `device.poll` or
//! `pollster`). Callers enter through [`create_editor_with`] or
//! [`create_editor_with_backend`].

use std::cell::{Cell, RefCell};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, App, AppCell, AppContext as _, BackgroundExecutor,
    Bounds, Capslock, ClipboardItem, CursorStyle, Decorations, DevicePixels, DispatchEventResult,
    DummyKeyboardMapper, Entity, ForegroundExecutor, GpuSpecs, Keymap, Menu, MenuItem, Modifiers,
    PathPromptOptions, Pixels, Platform, PlatformAtlas, PlatformDisplay, PlatformInput,
    PlatformInputHandler, PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem,
    PlatformWindow, Point, PromptButton, PromptLevel, Render, RequestFrameOptions, ResizeEdge,
    Scene, Size, Task, ThermalState, Window, WindowAppearance, WindowBackgroundAppearance,
    WindowBounds, WindowControlArea, WindowControls, WindowDecorations, WindowKind, WindowOptions,
    WindowParams, WindowVisibility, px,
};
use gpui_foreign_parent::CallbackSlot;
use gpui_web::{WebDispatcher, WebDisplay, WebKeyboardLayout};
use gpui_wgpu::{
    CosmicTextSystem, PreparedWebGraphics, WebBackendPreference, WgpuContext, WgpuRenderer,
    WgpuSurfaceConfig, wgpu,
};

use crate::host::{self, ForeignRenderer};
use crate::input::CompositionOp;

const DEFAULT_FONT_FAMILY: &str = "IBM Plex Sans";

fn sanitize_dpr(dpr: f64) -> f32 {
    if dpr.is_finite() && dpr > 0.0 {
        dpr as f32
    } else {
        1.0
    }
}

fn initial_canvas_geometry(
    editor_id: u32,
    canvas: &web_sys::HtmlCanvasElement,
    browser_window: &web_sys::Window,
) -> ((u32, u32), Size<Pixels>, f32) {
    let dpr = sanitize_dpr(browser_window.device_pixel_ratio());
    let dpr_f64 = f64::from(dpr);
    let physical = host::last_observed_physical_size(editor_id).unwrap_or_else(|| {
        let client_w = canvas.client_width();
        let client_h = canvas.client_height();
        if client_w > 0 && client_h > 0 {
            (
                (f64::from(client_w) * dpr_f64).round().max(1.0) as u32,
                (f64::from(client_h) * dpr_f64).round().max(1.0) as u32,
            )
        } else {
            (canvas.width().max(1), canvas.height().max(1))
        }
    });
    let clamped = (physical.0.max(1), physical.1.max(1));
    let logical = Size {
        width: px((f64::from(clamped.0) / dpr_f64) as f32),
        height: px((f64::from(clamped.1) / dpr_f64) as f32),
    };
    (clamped, logical, dpr)
}

async fn init_web_graphics(
    editor_id: u32,
    canvas: &web_sys::HtmlCanvasElement,
    preference: WebBackendPreference,
) -> Result<PreparedWebGraphics> {
    match preference {
        WebBackendPreference::Auto => {
            let webgpu_result = if wgpu::util::is_browser_webgpu_supported().await {
                if !host::is_editor_live(editor_id) {
                    anyhow::bail!("editor destroyed during WebGPU probe");
                }
                WgpuContext::new_web(canvas, WebBackendPreference::WebGpu).await
            } else {
                Err(anyhow::anyhow!(
                    "browser WebGPU probe did not return a usable adapter"
                ))
            };
            match webgpu_result {
                Ok(prepared) => Ok(prepared),
                Err(webgpu_error) => {
                    if !host::is_editor_live(editor_id) {
                        anyhow::bail!("editor destroyed before WebGL2 fallback");
                    }
                    log::warn!(
                        "WebGPU initialization failed for foreign editor {editor_id}; falling back to WebGL2: {webgpu_error:#}"
                    );
                    WgpuContext::new_web(canvas, WebBackendPreference::WebGl)
                        .await
                        .map_err(|webgl_error| {
                            anyhow::anyhow!(
                                "no browser graphics backend available (WebGPU: {webgpu_error:#}; WebGL2: {webgl_error:#})"
                            )
                        })
                }
            }
        }
        WebBackendPreference::WebGpu | WebBackendPreference::WebGl => {
            WgpuContext::new_web(canvas, preference).await
        }
    }
}

/// Create a GPUI foreign editor inside the page-owned `<canvas id="...">`
/// using [`WebBackendPreference::Auto`] (WebGPU with WebGL2 fallback).
///
/// Returns the numeric editor ID immediately (`0` if the canvas cannot be
/// resolved), while graphics initialization runs asynchronously via
/// `wasm_bindgen_futures::spawn_local`. If [`host::destroy_editor`] is called
/// before initialization finishes, the pending surface is discarded cleanly.
pub fn create_editor_with<V: Render + 'static>(
    canvas_id: &str,
    label: &str,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> u32 {
    create_editor_with_backend(
        canvas_id,
        label,
        WebBackendPreference::Auto,
        build_root_view,
    )
}

/// Create a GPUI foreign editor inside the page-owned `<canvas id="...">`
/// with an explicit [`WebBackendPreference`].
///
/// Returns `0` when the canvas id is invalid or missing.
pub fn create_editor_with_backend<V: Render + 'static>(
    canvas_id: &str,
    label: &str,
    preference: WebBackendPreference,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> u32 {
    let editor_id = host::create_editor(canvas_id, label);
    if editor_id == 0 {
        return 0;
    }
    let Some(canvas) = host::editor_canvas(editor_id) else {
        host::destroy_editor(editor_id);
        return 0;
    };
    let Some(browser_window) = web_sys::window() else {
        host::destroy_editor(editor_id);
        return 0;
    };

    wasm_bindgen_futures::spawn_local(async move {
        if !host::is_editor_live(editor_id) {
            return;
        }
        let PreparedWebGraphics { context, surface } = match init_web_graphics(
            editor_id, &canvas, preference,
        )
        .await
        {
            Ok(prepared) => prepared,
            Err(error) => {
                host::log_error(&format!(
                    "gpui-web-foreign: browser graphics init failed for editor {editor_id}: {error:#}"
                ));
                return;
            }
        };
        if !host::is_editor_live(editor_id) {
            return;
        }

        let (physical_size, logical_size, dpr) =
            initial_canvas_geometry(editor_id, &canvas, &browser_window);
        let max_texture_dimension = context.device.limits().max_texture_dimension_2d.max(1);
        let clamped_w = physical_size.0.clamp(1, max_texture_dimension);
        let clamped_h = physical_size.1.clamp(1, max_texture_dimension);
        if canvas.width() != clamped_w || canvas.height() != clamped_h {
            canvas.set_width(clamped_w);
            canvas.set_height(clamped_h);
        }

        let renderer_config = WgpuSurfaceConfig {
            size: Size {
                width: DevicePixels(clamped_w as i32),
                height: DevicePixels(clamped_h as i32),
            },
            transparent: false,
            preferred_present_mode: None,
        };
        let wgpu_renderer = match WgpuRenderer::new_from_surface(&context, surface, renderer_config)
        {
            Ok(renderer) => renderer,
            Err(error) => {
                host::log_error(&format!(
                    "gpui-web-foreign: WgpuRenderer::new_from_surface failed for editor {editor_id}: {error:#}"
                ));
                return;
            }
        };

        let geometry = InitialWindowGeometry {
            size: logical_size,
            scale: dpr,
            physical: (clamped_w, clamped_h),
            max_texture_dimension,
        };
        let platform = Rc::new(WebForeignPlatform::new(
            editor_id,
            browser_window,
            canvas,
            wgpu_renderer,
            geometry,
        ));
        let platform_ref = Rc::clone(&platform);
        let app = gpui::Application::with_platform(platform);
        let app_cell = app.clone_app_cell();
        let opened_handle = Rc::new(Cell::new(None));
        let opened_handle_clone = Rc::clone(&opened_handle);

        app.run(move |cx: &mut App| {
            match cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: Point::default(),
                        size: logical_size,
                    })),
                    ..Default::default()
                },
                build_root_view,
            ) {
                Ok(handle) => {
                    opened_handle_clone.set(Some(handle.into()));
                }
                Err(error) => {
                    host::log_error(&format!(
                        "gpui-web-foreign: open_window failed for editor {editor_id}: {error:#}"
                    ));
                }
            }
        });

        let Some(window_handle) = opened_handle.get() else {
            return;
        };
        let Some(window_inner) = platform_ref.take_opened_window() else {
            return;
        };
        if !host::is_editor_live(editor_id) {
            if let Ok(mut cx) = app_cell.try_borrow_mut() {
                let _ = cx.update_window(window_handle, |_, window, _| {
                    window.remove_window();
                });
            }
            return;
        }

        let renderer = GpuiWebForeignRenderer {
            inner: window_inner,
            window_handle,
            _app_cell: app_cell,
        };
        host::set_renderer(editor_id, renderer);
    });

    editor_id
}

/// [`ForeignRenderer`] backed by GPUI's `WgpuRenderer` on a page-owned canvas.
///
/// Retains `_app_cell` because [`WebForeignPlatform::run`] executes
/// synchronously and returns control to the browser event loop immediately.
pub struct GpuiWebForeignRenderer {
    inner: Rc<WebForeignWindowInner>,
    window_handle: AnyWindowHandle,
    _app_cell: Rc<AppCell>,
}

impl Drop for GpuiWebForeignRenderer {
    #[allow(clippy::used_underscore_binding)]
    fn drop(&mut self) {
        if let Ok(mut cx) = self._app_cell.try_borrow_mut() {
            let _ = cx.update_window(self.window_handle, |_, window, _| {
                window.remove_window();
            });
        }
    }
}

impl ForeignRenderer for GpuiWebForeignRenderer {
    fn request_frame(&mut self) {
        self.inner
            .request_frame
            .emit(RequestFrameOptions::default());
    }

    fn resize(&mut self, physical: (u32, u32)) {
        let clamped_w = physical.0.clamp(1, self.inner.max_texture_dimension);
        let clamped_h = physical.1.clamp(1, self.inner.max_texture_dimension);
        let dpr = sanitize_dpr(self.inner.browser_window.device_pixel_ratio());
        let dpr_f64 = f64::from(dpr);
        let logical_size = Size {
            width: px((f64::from(clamped_w) / dpr_f64) as f32),
            height: px((f64::from(clamped_h) / dpr_f64) as f32),
        };

        let size_changed = self.inner.last_physical_size.get() != (clamped_w, clamped_h);
        let scale_changed = {
            let mut state = self.inner.state.borrow_mut();
            let scale_changed = (state.scale_factor - dpr).abs() > f32::EPSILON;
            state.bounds.size = logical_size;
            state.scale_factor = dpr;
            scale_changed
        };
        if size_changed {
            self.inner.last_physical_size.set((clamped_w, clamped_h));
            self.inner
                .pending_physical_size
                .set(Some((clamped_w, clamped_h)));
        }
        if size_changed || scale_changed {
            self.inner.resize.emit((logical_size, dpr));
        }
    }

    fn input(&mut self, input: PlatformInput) {
        {
            let mut state = self.inner.state.borrow_mut();
            match &input {
                PlatformInput::MouseDown(event) => {
                    state.mouse_position = event.position;
                    state.modifiers = event.modifiers;
                }
                PlatformInput::MouseUp(event) => {
                    state.mouse_position = event.position;
                    state.modifiers = event.modifiers;
                }
                PlatformInput::MouseMove(event) => {
                    state.mouse_position = event.position;
                    state.modifiers = event.modifiers;
                }
                PlatformInput::MouseExited(event) => {
                    state.mouse_position = event.position;
                    state.modifiers = event.modifiers;
                }
                PlatformInput::ScrollWheel(event) => {
                    state.modifiers = event.modifiers;
                }
                PlatformInput::KeyDown(event) => {
                    state.modifiers = event.keystroke.modifiers;
                }
                PlatformInput::KeyUp(event) => {
                    state.modifiers = event.keystroke.modifiers;
                }
                PlatformInput::ModifiersChanged(event) => {
                    state.modifiers = event.modifiers;
                    state.capslock = event.capslock;
                }
                _ => {}
            }
        }

        let text_to_insert = match &input {
            PlatformInput::KeyDown(event)
                if !event.keystroke.modifiers.control
                    && !event.keystroke.modifiers.platform
                    && !event.keystroke.modifiers.alt =>
            {
                event.keystroke.key_char.clone()
            }
            _ => None,
        };

        let result = self.inner.input.emit_with(input);
        if let Some(text) = text_to_insert
            && result.is_none_or(|res| res.propagate)
        {
            self.inner.with_input_handler(|handler| {
                handler.replace_text_in_range(None, &text);
            });
        }
    }

    fn composition(&mut self, op: CompositionOp) {
        match op {
            CompositionOp::SetMarked(text) => {
                self.inner.with_input_handler(|handler| {
                    handler.replace_and_mark_text_in_range(None, &text, None);
                });
            }
            CompositionOp::Commit(text) => {
                if text.is_empty() {
                    self.inner.with_input_handler(|handler| {
                        handler.unmark_text();
                    });
                } else {
                    self.inner.with_input_handler(|handler| {
                        handler.replace_text_in_range(None, &text);
                    });
                }
            }
        }
    }

    fn set_active(&mut self, active: bool) {
        self.inner.is_active.set(active);
        self.inner.active_status_change.emit(active);
    }

    fn set_hovered(&mut self, hovered: bool) {
        self.inner.is_hovered.set(hovered);
        self.inner.hover_status_change.emit(hovered);
    }
}

type AppMenuActionCallback = Box<dyn FnMut(&dyn Action)>;
type ValidateAppMenuCommandCallback = Box<dyn FnMut(&dyn Action) -> bool>;

#[derive(Default)]
struct WebForeignPlatformCallbacks {
    open_urls: Option<Box<dyn FnMut(Vec<String>)>>,
    quit: Option<Box<dyn FnMut() -> bool>>,
    reopen: Option<Box<dyn FnMut()>>,
    app_menu_action: Option<AppMenuActionCallback>,
    will_open_app_menu: Option<Box<dyn FnMut()>>,
    validate_app_menu_command: Option<ValidateAppMenuCommandCallback>,
    keyboard_layout_change: Option<Box<dyn FnMut()>>,
    thermal_state_change: Option<Box<dyn FnMut()>>,
}

#[derive(Clone, Copy)]
struct InitialWindowGeometry {
    size: Size<Pixels>,
    scale: f32,
    physical: (u32, u32),
    max_texture_dimension: u32,
}

/// GPUI [`Platform`] implementation for a single page-owned foreign canvas.
pub struct WebForeignPlatform {
    browser_window: web_sys::Window,
    canvas: web_sys::HtmlCanvasElement,
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    active_display: Rc<dyn PlatformDisplay>,
    active_window: Rc<RefCell<Option<AnyWindowHandle>>>,
    pending_window: RefCell<Option<WebForeignWindow>>,
    opened_window: RefCell<Option<Rc<WebForeignWindowInner>>>,
    cursor_visible: Cell<bool>,
    last_cursor_css: Cell<&'static str>,
    callbacks: RefCell<WebForeignPlatformCallbacks>,
}

impl WebForeignPlatform {
    fn new(
        editor_id: u32,
        browser_window: web_sys::Window,
        canvas: web_sys::HtmlCanvasElement,
        renderer: WgpuRenderer,
        geometry: InitialWindowGeometry,
    ) -> Self {
        let dispatcher = Arc::new(WebDispatcher::new(browser_window.clone(), true));
        let background_executor = BackgroundExecutor::new(dispatcher.clone());
        let foreground_executor = ForegroundExecutor::new(dispatcher);
        let text_system: Arc<dyn PlatformTextSystem> = Arc::new(
            CosmicTextSystem::new_without_system_fonts(DEFAULT_FONT_FAMILY),
        );
        let active_display: Rc<dyn PlatformDisplay> =
            Rc::new(WebDisplay::new(browser_window.clone()));
        let window = WebForeignWindow::new(
            editor_id,
            browser_window.clone(),
            canvas.clone(),
            Rc::clone(&active_display),
            renderer,
            geometry,
        );

        Self {
            browser_window,
            canvas,
            background_executor,
            foreground_executor,
            text_system,
            active_display,
            active_window: Rc::new(RefCell::new(None)),
            pending_window: RefCell::new(Some(window)),
            opened_window: RefCell::new(None),
            cursor_visible: Cell::new(true),
            last_cursor_css: Cell::new("default"),
            callbacks: RefCell::new(WebForeignPlatformCallbacks::default()),
        }
    }

    fn take_opened_window(&self) -> Option<Rc<WebForeignWindowInner>> {
        self.opened_window.borrow_mut().take()
    }
}

impl Platform for WebForeignPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        Arc::clone(&self.text_system)
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        // The host page drives the browser event loop; invoke launch
        // synchronously while `_app_cell` stays pinned by `GpuiWebForeignRenderer`.
        on_finish_launching();
    }

    fn quit(&self) {
        log::warn!("WebForeignPlatform::quit is not supported in embedded canvases");
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<OsString>) {}

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![Rc::clone(&self.active_display)]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::clone(&self.active_display))
    }

    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn active_window(&self) -> Option<AnyWindowHandle> {
        *self.active_window.borrow()
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> Result<Box<dyn PlatformWindow>> {
        if !matches!(options.kind, WindowKind::Normal) {
            anyhow::bail!(
                "gpui-web-foreign supports only normal embedded windows, got {:?}",
                options.kind
            );
        }
        let window = self
            .pending_window
            .borrow_mut()
            .take()
            .ok_or_else(|| anyhow::anyhow!("foreign canvas window already opened"))?;
        *self.opened_window.borrow_mut() = Some(Rc::clone(&window.inner));
        *self.active_window.borrow_mut() = Some(handle);
        Ok(Box::new(window))
    }

    fn window_appearance(&self) -> WindowAppearance {
        match self
            .browser_window
            .match_media("(prefers-color-scheme: dark)")
        {
            Ok(Some(query)) if query.matches() => WindowAppearance::Dark,
            _ => WindowAppearance::Light,
        }
    }

    fn open_url(&self, url: &str) {
        if let Err(error) = self.browser_window.open_with_url(url) {
            log::warn!("failed to open URL '{url}': {error:?}");
        }
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.callbacks.borrow_mut().open_urls = Some(callback);
    }

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Err(anyhow::anyhow!(
            "prompt_for_paths is not supported in embedded web canvases"
        )));
        rx
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Err(anyhow::anyhow!(
            "prompt_for_new_path is not supported in embedded web canvases"
        )));
        rx
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, _path: &Path) {}

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.callbacks.borrow_mut().quit = Some(callback);
    }

    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().reopen = Some(callback);
    }

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>) {
        self.callbacks.borrow_mut().app_menu_action = Some(callback);
    }

    fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().will_open_app_menu = Some(callback);
    }

    fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        self.callbacks.borrow_mut().validate_app_menu_command = Some(callback);
    }

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().thermal_state_change = Some(callback);
    }

    fn prevent_idle_sleep(&self, reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Err(anyhow::anyhow!(
            "idle sleep prevention for {reason:?} is not supported in embedded web canvases"
        )))
    }

    fn compositor_name(&self) -> &'static str {
        "WebForeign"
    }

    fn app_path(&self) -> Result<PathBuf> {
        Err(anyhow::anyhow!(
            "app_path is not available in embedded web canvases"
        ))
    }

    fn path_for_auxiliary_executable(&self, _name: &str) -> Result<PathBuf> {
        Err(anyhow::anyhow!(
            "path_for_auxiliary_executable is not available in embedded web canvases"
        ))
    }

    fn set_cursor_style(&self, style: CursorStyle) {
        let css_cursor = match style {
            CursorStyle::Arrow => "default",
            CursorStyle::IBeam => "text",
            CursorStyle::Crosshair => "crosshair",
            CursorStyle::ClosedHand => "grabbing",
            CursorStyle::OpenHand => "grab",
            CursorStyle::PointingHand => "pointer",
            CursorStyle::ResizeLeft | CursorStyle::ResizeRight | CursorStyle::ResizeLeftRight => {
                "ew-resize"
            }
            CursorStyle::ResizeUp | CursorStyle::ResizeDown | CursorStyle::ResizeUpDown => {
                "ns-resize"
            }
            CursorStyle::ResizeUpLeftDownRight => "nesw-resize",
            CursorStyle::ResizeUpRightDownLeft => "nwse-resize",
            CursorStyle::ResizeColumn => "col-resize",
            CursorStyle::ResizeRow => "row-resize",
            CursorStyle::IBeamCursorForVerticalLayout => "vertical-text",
            CursorStyle::OperationNotAllowed => "not-allowed",
            CursorStyle::DragLink => "alias",
            CursorStyle::DragCopy => "copy",
            CursorStyle::ContextualMenu => "context-menu",
        };
        self.last_cursor_css.set(css_cursor);
        if self.cursor_visible.get() {
            let _ = self.canvas.style().set_property("cursor", css_cursor);
        }
    }

    fn hide_cursor_until_mouse_moves(&self) {
        if self.cursor_visible.replace(false) {
            let _ = self.canvas.style().set_property("cursor", "none");
        }
    }

    fn is_cursor_visible(&self) -> bool {
        self.cursor_visible.get()
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        None
    }

    fn write_to_clipboard(&self, _item: ClipboardItem) {}

    fn write_credentials(&self, _url: &str, _username: &str, _password: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow::anyhow!(
            "credential storage is not available on the web"
        )))
    }

    fn read_credentials(&self, _url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }

    fn delete_credentials(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Err(anyhow::anyhow!(
            "credential storage is not available on the web"
        )))
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(WebKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.callbacks.borrow_mut().keyboard_layout_change = Some(callback);
    }
}

struct WebForeignWindowMutableState {
    bounds: Bounds<Pixels>,
    scale_factor: f32,
    mouse_position: Point<Pixels>,
    modifiers: Modifiers,
    capslock: Capslock,
}

struct WebForeignWindowInner {
    editor_id: u32,
    browser_window: web_sys::Window,
    canvas: web_sys::HtmlCanvasElement,
    renderer: RefCell<WgpuRenderer>,
    sprite_atlas: Arc<dyn PlatformAtlas>,
    supports_dual_source_blending: bool,
    max_texture_dimension: u32,
    state: RefCell<WebForeignWindowMutableState>,
    input_handler: RefCell<Option<PlatformInputHandler>>,
    is_active: Cell<bool>,
    is_hovered: Cell<bool>,
    last_physical_size: Cell<(u32, u32)>,
    pending_physical_size: Cell<Option<(u32, u32)>>,
    request_frame: CallbackSlot<RequestFrameOptions>,
    input: CallbackSlot<PlatformInput, DispatchEventResult>,
    active_status_change: CallbackSlot<bool>,
    visibility_change: CallbackSlot<WindowVisibility>,
    hover_status_change: CallbackSlot<bool>,
    resize: CallbackSlot<(Size<Pixels>, f32)>,
    moved: CallbackSlot<()>,
    should_close: CallbackSlot<(), bool>,
    hit_test_window_control: CallbackSlot<(), Option<WindowControlArea>>,
    close: RefCell<Option<Box<dyn FnOnce()>>>,
    appearance_changed: CallbackSlot<()>,
}

impl WebForeignWindowInner {
    fn with_input_handler<R>(&self, f: impl FnOnce(&mut PlatformInputHandler) -> R) -> Option<R> {
        let mut handler = self.input_handler.borrow_mut().take()?;
        let result = f(&mut handler);
        let mut slot = self.input_handler.borrow_mut();
        if slot.is_none() {
            *slot = Some(handler);
        }
        Some(result)
    }
}

/// GPUI [`PlatformWindow`] backed by a page-owned `<canvas>` element.
pub struct WebForeignWindow {
    inner: Rc<WebForeignWindowInner>,
    display: Rc<dyn PlatformDisplay>,
}

impl WebForeignWindow {
    fn new(
        editor_id: u32,
        browser_window: web_sys::Window,
        canvas: web_sys::HtmlCanvasElement,
        display: Rc<dyn PlatformDisplay>,
        renderer: WgpuRenderer,
        geometry: InitialWindowGeometry,
    ) -> Self {
        let sprite_atlas: Arc<dyn PlatformAtlas> = Arc::clone(renderer.sprite_atlas()) as _;
        let supports_dual_source_blending = renderer.supports_dual_source_blending();
        let inner = Rc::new(WebForeignWindowInner {
            editor_id,
            browser_window,
            canvas,
            renderer: RefCell::new(renderer),
            sprite_atlas,
            supports_dual_source_blending,
            max_texture_dimension: geometry.max_texture_dimension,
            state: RefCell::new(WebForeignWindowMutableState {
                bounds: Bounds {
                    origin: Point::default(),
                    size: geometry.size,
                },
                scale_factor: geometry.scale,
                mouse_position: Point::default(),
                modifiers: Modifiers::default(),
                capslock: Capslock::default(),
            }),
            input_handler: RefCell::new(None),
            is_active: Cell::new(true),
            is_hovered: Cell::new(false),
            last_physical_size: Cell::new(geometry.physical),
            pending_physical_size: Cell::new(None),
            request_frame: CallbackSlot::new(),
            input: CallbackSlot::new(),
            active_status_change: CallbackSlot::new(),
            visibility_change: CallbackSlot::new(),
            hover_status_change: CallbackSlot::new(),
            resize: CallbackSlot::new(),
            moved: CallbackSlot::new(),
            should_close: CallbackSlot::new(),
            hit_test_window_control: CallbackSlot::new(),
            close: RefCell::new(None),
            appearance_changed: CallbackSlot::new(),
        });
        Self { inner, display }
    }
}

impl raw_window_handle::HasWindowHandle for WebForeignWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::Unavailable)
    }
}

impl raw_window_handle::HasDisplayHandle for WebForeignWindow {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Ok(raw_window_handle::DisplayHandle::web())
    }
}

impl PlatformWindow for WebForeignWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.inner.state.borrow().bounds
    }

    fn is_maximized(&self) -> bool {
        false
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.inner.state.borrow().bounds.size
    }

    fn resize(&mut self, _size: Size<Pixels>) {
        // Host owns the page canvas CSS geometry (contract §3.3).
    }

    fn scale_factor(&self) -> f32 {
        self.inner.state.borrow().scale_factor
    }

    fn appearance(&self) -> WindowAppearance {
        match self
            .inner
            .browser_window
            .match_media("(prefers-color-scheme: dark)")
        {
            Ok(Some(query)) if query.matches() => WindowAppearance::Dark,
            _ => WindowAppearance::Light,
        }
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::clone(&self.display))
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.inner.state.borrow().mouse_position
    }

    fn modifiers(&self) -> Modifiers {
        self.inner.state.borrow().modifiers
    }

    fn capslock(&self) -> Capslock {
        self.inner.state.borrow().capslock
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        *self.inner.input_handler.borrow_mut() = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.inner.input_handler.borrow_mut().take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.inner.is_active.get()
    }

    fn visibility(&self) -> WindowVisibility {
        WindowVisibility::Visible
    }

    fn is_hovered(&self) -> bool {
        self.inner.is_hovered.get()
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, _title: &str) {}

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}

    fn zoom(&self) {}

    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        false
    }

    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        // Capture only the numeric editor ID so the window invalidator cannot
        // form an `Rc` cycle with `WebForeignWindowInner`.
        let editor_id = self.inner.editor_id;
        Some(Rc::new(move || {
            host::wake_editor_frame(editor_id);
        }))
    }

    fn schedule_frame(&self) {
        host::wake_editor_frame(self.inner.editor_id);
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.inner.request_frame.set(callback);
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.inner.input.set(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.inner.active_status_change.set(callback);
    }

    fn on_visibility_change(&self, callback: Box<dyn FnMut(WindowVisibility)>) {
        self.inner.visibility_change.set(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.inner.hover_status_change.set(callback);
    }

    fn on_resize(&self, mut callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.inner
            .resize
            .set(move |(size, scale)| callback(size, scale));
    }

    fn on_moved(&self, mut callback: Box<dyn FnMut()>) {
        self.inner.moved.set(move |()| callback());
    }

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn on_should_close(&self, mut callback: Box<dyn FnMut() -> bool>) {
        self.inner.should_close.set(move |()| callback());
    }

    fn on_hit_test_window_control(
        &self,
        mut callback: Box<dyn FnMut() -> Option<WindowControlArea>>,
    ) {
        self.inner.hit_test_window_control.set(move |()| callback());
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        *self.inner.close.borrow_mut() = Some(callback);
    }

    fn on_appearance_changed(&self, mut callback: Box<dyn FnMut()>) {
        self.inner.appearance_changed.set(move |()| callback());
    }

    fn draw(&self, scene: &Scene) {
        if let Some((width, height)) = self.inner.pending_physical_size.take() {
            let width = width.clamp(1, self.inner.max_texture_dimension);
            let height = height.clamp(1, self.inner.max_texture_dimension);
            if self.inner.canvas.width() != width || self.inner.canvas.height() != height {
                self.inner.canvas.set_width(width);
                self.inner.canvas.set_height(height);
            }
            if let Ok(mut renderer) = self.inner.renderer.try_borrow_mut() {
                renderer.update_drawable_size(Size {
                    width: DevicePixels(width as i32),
                    height: DevicePixels(height as i32),
                });
            } else {
                self.inner.pending_physical_size.set(Some((width, height)));
            }
        }
        if let Ok(mut renderer) = self.inner.renderer.try_borrow_mut() {
            renderer.draw(scene);
        }
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        Arc::clone(&self.inner.sprite_atlas)
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        self.inner.supports_dual_source_blending
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.inner
            .renderer
            .try_borrow()
            .ok()
            .map(|renderer| renderer.gpu_specs())
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}

    fn request_decorations(&self, _decorations: WindowDecorations) {}

    fn show_window_menu(&self, _position: Point<Pixels>) {}

    fn start_window_move(&self) {}

    fn start_window_resize(&self, _edge: ResizeEdge) {}

    fn window_decorations(&self) -> Decorations {
        Decorations::Server
    }

    fn set_app_id(&mut self, _app_id: &str) {}

    fn window_controls(&self) -> WindowControls {
        WindowControls {
            fullscreen: false,
            maximize: false,
            minimize: false,
            window_menu: false,
        }
    }

    fn set_client_inset(&self, _inset: Pixels) {}
}
