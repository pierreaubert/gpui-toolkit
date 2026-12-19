//! Android window implementation.
//!
//! `AndroidWindow` wraps an `ANativeWindow *` (handed to us by the system via
//! `APP_CMD_INIT_WINDOW`) and owns the `WgpuRenderer` that draws into it.
//!
//! ## Lifecycle
//!
//! Android windows can be destroyed and recreated at any time (e.g. when the
//! app goes to the background and returns).  The window must handle:
//!
//! * `APP_CMD_INIT_WINDOW`  — create the wgpu surface and renderer.
//! * `APP_CMD_TERM_WINDOW`  — destroy the renderer, keep the window struct.
//! * `APP_CMD_WINDOW_RESIZED` — call `update_drawable_size`.
//!
//! ## Thread safety
//!
//! `AndroidWindow` is `Send + Sync`.  All renderer access is serialised through
//! a `Mutex<Option<WgpuRenderer>>`; the `Option` is `None` while the window
//! surface is unavailable.
//!
//! ## Input events
//!
//! Touch points and key events arrive via the NDK input queue and are
//! translated into the `TouchPoint` / `AndroidKeyEvent` types defined in
//! `mod.rs` before being forwarded to registered callbacks.
//!
//! ## GPUI integration
//!
//! `AndroidPlatformWindow` wraps an `Arc<AndroidWindow>` and implements
//! `gpui::PlatformWindow`, `HasWindowHandle`, and `HasDisplayHandle` so it
//! can be returned from `Platform::open_window`.

#![allow(unsafe_code)]

use anyhow::{Context as _, Result};
use futures::channel::oneshot;
use gpui::{
    self, AtlasKey, AtlasTile, Capslock, DispatchEventResult, GpuSpecs, Modifiers, PlatformAtlas,
    PlatformDisplay, PlatformInputHandler, PlatformWindow, PromptButton, PromptLevel,
    RequestFrameOptions, WindowBackgroundAppearance, WindowBounds, WindowControlArea,
    WindowVisibility,
};
use gpui_foreign_parent::sync::SyncResizeDebounce;
use gpui_wgpu::{GpuContext, WgpuRenderer, WgpuSurfaceConfig, wgpu};
use jni::objects::{Global, JObject};
use parking_lot::Mutex;
use raw_window_handle::{
    AndroidDisplayHandle, AndroidNdkWindowHandle, HasDisplayHandle, HasWindowHandle,
    RawDisplayHandle, RawWindowHandle,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

use super::{AndroidKeyEvent, Bounds, DevicePixels, Pixels, Point, Size, TouchPoint};
use crate::lifecycle::{active_state_changed, restore_taken_value};
use crate::momentum::{MomentumScroller, VelocityTracker};

/// Lightweight, owned window handle for wgpu surface creation.
/// Stores the raw ANativeWindow pointer and implements the traits
/// required by `WgpuRenderer::new` (`Clone + Debug + Send + Sync + 'static`).
#[derive(Debug, Clone, Copy)]
struct RawAndroidWindow {
    nw_ptr: *mut std::ffi::c_void,
}

unsafe impl Send for RawAndroidWindow {}
unsafe impl Sync for RawAndroidWindow {}

impl HasWindowHandle for RawAndroidWindow {
    fn window_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError>
    {
        let ptr = NonNull::new(self.nw_ptr).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let handle = AndroidNdkWindowHandle::new(ptr);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(handle.into()) })
    }
}

impl HasDisplayHandle for RawAndroidWindow {
    fn display_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError>
    {
        Ok(unsafe {
            raw_window_handle::DisplayHandle::borrow_raw(RawDisplayHandle::Android(
                AndroidDisplayHandle::new(),
            ))
        })
    }
}

/// Shared momentum scrolling state, accessible from both the touch callback
/// (which starts/cancels flings and records velocity samples) and the
/// request-frame callback (which pumps the decelerating animation).
///
/// ## Coalesced scroll deltas
///
/// Android can deliver many `ACTION_MOVE` events between frames.  Instead of
/// dispatching a `ScrollWheel` event for every single move (which triggers a
/// full GPUI layout+paint each time), the touch callback **accumulates** the
/// delta into `pending_scroll_dx/dy`.  The `on_request_frame` callback then
/// drains the accumulated delta and emits a single `ScrollWheel` event per
/// frame.  This dramatically reduces the number of layout passes during a
/// drag and eliminates the "laggy" feeling on complex screens.
struct MomentumState {
    velocity_tracker: VelocityTracker,
    scroller: MomentumScroller,

    // ── Coalesced scroll state ───────────────────────────────────────────
    /// Accumulated scroll delta (logical px) from touch MOVE events since
    /// the last frame.  Drained by the frame callback.
    pending_scroll_dx: f32,
    pending_scroll_dy: f32,
    /// The most recent touch position (logical px) for the coalesced event.
    /// Updated on every MOVE so the ScrollWheel `position` field is correct.
    pending_scroll_pos_x: f32,
    pending_scroll_pos_y: f32,
    /// Whether there is a pending scroll delta to emit.
    has_pending_scroll: bool,
    /// The touch phase for the pending scroll event (Started for the first
    /// coalesced batch, Moved for subsequent ones).
    pending_scroll_phase: gpui::TouchPhase,
}

fn new_momentum_state() -> Arc<Mutex<MomentumState>> {
    Arc::new(Mutex::new(MomentumState {
        velocity_tracker: VelocityTracker::new(),
        scroller: MomentumScroller::new(),
        pending_scroll_dx: 0.0,
        pending_scroll_dy: 0.0,
        pending_scroll_pos_x: 0.0,
        pending_scroll_pos_y: 0.0,
        has_pending_scroll: false,
        pending_scroll_phase: gpui::TouchPhase::Moved,
    }))
}

// Re-export for use with raw-window-handle and the frame-rate helper.
use ndk::native_window::NativeWindow;

type SetFrameRateFn = unsafe extern "C" fn(*mut ndk_sys::ANativeWindow, f32, i8) -> i32;
type SetFrameRateWithChangeStrategyFn =
    unsafe extern "C" fn(*mut ndk_sys::ANativeWindow, f32, i8, i8) -> i32;

const DEFAULT_FRAME_RATE_COMPATIBILITY: i8 = 0;
const ONLY_IF_SEAMLESS: i8 = 0;
const HIGH_FRAME_RATE: f32 = 120.0;

// Resolve an optional libandroid symbol at runtime.
//
// Linking API 30/31 frame-rate entry points directly would make the shared
// library fail to `dlopen` on older devices before our own code runs, so we
// always go through `dlsym`. Keep this dynamic lookup even if `ndk` grows
// nicer wrappers — reintroducing a static link would crash on pre-API-30.
fn load_libandroid_symbol(name: &[u8]) -> *mut c_void {
    debug_assert_eq!(name.last().copied(), Some(0));
    unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr().cast()) }
}

fn load_set_frame_rate() -> Option<SetFrameRateFn> {
    static SYMBOL: OnceLock<Option<SetFrameRateFn>> = OnceLock::new();
    *SYMBOL.get_or_init(|| {
        let symbol = load_libandroid_symbol(b"ANativeWindow_setFrameRate\0");
        if symbol.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute::<*mut c_void, SetFrameRateFn>(symbol) })
        }
    })
}

fn load_set_frame_rate_with_change_strategy() -> Option<SetFrameRateWithChangeStrategyFn> {
    static SYMBOL: OnceLock<Option<SetFrameRateWithChangeStrategyFn>> = OnceLock::new();
    *SYMBOL.get_or_init(|| {
        let symbol = load_libandroid_symbol(b"ANativeWindow_setFrameRateWithChangeStrategy\0");
        if symbol.is_null() {
            None
        } else {
            Some(unsafe {
                std::mem::transmute::<*mut c_void, SetFrameRateWithChangeStrategyFn>(symbol)
            })
        }
    })
}

/// Request 120 Hz refresh rate from the native window when the platform exposes the API.
///
/// The NDK entry points are resolved with `dlsym` so this library still loads
/// on pre-API-30/31 devices where the symbols do not exist.
fn request_high_frame_rate(window: &NativeWindow) {
    let api_level = unsafe { ndk_sys::android_get_device_api_level() };
    let native_window = window.ptr().as_ptr();

    let status = if api_level >= 31 {
        load_set_frame_rate_with_change_strategy().map(|set_frame_rate| unsafe {
            set_frame_rate(
                native_window,
                HIGH_FRAME_RATE,
                DEFAULT_FRAME_RATE_COMPATIBILITY,
                ONLY_IF_SEAMLESS,
            )
        })
    } else if api_level >= 30 {
        load_set_frame_rate().map(|set_frame_rate| unsafe {
            set_frame_rate(
                native_window,
                HIGH_FRAME_RATE,
                DEFAULT_FRAME_RATE_COMPATIBILITY,
            )
        })
    } else {
        None
    };

    match status {
        Some(0) => log::info!("Requested 120 Hz frame rate"),
        Some(status) => log::warn!("ANativeWindow_setFrameRate* failed with status {status}"),
        None => log::debug!("Skipping high frame rate request on API {api_level}"),
    }
}

// ── callback type aliases ─────────────────────────────────────────────────────

/// Called once per VSync tick to produce the next `Scene`.
pub type RequestFrameCallback = Box<dyn FnMut() + Send + 'static>;

/// Called when a touch event arrives.
pub type TouchCallback = Box<dyn FnMut(TouchPoint) + Send + 'static>;

const ANDROID_MAX_TOUCHES: usize = 8;
const ANDROID_PINCH_MIN_DISTANCE: f32 = 1.0;
const ANDROID_SCROLL_SLOP: f32 = 8.0;
static NEXT_ANDROID_WINDOW_ID: AtomicU64 = AtomicU64::new(1);
static LOW_LATENCY_PRESENT_MODE: AtomicBool = AtomicBool::new(false);

/// Opt into `wgpu::PresentMode::Mailbox` for low-latency presentation instead
/// of the default VSync-paced `wgpu::PresentMode::Fifo`.
pub fn set_low_latency_present_mode(enabled: bool) {
    LOW_LATENCY_PRESENT_MODE.store(enabled, Ordering::Relaxed);
}

fn preferred_present_mode() -> wgpu::PresentMode {
    if LOW_LATENCY_PRESENT_MODE.load(Ordering::Relaxed)
        || std::env::var_os("GPUI_ANDROID_LOW_LATENCY_PRESENT")
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
    {
        wgpu::PresentMode::Mailbox
    } else {
        wgpu::PresentMode::Fifo
    }
}

