use super::super::AuDisplay;
use super::PENDING_VIEW;
use super::au_raw_window::AuRawWindow;
use super::fallback_atlas::FallbackAtlas;
use crate::helpers::{nslog, nslog_verbose};
use crate::params::AuParameterTree;
use gpui::{
    AnyWindowHandle, Bounds, Capslock, DevicePixels, DispatchEventResult, GpuSpecs, Modifiers,
    Pixels, PlatformAtlas, PlatformDisplay, PlatformInput, PlatformInputHandler, PlatformWindow,
    Point, PromptButton, PromptLevel, RequestFrameOptions, Scene, Size, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowControlArea, WindowParams, WindowVisibility,
    px, size,
};
use gpui_foreign_parent::{CallbackSlot, FrameThrottle, ResizeDebounce, TransitionCell};
use gpui_wgpu::{GpuContext, WgpuContext, WgpuRenderer, WgpuSurfaceConfig};
use objc::{class, msg_send, runtime::Object, sel, sel_impl};
use raw_window_handle::{
    AppKitDisplayHandle, AppKitWindowHandle, HasDisplayHandle, HasWindowHandle,
};
use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    ptr::NonNull,
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

thread_local! {
    /// Main-thread shared `GpuContext` held via `Weak` so all live AU plugin
    /// instances in the host DAW share one Metal `wgpu::Device`, `wgpu::Queue`,
    /// and `wgpu::Instance`, and cleanly drop them when the last instance closes.
    static SHARED_AU_GPU_CONTEXT: RefCell<Weak<RefCell<Option<WgpuContext>>>> =
        const { RefCell::new(Weak::new()) };
}

pub(crate) fn shared_au_gpu_context() -> GpuContext {
    SHARED_AU_GPU_CONTEXT.with(|slot| {
        if let Some(existing) = slot.borrow().upgrade() {
            let device_lost = existing
                .borrow()
                .as_ref()
                .is_some_and(WgpuContext::device_lost);
            if !device_lost {
                return existing;
            }
        }
        let created: GpuContext = Rc::new(RefCell::new(None));
        *slot.borrow_mut() = Rc::downgrade(&created);
        created
    })
}

fn sanitize_geometry(width: f32, height: f32, scale: f32) -> Option<(f32, f32, f32)> {
    if !width.is_finite()
        || !height.is_finite()
        || !scale.is_finite()
        || width <= 0.0
        || height <= 0.0
        || scale <= 0.0
    {
        return None;
    }
    Some((width, height, scale))
}

fn drawable_pixels(width: f32, height: f32, scale: f32) -> (i32, i32) {
    let pixel_w = ((f64::from(width) * f64::from(scale)).round() as i32).max(1);
    let pixel_h = ((f64::from(height) * f64::from(scale)).round() as i32).max(1);
    (pixel_w, pixel_h)
}

fn previous_utf16_code_point_start(caret: usize, suffix: &str) -> usize {
    suffix.chars().last().map_or(caret, |character| {
        caret.saturating_sub(character.len_utf16())
    })
}

pub(crate) struct AuWindow {
    /// The `NSView` we render into (owned by the Swift `AUViewController`)
    pub(super) view: *mut Object,
    pub(super) bounds: Cell<Bounds<Pixels>>,
    pub(super) scale_factor: Cell<f32>,
    pub(super) input_handler: RefCell<Option<PlatformInputHandler>>,
    pub(crate) request_frame_callback: CallbackSlot<RequestFrameOptions>,
    pub(super) input_callback: CallbackSlot<PlatformInput, DispatchEventResult>,
    active: TransitionCell,
    hovered: TransitionCell,
    pub(super) resize_callback: CallbackSlot<(Size<Pixels>, f32)>,
    pub(super) moved_callback: CallbackSlot<()>,
    pub(super) should_close_callback: CallbackSlot<(), bool>,
    pub(super) hit_test_callback: CallbackSlot<(), Option<WindowControlArea>>,
    pub(super) close_callback: RefCell<Option<Box<dyn FnOnce()>>>,
    pub(super) appearance_changed_callback: CallbackSlot<()>,
    pub(super) mouse_position: Cell<Point<Pixels>>,
    pub(super) modifiers: Cell<Modifiers>,
    pub(super) renderer: RefCell<Option<WgpuRenderer>>,
    /// Cached atlas handle populated when `renderer` initializes so
    /// `sprite_atlas()` never borrows `renderer` on the hot paint path.
    sprite_atlas: RefCell<Option<Arc<dyn PlatformAtlas>>>,
    /// Shared GPU context (process-wide `Weak`-backed main-thread singleton),
    /// consumed by deferred renderer construction so multiple AU instances
    /// share one Metal device/queue.
    gpu_context: GpuContext,
    /// Deferred wgpu construction args. `AuWindow::new` runs on the plugin
    /// main thread during AU instantiation, so it only attaches the cheap
    /// `CAMetalLayer` and stashes these; the blocking `WgpuRenderer::new`
    /// runs lazily from `ensure_renderer_initialized()` on the first frame.
    /// (`AppKit` surface creation is main-thread-affine, so a background
    /// thread cannot safely take this work instead.)
    pending_gpu_init: Cell<Option<PendingGpuInit>>,
    /// Debounced wgpu surface reconfiguration (contract §§5–6).
    surface_debounce: ResizeDebounce<Size<DevicePixels>>,
    /// Host-pump frame-request throttle (contract §6).
    frame_throttle: FrameThrottle,
    /// Dirty flag gating `request_frame()` so idle `CVDisplayLink` ticks
    /// return immediately in O(1) instead of unconditionally pumping GPUI.
    needs_render: AtomicBool,
    /// Last `AuParameterTree::change_generation()` observed by a rendered frame.
    last_param_generation: Cell<u64>,
    /// Frames dropped because the renderer was busy (`try_borrow_mut` failed).
    dropped_frames: AtomicUsize,
    /// Per-window bounded fallback atlas used before wgpu initialization or under contention.
    fallback_atlas: Arc<FallbackAtlas>,
    /// Shared host parameter bridge (`AUParameterTree` analogue), also held on `AuContext`
    /// so audio/automation threads can access parameters without touching `!Send` `AuWindow`.
    parameters: Arc<AuParameterTree>,
}