fn next_android_window_id() -> u64 {
    NEXT_ANDROID_WINDOW_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct AndroidActiveTouch {
    id: i32,
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum AndroidTouchGesture {
    Idle,
    Pending { start_x: f32, start_y: f32 },
    Dragging,
    Scrolling { prev_x: f32, prev_y: f32 },
    Pinching { last_distance: f32 },
}

impl Default for AndroidTouchGesture {
    fn default() -> Self {
        Self::Idle
    }
}

#[derive(Clone, Debug, Default)]
struct AndroidTouchState {
    active: [Option<AndroidActiveTouch>; ANDROID_MAX_TOUCHES],
    gesture: AndroidTouchGesture,
}

impl AndroidTouchState {
    fn upsert(&mut self, id: i32, x: f32, y: f32) {
        for touch in self.active.iter_mut().flatten() {
            if touch.id == id {
                touch.x = x;
                touch.y = y;
                return;
            }
        }

        for slot in &mut self.active {
            if slot.is_none() {
                *slot = Some(AndroidActiveTouch { id, x, y });
                return;
            }
        }

        log::warn!("dropping Android touch id={id}: reached {ANDROID_MAX_TOUCHES}-contact limit");
    }

    fn remove(&mut self, id: i32) {
        for slot in &mut self.active {
            if slot.as_ref().is_some_and(|touch| touch.id == id) {
                *slot = None;
                return;
            }
        }
    }

    fn active_count(&self) -> usize {
        self.active.iter().flatten().count()
    }

    fn two_active_touches(&self) -> Option<(AndroidActiveTouch, AndroidActiveTouch)> {
        let mut touches = self.active.iter().flatten().copied();
        let first = touches.next()?;
        let second = touches.next()?;
        touches.next().is_none().then_some((first, second))
    }

    fn pinch_geometry(&self) -> Option<(f32, f32, f32)> {
        let (first, second) = self.two_active_touches()?;
        let dx = second.x - first.x;
        let dy = second.y - first.y;
        let distance = (dx * dx + dy * dy).sqrt();
        (distance > ANDROID_PINCH_MIN_DISTANCE).then_some((
            (first.x + second.x) * 0.5,
            (first.y + second.y) * 0.5,
            distance,
        ))
    }

    fn pinch_update(&mut self) -> Option<(f32, f32, f32, gpui::TouchPhase)> {
        let (x, y, distance) = self.pinch_geometry()?;
        match self.gesture {
            AndroidTouchGesture::Pinching { last_distance }
                if last_distance > f32::EPSILON && distance > f32::EPSILON =>
            {
                let delta = distance / last_distance - 1.0;
                self.gesture = AndroidTouchGesture::Pinching {
                    last_distance: distance,
                };
                delta
                    .is_finite()
                    .then_some((x, y, delta, gpui::TouchPhase::Moved))
            }
            _ => {
                self.gesture = AndroidTouchGesture::Pinching {
                    last_distance: distance,
                };
                Some((x, y, 0.0, gpui::TouchPhase::Started))
            }
        }
    }

    fn end_pinch(&mut self) -> bool {
        if matches!(self.gesture, AndroidTouchGesture::Pinching { .. }) {
            self.gesture = AndroidTouchGesture::Idle;
            true
        } else {
            false
        }
    }
}

/// Called when the window's active status changes (foreground/background).
pub type ActiveStatusCallback = Box<dyn FnMut(bool) + Send + 'static>;

/// Called when a key event arrives.
pub type KeyCallback = Box<dyn FnMut(AndroidKeyEvent) + Send + 'static>;

/// Called when the window is resized.
pub type ResizeCallback = Box<dyn FnMut(Size<DevicePixels>, f32) + Send + 'static>;

/// Called when the window is destroyed (surface lost).
pub type CloseCallback = Box<dyn FnOnce() + Send + 'static>;

/// Called when the window appearance (light/dark) changes.
pub type AppearanceCallback = Box<dyn FnMut(WindowAppearance) + Send + 'static>;

// ── appearance ────────────────────────────────────────────────────────────────

/// Light / dark / high-contrast appearance of the window.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default)]
pub enum WindowAppearance {
    #[default]
    Light,
    Dark,
    HighContrastLight,
    HighContrastDark,
}

// ── window state (interior-mutable) ──────────────────────────────────────────

/// Safe area insets in physical (device) pixels.
///
/// These represent the areas of the screen occupied by system UI elements
/// (status bar, navigation bar, camera notch, etc.) that the app content
/// should avoid drawing into — or at least pad/account for.
#[derive(Debug, Clone, Copy, Default)]
pub struct SafeAreaInsets {
    /// Top inset in device pixels (status bar / camera notch).
    pub top: f32,
    /// Bottom inset in device pixels (navigation bar / gesture indicator).
    pub bottom: f32,
    /// Left inset in device pixels (e.g. display cutout on landscape).
    pub left: f32,
    /// Right inset in device pixels (e.g. display cutout on landscape).
    pub right: f32,
}

impl SafeAreaInsets {
    /// Convert physical-pixel insets to logical pixels using the given scale factor.
    pub fn to_logical(&self, scale_factor: f32) -> SafeAreaInsets {
        SafeAreaInsets {
            top: self.top / scale_factor,
            bottom: self.bottom / scale_factor,
            left: self.left / scale_factor,
            right: self.right / scale_factor,
        }
    }
}

/// Thread-confined wrapper that makes storing `!Send` handles (such as
/// `gpui_wgpu::GpuContext = Rc<RefCell<Option<WgpuContext>>>`) inside a
/// `Mutex`-protected state struct sound across threads.
///
/// Every access asserts the caller is on the creator thread, and `Drop` only
/// runs the inner destructor on that thread (forgetting the value if the last
/// `Arc` happens to drop off-thread rather than racing non-atomic `Rc` counts).
pub(crate) struct ThreadBound<T> {
    owner: std::thread::ThreadId,
    value: std::mem::ManuallyDrop<T>,
}

impl<T> ThreadBound<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            owner: std::thread::current().id(),
            value: std::mem::ManuallyDrop::new(value),
        }
    }

    pub(crate) fn get_expect(&self, context: &'static str) -> &T {
        assert_eq!(
            std::thread::current().id(),
            self.owner,
            "{context}: ThreadBound value accessed from non-owner thread"
        );
        &self.value
    }

    pub(crate) fn set(&mut self, value: T, context: &'static str) {
        assert_eq!(
            std::thread::current().id(),
            self.owner,
            "{context}: ThreadBound value replaced from non-owner thread"
        );
        // SAFETY: Verified we are on `self.owner`, and `self.value` is immediately
        // re-initialized with `ManuallyDrop::new(value)`.
        unsafe {
            std::mem::ManuallyDrop::drop(&mut self.value);
        }
        self.value = std::mem::ManuallyDrop::new(value);
    }
}

impl<T> Drop for ThreadBound<T> {
    fn drop(&mut self) {
        if std::thread::current().id() == self.owner {
            // SAFETY: Running on the creator thread; dropped at most once in `Drop`.
            unsafe {
                std::mem::ManuallyDrop::drop(&mut self.value);
            }
        } else {
            log::warn!(
                "ThreadBound dropped off owner thread ({:?} != {:?}); leaking handle to prevent `!Send` UB",
                std::thread::current().id(),
                self.owner
            );
        }
    }
}

// SAFETY: `ThreadBound<T>` never exposes `&T`, `&mut T`, or `T::drop` to any
// thread other than `self.owner`.
unsafe impl<T> Send for ThreadBound<T> {}
unsafe impl<T> Sync for ThreadBound<T> {}

struct WindowState {
    /// The `NativeWindow` handle.  Reference-counted via `ndk::NativeWindow`
    /// (Clone acquires, Drop releases).  `None` while the surface is
    /// unavailable (between `term_window` and the next `init_window`).
    native_window: Option<NativeWindow>,

    /// Shared GPU context (instance + adapter + device + queue), confined to
    /// the creator thread via `ThreadBound`.
    gpu_context: ThreadBound<GpuContext>,

    /// The wgpu renderer from `gpui_wgpu`.  `None` while the surface is unavailable.
    renderer: Option<WgpuRenderer>,

    /// Cached display geometry.
    width: i32,
    height: i32,
    scale_factor: f32,

    /// Safe area insets in physical (device) pixels.
    ///
    /// Updated from `AndroidApp::content_rect()` during `InitWindow` and
    /// `WindowResized`.  The top inset accounts for the status bar / notch,
    /// and the bottom inset accounts for the navigation bar / gesture area.
    safe_area_insets: SafeAreaInsets,

    /// Last IME anchor sent to Java. Avoid repeated JNI work for unchanged carets.
    last_ime_bounds: Option<(f32, f32, f32)>,

    /// Current appearance.
    appearance: WindowAppearance,

    /// Whether the window is currently visible / active.
    is_active: bool,

    /// Whether the window background should be transparent.
    transparent: bool,

    // ── callbacks ─────────────────────────────────────────────────────────
    request_frame_callback: Option<RequestFrameCallback>,
    touch_callback: Option<TouchCallback>,
    key_callback: Option<KeyCallback>,
    resize_callback: Option<ResizeCallback>,
    close_callback: Option<CloseCallback>,
    appearance_callback: Option<AppearanceCallback>,
    active_status_callback: Option<ActiveStatusCallback>,
}

/// Returns a renderer removed for an unlocked draw to its window state even
/// when `WgpuRenderer::draw` unwinds.
struct RendererRestore<'a> {
    state: &'a Arc<Mutex<WindowState>>,
    renderer: Option<WgpuRenderer>,
}

impl Drop for RendererRestore<'_> {
    fn drop(&mut self) {
        let Some(renderer) = self.renderer.take() else {
            return;
        };
        let mut state = self.state.lock();
        if state.renderer.is_none() {
            restore_taken_value(&mut state.renderer, renderer);
        }
    }
}

// SAFETY: `WindowState` is only ever accessed while holding the
// `Mutex<WindowState>` lock, and all GPU work (including any use of
// `GpuContext = Rc<RefCell<Option<WgpuContext>>>`) happens exclusively on the
// Android main thread.  The `Rc` never escapes to another thread.
unsafe impl Send for WindowState {}

// ── AndroidWindow ─────────────────────────────────────────────────────────────

/// A GPUI window on Android.
///
/// Each `AndroidWindow` corresponds to one `ANativeWindow *` provided by the
/// system.  On a typical Android device there is exactly one window per app,
/// but foldable / multi-display devices may have two.
pub struct AndroidWindow {
    state: Arc<Mutex<WindowState>>,
    /// Stable monotonic ID for the lifetime of this logical window.
    id: u64,
    /// Whether the window is currently active (foregrounded).
    ///
    /// This is an `AtomicBool` separate from `WindowState` so that
    /// lifecycle handlers can set it without acquiring the state lock
    /// (which may be held by a background render thread).
    active: Arc<std::sync::atomic::AtomicBool>,
    /// Contacts currently owned by a direct GPUI surface. Kept outside the
    /// touch callback so lifecycle changes can release adapter-side ownership.
    direct_contact_claims: Arc<Mutex<HashSet<i32>>>,
    /// Shared scroll state read by the native event loop to decide whether it
    /// must pump another animation frame.
    momentum: Arc<Mutex<MomentumState>>,
    /// One-shot frame demand from GPUI's `schedule_frame` (`on_next_frame`
    /// and dirtying refreshes). Part of the event loop's wake decision so
    /// a one-shot animation cannot stall in an indefinite poll.
    scheduled_frame: crate::event_stages::ScheduledFrame,
    /// Dirty-gated, VSync-aligned frame pacer coordinating `AChoreographer`
    /// callbacks, display refresh period tracking, and thermal throttling.
    vsync_pacer: crate::event_stages::VsyncPacer,
    /// Latest Android thermal status (PowerManager), set from the JNI
    /// thermal callback; the event loop slows the frame pump as it rises.
    thermal_status: std::sync::atomic::AtomicU32,
}

// SAFETY: `WindowState` is protected by a `Mutex`.
unsafe impl Send for AndroidWindow {}
unsafe impl Sync for AndroidWindow {}

impl AndroidWindow {
    // ── constructors ─────────────────────────────────────────────────────────

    /// Create an `AndroidWindow` from an `ndk::NativeWindow`.
    ///
    /// Initialises the wgpu surface and renderer immediately.
    ///
    /// `gpu_context` — shared wgpu device/queue/instance.  Pass `None` on the
    /// first window; it will be initialised and stored.  Subsequent windows
    /// should pass the same `Option<WgpuContext>` so that the GPU context is
    /// shared.
    ///
    /// `scale_factor` — the display density relative to 160 dpi (e.g. 3.0 for
    /// a 480 dpi device).
    ///
    /// `transparent` — whether to request a pre-multiplied alpha surface.
    pub fn new(
        native_window: NativeWindow,
        gpu_context: GpuContext,
        scale_factor: f32,
        transparent: bool,
    ) -> Result<Arc<Self>> {
        request_high_frame_rate(&native_window);

        let width = native_window.width();
        let height = native_window.height();

        log::info!(
            "AndroidWindow::new — {}×{} scale={:.1}",
            width,
            height,
            scale_factor
        );

        let renderer = Self::create_renderer(
            &native_window,
            Rc::clone(&gpu_context),
            width,
            height,
            transparent,
        )
        .context("failed to create gpui_wgpu renderer")?;

        let id = next_android_window_id();

        let state = Arc::new(Mutex::new(WindowState {
            native_window: Some(native_window),
            gpu_context: ThreadBound::new(gpu_context),
            renderer: Some(renderer),
            width,
            height,
            scale_factor,
            safe_area_insets: SafeAreaInsets::default(),
            last_ime_bounds: None,
            appearance: WindowAppearance::Light,
            is_active: true,
            transparent,
            request_frame_callback: None,
            touch_callback: None,
            key_callback: None,
            resize_callback: None,
            close_callback: None,
            appearance_callback: None,
            active_status_callback: None,
        }));

        let vsync_pacer = crate::event_stages::VsyncPacer::new();
        vsync_pacer.mark_dirty();

        Ok(Arc::new(Self {
            state,
            id,
            active: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            direct_contact_claims: Arc::new(Mutex::new(HashSet::new())),
            momentum: new_momentum_state(),
            scheduled_frame: crate::event_stages::ScheduledFrame::new(),
            vsync_pacer,
            thermal_status: std::sync::atomic::AtomicU32::new(0),
        }))
    }

    /// Create a headless `AndroidWindow` for testing.
    ///
    /// No wgpu surface is created.
    pub fn headless(width: i32, height: i32, scale_factor: f32) -> Arc<Self> {
        let state = Arc::new(Mutex::new(WindowState {
            native_window: None,
            gpu_context: ThreadBound::new(Rc::new(RefCell::new(None))),
            renderer: None,
            width,
            height,
            scale_factor,
            safe_area_insets: SafeAreaInsets::default(),
            last_ime_bounds: None,
            appearance: WindowAppearance::Light,
            is_active: false,
            transparent: false,
            request_frame_callback: None,
            touch_callback: None,
            key_callback: None,
            resize_callback: None,
            close_callback: None,
            appearance_callback: None,
            active_status_callback: None,
        }));

        Arc::new(Self {
            state,
            id: next_android_window_id(),
            active: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            direct_contact_claims: Arc::new(Mutex::new(HashSet::new())),
            momentum: new_momentum_state(),
            scheduled_frame: crate::event_stages::ScheduledFrame::new(),
            vsync_pacer: crate::event_stages::VsyncPacer::new(),
            thermal_status: std::sync::atomic::AtomicU32::new(0),
        })
    }

    // ── window lifecycle ──────────────────────────────────────────────────────