/// Deferred arguments for lazy wgpu renderer construction.
#[derive(Clone, Copy)]
struct PendingGpuInit {
    ns_view: *mut c_void,
    size: Size<DevicePixels>,
}

impl AuWindow {
    /// Create a new AU window that renders into the `NSView` from `PENDING_VIEW`,
    /// sharing `gpu_context` across live AU plugin instances.
    ///
    /// The `NSView` must have been set in the `PENDING_VIEW` thread-local by
    /// `gpui_au_create` before calling `app.run()` / `open_window()`.
    pub(crate) fn with_parameters_and_gpu_context(
        _handle: AnyWindowHandle,
        _params: WindowParams,
        parameters: Arc<AuParameterTree>,
        gpu_context: GpuContext,
    ) -> Self {
        nslog_verbose(b"SOTF AuWindow::new: entry");

        let view_info = PENDING_VIEW.with(|pv| pv.borrow_mut().take());
        let (ns_view, width, height, scale) = if let Some(info) = view_info {
            nslog_verbose(b"SOTF AuWindow::new: PENDING_VIEW found");
            let width = if info.width.is_finite() && info.width > 0.0 {
                info.width
            } else {
                600.0
            };
            let height = if info.height.is_finite() && info.height > 0.0 {
                info.height
            } else {
                400.0
            };
            let scale = if info.scale.is_finite() && info.scale > 0.0 {
                info.scale
            } else {
                2.0
            };
            (info.ns_view, width, height, scale)
        } else {
            nslog_verbose(b"SOTF AuWindow::new: No PENDING_VIEW -- creating without renderer");
            return Self::without_view_with_parameters_and_gpu_context(parameters, gpu_context);
        };

        // Configure the NSView with a CAMetalLayer for wgpu rendering.
        // This is cheap and stays on the instantiation path; the blocking
        // wgpu device/surface creation is deferred to the first frame.
        nslog_verbose(b"SOTF AuWindow::new: setting up CAMetalLayer");
        // SAFETY: `ns_view` is the non-null view stashed by
        // `gpui_au_create`; `CAMetalLayer` setup follows AppKit conventions.
        unsafe {
            let _: () = msg_send![ns_view, setWantsLayer: true];

            // Create a CAMetalLayer and set it as the view's layer
            let metal_layer: *mut Object = msg_send![class!(CAMetalLayer), layer];
            let _: () =
                msg_send![metal_layer, setContentsScale: scale as core_graphics::base::CGFloat];
            // Match the view's bounds
            let view_bounds: core_graphics::geometry::CGRect = msg_send![ns_view, bounds];
            let _: () = msg_send![metal_layer, setFrame: view_bounds];
            let _: () = msg_send![ns_view, setLayer: metal_layer];
        }

        // Defer the blocking wgpu device/surface creation to the first frame
        // (see `ensure_renderer_initialized`): AU instantiation must return
        // to the host quickly with only the placeholder layer in place.
        let (pixel_w, pixel_h) = drawable_pixels(width, height, scale);

        let initial_param_generation = parameters.change_generation();

        Self {
            view: ns_view,
            bounds: Cell::new(Bounds {
                origin: Default::default(),
                size: size(px(width), px(height)),
            }),
            scale_factor: Cell::new(scale),
            input_handler: RefCell::new(None),
            request_frame_callback: CallbackSlot::new(),
            input_callback: CallbackSlot::new(),
            active: TransitionCell::new(true),
            hovered: TransitionCell::new(false),
            resize_callback: CallbackSlot::new(),
            moved_callback: CallbackSlot::new(),
            should_close_callback: CallbackSlot::new(),
            hit_test_callback: CallbackSlot::new(),
            close_callback: RefCell::new(None),
            appearance_changed_callback: CallbackSlot::new(),
            mouse_position: Cell::new(Point::default()),
            modifiers: Cell::new(Modifiers::default()),
            renderer: RefCell::new(None),
            sprite_atlas: RefCell::new(None),
            gpu_context,
            pending_gpu_init: Cell::new(Some(PendingGpuInit {
                ns_view: ns_view.cast::<c_void>(),
                size: size(DevicePixels(pixel_w), DevicePixels(pixel_h)),
            })),
            surface_debounce: ResizeDebounce::default(),
            frame_throttle: FrameThrottle::default(),
            needs_render: AtomicBool::new(true),
            last_param_generation: Cell::new(initial_param_generation),
            dropped_frames: AtomicUsize::new(0),
            fallback_atlas: Arc::new(FallbackAtlas::new()),
            parameters,
        }
    }