    /// Called when `APP_CMD_INIT_WINDOW` fires and a new `NativeWindow` is
    /// available (e.g. after returning from the background).
    pub fn init_window(&self, native_window: NativeWindow, gpu_context: GpuContext) -> Result<()> {
        request_high_frame_rate(&native_window);

        let width = native_window.width();
        let height = native_window.height();
        let raw_window = Self::raw_window(&native_window);

        let mut state = self.state.lock();
        let transparent = state.transparent;

        // GPUI captures `PlatformWindow::sprite_atlas()` once at window
        // creation and paints glyphs into that atlas for the window's whole
        // life, so the renderer (and its atlas) must survive surface
        // recreation: recover the retained renderer onto the fresh
        // ANativeWindow instead of building a new one with a new atlas.
        // `recover` clears the atlas tiles, so the forced repaint below
        // re-rasterizes text into the same atlas the renderer draws with.
        let mut recovered = false;
        if let Some(mut renderer) = state.renderer.take() {
            match renderer.recover(&raw_window) {
                Ok(()) => {
                    renderer.update_drawable_size(gpui::size(
                        gpui::DevicePixels(width),
                        gpui::DevicePixels(height),
                    ));
                    state.renderer = Some(renderer);
                    recovered = true;
                    log::info!(
                        "AndroidWindow::init_window — recovered renderer {}×{}",
                        width,
                        height
                    );
                }
                Err(error) => {
                    log::warn!(
                        "AndroidWindow::init_window — renderer recovery failed, recreating: {error}"
                    );
                }
            }
        }
        if state.renderer.is_none() {
            let existing = state.gpu_context.get_expect("AndroidWindow::init_window");
            let ctx = if existing.borrow().is_some() {
                Rc::clone(existing)
            } else {
                // Use the context from the platform; store it in our state too.
                state
                    .gpu_context
                    .set(Rc::clone(&gpu_context), "AndroidWindow::init_window");
                gpu_context
            };
            let renderer = Self::create_renderer(&native_window, ctx, width, height, transparent)?;
            state.renderer = Some(renderer);
            log::info!(
                "AndroidWindow::init_window — created renderer {}×{}",
                width,
                height
            );
        }

        // Store the new native window (drops previous one if any).
        state.native_window = Some(native_window);
        state.width = width;
        state.height = height;
        state.is_active = true;
        let scale_factor = state.scale_factor;
        self.active
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.vsync_pacer.reset_vsync();
        self.vsync_pacer.mark_dirty();
        drop(state);

        if recovered {
            // Recovery cleared the atlas tiles; force a full relayout and
            // repaint through the resize path (as Windows does after device
            // loss) so text re-rasterizes instead of replaying the view cache.
            self.fire_resize_callback(width, height, scale_factor);
        }

        Ok(())
    }

    /// Invoke the resize callback outside the state lock, then restore it.
    fn fire_resize_callback(&self, width: i32, height: i32, scale: f32) {
        let cb = {
            let mut state = self.state.lock();
            state.resize_callback.take()
        };
        if let Some(mut cb) = cb {
            cb(
                Size {
                    width: DevicePixels(width),
                    height: DevicePixels(height),
                },
                scale,
            );
            let mut state = self.state.lock();
            if state.resize_callback.is_none() {
                state.resize_callback = Some(cb);
            }
        }
    }

    /// Called when `APP_CMD_TERM_WINDOW` fires and the surface is about to be
    /// destroyed.
    ///
    /// Releases the renderer's surface-bound resources but retains the
    /// renderer itself — and with it the sprite atlas GPUI captured at
    /// window creation — so `init_window` can recover it onto the next
    /// surface. The window struct and callbacks also stay alive.
    pub fn term_window(&self) {
        let mut state = self.state.lock();

        if let Some(renderer) = state.renderer.as_mut() {
            renderer.destroy();
            log::info!("AndroidWindow::term_window — surface released, renderer retained");
        }

        // Release our reference on the native window.
        state.native_window = None;

        state.is_active = false;
        self.active
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.vsync_pacer.reset_vsync();

        // NOTE: We intentionally do NOT fire the close callback here.
        // On Android, term_window means the surface is being destroyed
        // (e.g. the app is going to the background), but the logical
        // window and all its GPUI callbacks should stay alive so that
        // when the surface is recreated on resume, rendering resumes
        // seamlessly via init_window().
    }

    /// Called when `APP_CMD_WINDOW_RESIZED` fires.
    pub fn handle_resize(&self) {
        let (new_w, new_h, scale, renderer) = {
            let mut state = self.state.lock();

            let nw = match state.native_window.as_ref() {
                Some(nw) => nw,
                None => return,
            };

            let new_w = nw.width();
            let new_h = nw.height();

            if new_w == state.width && new_h == state.height {
                log::debug!("handle_resize: no change ({}×{})", new_w, new_h);
                return;
            }

            log::info!(
                "AndroidWindow resize: {}×{} → {}×{}",
                state.width,
                state.height,
                new_w,
                new_h
            );

            state.width = new_w;
            state.height = new_h;
            state.last_ime_bounds = None;
            let scale = state.scale_factor;

            // update_drawable_size calls device.poll(Wait), so remove the
            // renderer and release WindowState before invoking it.
            let renderer = state.renderer.take();

            (new_w, new_h, scale, renderer)
        }; // state lock dropped

        if let Some(mut renderer) = renderer {
            renderer.update_drawable_size(gpui::size(
                gpui::DevicePixels(new_w),
                gpui::DevicePixels(new_h),
            ));
            let mut state = self.state.lock();
            if state.renderer.is_none() {
                state.renderer = Some(renderer);
            }
        }

        // Fire the resize callback outside the lock — GPUI's callback may
        // call bounds() / scale_factor() which need the state lock.
        self.mark_dirty();
        self.fire_resize_callback(new_w, new_h, scale);
    }

    /// Host-driven resize for foreign-parent editors.
    ///
    /// Unlike [`AndroidWindow::handle_resize`], which re-queries the
    /// `NativeWindow`, the geometry comes from the host call. Stored
    /// geometry tracks it immediately; only the surface reconfigure is
    /// debounced through the shared policy.
    pub fn resize_foreign(
        &self,
        width: i32,
        height: i32,
        scale: f32,
        debounce: &SyncResizeDebounce<(i32, i32)>,
    ) {
        let resize_cb = {
            let mut state = self.state.lock();
            state.width = width;
            state.height = height;
            state.scale_factor = scale;
            state.last_ime_bounds = None;
            state.resize_callback.take()
        };
        debounce.submit((width, height), |(w, h)| self.reconfigure_surface(w, h));
        if let Some(mut cb) = resize_cb {
            cb(
                Size {
                    width: DevicePixels(width),
                    height: DevicePixels(height),
                },
                scale,
            );
            let mut state = self.state.lock();
            if state.resize_callback.is_none() {
                state.resize_callback = Some(cb);
            }
        }
    }

    /// Reconfigure the surface without blocking the caller.
    ///
    /// Returns false when the state lock is contended or there is no
    /// renderer (headless); the caller stashes the size and retries from
    /// a later frame. `update_drawable_size` blocks on `device.poll`, so
    /// it always runs outside the lock, mirroring `handle_resize`.
    pub fn reconfigure_surface(&self, width: i32, height: i32) -> bool {
        let mut renderer = match self.state.try_lock() {
            Some(mut state) => match state.renderer.take() {
                Some(renderer) => renderer,
                None => return false,
            },
            None => return false,
        };
        renderer.update_drawable_size(gpui::size(
            gpui::DevicePixels(width),
            gpui::DevicePixels(height),
        ));
        // Restore under a blocking acquire: the GPU work already happened
        // outside the lock, so this critical section is short, and losing
        // the renderer here would strand the surface.
        let mut state = self.state.lock();
        if state.renderer.is_none() {
            state.renderer = Some(renderer);
        }
        true
    }

    // ── drawing ───────────────────────────────────────────────────────────────

    /// Returns `true` when the scene contains no renderable primitives.
    ///
    /// Checks every primitive bucket instead of just `quads`, because text
    /// and images are emitted as sprite primitives.
    fn scene_is_empty(scene: &gpui::Scene) -> bool {
        scene.shadows.is_empty()
            && scene.quads.is_empty()
            && scene.paths.is_empty()
            && scene.underlines.is_empty()
            && scene.monochrome_sprites.is_empty()
            && scene.subpixel_sprites.is_empty()
            && scene.polychrome_sprites.is_empty()
            && scene.surfaces.is_empty()
    }

    /// Draw `scene` into the window's next frame.
    ///
    /// Accepts a `gpui::Scene` directly — the `gpui_wgpu::WgpuRenderer`
    /// natively consumes it without any type bridging.
    ///
    /// No-ops if the renderer is not available (surface lost).
    ///
    /// **Guard against empty scenes**: If the scene contains zero
    /// primitives (no quads, shadows, paths, underlines, or sprites)
    /// we skip the draw entirely.  The upstream `gpui_wgpu` renderer
    /// clears the surface to transparent/black before drawing, so
    /// presenting an empty scene produces a visible flash where all
    /// content disappears for one frame.  This commonly happens:
    ///
    /// - During the first few event-loop iterations before GPUI has
    ///   finished building the view tree.
    /// - When the surface is reconfigured after a Lost/Outdated error
    ///   and the next frame callback produces an empty scene.
    /// - Intermittently during fast scrolling if the layout pass
    ///   hasn't produced new content yet.
    pub fn draw(&self, scene: &gpui::Scene) {
        // Skip only truly empty scenes. Text and images are emitted as sprite
        // primitives, not quads, so checking `scene.quads` alone can drop
        // valid text-only frames during scroll or cache refresh and produce
        // the flicker we were trying to avoid.
        if Self::scene_is_empty(scene) {
            log::trace!("AndroidWindow::draw — skipping empty scene");
            return;
        }

        // Take the renderer out of state so we can draw WITHOUT holding
        // the state lock.  renderer.draw() calls get_current_texture()
        // which can block on the GPU / Vulkan driver.  Holding the lock
        // during that time prevents all other state accessors (bounds,
        // scale_factor, etc.) from running, leading to deadlock when
        // GPUI's layout or the event loop needs state during a render.
        let renderer = {
            let mut state = self.state.lock();
            match state.renderer.take() {
                Some(r) => r,
                None => return,
            }
        };

        let mut restore = RendererRestore {
            state: &self.state,
            renderer: Some(renderer),
        };
        if let Some(renderer) = restore.renderer.as_mut() {
            renderer.draw(scene);
        }
    }

    /// Invoke the `request_frame_callback` if one is registered.
    ///
    /// Called by the event loop on every iteration (~60 fps).
    ///
    /// **Important**: The callback is taken out of the lock before being
    /// invoked and put back afterwards.  This avoids a deadlock: the GPUI
    /// callback runs layout → paint → `PlatformWindow::draw` →
    /// `AndroidWindow::draw`, which needs to acquire the same `state` lock
    /// to access the renderer.
    /// Whether the event loop must continue polling at the frame cadence:
    /// a coalesced scroll or decelerating fling is in flight, or GPUI has
    /// a scheduled frame (`on_next_frame`/refresh) awaiting delivery.
    pub fn needs_frame_pump(&self) -> bool {
        if self.scheduled_frame.is_pending() {
            return true;
        }
        let momentum = self.momentum.lock();
        momentum.has_pending_scroll || momentum.scroller.is_active()
    }

    /// Record the latest Android thermal status (PowerManager).
    pub fn set_thermal_status(&self, status: u32) {
        self.thermal_status
            .store(status, std::sync::atomic::Ordering::Relaxed);
    }

    /// Thermal band currently in effect for frame-pump cadence.
    pub fn thermal_level(&self) -> crate::event_stages::ThermalLevel {
        crate::event_stages::ThermalLevel::from_android_status(
            self.thermal_status
                .load(std::sync::atomic::Ordering::Relaxed),
        )
    }

    /// Record GPUI's one-shot frame demand (`PlatformWindow::schedule_frame`).
    pub fn schedule_frame(&self) {
        self.scheduled_frame.schedule();
        self.vsync_pacer.mark_dirty();
    }

    /// Mark the window dirty so the next VSync tick renders a frame.
    pub fn mark_dirty(&self) {
        self.vsync_pacer.mark_dirty();
    }

    /// Whether the window has pending visual work that requires a render pass.
    pub fn needs_render(&self) -> bool {
        if self.vsync_pacer.is_dirty() {
            return true;
        }
        if self.needs_frame_pump() || crate::TEXT_INPUT_DIRTY.load(Ordering::Acquire) {
            self.vsync_pacer.mark_dirty();
            return true;
        }
        false
    }

    /// Access the window's dirty-gated VSync pacer.
    pub fn vsync_pacer(&self) -> &crate::event_stages::VsyncPacer {
        &self.vsync_pacer
    }

    /// Deliver a hardware VSync timestamp from `AChoreographer` and propagate
    /// the observed refresh period to [`crate::android::display`].
    pub fn on_vsync(&self, frame_time_nanos: i64) {
        self.vsync_pacer.on_vsync(frame_time_nanos);
        if let Some(interval) = self.vsync_pacer.refresh_interval() {
            crate::android::display::set_display_refresh_interval(interval);
        }
    }