    /// Window without a host view (no `PENDING_VIEW`): placeholder bounds and
    /// no renderer. Drawing falls back to the per-window bounded CPU atlas stub
    /// and all surface work is skipped until a view arrives via `handle_resize`.
    #[cfg(test)]
    pub(crate) fn without_view_with_parameters(parameters: Arc<AuParameterTree>) -> Self {
        Self::without_view_with_parameters_and_gpu_context(parameters, shared_au_gpu_context())
    }

    fn without_view_with_parameters_and_gpu_context(
        parameters: Arc<AuParameterTree>,
        gpu_context: GpuContext,
    ) -> Self {
        let initial_param_generation = parameters.change_generation();
        Self {
            view: std::ptr::null_mut(),
            bounds: Cell::new(Bounds {
                origin: Default::default(),
                size: size(px(600.0), px(400.0)),
            }),
            scale_factor: Cell::new(2.0),
            input_handler: RefCell::new(None),
            request_frame_callback: CallbackSlot::new(),
            input_callback: CallbackSlot::new(),
            active: TransitionCell::new(true),
            hovered: TransitionCell::new(false),
            resize_callback: CallbackSlot::new(),
            moved_callback: CallbackSlot::new(),
            should_close_callback: CallbackSlot::new(),
            hit_test_callback: CallbackSlot::new(),
            close_callback: RefCell::new(None),
            appearance_changed_callback: CallbackSlot::new(),
            mouse_position: Cell::new(Point::default()),
            modifiers: Cell::new(Modifiers::default()),
            renderer: RefCell::new(None),
            sprite_atlas: RefCell::new(None),
            gpu_context,
            pending_gpu_init: Cell::new(None),
            surface_debounce: ResizeDebounce::default(),
            frame_throttle: FrameThrottle::default(),
            needs_render: AtomicBool::new(true),
            last_param_generation: Cell::new(initial_param_generation),
            dropped_frames: AtomicUsize::new(0),
            fallback_atlas: Arc::new(FallbackAtlas::new()),
            parameters,
        }
    }

    /// Mark the window dirty so the next `CVDisplayLink` tick renders a frame.
    pub(crate) fn mark_dirty(&self) {
        self.needs_render.store(true, Ordering::Release);
    }

    pub(crate) fn parameters_arc(&self) -> Arc<AuParameterTree> {
        Arc::clone(&self.parameters)
    }

    /// Construct the wgpu renderer on first use, not on the AU instantiation
    /// path. No-op once initialized, when there is no host view, or when a
    /// previous attempt already consumed the deferred args (a later
    /// `handle_resize` re-arms the attempt with the newest size).
    fn ensure_renderer_initialized(&self) {
        if self.view.is_null() {
            return;
        }
        let already_initialized = self
            .renderer
            .try_borrow()
            .is_ok_and(|renderer| renderer.is_some());
        if already_initialized {
            return;
        }
        let Some(pending) = self.pending_gpu_init.take() else {
            return;
        };
        nslog_verbose(b"SOTF AuWindow: lazy wgpu renderer init");
        // Create a lightweight raw window handle for WgpuRenderer::new().
        // WgpuRenderer::new handles instance + surface creation internally and
        // reuses the shared `WgpuContext` once the first AU window creates it.
        let raw_window = AuRawWindow {
            ns_view: pending.ns_view,
        };
        // `preferred_present_mode: None` selects `PresentMode::Fifo`
        // (VSync) in the renderer's surface setup, so frames stay paced by
        // the display link instead of free-running.
        let config = WgpuSurfaceConfig {
            size: pending.size,
            transparent: false,
            preferred_present_mode: None,
        };
        match WgpuRenderer::new(Rc::clone(&self.gpu_context), &raw_window, config, None) {
            Ok(renderer) => {
                nslog_verbose(b"SOTF AuWindow: lazy wgpu renderer created OK");
                *self.sprite_atlas.borrow_mut() = Some(renderer.sprite_atlas().clone());
                if let Ok(mut slot) = self.renderer.try_borrow_mut() {
                    *slot = Some(renderer);
                }
            }
            Err(e) => {
                let msg = format!("SOTF AuWindow: lazy wgpu renderer FAILED: {e:#}");
                nslog(msg.as_bytes());
            }
        }
    }

    /// Attempt a surface reconfigure without blocking: returns false when
    /// there is no renderer yet or a reentrant borrow is active. The realtime
    /// path must never wait on the GPU.
    fn try_reconfigure_surface(&self, drawable: Size<DevicePixels>) -> bool {
        let Ok(mut slot) = self.renderer.try_borrow_mut() else {
            return false;
        };
        let Some(renderer) = slot.as_mut() else {
            return false;
        };
        renderer.update_drawable_size(drawable);
        true
    }

    /// Apply a new drawable size to the wgpu surface.
    ///
    /// The expensive `surface.configure` is debounced through the shared
    /// policy; a size that arrives inside the window is stashed and picked
    /// up by `apply_pending_surface_size()` on the next drawn frame, so the
    /// surface always converges to the latest host size.
    fn reconfigure_surface(&self, drawable: Size<DevicePixels>) {
        self.surface_debounce
            .submit(drawable, |size| self.try_reconfigure_surface(size));
    }