    pub fn request_frame(&self) {
        // Delivering a frame consumes the scheduled demand and dirty state; a
        // callback that re-schedules (continuous animation) sets them again below.
        self.scheduled_frame.take();
        self.vsync_pacer.consume_render();
        // Take the callback out of the lock so it can be invoked without
        // holding it.  This lets `draw()` (called from inside the callback)
        // acquire the lock for the renderer.
        let cb = {
            let mut state = self.state.lock();
            state.request_frame_callback.take()
        };

        if let Some(mut cb) = cb {
            cb();

            // Put the callback back so it fires again next frame.
            let mut state = self.state.lock();
            // Only put it back if nothing else registered a new callback
            // while we were running (unlikely but defensive).
            if state.request_frame_callback.is_none() {
                state.request_frame_callback = Some(cb);
            }
        }
    }

    // ── input event delivery ──────────────────────────────────────────────────

    /// Deliver a touch point to the registered touch callback.
    ///
    /// The callback is taken out of the lock before invocation (same pattern
    /// as `request_frame`) to avoid potential deadlocks if the callback
    /// re-enters any window method that needs the lock.
    pub fn handle_touch(&self, point: TouchPoint) {
        self.mark_dirty();
        let cb = {
            let mut state = self.state.lock();
            state.touch_callback.take()
        };
        if let Some(mut cb) = cb {
            if log::log_enabled!(log::Level::Debug) {
                let scale = self.scale_factor();
                log::debug!(
                    "handle_touch: id={} action={} phys=({:.0},{:.0}) logical=({:.0},{:.0}) scale={:.1}",
                    point.id,
                    point.action,
                    point.x,
                    point.y,
                    point.x / scale,
                    point.y / scale,
                    scale,
                );
            }
            cb(point);
            let mut state = self.state.lock();
            if state.touch_callback.is_none() {
                state.touch_callback = Some(cb);
            }
        } else {
            log::warn!(
                "handle_touch: NO touch_callback registered — touch dropped (id={} action={})",
                point.id,
                point.action,
            );
        }
    }

    /// Deliver a key event to the registered key callback.
    pub fn handle_key_event(&self, event: AndroidKeyEvent) {
        self.mark_dirty();
        let cb = {
            let mut state = self.state.lock();
            state.key_callback.take()
        };
        if let Some(mut cb) = cb {
            cb(event);
            let mut state = self.state.lock();
            if state.key_callback.is_none() {
                state.key_callback = Some(cb);
            }
        }
    }

    // ── appearance ────────────────────────────────────────────────────────────

    /// Update the window's appearance (e.g. after a dark-mode change).
    pub fn set_appearance(&self, appearance: WindowAppearance) {
        let changed = {
            let mut state = self.state.lock();
            if state.appearance == appearance {
                return;
            }
            state.appearance = appearance;
            true
        };
        if changed {
            self.mark_dirty();
            // Fire callback outside the lock — it may call back into
            // GPUI which needs state access.
            let cb = {
                let mut state = self.state.lock();
                state.appearance_callback.take()
            };
            if let Some(mut cb) = cb {
                cb(appearance);
                let mut state = self.state.lock();
                if state.appearance_callback.is_none() {
                    state.appearance_callback = Some(cb);
                }
            }
        }
    }

    /// Returns the current appearance.
    pub fn appearance(&self) -> WindowAppearance {
        self.state.lock().appearance
    }

    /// Update the active (foreground/background) status of the window.
    ///
    /// Called by `on_window_focus_changed` in `jni.rs`.
    pub fn set_active(&self, active: bool) {
        if active_state_changed(&self.active, active) {
            log::info!("AndroidWindow::set_active({}) — changed", active);
            if active {
                self.mark_dirty();
            } else {
                self.vsync_pacer.reset_vsync();
            }
            // Take the callback out of the state so we can invoke it WITHOUT
            // holding the window state lock.  The callback wraps a GPUI
            // closure that acquires its own Mutex (and may call back into
            // GPUI), so calling it under the state lock deadlocks.
            let taken_cb = {
                let mut state = self.state.lock();
                state.is_active = active;
                state.active_status_callback.take()
            };
            // Fire callback outside the lock.
            if let Some(mut cb) = taken_cb {
                cb(active);
                // Put it back so future calls still fire.
                {
                    let mut state = self.state.lock();
                    state.active_status_callback = Some(cb);
                }
            }
            log::info!("AndroidWindow::set_active({}) — done", active);
        }
    }

    // ── transparency ──────────────────────────────────────────────────────────

    /// Enable or disable transparent compositing.
    pub fn set_transparent(&self, transparent: bool) {
        let mut state = self.state.lock();
        if state.transparent == transparent {
            return;
        }
        state.transparent = transparent;
        if let Some(renderer) = state.renderer.as_mut() {
            renderer.update_transparency(transparent);
        }
    }

    // ── geometry / scale ──────────────────────────────────────────────────────

    /// Physical size of the window in device pixels.
    pub fn physical_size(&self) -> Size<DevicePixels> {
        let state = self.state.lock();
        Size {
            width: DevicePixels(state.width),
            height: DevicePixels(state.height),
        }
    }

    /// Logical size of the window in density-independent pixels.
    pub fn logical_size(&self) -> Size<Pixels> {
        let state = self.state.lock();
        Size {
            width: Pixels(state.width as f32 / state.scale_factor),
            height: Pixels(state.height as f32 / state.scale_factor),
        }
    }

    /// Physical bounds with origin at `(0, 0)`.
    pub fn bounds(&self) -> Bounds<DevicePixels> {
        Bounds {
            origin: Point {
                x: DevicePixels(0),
                y: DevicePixels(0),
            },
            size: self.physical_size(),
        }
    }

    /// Display scale factor (device pixels per logical pixel).
    pub fn scale_factor(&self) -> f32 {
        self.state.lock().scale_factor
    }

    /// Returns the current safe area insets in physical (device) pixels.
    pub fn safe_area_insets(&self) -> SafeAreaInsets {
        self.state.lock().safe_area_insets
    }

    /// Returns the current safe area insets in logical pixels.
    pub fn safe_area_insets_logical(&self) -> SafeAreaInsets {
        let state = self.state.lock();
        state.safe_area_insets.to_logical(state.scale_factor)
    }

    /// Update the safe area insets from the content rect provided by the system.
    ///
    /// `content_rect` is `(left, top, right, bottom)` in physical pixels — the
    /// area of the window NOT covered by system bars.  We compute insets by
    /// subtracting from the full window dimensions.
    pub fn update_safe_area_from_content_rect(
        &self,
        content_left: i32,
        content_top: i32,
        content_right: i32,
        content_bottom: i32,
    ) {
        let mut state = self.state.lock();
        let insets = SafeAreaInsets {
            top: content_top as f32,
            bottom: (state.height - content_bottom).max(0) as f32,
            left: content_left as f32,
            right: (state.width - content_right).max(0) as f32,
        };
        log::info!(
            "safe_area_insets updated: top={:.0} bottom={:.0} left={:.0} right={:.0} (physical px)",
            insets.top,
            insets.bottom,
            insets.left,
            insets.right,
        );
        state.safe_area_insets = insets;
    }

    // ── state queries ─────────────────────────────────────────────────────────

    /// Whether the window currently has an active wgpu surface.
    pub fn has_surface(&self) -> bool {
        let state = self.state.lock();
        state.renderer.is_some() && state.native_window.is_some()
    }

    /// Returns the sprite atlas from the renderer, if available.
    pub fn sprite_atlas(&self) -> Option<Arc<dyn PlatformAtlas>> {
        let state = self.state.lock();
        state
            .renderer
            .as_ref()
            .map(|r| r.sprite_atlas().clone() as Arc<dyn PlatformAtlas>)
    }

    /// Returns GPU specs from the renderer, if available.
    pub fn gpu_specs(&self) -> Option<GpuSpecs> {
        let state = self.state.lock();
        state.renderer.as_ref().map(|r| r.gpu_specs())
    }

    /// Whether a live native surface is currently bound.
    ///
    /// `false` between `TerminateWindow` and the next `InitWindow`, when
    /// the logical window (and its callbacks) outlives the surface but
    /// the renderer has no GPU resources to draw with.
    pub fn has_native_window(&self) -> bool {
        self.state.lock().native_window.is_some()
    }

    /// Whether the window is currently active / visible.
    pub fn is_active(&self) -> bool {
        self.active.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// A stable numeric identifier for this window.
    pub fn id(&self) -> u64 {
        self.id
    }

    // ── callback registration ─────────────────────────────────────────────────

    /// Register a callback invoked once per VSync tick.
    pub fn on_request_frame<F>(&self, cb: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.state.lock().request_frame_callback = Some(Box::new(cb));
    }

    /// Register a callback invoked for each touch point.
    pub fn on_touch<F>(&self, cb: F)
    where
        F: FnMut(TouchPoint) + Send + 'static,
    {
        self.state.lock().touch_callback = Some(Box::new(cb));
    }

    /// Register a callback invoked for each key event.
    pub fn on_key_event<F>(&self, cb: F)
    where
        F: FnMut(AndroidKeyEvent) + Send + 'static,
    {
        self.state.lock().key_callback = Some(Box::new(cb));
    }

    /// Register a callback invoked when the window is resized.
    pub fn on_resize<F>(&self, cb: F)
    where
        F: FnMut(Size<DevicePixels>, f32) + Send + 'static,
    {
        self.state.lock().resize_callback = Some(Box::new(cb));
    }

    /// Register a callback invoked once when the window surface is lost.
    pub fn on_close<F>(&self, cb: F)
    where
        F: FnOnce() + Send + 'static,
    {
        self.state.lock().close_callback = Some(Box::new(cb));
    }

    /// Register a callback invoked when the appearance (light/dark) changes.
    pub fn on_appearance_changed<F>(&self, cb: F)
    where
        F: FnMut(WindowAppearance) + Send + 'static,
    {
        self.state.lock().appearance_callback = Some(Box::new(cb));
    }

    /// Register a callback invoked when the window's active status changes.
    pub fn on_active_status_change<F>(&self, cb: F)
    where
        F: FnMut(bool) + Send + 'static,
    {
        self.state.lock().active_status_callback = Some(Box::new(cb));
    }

    // ── GPU introspection ─────────────────────────────────────────────────────

    /// Whether the GPU supports dual-source blending (subpixel text AA).
    pub fn supports_subpixel_aa(&self) -> bool {
        self.state
            .lock()
            .renderer
            .as_ref()
            .map(|r| r.supports_dual_source_blending())
            .unwrap_or(false)
    }

    // ── private helpers ───────────────────────────────────────────────────────

    /// Build a raw-window-handle wrapper for the given `NativeWindow`.
    ///
    /// `ndk::NativeWindow` implements `HasWindowHandle` but not `HasDisplayHandle`,
    /// so we wrap both into a single owned struct that satisfies the
    /// `Clone + Debug + Send + Sync + 'static` bounds required by `WgpuRenderer::new`.
    fn raw_window(native_window: &NativeWindow) -> RawAndroidWindow {
        let ptr = native_window
            .window_handle()
            .expect("NativeWindow handle unavailable")
            .as_raw();
        // Extract the raw pointer from the RawWindowHandle
        let nw_ptr = match ptr {
            RawWindowHandle::AndroidNdk(h) => h.a_native_window.as_ptr(),
            _ => panic!("Expected AndroidNdk window handle"),
        };
        RawAndroidWindow { nw_ptr }
    }

    /// Create a `WgpuRenderer` for the given `NativeWindow`.
    fn create_renderer(
        native_window: &NativeWindow,
        gpu_context: GpuContext,
        width: i32,
        height: i32,
        transparent: bool,
    ) -> Result<WgpuRenderer> {
        let raw = Self::raw_window(native_window);

        let config = WgpuSurfaceConfig {
            size: gpui::size(gpui::DevicePixels(width), gpui::DevicePixels(height)),
            transparent,
            preferred_present_mode: Some(preferred_present_mode()),
        };

        WgpuRenderer::new(gpu_context, &raw, config, None)
    }
}

impl Drop for AndroidWindow {
    fn drop(&mut self) {
        let mut state = self.state.lock();

        // Destroy renderer before releasing the native window.
        if let Some(mut renderer) = state.renderer.take() {
            renderer.destroy();
        }

        state.native_window = None;
    }
}

// ── AndroidPlatformWindow (PlatformWindow impl) ──────────────────────────────

/// A wrapper around `Arc<AndroidWindow>` that implements `gpui::PlatformWindow`.
///
/// GPUI expects `Box<dyn PlatformWindow>` from `Platform::open_window`.  This
/// struct provides the trait implementation by delegating to the underlying
/// `AndroidWindow` methods.
#[allow(clippy::type_complexity)]
pub struct AndroidPlatformWindow {
    window: Arc<AndroidWindow>,
    display: Option<Rc<dyn PlatformDisplay>>,
    input_handler: Arc<Mutex<MainThreadInputHandler>>,
    title: String,
    /// Shared momentum scrolling state — used by both the touch callback
    /// (to start/cancel flings) and the frame callback (to pump inertia).
    momentum: Arc<Mutex<MomentumState>>,
    /// Shared reference to the GPUI input callback, so the frame callback can
    /// emit synthetic momentum ScrollWheel events.  Initialised to a no-op;
    /// replaced when `on_input` is called.
    momentum_input_cb:
        Arc<Mutex<Box<dyn FnMut(gpui::PlatformInput) -> DispatchEventResult + Send>>>,
    /// Java objects retained after the first successful IME anchor update.
    ime_jni_cache: Mutex<Option<ImeJniCache>>,
}

struct ImeJniCache {
    input_method_manager: Global<JObject<'static>>,
    decor_view: Global<JObject<'static>>,
}

struct MainThreadInputHandler(Option<PlatformInputHandler>);

// SAFETY: AndroidWindow invokes request-frame callbacks only on the native
// GPUI main thread. Other threads can enqueue plain ImeEvent values but never
// access this handler. This wrapper exists solely because AndroidWindow's
// callback registry uses a Send bound for all callbacks.
unsafe impl Send for MainThreadInputHandler {}

/// The GPUI main (event-loop) thread for a confined callback: the
/// thread that constructed it (all `PlatformWindow::on_*` registrations
/// run there by GPUI's construction contract). Pinned per callback,
/// not process-wide, because activity recreation runs each generation
/// on a fresh glue thread.
fn main_thread_id() -> std::thread::ThreadId {
    std::thread::current().id()
}

/// A `!Send` GPUI callback confined to the Android main thread.
///
/// GPUI hands `PlatformWindow` callbacks as `Box<dyn FnMut>` without a
/// `Send` bound, while `AndroidWindow`'s callback registry requires
/// `Send` because the window is shared through `Arc`. The old code
/// transmuted the boxes to add `Send` at six call sites. This wrapper
/// makes the claim once, auditable: the callback is only ever invoked
/// through [`lock`](Self::lock), which asserts the main thread in
/// every profile, and storage in the registry never invokes it.
///
/// Residual, documented: dropping the wrapper off the main thread
/// drops the callback's captures there. GPUI window teardown is
/// main-thread by construction (the registry owner is dropped from
/// destroy paths on the event loop); a typed-command main-thread owner
/// remains the long-term replacement (audit-20261113 step 3).
struct MainThreadCallback<I, R> {
    owner: std::thread::ThreadId,
    callback: Mutex<Box<dyn FnMut(I) -> R>>,
}

// SAFETY: see the type docs — invocation is main-thread asserted in
// `lock`, and the mutex only serializes storage access.
unsafe impl<I, R> Send for MainThreadCallback<I, R> {}
// SAFETY: same confinement as `Send`; shared references can only call
// `lock`, which asserts the main thread before touching the callback.
unsafe impl<I, R> Sync for MainThreadCallback<I, R> {}

impl<I, R> MainThreadCallback<I, R> {
    fn new(callback: Box<dyn FnMut(I) -> R>) -> Self {
        Self {
            owner: main_thread_id(),
            callback: Mutex::new(callback),
        }
    }