    /// Apply a debounced resize ahead of drawing, if one is pending and the
    /// debounce window has elapsed. Returns `true` when a surface resize was
    /// applied.
    fn apply_pending_surface_size(&self) -> bool {
        let mut applied = false;
        self.surface_debounce.poll(|size| {
            applied = self.try_reconfigure_surface(size);
            applied
        });
        applied
    }

    /// Request a frame render (called from Swift via FFI)
    pub fn request_frame(&self) {
        // Drain pending parameter observers on the host main thread before any
        // idle/callback/throttle early returns so display-link ticks always
        // deliver audio-thread updates promptly.
        if self.parameters.has_pending_observers() {
            self.parameters.poll_observers();
        }

        // Converge a debounced surface resize once its window elapses; an
        // applied surface reconfigure always requires a redraw.
        if self.apply_pending_surface_size() {
            self.mark_dirty();
        }

        let param_gen = self.parameters.change_generation();
        let params_changed = param_gen != self.last_param_generation.get();
        if !self.needs_render.load(Ordering::Acquire) && !params_changed {
            return;
        }

        // Wait until GPUI has installed a frame callback before consuming
        // dirty state or throttle budget.
        if !self.request_frame_callback.is_set() {
            return;
        }

        // Coalesce CVDisplayLink overdrive: ticks arriving faster than the
        // throttle interval are counted and dropped instead of queueing
        // redundant GPUI frame work. Dirty stays armed for the next eligible tick.
        if !self.frame_throttle.should_forward() {
            return;
        }

        // Clear dirty BEFORE invoking the callback so animations and GPUI
        // `schedule_frame()` calls during the frame re-arm `needs_render` for
        // the next display-link tick.
        self.needs_render.store(false, Ordering::Release);
        self.last_param_generation.set(param_gen);
        self.request_frame_callback
            .emit(RequestFrameOptions::default());
    }

    /// Update host focus state and notify GPUI only on a transition.
    pub fn update_active_status(&self, is_active: bool) {
        if self.active.get() != is_active {
            self.mark_dirty();
            self.active.update(is_active);
        }
    }

    /// Update pointer-in-view state and notify GPUI only on a transition.
    pub fn update_hover_status(&self, is_hovered: bool) {
        if self.hovered.get() != is_hovered {
            self.mark_dirty();
            self.hovered.update(is_hovered);
        }
    }

    /// Handle resize from the host (called from Swift via FFI)
    pub fn handle_resize(&self, width: f32, height: f32, scale: f32) {
        let Some((width, height, scale)) = sanitize_geometry(width, height, scale) else {
            return;
        };
        let new_size = size(px(width), px(height));
        self.bounds.set(Bounds {
            origin: Default::default(),
            size: new_size,
        });
        self.scale_factor.set(scale);

        // Update Metal layer scale and frame
        if !self.view.is_null() {
            // SAFETY: `view` is null-checked and live; `layer` messaging
            // uses valid selectors with matching argument types.
            unsafe {
                let layer: *mut Object = msg_send![self.view, layer];
                let _: () =
                    msg_send![layer, setContentsScale: scale as core_graphics::base::CGFloat];
                let new_frame = core_graphics::geometry::CGRect {
                    origin: core_graphics::geometry::CGPoint { x: 0.0, y: 0.0 },
                    size: core_graphics::geometry::CGSize {
                        width: f64::from(width),
                        height: f64::from(height),
                    },
                };
                let _: () = msg_send![layer, setFrame: new_frame];
            }
        }

        // Update wgpu surface (debounced; bounds/layer/callback above already
        // track the newest host size immediately).
        let (pixel_w, pixel_h) = drawable_pixels(width, height, scale);
        let drawable = size(DevicePixels(pixel_w), DevicePixels(pixel_h));
        if !self.view.is_null()
            && self
                .renderer
                .try_borrow()
                .is_ok_and(|renderer| renderer.is_none())
        {
            // No renderer yet (lazy init pending or a previous attempt
            // failed): refresh the deferred args so the next frame builds
            // the surface at the newest size.
            self.pending_gpu_init.set(Some(PendingGpuInit {
                ns_view: self.view.cast::<c_void>(),
                size: drawable,
            }));
        }
        self.reconfigure_surface(drawable);
        self.mark_dirty();

        // Fire resize callback
        self.resize_callback.emit((new_size, scale));
    }

    /// Dispatch a mouse event (called from Swift via FFI)
    pub fn dispatch_input(&self, event: PlatformInput) {
        self.mark_dirty();
        // Update tracked mouse position for MouseMove/Down/Up
        match &event {
            PlatformInput::MouseDown(e) => {
                self.mouse_position.set(e.position);
                self.modifiers.set(e.modifiers);
            }
            PlatformInput::MouseUp(e) => {
                self.mouse_position.set(e.position);
                self.modifiers.set(e.modifiers);
            }
            PlatformInput::MouseMove(e) => {
                self.mouse_position.set(e.position);
                self.modifiers.set(e.modifiers);
            }
            PlatformInput::ScrollWheel(e) => self.modifiers.set(e.modifiers),
            PlatformInput::KeyDown(e) => self.modifiers.set(e.keystroke.modifiers),
            PlatformInput::KeyUp(e) => self.modifiers.set(e.keystroke.modifiers),
            _ => {}
        }

        // The dispatch result is informational; embedded input has no
        // further propagation target.
        let _ = self.input_callback.emit_with(event);
    }

    pub fn insert_text(&self, text: &str) {
        self.mark_dirty();
        if let Some(handler) = self.input_handler.borrow_mut().as_mut() {
            handler.replace_text_in_range(None, text);
        }
    }

    pub fn set_marked_text(&self, text: &str, selected_location: usize, selected_length: usize) {
        self.mark_dirty();
        if let Some(handler) = self.input_handler.borrow_mut().as_mut() {
            let text_len = text.encode_utf16().count();
            let start = selected_location.min(text_len);
            let end = start.saturating_add(selected_length).min(text_len);
            handler.replace_and_mark_text_in_range(None, text, Some(start..end));
        }
    }

    pub fn unmark_text(&self) {
        self.mark_dirty();
        if let Some(handler) = self.input_handler.borrow_mut().as_mut() {
            handler.unmark_text();
        }
    }

    pub fn delete_backward(&self) {
        self.mark_dirty();
        if let Some(handler) = self.input_handler.borrow_mut().as_mut()
            && let Some(selection) = handler.selected_text_range(true)
        {
            let start = if selection.range.is_empty() {
                let caret = selection.range.start;
                let mut adjusted = None;
                handler
                    .text_for_range(caret.saturating_sub(2)..caret, &mut adjusted)
                    .map_or_else(
                        || caret.saturating_sub(1),
                        |suffix| previous_utf16_code_point_start(caret, &suffix),
                    )
            } else {
                selection.range.start
            };
            handler.replace_text_in_range(Some(start..selection.range.end), "");
        }
    }

    /// Frames dropped because the renderer was busy when `draw` ran.
    pub fn dropped_frames(&self) -> usize {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// `CVDisplayLink` ticks coalesced by the frame-request throttle.
    pub fn coalesced_frames(&self) -> usize {
        self.frame_throttle.coalesced()
    }

    /// Number of parameters in the plugin's parameter tree.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn parameter_count(&self) -> usize {
        self.parameters.parameter_count()
    }

    /// Current value of a parameter, or `None` for an unknown id.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn parameter_value(&self, id: u32) -> Option<f32> {
        self.parameters.get_value(id)
    }

    /// Store a clamped parameter value. Returns false for an unknown id.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_parameter_value(&self, id: u32, value: f32) -> bool {
        self.parameters.set_value(id, value).is_ok()
    }

    /// Register a host parameter. Returns false on duplicate ids or
    /// invalid ranges.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn register_parameter(
        &self,
        id: u32,
        name: &str,
        min_value: f32,
        max_value: f32,
        default_value: f32,
    ) -> bool {
        self.parameters
            .add_parameter(id, name, min_value, max_value, default_value)
            .is_ok()
    }

    /// Serialize the plugin state (`fullState` analogue).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn capture_plugin_state(&self) -> Vec<u8> {
        self.parameters.capture_state()
    }

    /// Restore plugin state. Returns false on a corrupt payload.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn restore_plugin_state(&self, bytes: &[u8]) -> bool {
        self.parameters.restore_state(bytes).is_ok()
    }
}

impl HasWindowHandle for AuWindow {
    fn window_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError>
    {
        let view = NonNull::new(self.view.cast::<c_void>())
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        let handle = AppKitWindowHandle::new(view);
        // SAFETY: `view` is a non-null live `NSView` for the borrowed
        // lifetime; the handle only names it for surface creation.
        let raw = unsafe { raw_window_handle::WindowHandle::borrow_raw(handle.into()) };
        Ok(raw)
    }
}

impl HasDisplayHandle for AuWindow {
    fn display_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError>
    {
        let handle = AppKitDisplayHandle::new();
        // SAFETY: the AppKit display handle is a process-global unit value
        // with no lifetime obligations beyond the borrow.
        let raw = unsafe { raw_window_handle::DisplayHandle::borrow_raw(handle.into()) };
        Ok(raw)
    }
}

impl PlatformWindow for AuWindow {
    fn visibility(&self) -> WindowVisibility {
        // The host drives presentation; the embedded view is treated as
        // presented whenever it requests frames.
        WindowVisibility::Visible
    }