    fn lock(&self) -> parking_lot::MutexGuard<'_, Box<dyn FnMut(I) -> R>> {
        assert_eq!(
            std::thread::current().id(),
            self.owner,
            "GPUI callbacks must be invoked on the Android main thread"
        );
        self.callback.lock()
    }
}

/// `FnOnce` twin of [`MainThreadCallback`] (close callbacks).
struct MainThreadFnOnce {
    owner: std::thread::ThreadId,
    callback: Mutex<Option<Box<dyn FnOnce()>>>,
}

// SAFETY: same main-thread confinement as `MainThreadCallback`.
unsafe impl Send for MainThreadFnOnce {}
// SAFETY: same main-thread confinement as `MainThreadCallback`.
unsafe impl Sync for MainThreadFnOnce {}

impl MainThreadFnOnce {
    fn new(callback: Box<dyn FnOnce()>) -> Self {
        Self {
            owner: main_thread_id(),
            callback: Mutex::new(Some(callback)),
        }
    }

    fn call_once(&self) {
        assert_eq!(
            std::thread::current().id(),
            self.owner,
            "GPUI callbacks must be invoked on the Android main thread"
        );
        if let Some(callback) = self.callback.lock().take() {
            callback();
        }
    }
}

impl AndroidPlatformWindow {
    /// Create a new `AndroidPlatformWindow` wrapping an existing `AndroidWindow`.
    pub fn new(window: Arc<AndroidWindow>, display: Option<Rc<dyn PlatformDisplay>>) -> Self {
        // No-op input callback used until on_input is called.
        let noop_input_cb: Box<dyn FnMut(gpui::PlatformInput) -> DispatchEventResult + Send> =
            Box::new(|_| DispatchEventResult::default());
        let momentum = Arc::clone(&window.momentum);
        Self {
            window,
            display,
            input_handler: Arc::new(Mutex::new(MainThreadInputHandler(None))),
            title: String::new(),
            momentum,
            momentum_input_cb: Arc::new(Mutex::new(noop_input_cb)),
            ime_jni_cache: Mutex::new(None),
        }
    }

    /// Access the underlying `AndroidWindow`.
    pub fn inner(&self) -> &Arc<AndroidWindow> {
        &self.window
    }
}

impl HasWindowHandle for AndroidPlatformWindow {
    fn window_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError>
    {
        let state = self.window.state.lock();
        let nw = state
            .native_window
            .as_ref()
            .ok_or(raw_window_handle::HandleError::Unavailable)?;
        // Build the handle from the raw pointer.  The pointer remains valid
        // because AndroidWindow holds a NativeWindow reference for as long
        // as this AndroidPlatformWindow (and thus `self`) is alive.
        let handle = AndroidNdkWindowHandle::new(NonNull::new(nw.ptr().as_ptr().cast()).unwrap());
        let raw = RawWindowHandle::AndroidNdk(handle);
        Ok(unsafe { raw_window_handle::WindowHandle::borrow_raw(raw) })
    }
}

impl HasDisplayHandle for AndroidPlatformWindow {
    fn display_handle(
        &self,
    ) -> std::result::Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError>
    {
        let raw = RawDisplayHandle::Android(AndroidDisplayHandle::new());
        // SAFETY: Android display handle has no lifetime requirements.
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(raw) })
    }
}

impl PlatformWindow for AndroidPlatformWindow {
    fn visibility(&self) -> WindowVisibility {
        WindowVisibility::Visible
    }

    fn on_visibility_change(&self, _callback: Box<dyn FnMut(WindowVisibility)>) {}

    fn on_display_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn bounds(&self) -> gpui::Bounds<gpui::Pixels> {
        let state = self.window.state.lock();
        let w = state.width as f32 / state.scale_factor;
        let h = state.height as f32 / state.scale_factor;
        gpui::Bounds {
            origin: gpui::point(gpui::px(0.0), gpui::px(0.0)),
            size: gpui::size(gpui::px(w), gpui::px(h)),
        }
    }

    fn is_maximized(&self) -> bool {
        // Android windows are always effectively maximized (fullscreen).
        true
    }

    fn window_bounds(&self) -> WindowBounds {
        // Android windows are always fullscreen.
        WindowBounds::Fullscreen(self.bounds())
    }

    fn content_size(&self) -> gpui::Size<gpui::Pixels> {
        self.bounds().size
    }

    fn resize(&mut self, _size: gpui::Size<gpui::Pixels>) {
        // Android windows are resized by the system, not the application.
        // No-op: the system controls window size.
    }

    fn scale_factor(&self) -> f32 {
        self.window.scale_factor()
    }