    fn on_visibility_change(&self, _callback: Box<dyn FnMut(WindowVisibility)>) {}

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    fn is_maximized(&self) -> bool {
        false
    }

    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Windowed(self.bounds.get())
    }

    fn content_size(&self) -> Size<Pixels> {
        self.bounds.get().size
    }

    fn resize(&mut self, _size: Size<Pixels>) {
        // Resize is driven externally by the host via handle_resize
    }

    fn scale_factor(&self) -> f32 {
        self.scale_factor.get()
    }

    fn appearance(&self) -> WindowAppearance {
        if self.view.is_null() {
            return WindowAppearance::Light;
        }
        // SAFETY: `view` and every derived object are null-checked, so
        // only live objects are messaged; unknown states fall back to Light.
        unsafe {
            let effective: *mut Object = msg_send![self.view, effectiveAppearance];
            if effective.is_null() {
                return WindowAppearance::Light;
            }
            let name: *mut Object = msg_send![effective, name];
            if name.is_null() {
                return WindowAppearance::Light;
            }
            if crate::helpers::is_dark_aqua_appearance_name(name) {
                WindowAppearance::Dark
            } else {
                WindowAppearance::Light
            }
        }
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::new(AuDisplay::main()))
    }

    fn mouse_position(&self) -> Point<Pixels> {
        self.mouse_position.get()
    }

    fn modifiers(&self) -> Modifiers {
        self.modifiers.get()
    }

    fn capslock(&self) -> Capslock {
        Capslock { on: false }
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        *self.input_handler.borrow_mut() = Some(input_handler);
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.input_handler.borrow_mut().take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<futures::channel::oneshot::Receiver<usize>> {
        // No prompt support in AU extensions
        None
    }

    fn activate(&self) {}

    fn is_active(&self) -> bool {
        self.active.get()
    }

    fn is_hovered(&self) -> bool {
        self.hovered.get()
    }

    fn set_title(&mut self, _title: &str) {}

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_background_appearance(&self, _background_appearance: WindowBackgroundAppearance) {}

    fn minimize(&self) {}
    fn zoom(&self) {}
    fn toggle_fullscreen(&self) {}

    fn is_fullscreen(&self) -> bool {
        false
    }

    fn schedule_frame(&self) {
        self.mark_dirty();
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.request_frame_callback.set(callback);
        self.mark_dirty();
    }

    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.input_callback.set(callback);
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.active.on_change(callback);
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.hovered.on_change(callback);
    }

    fn on_resize(&self, mut callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.resize_callback
            .set(move |(size, scale)| callback(size, scale));
    }

    fn on_moved(&self, mut callback: Box<dyn FnMut()>) {
        self.moved_callback.set(move |()| callback());
    }

    fn on_should_close(&self, mut callback: Box<dyn FnMut() -> bool>) {
        self.should_close_callback.set(move |()| callback());
    }

    fn on_hit_test_window_control(
        &self,
        mut callback: Box<dyn FnMut() -> Option<WindowControlArea>>,
    ) {
        self.hit_test_callback.set(move |()| callback());
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        *self.close_callback.borrow_mut() = Some(callback);
    }

    fn on_appearance_changed(&self, mut callback: Box<dyn FnMut()>) {
        self.appearance_changed_callback.set(move |()| callback());
    }

    fn draw(&self, scene: &Scene) {
        self.ensure_renderer_initialized();
        self.apply_pending_surface_size();
        // Non-blocking borrow on the main-thread renderer: if a reentrant
        // draw is already in flight or the renderer is not ready yet, drop
        // this frame and re-arm dirty instead of stalling or panicking.
        let Ok(mut slot) = self.renderer.try_borrow_mut() else {
            self.dropped_frames.fetch_add(1, Ordering::Relaxed);
            if !self.view.is_null() {
                self.mark_dirty();
            }
            return;
        };
        let Some(renderer) = slot.as_mut() else {
            self.dropped_frames.fetch_add(1, Ordering::Relaxed);
            // Only re-arm dirty when lazy renderer init is still pending/re-armed;
            // if `WgpuRenderer::new` already consumed `pending_gpu_init` and failed,
            // stay idle until `handle_resize` re-arms it instead of spinning every
            // `CVDisplayLink` tick forever.
            if !self.view.is_null() && self.pending_gpu_init.get().is_some() {
                self.mark_dirty();
            }
            return;
        };
        renderer.draw(scene);
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        if let Some(atlas) = self.sprite_atlas.borrow().as_ref() {
            return Arc::clone(atlas);
        }
        Arc::clone(&self.fallback_atlas) as Arc<dyn PlatformAtlas>
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.renderer
            .try_borrow()
            .ok()
            .and_then(|slot| slot.as_ref().map(WgpuRenderer::gpu_specs))
    }

    fn update_ime_position(&self, _bounds: Bounds<Pixels>) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::window::with_au_window;

    fn empty_window() -> AuWindow {
        AuWindow::without_view_with_parameters(Arc::new(
            AuParameterTree::with_default_plugin_params(),
        ))
    }

    #[test]
    fn test_with_au_window_returns_none_when_unregistered() {
        // Ensure that with_au_window returns None when no window is registered
        let result = with_au_window(|_window| 42);
        assert!(result.is_none());
    }

    #[test]
    fn deferred_drop_waits_for_active_lease_after_close() {
        use crate::window::{defer_until_idle, register_au_window, unregister_au_window};
        let dropped = Rc::new(Cell::new(0));
        let fake = empty_window();
        register_au_window(&fake);
        let counter = dropped.clone();
        let result = with_au_window(|_| {
            unregister_au_window();
            defer_until_idle(move || counter.set(counter.get() + 1));
            assert_eq!(dropped.get(), 0, "destruction deferred during lease");
            assert!(
                with_au_window(|_| ()).is_none(),
                "closed slots stop resolving"
            );
            7
        });
        assert_eq!(result, Some(7));
        assert_eq!(dropped.get(), 1, "destruction runs after the lease returns");
    }

    #[test]
    fn deferred_drop_runs_immediately_when_idle() {
        use crate::window::defer_until_idle;
        let dropped = Rc::new(Cell::new(0));
        let counter = dropped.clone();
        defer_until_idle(move || counter.set(1));
        assert_eq!(dropped.get(), 1);
    }

    #[test]
    fn host_focus_and_hover_transitions_update_state_once() {
        let window = empty_window();
        let active_transitions = Rc::new(RefCell::new(Vec::new()));
        let hover_transitions = Rc::new(RefCell::new(Vec::new()));
        let active_capture = Rc::clone(&active_transitions);
        let hover_capture = Rc::clone(&hover_transitions);
        window.active.on_change(move |active| {
            active_capture.borrow_mut().push(active);
        });
        window.hovered.on_change(move |hovered| {
            hover_capture.borrow_mut().push(hovered);
        });

        window.update_active_status(false);
        window.update_active_status(false);
        window.update_hover_status(true);
        window.update_hover_status(true);

        assert_eq!(&*active_transitions.borrow(), &[false]);
        assert_eq!(&*hover_transitions.borrow(), &[true]);
        assert!(!PlatformWindow::is_active(&window));
        assert!(PlatformWindow::is_hovered(&window));
    }

    #[test]
    fn backspace_moves_over_a_complete_utf16_code_point() {
        assert_eq!(previous_utf16_code_point_start(1, "a"), 0);
        assert_eq!(previous_utf16_code_point_start(2, "😀"), 0);
        assert_eq!(previous_utf16_code_point_start(4, "a😀"), 2);
    }

    #[test]
    fn test_sprite_atlas_reuses_fallback() {
        let window = empty_window();
        let atlas1 = window.sprite_atlas();
        let atlas2 = window.sprite_atlas();
        assert!(Arc::ptr_eq(&atlas1, &atlas2));
    }

    #[test]
    fn rapid_resize_stashes_pending_size_until_debounce_elapses() {
        let window = empty_window();
        // No renderer yet: reconfigures cannot apply, so the newest size
        // is stashed for the next frame.
        window.handle_resize(800.0, 600.0, 2.0);
        window.handle_resize(1024.0, 768.0, 2.0);
        let pending = window
            .surface_debounce
            .pending()
            .expect("resize should stash a pending size");
        assert_eq!(pending, size(DevicePixels(2048), DevicePixels(1536)));
        // Bounds still track the latest host size immediately.
        assert_eq!(window.bounds.get().size, size(px(1024.0), px(768.0)));
    }

    #[test]
    fn frame_request_overdrive_is_coalesced() {
        let window = empty_window();
        let frames = Rc::new(Cell::new(0usize));
        let capture = Rc::clone(&frames);
        window
            .request_frame_callback
            .set(move |_| capture.set(capture.get() + 1));
        window.request_frame();
        // Subsequent dirty ticks inside the minimum interval coalesce rather
        // than forwarding redundant frames.
        window.mark_dirty();
        window.request_frame();
        window.request_frame();
        assert_eq!(frames.get(), 1);
        assert_eq!(window.coalesced_frames(), 2);
    }

    #[test]
    fn idle_display_link_ticks_skip_gpui_callback() {
        let window = empty_window();
        let frames = Rc::new(Cell::new(0usize));
        let capture = Rc::clone(&frames);
        window
            .request_frame_callback
            .set(move |_| capture.set(capture.get() + 1));

        // Initial dirty frame renders once; subsequent idle ticks are no-ops
        // and must not even count as coalesced overdrive.
        window.request_frame();
        assert_eq!(frames.get(), 1);
        for _ in 0..10 {
            window.request_frame();
        }
        assert_eq!(frames.get(), 1);
        assert_eq!(window.coalesced_frames(), 0);
    }

    #[test]
    fn schedule_frame_resize_input_and_params_rearm_dirty() {
        let window = Rc::new(empty_window());
        let frames = Rc::new(Cell::new(0usize));
        let capture = Rc::clone(&frames);
        let rearm_once = Rc::new(Cell::new(true));
        let rearm_capture = Rc::clone(&rearm_once);
        let window_for_cb = Rc::clone(&window);
        window.on_request_frame(Box::new(move |_| {
            capture.set(capture.get() + 1);
            // Simulate an animation requesting one follow-up frame from inside
            // the frame callback (after `needs_render` was cleared).
            if rearm_capture.replace(false) {
                PlatformWindow::schedule_frame(window_for_cb.as_ref());
            }
        }));

        // Initial render clears dirty, then the callback re-arms dirty via
        // `schedule_frame()` for one animation follow-up frame.
        window.request_frame();
        assert_eq!(frames.get(), 1);
        assert!(window.needs_render.load(Ordering::Acquire));

        // Follow-up frame renders once and returns to idle.
        std::thread::sleep(gpui_foreign_parent::DEFAULT_FRAME_MIN_INTERVAL);
        window.request_frame();
        assert_eq!(frames.get(), 2);
        assert!(!window.needs_render.load(Ordering::Acquire));

        // Idle tick skips callback.
        std::thread::sleep(gpui_foreign_parent::DEFAULT_FRAME_MIN_INTERVAL);
        window.request_frame();
        assert_eq!(frames.get(), 2);

        // Resize re-arms dirty.
        window.handle_resize(800.0, 600.0, 2.0);
        assert!(window.needs_render.load(Ordering::Acquire));
        std::thread::sleep(gpui_foreign_parent::DEFAULT_FRAME_MIN_INTERVAL);
        window.request_frame();
        assert_eq!(frames.get(), 3);

        // Parameter change wakes next tick; writing the identical value stays idle.
        assert!(window.set_parameter_value(0, 0.25));
        std::thread::sleep(gpui_foreign_parent::DEFAULT_FRAME_MIN_INTERVAL);
        window.request_frame();
        assert_eq!(frames.get(), 4);
        assert!(window.set_parameter_value(0, 0.25));
        std::thread::sleep(gpui_foreign_parent::DEFAULT_FRAME_MIN_INTERVAL);
        window.request_frame();
        assert_eq!(frames.get(), 4);
    }

    #[test]
    fn draw_without_renderer_drops_frame_without_panicking() {
        let window = empty_window();
        // `empty_window` has a null view, so lazy init is skipped and the
        // frame is dropped against the missing renderer.
        window.draw(&Scene::default());
        assert_eq!(window.dropped_frames(), 1);
        assert!(window.gpu_specs().is_none());
    }

    #[test]
    fn draw_after_failed_renderer_init_does_not_rearm_dirty_spin() {
        let mut window = empty_window();
        // Simulate a non-null host view whose lazy `WgpuRenderer::new` attempt
        // already consumed `pending_gpu_init` and failed (`pending_gpu_init` is
        // `None` and `renderer` is `None`).
        window.view = std::ptr::dangling_mut();
        window.needs_render.store(false, Ordering::Release);
        window.draw(&Scene::default());
        assert_eq!(window.dropped_frames(), 1);
        assert!(
            !window.needs_render.load(Ordering::Acquire),
            "permanent renderer init failure must not re-arm dirty on every tick"
        );
    }

    #[test]
    fn window_exposes_default_plugin_parameters() {
        let window = empty_window();
        assert!(window.parameter_count() >= 2);
        assert_eq!(window.parameter_value(0), Some(0.8));
        assert!(window.set_parameter_value(0, 0.5));
        assert!(!window.set_parameter_value(9999, 0.5));
        assert!(window.register_parameter(10, "cutoff", 20.0, 20000.0, 440.0));
        assert!(!window.register_parameter(10, "dup", 0.0, 1.0, 0.5));
        let bytes = window.capture_plugin_state();
        assert!(window.set_parameter_value(0, 0.1));
        assert!(window.restore_plugin_state(&bytes));
        assert!(!window.restore_plugin_state(b"not-a-state"));
        assert_eq!(window.parameter_value(0), Some(0.5));
    }

    #[test]
    fn multiple_windows_share_weak_gpu_context_and_release_on_last_drop() {
        let first = empty_window();
        let second = empty_window();
        assert!(
            Rc::ptr_eq(&first.gpu_context, &second.gpu_context),
            "concurrent AU windows must share the same GpuContext"
        );
        let weak = Rc::downgrade(&first.gpu_context);
        drop(first);
        assert!(
            weak.upgrade().is_some(),
            "shared GpuContext must stay alive while another AU window is open"
        );
        drop(second);
        assert!(
            weak.upgrade().is_none(),
            "shared GpuContext must drop cleanly once the last AU window closes"
        );
    }

    #[test]
    fn request_frame_drains_parameter_observers_before_early_returns() {
        let window = empty_window();
        let observed = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let capture = Arc::clone(&observed);
        window.parameters.observe(move |id, value| {
            capture.lock().push((id, value));
        });

        // 1. Early return when `request_frame_callback` is not yet installed.
        assert!(window.set_parameter_value(0, 0.3));
        assert!(window.parameters.has_pending_observers());
        window.request_frame();
        assert_eq!(*observed.lock(), vec![(0, 0.3)]);
        assert!(!window.parameters.has_pending_observers());

        // 2. Early return when `frame_throttle` coalesces an overdrive tick.
        let frames = Rc::new(Cell::new(0usize));
        let frame_capture = Rc::clone(&frames);
        window
            .request_frame_callback
            .set(move |_| frame_capture.set(frame_capture.get() + 1));
        window.request_frame();
        assert_eq!(frames.get(), 1);
        assert!(window.set_parameter_value(0, 0.6));
        window.request_frame();
        assert_eq!(frames.get(), 1);
        assert_eq!(window.coalesced_frames(), 1);
        assert_eq!(*observed.lock(), vec![(0, 0.3), (0, 0.6)]);
        assert!(!window.parameters.has_pending_observers());

        // 3. Early return when idle (`!needs_render && !params_changed`) — e.g.
        //    a finite same-value write while observers are registered.
        std::thread::sleep(gpui_foreign_parent::DEFAULT_FRAME_MIN_INTERVAL);
        window.request_frame();
        assert_eq!(frames.get(), 2);
        assert!(!window.needs_render.load(Ordering::Acquire));
        assert!(window.set_parameter_value(0, 0.6));
        assert!(window.parameters.has_pending_observers());
        window.request_frame();
        assert_eq!(frames.get(), 2);
        assert_eq!(*observed.lock(), vec![(0, 0.3), (0, 0.6), (0, 0.6)]);
        assert!(!window.parameters.has_pending_observers());
    }
}