    fn appearance(&self) -> gpui::WindowAppearance {
        let local_appearance = self.window.appearance();
        match local_appearance {
            WindowAppearance::Dark => gpui::WindowAppearance::Dark,
            WindowAppearance::HighContrastDark => gpui::WindowAppearance::VibrantDark,
            WindowAppearance::Light | WindowAppearance::HighContrastLight => {
                gpui::WindowAppearance::Light
            }
        }
    }

    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.display.clone()
    }

    fn mouse_position(&self) -> gpui::Point<gpui::Pixels> {
        // Android is primarily touch-based; return a default position.
        // Touch events are delivered through the input callback.
        gpui::Point::default()
    }

    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }

    fn capslock(&self) -> Capslock {
        Capslock::default()
    }

    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.input_handler.lock().0 = Some(input_handler);
        crate::android::jni::reset_ime_shadow();
    }

    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.input_handler.lock().0.take()
    }

    fn prompt(
        &self,
        _level: PromptLevel,
        _msg: &str,
        _detail: Option<&str>,
        _answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        // Android prompts would require JNI calls to show an AlertDialog.
        // Return None to indicate the platform cannot show prompts natively.
        None
    }

    fn activate(&self) {
        // Android windows are always "active" when in the foreground.
        // The system manages window activation via the activity lifecycle.
    }

    fn is_active(&self) -> bool {
        self.window.is_active()
    }

    fn is_hovered(&self) -> bool {
        // Touch-based — always "hovered" when active.
        self.window.is_active()
    }

    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }

    fn set_title(&mut self, title: &str) {
        self.title = title.to_string();
        // Android NativeActivity doesn't have a title bar to set.
        log::debug!("AndroidPlatformWindow::set_title({title})");
    }

    fn set_background_appearance(&self, _background: WindowBackgroundAppearance) {
        // Could toggle transparency on the renderer, but for now no-op.
    }

    fn minimize(&self) {
        // Android apps minimize via the system back/home button, not programmatically.
        log::debug!("AndroidPlatformWindow::minimize — no-op on Android");
    }

    fn zoom(&self) {
        // Android windows are always fullscreen.
    }

    fn toggle_fullscreen(&self) {
        // Android windows are always fullscreen.
    }

    fn is_fullscreen(&self) -> bool {
        true
    }

    fn schedule_frame(&self) {
        self.window.schedule_frame();
    }

    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        let send_callback = MainThreadCallback::new(callback);

        // Also capture the input callback so we can emit momentum scroll
        // events before the GPUI render pass.  The input_callback is stored
        // as an Arc<Mutex<…>> by on_input — we clone the same Arc here.
        //
        // We need a reference to the shared momentum state and the shared
        // input callback so that the frame callback can pump inertia.
        let momentum = Arc::clone(&self.momentum);
        // The input_cb Arc is set up by on_input.  We store a clone of it
        // on the struct so on_request_frame can capture it.
        let input_cb = Arc::clone(&self.momentum_input_cb);
        let input_handler = Arc::clone(&self.input_handler);

        self.window.on_request_frame(move || {
            {
                let events = crate::drain_ime_events();
                if !events.is_empty()
                    && let Some(handler) = input_handler.lock().0.as_mut()
                {
                    for event in events {
                        match event {
                            crate::ImeEvent::Commit(text) => {
                                handler.replace_text_in_range(None, &text);
                                handler.unmark_text();
                            }
                            crate::ImeEvent::SetComposing(text) => {
                                let selected = text.encode_utf16().count();
                                handler.replace_and_mark_text_in_range(
                                    None,
                                    &text,
                                    Some(selected..selected),
                                );
                            }
                            crate::ImeEvent::FinishComposing => handler.unmark_text(),
                            crate::ImeEvent::DeleteSurrounding { before, after } => {
                                if let Some(selection) = handler.selected_text_range(true) {
                                    let start = selection.range.start.saturating_sub(before);
                                    let end = selection.range.end.saturating_add(after);
                                    handler.replace_text_in_range(Some(start..end), "");
                                }
                            }
                        }
                    }
                }
            }

            // ── Drain coalesced touch-scroll deltas ──────────────────
            // The touch callback accumulates scroll deltas into
            // MomentumState rather than emitting ScrollWheel events
            // immediately.  We drain the accumulated delta here,
            // emitting at most ONE ScrollWheel event per frame.
            // This avoids redundant layout passes when Android
            // delivers many MOVE events between frames.
            {
                let mut ms = momentum.lock();

                if ms.has_pending_scroll {
                    let dx = ms.pending_scroll_dx;
                    let dy = ms.pending_scroll_dy;
                    let pos_x = ms.pending_scroll_pos_x;
                    let pos_y = ms.pending_scroll_pos_y;
                    let phase = ms.pending_scroll_phase;

                    // Reset the accumulator.
                    ms.pending_scroll_dx = 0.0;
                    ms.pending_scroll_dy = 0.0;
                    ms.has_pending_scroll = false;

                    // Drop the lock before calling the input callback
                    // to avoid holding it during GPUI dispatch.
                    drop(ms);

                    let position = gpui::point(gpui::px(pos_x), gpui::px(pos_y));
                    if let Some(mut guard) = input_cb.try_lock() {
                        let _ = guard(gpui::PlatformInput::ScrollWheel(gpui::ScrollWheelEvent {
                            position,
                            delta: gpui::ScrollDelta::Pixels(gpui::point(
                                gpui::px(dx),
                                gpui::px(dy),
                            )),
                            modifiers: gpui::Modifiers::default(),
                            touch_phase: phase,
                        }));
                    }
                } else if ms.scroller.is_active() {
                    // ── Momentum scrolling pump ──────────────────────
                    // No active touch drag — pump the momentum scroller.
                    if let Some(delta) = ms.scroller.step() {
                        let position =
                            gpui::point(gpui::px(delta.position_x), gpui::px(delta.position_y));
                        let fling_ended = !ms.scroller.is_active();

                        // Drop the lock before calling the input callback.
                        drop(ms);

                        if let Some(mut guard) = input_cb.try_lock() {
                            let _ =
                                guard(gpui::PlatformInput::ScrollWheel(gpui::ScrollWheelEvent {
                                    position,
                                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                                        gpui::px(delta.dx),
                                        gpui::px(delta.dy),
                                    )),
                                    modifiers: gpui::Modifiers::default(),
                                    touch_phase: gpui::TouchPhase::Moved,
                                }));

                            // If this was the last momentum frame (scroller
                            // deactivated during step), send the Ended event
                            // now so GPUI knows the gesture is complete.
                            if fling_ended {
                                let _ = guard(gpui::PlatformInput::ScrollWheel(
                                    gpui::ScrollWheelEvent {
                                        position,
                                        delta: gpui::ScrollDelta::Pixels(gpui::point(
                                            gpui::px(0.0),
                                            gpui::px(0.0),
                                        )),
                                        modifiers: gpui::Modifiers::default(),
                                        touch_phase: gpui::TouchPhase::Ended,
                                    },
                                ));
                            }
                        }
                    } else {
                        // Fling finished — emit a zero-delta Ended event.
                        let pos = gpui::point(
                            gpui::px(ms.scroller.position_x()),
                            gpui::px(ms.scroller.position_y()),
                        );
                        drop(ms);

                        if let Some(mut guard) = input_cb.try_lock() {
                            let _ =
                                guard(gpui::PlatformInput::ScrollWheel(gpui::ScrollWheelEvent {
                                    position: pos,
                                    delta: gpui::ScrollDelta::Pixels(gpui::point(
                                        gpui::px(0.0),
                                        gpui::px(0.0),
                                    )),
                                    modifiers: gpui::Modifiers::default(),
                                    touch_phase: gpui::TouchPhase::Ended,
                                }));
                        }
                    }
                }
            }

            // Check if text input arrived since last frame — if so, force a
            // render so drain_pending_text() runs and the UI updates.
            let text_dirty =
                crate::TEXT_INPUT_DIRTY.swap(false, std::sync::atomic::Ordering::AcqRel);

            let mut cb = send_callback.lock();
            cb(RequestFrameOptions {
                require_presentation: true,
                force_render: text_dirty,
                ..Default::default()
            });
        });
    }

    fn on_input(&self, callback: Box<dyn FnMut(gpui::PlatformInput) -> DispatchEventResult>) {
        // Bridge AndroidWindow touch/key callbacks → gpui::PlatformInput.
        //
        let input_cb = Arc::new(MainThreadCallback::new(callback));

        // Store a clone for the momentum pump in on_request_frame.
        *self.momentum_input_cb.lock() = {
            let cb = Arc::clone(&input_cb);
            Box::new(move |input: gpui::PlatformInput| -> DispatchEventResult { cb.lock()(input) })
        };

        // ── Touch events → PlatformInput ─────────────────────────────────
        //
        // Android touch events must be translated into both mouse events
        // (for taps / clicks) and scroll-wheel events (for drag-to-scroll).
        //
        // A small state machine distinguishes the two gestures:
        //
        //   DOWN  → record start position, enter "pending" state
        //   MOVE  → if finger moved > threshold → switch to "scrolling",
        //           cancel the mouse-down, emit ScrollWheel deltas
        //   UP    → if still "pending" → emit MouseDown + MouseUp (tap)
        //           if "scrolling"   → emit final ScrollWheel (Ended) +
        //           start momentum fling
        //
        // The threshold is in logical pixels (~8 px ≈ ~3 mm at 160 dpi).
        {
            let cb = Arc::clone(&input_cb);
            let scale_factor = self.window.scale_factor();
            let momentum = Arc::clone(&self.momentum);
            let touch_state = Mutex::new(AndroidTouchState::default());
            let claimed_contacts = Arc::clone(&self.window.direct_contact_claims);

            self.window.on_touch(move |touch| {
                let logical_x = touch.x / scale_factor;
                let logical_y = touch.y / scale_factor;
                let modifiers = gpui::Modifiers::default();
                let position = gpui::point(gpui::px(logical_x), gpui::px(logical_y));

                let pointer_phase = match touch.action {
                    0 => Some(gpui::PointerPhase::Down),
                    1 => Some(gpui::PointerPhase::Up),
                    2 => Some(gpui::PointerPhase::Move),
                    3 => Some(gpui::PointerPhase::Cancel),
                    _ => None,
                };
                let pointer_device = match touch.tool {
                    super::TouchTool::Finger => Some(gpui::PointerDevice::Touch),
                    super::TouchTool::Stylus => Some(gpui::PointerDevice::Pen),
                    super::TouchTool::Other => None,
                };
                if let (Some(phase), Some(device)) = (pointer_phase, pointer_device) {
                    let contact_was_claimed = claimed_contacts.lock().contains(&touch.id);
                    if phase == gpui::PointerPhase::Move && contact_was_claimed {
                        for sample in &touch.history {
                            let sample_x = sample.x / scale_factor;
                            let sample_y = sample.y / scale_factor;
                            let _ = cb.lock()(gpui::PlatformInput::Pointer(gpui::PointerEvent {
                                phase: gpui::PointerPhase::Move,
                                device,
                                pointer_id: touch.id.max(0) as u64,
                                timestamp_ns: sample.timestamp_ns,
                                position: gpui::point(gpui::px(sample_x), gpui::px(sample_y)),
                                pressure: sample
                                    .pressure
                                    .filter(|pressure| pressure.is_finite())
                                    .map(|pressure| pressure.clamp(0.0, 1.0)),
                                buttons: Vec::new(),
                                modifiers,
                            }));
                        }
                    }
                    let result = cb.lock()(gpui::PlatformInput::Pointer(gpui::PointerEvent {
                        phase,
                        device,
                        pointer_id: touch.id.max(0) as u64,
                        timestamp_ns: touch.timestamp_ns,
                        position,
                        pressure: touch
                            .pressure
                            .filter(|pressure| pressure.is_finite())
                            .map(|pressure| pressure.clamp(0.0, 1.0)),
                        buttons: Vec::new(),
                        modifiers,
                    }));
                    let claim_phase = match phase {
                        gpui::PointerPhase::Down => crate::event_stages::ContactPhase::Down,
                        gpui::PointerPhase::Move => crate::event_stages::ContactPhase::Move,
                        gpui::PointerPhase::Up => crate::event_stages::ContactPhase::Up,
                        gpui::PointerPhase::Cancel => crate::event_stages::ContactPhase::Cancel,
                    };
                    let was_claimed = crate::event_stages::route_direct_contact(
                        &mut claimed_contacts.lock(),
                        touch.id,
                        claim_phase,
                        phase == gpui::PointerPhase::Down && result.direct_pointer_captured,
                    );
                    if was_claimed {
                        if matches!(phase, gpui::PointerPhase::Up | gpui::PointerPhase::Cancel) {
                            claimed_contacts.lock().remove(&touch.id);
                            touch_state.lock().remove(touch.id);
                        }
                        return;
                    }
                }

                let mut state = touch_state.lock();

                match touch.action {
                    // ACTION_DOWN / ACTION_POINTER_DOWN
                    0 => {
                        {
                            let mut ms = momentum.lock();
                            ms.scroller.cancel();
                            ms.velocity_tracker.reset();
                            ms.pending_scroll_dx = 0.0;
                            ms.pending_scroll_dy = 0.0;
                            ms.has_pending_scroll = false;
                        }

                        state.upsert(touch.id, logical_x, logical_y);
                        if state.active_count() == 1 {
                            state.gesture = AndroidTouchGesture::Pending {
                                start_x: logical_x,
                                start_y: logical_y,
                            };
                        }

                        if let Some((x, y, delta, phase)) = state.pinch_update() {
                            let mut guard = cb.lock();
                            let _ = guard(gpui::PlatformInput::Pinch(gpui::PinchEvent {
                                position: gpui::point(gpui::px(x), gpui::px(y)),
                                delta,
                                modifiers,
                                phase,
                            }));
                        }
                    }

                    // ACTION_MOVE
                    2 => {
                        state.upsert(touch.id, logical_x, logical_y);

                        if matches!(state.gesture, AndroidTouchGesture::Pinching { .. })
                            || state.active_count() == 2
                        {
                            if let Some((x, y, delta, phase)) = state.pinch_update() {
                                let mut ms = momentum.lock();
                                ms.scroller.cancel();
                                ms.velocity_tracker.reset();
                                ms.pending_scroll_dx = 0.0;
                                ms.pending_scroll_dy = 0.0;
                                ms.has_pending_scroll = false;
                                drop(ms);

                                let mut guard = cb.lock();
                                let _ = guard(gpui::PlatformInput::Pinch(gpui::PinchEvent {
                                    position: gpui::point(gpui::px(x), gpui::px(y)),
                                    delta,
                                    modifiers,
                                    phase,
                                }));
                                return;
                            }
                        }

                        if state.active_count() != 1 {
                            return;
                        }

                        match state.gesture {
                            AndroidTouchGesture::Pending { start_x, start_y } => {
                                let dx = logical_x - start_x;
                                let dy = logical_y - start_y;
                                let distance = (dx * dx + dy * dy).sqrt();

                                if distance > ANDROID_SCROLL_SLOP {
                                    // Probe GPUI with MouseDown + MouseMove before committing
                                    // to container scrolling so draggable controls (sliders,
                                    // knobs, canvas handles) that call `cx.stop_propagation()`
                                    // claim the gesture as a drag instead of scrolling.
                                    let start_pos = gpui::point(gpui::px(start_x), gpui::px(start_y));
                                    let captured_drag = {
                                        let mut guard = cb.lock();
                                        let down_res = guard(gpui::PlatformInput::MouseDown(
                                            gpui::MouseDownEvent {
                                                button: gpui::MouseButton::Left,
                                                position: start_pos,
                                                modifiers,
                                                click_count: 1,
                                                first_mouse: false,
                                            },
                                        ));
                                        let move_res = guard(gpui::PlatformInput::MouseMove(
                                            gpui::MouseMoveEvent {
                                                position,
                                                modifiers,
                                                pressed_button: Some(gpui::MouseButton::Left),
                                            },
                                        ));
                                        if !down_res.propagate || !move_res.propagate {
                                            true
                                        } else {
                                            let _ = guard(gpui::PlatformInput::MouseUp(
                                                gpui::MouseUpEvent {
                                                    button: gpui::MouseButton::Left,
                                                    position: start_pos,
                                                    modifiers,
                                                    click_count: 0,
                                                },
                                            ));
                                            false
                                        }
                                    };

                                    if captured_drag {
                                        state.gesture = AndroidTouchGesture::Dragging;
                                        let mut ms = momentum.lock();
                                        ms.scroller.cancel();
                                        ms.velocity_tracker.reset();
                                        ms.pending_scroll_dx = 0.0;
                                        ms.pending_scroll_dy = 0.0;
                                        ms.has_pending_scroll = false;
                                        return;
                                    }

                                    state.gesture = AndroidTouchGesture::Scrolling {
                                        prev_x: logical_x,
                                        prev_y: logical_y,
                                    };
                                    let mut ms = momentum.lock();
                                    ms.velocity_tracker.record(logical_x, logical_y);
                                    ms.pending_scroll_dx += dx;
                                    ms.pending_scroll_dy += dy;
                                    ms.pending_scroll_pos_x = logical_x;
                                    ms.pending_scroll_pos_y = logical_y;
                                    if !ms.has_pending_scroll {
                                        ms.pending_scroll_phase = gpui::TouchPhase::Started;
                                    }
                                    ms.has_pending_scroll = true;
                                    return;
                                }

                                let mut ms = momentum.lock();
                                ms.velocity_tracker.record(logical_x, logical_y);
                                drop(ms);

                                let mut guard = cb.lock();
                                let _ = guard(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                    position,
                                    modifiers,
                                    pressed_button: Some(gpui::MouseButton::Left),
                                }));
                            }
                            AndroidTouchGesture::Dragging => {
                                let mut guard = cb.lock();
                                let _ = guard(gpui::PlatformInput::MouseMove(gpui::MouseMoveEvent {
                                    position,
                                    modifiers,
                                    pressed_button: Some(gpui::MouseButton::Left),
                                }));
                            }
                            AndroidTouchGesture::Scrolling { prev_x, prev_y } => {
                                let dx = logical_x - prev_x;
                                let dy = logical_y - prev_y;
                                state.gesture = AndroidTouchGesture::Scrolling {
                                    prev_x: logical_x,
                                    prev_y: logical_y,
                                };
                                let mut ms = momentum.lock();
                                ms.velocity_tracker.record(logical_x, logical_y);
                                ms.pending_scroll_dx += dx;
                                ms.pending_scroll_dy += dy;
                                ms.pending_scroll_pos_x = logical_x;
                                ms.pending_scroll_pos_y = logical_y;
                                if !ms.has_pending_scroll {
                                    ms.pending_scroll_phase = gpui::TouchPhase::Moved;
                                }
                                ms.has_pending_scroll = true;
                            }
                            AndroidTouchGesture::Idle | AndroidTouchGesture::Pinching { .. } => {}
                        }
                    }

                    // ACTION_UP / ACTION_CANCEL / ACTION_POINTER_UP
                    1 | 3 => {
                        let cancelled = touch.action == crate::event_stages::TOUCH_ACTION_CANCEL;
                        if state.end_pinch() {
                            state.remove(touch.id);
                            let mut ms = momentum.lock();
                            ms.scroller.cancel();
                            ms.velocity_tracker.reset();
                            ms.pending_scroll_dx = 0.0;
                            ms.pending_scroll_dy = 0.0;
                            ms.has_pending_scroll = false;
                            drop(ms);

                            let mut guard = cb.lock();
                            let _ = guard(gpui::PlatformInput::Pinch(gpui::PinchEvent {
                                position,
                                delta: 0.0,
                                modifiers,
                                phase: gpui::TouchPhase::Ended,
                            }));
                            return;
                        }

                        state.remove(touch.id);

                        match state.gesture {
                            AndroidTouchGesture::Pending { start_x, start_y } => {
                                {
                                    let mut ms = momentum.lock();
                                    ms.velocity_tracker.reset();
                                    ms.has_pending_scroll = false;
                                }

                                if !cancelled {
                                    let tap_pos = gpui::point(gpui::px(start_x), gpui::px(start_y));
                                    let mut guard = cb.lock();
                                    let _ = guard(gpui::PlatformInput::MouseDown(
                                        gpui::MouseDownEvent {
                                            button: gpui::MouseButton::Left,
                                            position: tap_pos,
                                            modifiers,
                                            click_count: 1,
                                            first_mouse: false,
                                        },
                                    ));
                                    let _ =
                                        guard(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                            button: gpui::MouseButton::Left,
                                            position: tap_pos,
                                            modifiers,
                                            click_count: 1,
                                        }));
                                }
                            }
                            AndroidTouchGesture::Dragging => {
                                {
                                    let mut ms = momentum.lock();
                                    ms.velocity_tracker.reset();
                                    ms.scroller.cancel();
                                    ms.has_pending_scroll = false;
                                }
                                let mut guard = cb.lock();
                                let _ = guard(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                    button: gpui::MouseButton::Left,
                                    position,
                                    modifiers,
                                    click_count: if cancelled { 0 } else { 1 },
                                }));
                            }
                            AndroidTouchGesture::Scrolling { prev_x, prev_y } => {
                                let dx = logical_x - prev_x;
                                let dy = logical_y - prev_y;
                                let mut ms = momentum.lock();

                                let total_dx = ms.pending_scroll_dx + dx;
                                let total_dy = ms.pending_scroll_dy + dy;
                                ms.pending_scroll_dx = 0.0;
                                ms.pending_scroll_dy = 0.0;
                                ms.has_pending_scroll = false;

                                if cancelled {
                                    ms.velocity_tracker.reset();
                                    ms.scroller.cancel();
                                } else {
                                    let (vx, vy) = ms.velocity_tracker.velocity();
                                    ms.velocity_tracker.reset();
                                    ms.scroller.fling(vx, vy, logical_x, logical_y);
                                }
                                drop(ms);

                                let mut guard = cb.lock();
                                let _ = guard(gpui::PlatformInput::ScrollWheel(
                                    gpui::ScrollWheelEvent {
                                        position,
                                        delta: gpui::ScrollDelta::Pixels(gpui::point(
                                            gpui::px(total_dx),
                                            gpui::px(total_dy),
                                        )),
                                        modifiers,
                                        touch_phase: gpui::TouchPhase::Ended,
                                    },
                                ));
                                let _ = guard(gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
                                    button: gpui::MouseButton::Left,
                                    position,
                                    modifiers,
                                    click_count: 0,
                                }));
                            }
                            AndroidTouchGesture::Idle | AndroidTouchGesture::Pinching { .. } => {}
                        }

                        state.gesture = AndroidTouchGesture::Idle;
                    }

                    _ => {}
                }
            });
        }

        // ── Key events → PlatformInput ───────────────────────────────────
        {
            let cb = Arc::clone(&input_cb);
            self.window.on_key_event(move |key_event| {
                use crate::android::keyboard::{
                    AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, android_key_to_keystroke,
                };

                // On KeyDown, dispatch text through the global callback so
                // custom TextInput components (PENDING_TEXT) receive it.
                if key_event.action == AKEY_EVENT_ACTION_DOWN {
                    match key_event.key_code {
                        67 => crate::dispatch_text_input("\x08"), // KEYCODE_DEL (backspace)
                        21 => crate::dispatch_text_input("\x1b[D"), // DPAD_LEFT
                        22 => crate::dispatch_text_input("\x1b[C"), // DPAD_RIGHT
                        122 => crate::dispatch_text_input("\x1b[H"), // MOVE_HOME
                        123 => crate::dispatch_text_input("\x1b[F"), // MOVE_END
                        _ => {
                            if key_event.unicode_char != 0 {
                                if let Some(c) = char::from_u32(key_event.unicode_char) {
                                    let s = c.to_string();
                                    crate::dispatch_text_input(&s);
                                }
                            }
                            false
                        }
                    };
                }

                let keystroke = match android_key_to_keystroke(
                    key_event.key_code,
                    key_event.meta_state,
                    key_event.unicode_char,
                ) {
                    Some(ks) => ks,
                    None => return, // Modifier-only or unmapped key
                };

                let event = if key_event.action == AKEY_EVENT_ACTION_DOWN {
                    gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                        keystroke,
                        is_held: false,
                        prefer_character_input: key_event.unicode_char != 0,
                    })
                } else if key_event.action == AKEY_EVENT_ACTION_UP {
                    gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke })
                } else {
                    return; // ACTION_MULTIPLE or unknown
                };

                let mut guard = cb.lock();
                let _ = guard(event);
            });
        }
    }

    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        // Wire the callback to AndroidWindow's active status change.
        let send_callback = MainThreadCallback::new(callback);
        self.window.on_active_status_change(move |active| {
            let mut cb = send_callback.lock();
            cb(active);
        });
    }

    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        let _callback = Mutex::new(callback);
        // No hover concept on touch devices
    }

    fn on_resize(&self, callback: Box<dyn FnMut(gpui::Size<gpui::Pixels>, f32)>) {
        // Adapt the two-argument GPUI callback to the wrapper's
        // single-argument shape at construction.
        let mut callback = callback;
        let send_callback = Arc::new(MainThreadCallback::new(Box::new(
            move |(size, scale): (gpui::Size<gpui::Pixels>, f32)| callback(size, scale),
        )));
        self.window.on_resize(move |device_size, scale| {
            let mut cb = send_callback.lock();
            cb((
                gpui::size(
                    gpui::px(device_size.width.0 as f32 / scale),
                    gpui::px(device_size.height.0 as f32 / scale),
                ),
                scale,
            ));
        });
    }

    fn on_moved(&self, _callback: Box<dyn FnMut()>) {
        // Android windows don't move — they're always fullscreen.
    }

    fn on_should_close(&self, _callback: Box<dyn FnMut() -> bool>) {
        // Android app lifecycle is managed by the system.
    }

    fn on_hit_test_window_control(&self, _callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        // No window controls on Android.
    }

    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        let send_callback = MainThreadFnOnce::new(callback);
        self.window.on_close(move || send_callback.call_once());
    }

    fn on_appearance_changed(&self, mut callback: Box<dyn FnMut()>) {
        // Wire to system dark mode changes via Configuration. The wrapper
        // carries single-argument callbacks, so adapt the nullary GPUI
        // callback to a unit argument at construction.
        let send_callback = MainThreadCallback::new(Box::new(move |()| callback()));
        self.window.on_appearance_changed(move |_appearance| {
            let mut cb = send_callback.lock();
            cb(());
        });
    }

    fn draw(&self, scene: &gpui::Scene) {
        // gpui_wgpu::WgpuRenderer natively consumes gpui::Scene — no bridging needed.
        log::trace!(
            "AndroidPlatformWindow::draw — {} quads, {} shadows",
            scene.quads.len(),
            scene.shadows.len(),
        );

        self.window.draw(scene);
    }

    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.window
            .sprite_atlas()
            .unwrap_or_else(|| Arc::new(FallbackAtlas::new()))
    }

    fn is_subpixel_rendering_supported(&self) -> bool {
        self.window.supports_subpixel_aa()
    }

    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.window.gpu_specs()
    }

    fn a11y_init(&self, callbacks: gpui::A11yCallbacks) {
        crate::accessibility::init(callbacks);
    }

    fn a11y_tree_update(&self, tree_update: accesskit::TreeUpdate) {
        crate::accessibility::update(tree_update);
    }

    fn a11y_update_window_bounds(&self) {
        #[cfg(target_os = "android")]
        crate::android::jni::notify_accessibility_changed();
    }

    fn update_ime_position(&self, bounds: gpui::Bounds<gpui::Pixels>) {
        // Update the IME candidate window position via JNI.
        // Calls InputMethodManager.updateCursorAnchorInfo() with a
        // CursorAnchorInfo built from the given bounds.
        // Requires API level 21+ (Lollipop).

        use crate::android::jni as jni_helpers;
        use jni::objects::JValue;

        let x: f32 = bounds.origin.x.into();
        let y: f32 = bounds.origin.y.into();
        let h: f32 = bounds.size.height.into();
        let ime_bounds = (x, y, h);
        // Coalesce: identical carets skip the JNI round-trip entirely (the
        // predicate is unit-tested in `crate::event_stages`).
        if !crate::event_stages::ime_anchor_changed(
            self.window.state.lock().last_ime_bounds,
            x,
            y,
            h,
        ) {
            return;
        }

        if self.ime_jni_cache.lock().is_some() {
            let updated = jni_helpers::with_env(|env| {
                let cache = self.ime_jni_cache.lock();
                let cache = cache
                    .as_ref()
                    .ok_or_else(|| "IME JNI cache was cleared".to_string())?;
                update_cursor_anchor_info(
                    env,
                    cache.input_method_manager.as_obj(),
                    cache.decor_view.as_obj(),
                    x,
                    y,
                    h,
                )
            });
            if updated.is_ok() {
                self.window.state.lock().last_ime_bounds = Some(ime_bounds);
            } else {
                // The Activity/view may have been recreated; resolve fresh
                // objects on the next update rather than retaining stale refs.
                self.ime_jni_cache.lock().take();
            }
            return;
        }

        let updated = jni_helpers::with_env(|env| {
            let activity = jni_helpers::activity(env)?;

            // 1. Get InputMethodManager
            let service_name = env.new_string("input_method").map_err(|e| e.to_string())?;
            let imm = env
                .call_method(
                    &activity,
                    jni::jni_str!("getSystemService"),
                    jni::jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&service_name)],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    env.exception_clear();
                    e.to_string()
                })?;
            if imm.is_null() {
                return Err("getSystemService returned null".to_string());
            }

            // 2. Build CursorAnchorInfo
            let builder = env
                .new_object(
                    jni::jni_str!("android/view/inputmethod/CursorAnchorInfo$Builder"),
                    jni::jni_sig!("()V"),
                    &[],
                )
                .map_err(|e| {
                    env.exception_clear();
                    e.to_string()
                })?;

            let _ = env.call_method(
                &builder,
                jni::jni_str!("setInsertionMarkerLocation"),
                jni::jni_sig!("(FFFFI)Landroid/view/inputmethod/CursorAnchorInfo$Builder;"),
                &[
                    JValue::Float(x),
                    JValue::Float(y),
                    JValue::Float(y + h * 0.8),
                    JValue::Float(y + h),
                    JValue::Int(0),
                ],
            );
            env.exception_clear();

            let anchor_info = env
                .call_method(
                    &builder,
                    jni::jni_str!("build"),
                    jni::jni_sig!("()Landroid/view/inputmethod/CursorAnchorInfo;"),
                    &[],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    env.exception_clear();
                    e.to_string()
                })?;
            if anchor_info.is_null() {
                return Err("CursorAnchorInfo.build() returned null".to_string());
            }

            // 3. Get decor view: activity.getWindow().getDecorView()
            let window = env
                .call_method(
                    &activity,
                    jni::jni_str!("getWindow"),
                    jni::jni_sig!("()Landroid/view/Window;"),
                    &[],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    env.exception_clear();
                    e.to_string()
                })?;
            if window.is_null() {
                return Err("getWindow() returned null".to_string());
            }

            let decor_view = env
                .call_method(
                    &window,
                    jni::jni_str!("getDecorView"),
                    jni::jni_sig!("()Landroid/view/View;"),
                    &[],
                )
                .and_then(|v| v.l())
                .map_err(|e| {
                    env.exception_clear();
                    e.to_string()
                })?;
            if decor_view.is_null() {
                return Err("getDecorView() returned null".to_string());
            }

            // 4. imm.updateCursorAnchorInfo(view, info)
            let update = env.call_method(
                &imm,
                jni::jni_str!("updateCursorAnchorInfo"),
                jni::jni_sig!("(Landroid/view/View;Landroid/view/inputmethod/CursorAnchorInfo;)V"),
                &[JValue::Object(&decor_view), JValue::Object(&anchor_info)],
            );
            if let Err(error) = update {
                env.exception_clear();
                return Err(error.to_string());
            }

            if let (Ok(input_method_manager), Ok(decor_view)) =
                (env.new_global_ref(&imm), env.new_global_ref(&decor_view))
            {
                *self.ime_jni_cache.lock() = Some(ImeJniCache {
                    input_method_manager,
                    decor_view,
                });
            }

            log::trace!("update_ime_position: x={:.0} y={:.0} h={:.0}", x, y, h);

            Ok(())
        });
        if updated.is_ok() {
            self.window.state.lock().last_ime_bounds = Some(ime_bounds);
        }
    }
}

fn update_cursor_anchor_info(
    env: &mut jni::Env<'_>,
    input_method_manager: &jni::objects::JObject<'_>,
    decor_view: &jni::objects::JObject<'_>,
    x: f32,
    y: f32,
    height: f32,
) -> std::result::Result<(), String> {
    use jni::objects::JValue;

    let builder = env
        .new_object(
            jni::jni_str!("android/view/inputmethod/CursorAnchorInfo$Builder"),
            jni::jni_sig!("()V"),
            &[],
        )
        .map_err(|error| {
            env.exception_clear();
            error.to_string()
        })?;

    let _ = env.call_method(
        &builder,
        jni::jni_str!("setInsertionMarkerLocation"),
        jni::jni_sig!("(FFFFI)Landroid/view/inputmethod/CursorAnchorInfo$Builder;"),
        &[
            JValue::Float(x),
            JValue::Float(y),
            JValue::Float(y + height * 0.8),
            JValue::Float(y + height),
            JValue::Int(0),
        ],
    );
    env.exception_clear();

    let anchor_info = env
        .call_method(
            &builder,
            jni::jni_str!("build"),
            jni::jni_sig!("()Landroid/view/inputmethod/CursorAnchorInfo;"),
            &[],
        )
        .and_then(|value| value.l())
        .map_err(|error| {
            env.exception_clear();
            error.to_string()
        })?;
    if anchor_info.is_null() {
        return Err("CursorAnchorInfo.build() returned null".to_string());
    }

    let _ = env.call_method(
        input_method_manager,
        jni::jni_str!("updateCursorAnchorInfo"),
        jni::jni_sig!("(Landroid/view/View;Landroid/view/inputmethod/CursorAnchorInfo;)V"),
        &[JValue::Object(decor_view), JValue::Object(&anchor_info)],
    );
    env.exception_clear();
    Ok(())
}

// ── Fallback atlas ────────────────────────────────────────────────────────────

/// A minimal fallback `PlatformAtlas` used only when the renderer is not
/// available (e.g. before the wgpu surface is created).  Once the
/// `gpui_wgpu::WgpuRenderer` is initialised, `sprite_atlas()` returns the
/// real `WgpuAtlas` from the renderer instead.
struct FallbackAtlas {
    state: Mutex<FallbackAtlasState>,
}

struct FallbackAtlasState {
    next_id: u32,
    tiles: HashMap<AtlasKey, AtlasTile>,
}

impl FallbackAtlas {
    fn new() -> Self {
        Self {
            state: Mutex::new(FallbackAtlasState {
                next_id: 1,
                tiles: HashMap::new(),
            }),
        }
    }
}

impl PlatformAtlas for FallbackAtlas {
    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> anyhow::Result<
            Option<(gpui::Size<gpui::DevicePixels>, std::borrow::Cow<'a, [u8]>)>,
        >,
    ) -> anyhow::Result<Option<AtlasTile>> {
        let mut state = self.state.lock();

        if let Some(tile) = state.tiles.get(&key) {
            return Ok(Some(tile.clone()));
        }

        // A fallback atlas has no drawable backing store. Defer rasterization
        // until the real atlas is restored with the surface.
        let _ = build;
        let data: Option<(gpui::Size<gpui::DevicePixels>, Vec<u8>)> = None;
        if let Some((size, _pixels)) = data {
            let id = state.next_id;
            state.next_id += 1;

            let tile = AtlasTile {
                texture_id: gpui::AtlasTextureId {
                    index: 0,
                    kind: gpui::AtlasTextureKind::Monochrome,
                },
                tile_id: gpui::TileId(id),
                padding: 0,
                bounds: gpui::Bounds {
                    origin: gpui::point(gpui::DevicePixels(0), gpui::DevicePixels(0)),
                    size,
                },
            };

            state.tiles.insert(key, tile.clone());
            Ok(Some(tile))
        } else {
            Ok(None)
        }
    }

    fn remove(&self, key: &AtlasKey) {
        self.state.lock().tiles.remove(key);
    }
}

// ── WindowList helper ─────────────────────────────────────────────────────────

/// Tracks all live `AndroidWindow` instances in the process.
///
/// On a typical Android device there is at most one window, but the list
/// supports more for forward compatibility.
#[derive(Default)]
pub struct WindowList {
    windows: Vec<Arc<AndroidWindow>>,
}

impl WindowList {
    /// Add a window to the list.
    pub fn push(&mut self, window: Arc<AndroidWindow>) {
        self.windows.push(window);
    }

    /// Remove and return the window with the given `id`, if present.
    pub fn remove(&mut self, id: u64) -> Option<Arc<AndroidWindow>> {
        if let Some(pos) = self.windows.iter().position(|w| w.id() == id) {
            Some(self.windows.remove(pos))
        } else {
            None
        }
    }

    /// Find a window by id (shared reference).
    pub fn get(&self, id: u64) -> Option<&Arc<AndroidWindow>> {
        self.windows.iter().find(|w| w.id() == id)
    }

    /// Returns the first (primary) window, if any.
    pub fn primary(&self) -> Option<&Arc<AndroidWindow>> {
        self.windows.first()
    }

    /// Iterate over all windows.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<AndroidWindow>> {
        self.windows.iter()
    }

    pub fn len(&self) -> usize {
        self.windows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }
}

// ── tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_window_geometry() {
        let w = AndroidWindow::headless(1080, 1920, 3.0);
        assert_eq!(w.physical_size().width, DevicePixels(1080));
        assert_eq!(w.physical_size().height, DevicePixels(1920));
        assert!((w.scale_factor() - 3.0).abs() < f32::EPSILON);
        assert!(!w.has_surface());
        assert!(!w.is_active());
    }

    #[test]
    fn headless_window_logical_size() {
        let w = AndroidWindow::headless(1080, 1920, 3.0);
        let ls = w.logical_size();
        assert!((ls.width.0 - 360.0).abs() < f32::EPSILON);
        assert!((ls.height.0 - 640.0).abs() < f32::EPSILON);
    }

    #[test]
    fn headless_window_bounds_origin_is_zero() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        let b = w.bounds();
        assert_eq!(b.origin.x, DevicePixels(0));
        assert_eq!(b.origin.y, DevicePixels(0));
    }

    #[test]
    fn window_id_is_stable() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        assert_eq!(w.id(), w.id());
    }

    #[test]
    fn headless_windows_have_unique_ids() {
        let first = AndroidWindow::headless(1080, 1920, 2.0);
        let second = AndroidWindow::headless(1080, 1920, 2.0);
        assert_ne!(first.id(), second.id());
    }

    #[test]
    fn window_appearance_defaults_to_light() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        assert_eq!(w.appearance(), WindowAppearance::Light);
    }

    #[test]
    fn window_set_appearance_dark() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        w.set_appearance(WindowAppearance::Dark);
        assert_eq!(w.appearance(), WindowAppearance::Dark);
    }

    #[test]
    fn window_appearance_callback_fires() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);

        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fired_clone = fired.clone();

        w.on_appearance_changed(move |_| {
            fired_clone.store(true, std::sync::atomic::Ordering::Relaxed);
        });

        w.set_appearance(WindowAppearance::Dark);
        assert!(fired.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn window_appearance_callback_not_fired_if_unchanged() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        // Default is Light; setting Light again should not fire.
        let fired = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let fired_clone = fired.clone();

        w.on_appearance_changed(move |_| {
            fired_clone.store(true, std::sync::atomic::Ordering::Relaxed);
        });

        w.set_appearance(WindowAppearance::Light);
        assert!(!fired.load(std::sync::atomic::Ordering::Relaxed));
    }

    #[test]
    fn touch_callback_fires() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        let received = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<TouchPoint>::new()));
        let r2 = received.clone();

        w.on_touch(move |pt| {
            r2.lock().push(pt);
        });

        w.handle_touch(TouchPoint {
            id: 1,
            x: 100.0,
            y: 200.0,
            action: 0,
            ..Default::default()
        });

        let pts = received.lock();
        assert_eq!(pts.len(), 1);
        assert_eq!(pts[0].id, 1);
    }

    #[test]
    fn key_callback_fires() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        let received = std::sync::Arc::new(parking_lot::Mutex::new(Vec::<AndroidKeyEvent>::new()));
        let r2 = received.clone();

        w.on_key_event(move |e| {
            r2.lock().push(e);
        });

        w.handle_key_event(AndroidKeyEvent {
            key_code: 29, // KEYCODE_A
            action: 0,
            meta_state: 0,
            unicode_char: b'a' as u32,
        });

        let events = received.lock();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].key_code, 29);
    }

    #[test]
    fn scheduled_frame_wakes_the_pump_until_delivered() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        assert!(!w.needs_frame_pump());
        w.schedule_frame();
        assert!(
            w.needs_frame_pump(),
            "one-shot animation must wake the poll"
        );
        w.request_frame();
        assert!(!w.needs_frame_pump(), "delivery consumes the demand");
        // Re-scheduling from inside the delivered frame keeps demand.
        let w2 = AndroidWindow::headless(1080, 1920, 2.0);
        let w2_capture = w2.clone();
        w2.on_request_frame(move || w2_capture.schedule_frame());
        w2.schedule_frame();
        w2.request_frame();
        assert!(w2.needs_frame_pump());
    }

    #[test]
    fn request_frame_callback_fires() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let c2 = count.clone();

        w.on_request_frame(move || {
            c2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });

        w.request_frame();
        w.request_frame();

        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    #[test]
    fn window_list_push_get_remove() {
        let mut list = WindowList::default();
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        let id = w.id();

        list.push(w);
        assert_eq!(list.len(), 1);
        assert!(list.get(id).is_some());

        let removed = list.remove(id);
        assert!(removed.is_some());
        assert!(list.is_empty());
        assert!(list.get(id).is_none());
    }

    #[test]
    fn window_list_primary() {
        let mut list = WindowList::default();
        list.push(AndroidWindow::headless(1080, 1920, 2.0));
        assert!(list.primary().is_some());
    }

    #[test]
    fn window_list_remove_missing_returns_none() {
        let mut list = WindowList::default();
        assert!(list.remove(0xDEADBEEF).is_none());
    }

    #[test]
    fn subpixel_aa_false_for_headless() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        assert!(!w.supports_subpixel_aa());
    }

    #[test]
    fn gpu_specs_none_for_headless() {
        let w = AndroidWindow::headless(1080, 1920, 2.0);
        assert!(w.gpu_specs().is_none());
    }

    #[test]
    fn android_touch_state_reports_pinch_geometry_for_two_touches() {
        let mut state = AndroidTouchState::default();
        state.upsert(1, 0.0, 0.0);
        assert_eq!(state.pinch_geometry(), None);

        state.upsert(2, 6.0, 8.0);
        let (x, y, distance) = state.pinch_geometry().unwrap();
        assert_eq!(x, 3.0);
        assert_eq!(y, 4.0);
        assert_eq!(distance, 10.0);
    }

    #[test]
    fn android_touch_state_reports_incremental_pinch_delta() {
        let mut state = AndroidTouchState::default();
        state.upsert(1, 0.0, 0.0);
        state.upsert(2, 10.0, 0.0);

        let (_, _, delta, phase) = state.pinch_update().unwrap();
        assert_eq!(delta, 0.0);
        assert_eq!(phase, gpui::TouchPhase::Started);

        state.upsert(2, 15.0, 0.0);
        let (_, _, delta, phase) = state.pinch_update().unwrap();
        assert_eq!(delta, 0.5);
        assert_eq!(phase, gpui::TouchPhase::Moved);
    }

    #[test]
    fn android_touch_state_ends_active_pinch() {
        let mut state = AndroidTouchState::default();
        state.upsert(1, 0.0, 0.0);
        state.upsert(2, 10.0, 0.0);
        state.pinch_update().unwrap();

        assert!(state.end_pinch());
        assert_eq!(state.gesture, AndroidTouchGesture::Idle);
        assert!(!state.end_pinch());
    }

    #[test]
    fn android_touch_state_drops_contacts_beyond_capacity() {
        let mut state = AndroidTouchState::default();
        for id in 0..=ANDROID_MAX_TOUCHES as i32 {
            state.upsert(id, id as f32, 0.0);
        }

        assert_eq!(state.active_count(), ANDROID_MAX_TOUCHES);
        assert_eq!(state.active[0].unwrap().id, 0);
        assert!(state.active.iter().flatten().all(|touch| touch.id != 8));
    }
}
