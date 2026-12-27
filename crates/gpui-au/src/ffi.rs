//! C-compatible FFI functions for embedding GPUI in macOS Audio Unit `ViewControllers`.
//!
//! Every export is `unsafe` with a documented pointer/thread contract
//! and runs inside `ffi_boundary`, so a guest panic unwinds to the ABI
//! fallback instead of across the C boundary. The window itself is
//! reached only through the leased slot in `window/au_window_ptr.rs`.
//!
//! Note: `redundant_closure_for_method_calls` is expected below because the
//! `|window| window.method()` closures cannot use method paths: `AuWindow`
//! lives in the private `au_window` module and is unnameable from here.
#![expect(
    clippy::redundant_closure_for_method_calls,
    reason = "AuWindow is unnameable here: module au_window is private, so window closures cannot be replaced by method paths"
)]

use crate::helpers::{nslog, nslog_verbose};
use crate::params::AuParameterTree;
use crate::window::{
    PENDING_VIEW, PendingViewInfo, clear_last_opened_instance, defer_until_instance_idle,
    take_last_opened_instance, unregister_au_window_handle, with_au_window_handle,
};
use gpui::{
    App, AppCell, AppContext, Context, Entity, IntoElement, MouseButton, PlatformInput, Render,
    Styled, Window, WindowOptions, div, point, px,
};
use gpui_foreign_parent::{
    EditorHandle, OwnedEditorRegistry, ffi_boundary, fill_out_buffer, optional_c_string,
};
use objc::runtime::Object;
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::c_char;
use std::rc::Rc;
use std::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};

static INIT_LOGGER: Once = Once::new();

fn init_logger() {
    INIT_LOGGER.call_once(|| {
        let _ = env_logger::Builder::from_default_env()
            .filter_level(log::LevelFilter::Info)
            .try_init();
    });
}

// ── Root View ────────────────────────────────────────────────────────────────

/// Neutral placeholder root for the C entry point.
///
/// The C ABI cannot carry a Rust factory, so [`gpui_au_create`] renders
/// an empty root. Hosts that need real editor content inject it through
/// [`gpui_au_create_with`]; see `examples/demo_root_view.rs`.
struct PlaceholderRootView;

impl Render for PlaceholderRootView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

// ── Context ──────────────────────────────────────────────────────────────────

/// Editor instance behind the opaque context token passed to/from Swift.
///
/// Each context owns its own [`EditorHandle`] and [`Arc<AuParameterTree>`] so
/// multiple `AUv3` plugin instances on the host main thread stay isolated, and
/// real-time audio/automation threads can read/write parameters without
/// touching `!Send` `AuWindow` state.
///
/// Contexts live in [`AU_CONTEXTS`]; the `*mut AuContext` crossing the C ABI
/// is the registry token cast to a pointer, never a dereferenceable address.
/// Stale, forged, or double-destroyed tokens resolve to "no context"
/// instead of dereferencing freed memory.
pub struct AuContext {
    _plugin_type: String,
    window_handle: Option<EditorHandle>,
    parameters: Arc<AuParameterTree>,
    /// Prevents GPUI's `AppCell` (or headless test owner) from being deallocated after `Application::run()` returns.
    ///
    /// `Application::run(self`, callback) consumes self and the callback's captured Rc<AppCell>
    /// is dropped after the callback completes. Since `AuPlatform::run()` calls the callback
    /// immediately (unlike macOS/iOS platforms which block or defer), all Rc references would
    /// reach zero and `AppCell` would be deallocated. This clone keeps the refcount positive
    /// for the lifetime of the AU plugin view.
    _app_cell: Rc<dyn std::any::Any>,
}

impl AuContext {
    /// Create a new AU context (for use by external crates like plugins-ffi).
    ///
    /// Picks up the `(EditorHandle, Arc<AuParameterTree>)` registered by the
    /// preceding `AuPlatform::open_window` call on this thread, if any.
    pub fn new(plugin_type: String, app_cell: Rc<AppCell>) -> Self {
        let (window_handle, parameters) = match take_last_opened_instance() {
            Some((handle, params)) => (Some(handle), params),
            None => (
                None,
                Arc::new(AuParameterTree::with_default_plugin_params()),
            ),
        };
        Self {
            _plugin_type: plugin_type,
            window_handle,
            parameters,
            _app_cell: app_cell,
        }
    }

    /// Shared parameter tree for real-time audio and UI access. Value
    /// get/set is lock-free; observer fan-out takes the observer lock on
    /// the setter thread when observers are registered.
    pub fn parameters(&self) -> &Arc<AuParameterTree> {
        &self.parameters
    }
}

thread_local! {
    /// Live AU contexts on the host main thread, keyed by token.
    static AU_CONTEXTS: OwnedEditorRegistry<AuContext> = OwnedEditorRegistry::new();
}

/// Parameter-tree table for `CoreAudio` real-time render/automation threads
/// that must never block on a UI-thread `Mutex` or heap allocation on the
/// fast path.
///
/// The first `PARAM_TREE_SLOTS` concurrent AU instances live in a fixed atomic
/// slot table: UI-thread `insert`/`remove` serialize on `writer_lock` (never
/// touched by real-time readers), while `get` clones the `Arc<AuParameterTree>`
/// inside a bounded `SeqCst` active-reader hazard guard. An overflow map is
/// consulted only when `overflow_count > 0` (> 256 simultaneous live
/// instances) — and that fallback locks the overflow `Mutex` on the calling
/// thread, so `get` is wait-free only while the slot table has capacity.
const PARAM_TREE_SLOTS: usize = 256;

struct ParamTreeSlot {
    token: AtomicUsize,
    readers: AtomicUsize,
    ptr: AtomicPtr<AuParameterTree>,
}

impl ParamTreeSlot {
    const fn new() -> Self {
        Self {
            token: AtomicUsize::new(0),
            readers: AtomicUsize::new(0),
            ptr: AtomicPtr::new(std::ptr::null_mut()),
        }
    }
}

struct ParamTreeTable {
    slots: [ParamTreeSlot; PARAM_TREE_SLOTS],
    writer_lock: Mutex<()>,
    overflow_count: AtomicUsize,
    overflow: Mutex<HashMap<usize, Arc<AuParameterTree>>>,
}

impl ParamTreeTable {
    fn new() -> Self {
        Self {
            slots: std::array::from_fn(|_| ParamTreeSlot::new()),
            writer_lock: Mutex::new(()),
            overflow_count: AtomicUsize::new(0),
            overflow: Mutex::new(HashMap::new()),
        }
    }

    fn insert(&self, tok: usize, tree: Arc<AuParameterTree>) {
        debug_assert_ne!(tok, 0);
        let _writer = self
            .writer_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let start = tok % PARAM_TREE_SLOTS;
        for step in 0..PARAM_TREE_SLOTS {
            let slot = &self.slots[(start + step) % PARAM_TREE_SLOTS];
            if slot.token.load(Ordering::Acquire) == 0
                && slot.ptr.load(Ordering::Acquire).is_null()
                && slot.readers.load(Ordering::Acquire) == 0
            {
                let raw = Arc::into_raw(tree).cast_mut();
                slot.ptr.store(raw, Ordering::Release);
                slot.token.store(tok, Ordering::SeqCst);
                return;
            }
        }
        let mut overflow = self
            .overflow
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if overflow.insert(tok, tree).is_none() {
            self.overflow_count.fetch_add(1, Ordering::Release);
        }
    }

    #[inline]
    fn get(&self, tok: usize) -> Option<Arc<AuParameterTree>> {
        let start = tok % PARAM_TREE_SLOTS;
        for step in 0..PARAM_TREE_SLOTS {
            let slot = &self.slots[(start + step) % PARAM_TREE_SLOTS];
            if slot.token.load(Ordering::Acquire) != tok {
                continue;
            }
            slot.readers.fetch_add(1, Ordering::SeqCst);
            let cloned = if slot.token.load(Ordering::SeqCst) == tok {
                let raw = slot.ptr.load(Ordering::Acquire);
                if raw.is_null() {
                    None
                } else {
                    // SAFETY: `remove()` stores `token = 0` with `SeqCst` BEFORE
                    // waiting for `readers == 0` (`SeqCst`) to drop `raw`, so by
                    // Dekker's ordering `raw` remains live with strong count >= 1
                    // for the entire duration `readers > 0` after `token == tok`.
                    unsafe {
                        Arc::increment_strong_count(raw);
                        Some(Arc::from_raw(raw))
                    }
                }
            } else {
                None
            };
            slot.readers.fetch_sub(1, Ordering::Release);
            if cloned.is_some() {
                return cloned;
            }
        }
        if self.overflow_count.load(Ordering::Acquire) == 0 {
            return None;
        }
        self.overflow
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&tok)
            .cloned()
    }

    fn remove(&self, tok: usize) {
        let _writer = self
            .writer_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let start = tok % PARAM_TREE_SLOTS;
        for step in 0..PARAM_TREE_SLOTS {
            let slot = &self.slots[(start + step) % PARAM_TREE_SLOTS];
            if slot.token.load(Ordering::Acquire) == tok {
                slot.token.store(0, Ordering::SeqCst);
                while slot.readers.load(Ordering::SeqCst) != 0 {
                    std::hint::spin_loop();
                }
                let raw = slot.ptr.swap(std::ptr::null_mut(), Ordering::AcqRel);
                if !raw.is_null() {
                    // SAFETY: `raw` came from `Arc::into_raw` in `insert` and all
                    // active readers observed before `token = 0` have exited.
                    unsafe {
                        drop(Arc::from_raw(raw));
                    }
                }
                return;
            }
        }
        if self.overflow_count.load(Ordering::Acquire) > 0 {
            let mut overflow = self
                .overflow
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if overflow.remove(&tok).is_some() {
                self.overflow_count.fetch_sub(1, Ordering::Release);
            }
        }
    }
}

static PARAM_TREES: std::sync::LazyLock<ParamTreeTable> =
    std::sync::LazyLock::new(ParamTreeTable::new);

/// Decode the opaque token crossing the C ABI; null means no context.
fn context_token(context: *mut AuContext) -> Option<EditorHandle> {
    EditorHandle::from_usize(context as usize)
}

/// Register a context and return its ABI token (null on token exhaustion).
fn register_au_context(context: AuContext) -> *mut AuContext {
    let parameters = Arc::clone(&context.parameters);
    let window_handle = context.window_handle;
    let token = AU_CONTEXTS.with(|registry| registry.insert(context));
    if let Ok(token) = token {
        PARAM_TREES.insert(token.as_usize(), parameters);
        token.as_usize() as *mut AuContext
    } else {
        if let Some(handle) = window_handle {
            unregister_au_window_handle(handle);
        }
        std::ptr::null_mut()
    }
}

#[inline]
fn with_context_window<R>(
    context: *mut AuContext,
    f: impl FnOnce(&crate::AuWindow) -> R,
) -> Option<R> {
    let token = context_token(context)?;
    let handle = AU_CONTEXTS.with(|registry| registry.with(token, |ctx| ctx.window_handle))??;
    with_au_window_handle(handle, f)
}

#[inline]
fn context_parameters(context: *mut AuContext) -> Option<Arc<AuParameterTree>> {
    let token = context_token(context)?;
    PARAM_TREES.get(token.as_usize())
}

fn clone_application_cell(app: &gpui::Application) -> Rc<AppCell> {
    // Keep the app state alive after Application::run returns because
    // AuPlatform::run invokes the launch callback synchronously.
    app.clone_app_cell()
}

// ── Lifecycle ─────────────────────────────────────────────────────────────────

/// Create a GPUI context embedded in an `NSView`, with injected content.
///
/// Rust-native constructor behind [`gpui_au_create`]: plugin crates call
/// this with their own root-view factory instead of going through the C
/// ABI. Returns null when the view is null or the window fails to open.
///
/// # Safety
///
/// `ns_view` must be null or point to a live `NSView` that outlives the
/// returned context. All calls must happen on the host main thread.
pub unsafe fn gpui_au_create_with<V: Render + 'static>(
    ns_view: *mut Object,
    width: f32,
    height: f32,
    scale: f32,
    plugin_type: &str,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> *mut AuContext {
    init_logger();

    if ns_view.is_null() {
        nslog(b"SOTF gpui_au_create: null NSView!");
        return std::ptr::null_mut();
    }

    let msg = format!(
        "SOTF gpui_au_create: plugin={plugin_type}, size={width}x{height} @{scale:.1}x, view={ns_view:p}"
    );
    nslog_verbose(msg.as_bytes());

    // Clear any unconsumed handoff on every exit path — including a
    // panic in the root factory or `open_window` — so the next
    // unrelated window cannot claim this NSView.
    struct PendingViewGuard;
    impl Drop for PendingViewGuard {
        fn drop(&mut self) {
            PENDING_VIEW.with(|pv| {
                pv.borrow_mut().take();
            });
        }
    }
    let _pending_guard = PendingViewGuard;

    // Store the NSView info in a thread-local so AuWindow::new() can read it
    // during the open_window() call inside app.run().
    PENDING_VIEW.with(|pv| {
        *pv.borrow_mut() = Some(PendingViewInfo {
            ns_view,
            width,
            height,
            scale,
        });
    });

    nslog_verbose(b"SOTF gpui_au_create: creating GPUI Application");
    let platform = Rc::new(crate::AuPlatform::new());
    let platform_ref = Rc::clone(&platform);
    let app = gpui::Application::with_platform(platform);

    let app_cell = clone_application_cell(&app);
    nslog_verbose(b"SOTF gpui_au_create: Rc<AppCell> cloned for lifetime management");

    let window_opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let window_opened_clone = window_opened.clone();
    app.run(move |cx: &mut App| {
        nslog_verbose(b"SOTF gpui_au_create: inside app.run callback");
        match cx.open_window(
            WindowOptions {
                window_bounds: None,
                ..Default::default()
            },
            build_root_view,
        ) {
            Ok(_handle) => {
                nslog_verbose(b"SOTF gpui_au_create: window opened OK");
                window_opened_clone.set(true);
            }
            Err(e) => {
                let msg = format!("SOTF gpui_au_create: open_window FAILED: {e:#}");
                nslog(msg.as_bytes());
            }
        }
    });

    if !window_opened.get() {
        PENDING_VIEW.with(|pv| {
            pv.borrow_mut().take();
        });
        if let Some(handle) = platform_ref.opened_handle() {
            unregister_au_window_handle(handle);
        }
        clear_last_opened_instance();
        nslog(b"SOTF gpui_au_create: returning null because open_window failed");
        return std::ptr::null_mut();
    }

    // Consume the one-shot handoff so a later standalone `AuContext::new` cannot
    // accidentally claim this context's handle.
    clear_last_opened_instance();
    nslog_verbose(b"SOTF gpui_au_create: app.run() returned, context ready");

    register_au_context(AuContext {
        _plugin_type: plugin_type.to_string(),
        window_handle: platform_ref.opened_handle(),
        parameters: platform_ref.parameters(),
        _app_cell: app_cell,
    })
}

/// Create a GPUI context embedded in an `NSView`.
///
/// Null pointers are rejected; otherwise `ns_view` must be a valid `NSView`
/// pointer and `plugin_type` must be a valid C string. Renders the neutral
/// placeholder root; Rust hosts inject real content through
/// [`gpui_au_create_with`].
/// # Safety
///
/// `ns_view` must be null or a live `NSView` outliving the context,
/// `plugin_type` null or a valid NUL-terminated C string. Call on
/// the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_create(
    ns_view: *mut Object,
    width: f32,
    height: f32,
    scale: f32,
    plugin_type: *const c_char,
) -> *mut AuContext {
    ffi_boundary(std::ptr::null_mut(), || {
        init_logger();
        nslog_verbose(b"SOTF gpui_au_create: entry");

        if ns_view.is_null() || plugin_type.is_null() {
            nslog(b"SOTF gpui_au_create: null pointer argument!");
            return std::ptr::null_mut();
        }

        // SAFETY: `plugin_type` is null-checked above and documented as a
        // valid C string; invalid UTF-8 is rejected without dereferencing it.
        let plugin_type_str = unsafe {
            if let Ok(s) = CStr::from_ptr(plugin_type).to_str() {
                s.to_string()
            } else {
                nslog(b"SOTF gpui_au_create: invalid UTF-8");
                return std::ptr::null_mut();
            }
        };

        // SAFETY: `ns_view` is null-checked above and documented as a live
        // `NSView` outliving the context; hosts call on the main thread.
        unsafe {
            gpui_au_create_with(ns_view, width, height, scale, &plugin_type_str, |_, cx| {
                cx.new(|_| PlaceholderRootView)
            })
        }
    })
}

/// Destroy a GPUI AU context.
/// # Safety
///
/// `context` must be null or a context from `gpui_au_create`;
/// call on the host main thread. The pointer is an opaque token, never
/// a dereferenceable address; destroying twice, or passing a stale
/// token to any entry point, is a no-op.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_destroy(context: *mut AuContext) {
    ffi_boundary((), || {
        let Some(token) = context_token(context) else {
            return;
        };
        // Stop real-time parameter access first; calls already holding
        // an `Arc` clone finish against the still-live tree.
        PARAM_TREES.remove(token.as_usize());
        let Some(window_handle) =
            AU_CONTEXTS.with(|registry| registry.with(token, |ctx| ctx.window_handle))
        else {
            return; // Stale token or double destroy: nothing to do.
        };
        nslog_verbose(b"SOTF gpui_au_destroy: cleaning up");
        if let Some(handle) = window_handle {
            unregister_au_window_handle(handle);
        }
        // The context pins the AppCell keeping the window box alive;
        // defer closing it past any window lease active on this instance
        // in a reentrant callback so the window outlives that borrow.
        defer_until_instance_idle(window_handle, move || {
            AU_CONTEXTS.with(|registry| {
                registry.close(token);
            });
            nslog_verbose(b"SOTF gpui_au_destroy: done");
        });
    });
}

// ── Rendering ─────────────────────────────────────────────────────────────────

/// Request one frame of GPUI rendering.
/// Call from a timer/CVDisplayLink callback on the main thread.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_request_frame(context: *mut AuContext) {
    ffi_boundary((), || {
        with_context_window(context, |window| window.request_frame());
    });
}

/// Handle view resize from the host.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_resize(
    context: *mut AuContext,
    width: f32,
    height: f32,
    scale: f32,
) {
    ffi_boundary((), || {
        with_context_window(context, |window| {
            window.handle_resize(width, height, scale);
        });
    });
}

/// Report AU host focus changes for GPUI window activation state.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_set_active(context: *mut AuContext, is_active: bool) {
    ffi_boundary((), || {
        with_context_window(context, |window| window.update_active_status(is_active));
    });
}

/// Report whether the pointer is currently inside the AU view.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_set_hovered(context: *mut AuContext, is_hovered: bool) {
    ffi_boundary((), || {
        with_context_window(context, |window| window.update_hover_status(is_hovered));
    });
}

// ── Mouse Events ──────────────────────────────────────────────────────────────

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_mouse_down(
    context: *mut AuContext,
    x: f32,
    y: f32,
    button: i32,
    click_count: i32,
    modifier_flags: u32,
) {
    ffi_boundary((), || {
        if context.is_null() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let mouse_button = match button {
            1 => MouseButton::Right,
            2 => MouseButton::Middle,
            _ => MouseButton::Left,
        };
        dispatch_to_window(
            context,
            PlatformInput::MouseDown(gpui::MouseDownEvent {
                button: mouse_button,
                position: point(px(x), px(y)),
                modifiers: modifiers_from_ns_event(modifier_flags),
                click_count: click_count.max(0) as usize,
                first_mouse: false,
            }),
        );
    });
}

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_mouse_up(
    context: *mut AuContext,
    x: f32,
    y: f32,
    button: i32,
    modifier_flags: u32,
) {
    ffi_boundary((), || {
        if context.is_null() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let mouse_button = match button {
            1 => MouseButton::Right,
            2 => MouseButton::Middle,
            _ => MouseButton::Left,
        };
        dispatch_to_window(
            context,
            PlatformInput::MouseUp(gpui::MouseUpEvent {
                button: mouse_button,
                position: point(px(x), px(y)),
                modifiers: modifiers_from_ns_event(modifier_flags),
                click_count: 1,
            }),
        );
    });
}

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_mouse_moved(
    context: *mut AuContext,
    x: f32,
    y: f32,
    modifier_flags: u32,
) {
    ffi_boundary((), || {
        if context.is_null() || !x.is_finite() || !y.is_finite() {
            return;
        }
        dispatch_to_window(
            context,
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: None,
                modifiers: modifiers_from_ns_event(modifier_flags),
            }),
        );
    });
}

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_mouse_dragged(
    context: *mut AuContext,
    x: f32,
    y: f32,
    button: i32,
    modifier_flags: u32,
) {
    ffi_boundary((), || {
        if context.is_null() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let mouse_button = match button {
            1 => MouseButton::Right,
            2 => MouseButton::Middle,
            _ => MouseButton::Left,
        };
        dispatch_to_window(
            context,
            PlatformInput::MouseMove(gpui::MouseMoveEvent {
                position: point(px(x), px(y)),
                pressed_button: Some(mouse_button),
                modifiers: modifiers_from_ns_event(modifier_flags),
            }),
        );
    });
}

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_scroll_wheel(
    context: *mut AuContext,
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    modifier_flags: u32,
) {
    ffi_boundary((), || {
        if context.is_null()
            || !x.is_finite()
            || !y.is_finite()
            || !dx.is_finite()
            || !dy.is_finite()
        {
            return;
        }
        dispatch_to_window(
            context,
            PlatformInput::ScrollWheel(gpui::ScrollWheelEvent {
                position: point(px(x), px(y)),
                delta: gpui::ScrollDelta::Pixels(point(px(dx), px(dy))),
                modifiers: modifiers_from_ns_event(modifier_flags),
                touch_phase: gpui::TouchPhase::Moved,
            }),
        );
    });
}

fn dispatch_to_window(context: *mut AuContext, event: PlatformInput) {
    with_context_window(context, |window| {
        window.dispatch_input(event);
    });
}

fn modifiers_from_ns_event(flags: u32) -> gpui::Modifiers {
    gpui::Modifiers {
        control: flags & (1 << 18) != 0,
        alt: flags & (1 << 19) != 0,
        shift: flags & (1 << 17) != 0,
        platform: flags & (1 << 20) != 0,
        function: flags & (1 << 23) != 0,
    }
}

fn mac_key_code_to_key(key_code: u16) -> Option<&'static str> {
    match key_code {
        36 => Some("enter"),
        48 => Some("tab"),
        49 => Some("space"),
        51 => Some("backspace"),
        53 => Some("escape"),
        115 => Some("home"),
        116 => Some("pageup"),
        117 => Some("delete"),
        119 => Some("end"),
        121 => Some("pagedown"),
        123 => Some("left"),
        124 => Some("right"),
        125 => Some("down"),
        126 => Some("up"),
        _ => None,
    }
}

fn key_event(
    key_code: u16,
    characters: *const c_char,
    characters_ignoring_modifiers: *const c_char,
    modifier_flags: u32,
) -> gpui::Keystroke {
    let named_key = mac_key_code_to_key(key_code);
    let characters = named_key
        .is_none()
        .then(|| {
            // SAFETY: the host passes valid C strings or null; bytes are
            // copied out immediately.
            unsafe { optional_c_string(characters) }
        })
        .flatten();
    let characters_ignoring_modifiers = named_key
        .is_none()
        .then(|| {
            // SAFETY: same as `characters` above.
            unsafe { optional_c_string(characters_ignoring_modifiers) }
        })
        .flatten();
    let key = named_key
        .map(str::to_owned)
        .or_else(|| {
            characters_ignoring_modifiers
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(str::to_lowercase)
        })
        // Unknown hardware codes are not useful binding identifiers. Keep a
        // stable fallback and avoid formatting a fresh diagnostic string on
        // every repeat event.
        .unwrap_or_else(|| "unknown".to_owned());
    let key_char = characters.filter(|value| !value.is_empty() && key.chars().count() == 1);
    gpui::Keystroke {
        modifiers: modifiers_from_ns_event(modifier_flags),
        key,
        key_char,
    }
}

/// Forward an `NSEvent` keyDown event from the host `NSView`.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
/// String pointers must be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_key_down(
    context: *mut AuContext,
    key_code: u16,
    characters: *const c_char,
    characters_ignoring_modifiers: *const c_char,
    modifier_flags: u32,
    is_repeat: bool,
) {
    ffi_boundary((), || {
        if context.is_null() {
            return;
        }
        dispatch_to_window(
            context,
            PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: key_event(
                    key_code,
                    characters,
                    characters_ignoring_modifiers,
                    modifier_flags,
                ),
                is_held: is_repeat,
                prefer_character_input: false,
            }),
        );
    });
}

/// Forward an `NSEvent` keyUp event from the host `NSView`.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
/// String pointers must be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_key_up(
    context: *mut AuContext,
    key_code: u16,
    characters: *const c_char,
    characters_ignoring_modifiers: *const c_char,
    modifier_flags: u32,
) {
    ffi_boundary((), || {
        if context.is_null() {
            return;
        }
        dispatch_to_window(
            context,
            PlatformInput::KeyUp(gpui::KeyUpEvent {
                keystroke: key_event(
                    key_code,
                    characters,
                    characters_ignoring_modifiers,
                    modifier_flags,
                ),
            }),
        );
    });
}

/// Commit UTF-8 text from `NSTextInputClient::insertText`.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
/// String pointers must be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_insert_text(context: *mut AuContext, text: *const c_char) {
    ffi_boundary((), || {
        if context.is_null() {
            return;
        }
        // SAFETY: the host passes valid C strings or null; bytes are
        // copied out immediately.
        if let Some(text) = unsafe { optional_c_string(text) } {
            with_context_window(context, |window| window.insert_text(&text));
        }
    });
}

/// Forward an in-progress marked-text composition from `AppKit`.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
/// String pointers must be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_set_marked_text(
    context: *mut AuContext,
    text: *const c_char,
    selected_location: usize,
    selected_length: usize,
) {
    ffi_boundary((), || {
        if context.is_null() {
            return;
        }
        // SAFETY: the host passes valid C strings or null; bytes are
        // copied out immediately.
        if let Some(text) = unsafe { optional_c_string(text) } {
            with_context_window(context, |window| {
                window.set_marked_text(&text, selected_location, selected_length);
            });
        }
    });
}

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_unmark_text(context: *mut AuContext) {
    ffi_boundary((), || {
        with_context_window(context, |window| window.unmark_text());
    });
}

/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_delete_backward(context: *mut AuContext) {
    ffi_boundary((), || {
        with_context_window(context, |window| window.delete_backward());
    });
}

// ── Parameters & State ─────────────────────────────────────────────────────
// Minimal `AUParameterTree` / `fullState` bridge: `AuContext` and `AuWindow`
// share an `Arc<AuParameterTree>` so real-time audio/automation threads can
// read/write parameter values without touching `!Send` `AuWindow`. Reads are
// lock-free; writes are lock-free only while no observers are registered
// (observer fan-out locks the observer list on the setter thread).

/// Number of parameters in the plugin's parameter tree.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_parameter_count(context: *mut AuContext) -> usize {
    ffi_boundary(0, || {
        context_parameters(context).map_or(0, |tree| tree.parameter_count())
    })
}

/// Current value of a parameter; `ok` (when non-null) reports id lookup.
/// Unknown ids (or a null context) yield `0.0` with `ok` set to false.
/// Safe to call from real-time audio/automation threads while `context` is
/// live: value reads are lock-free. The only blocking path is the context
/// table's overflow fallback (> 256 simultaneous live instances), which
/// locks on the calling thread.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`.
/// `ok` must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_parameter_value(
    context: *mut AuContext,
    id: u32,
    ok: *mut bool,
) -> f32 {
    ffi_boundary(0.0, || {
        let value = context_parameters(context).and_then(|tree| tree.get_value(id));
        if !ok.is_null() {
            // SAFETY: `ok` is null-checked; the host passes a writable out flag.
            unsafe {
                *ok = value.is_some();
            }
        }
        value.unwrap_or(0.0)
    })
}

/// Store a (clamped) parameter value. Returns false for a null context or
/// an unknown id. Real-time audio/automation threads may call this while
/// `context` is live only when no observers are registered: with observers
/// present, the write locks the observer list on the calling thread (and
/// invokes every observer inline), which is not safe on an audio thread.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_parameter_set(
    context: *mut AuContext,
    id: u32,
    value: f32,
) -> bool {
    ffi_boundary(false, || {
        context_parameters(context).is_some_and(|tree| tree.set_value(id, value).is_ok())
    })
}

/// Register a host parameter. A null `name` falls back to `"param-{id}"`.
/// Returns false for a null context, duplicate ids, or invalid ranges.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`.
/// String pointers must be null or valid NUL-terminated C strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_parameter_register(
    context: *mut AuContext,
    id: u32,
    min_value: f32,
    max_value: f32,
    default_value: f32,
    name: *const c_char,
) -> bool {
    ffi_boundary(false, || {
        let Some(tree) = context_parameters(context) else {
            return false;
        };
        // SAFETY: the host passes valid C strings or null; bytes are
        // copied out immediately.
        let name = unsafe { optional_c_string(name) }.unwrap_or_else(|| format!("param-{id}"));
        tree.add_parameter(id, name, min_value, max_value, default_value)
            .is_ok()
    })
}

/// Serialize the plugin state (`fullState` analogue).
///
/// When `out` is null or `capacity` is 0, no bytes are written and the
/// required size is returned. Otherwise up to `capacity` bytes are written,
/// `*written` receives the count, and the return value is the total required
/// size (greater than `capacity` means the caller's buffer was too small).
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`.
/// `out` must be null or writable for `capacity` bytes.
/// Out-count pointers must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_save_state(
    context: *mut AuContext,
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
) -> usize {
    ffi_boundary(0, || {
        let bytes = context_parameters(context).map_or_else(Vec::new, |tree| tree.capture_state());
        // SAFETY: `out` is null or writable for `capacity` bytes and
        // `written` is null or writable, per the host contract documented
        // on this function.
        unsafe { fill_out_buffer(&bytes, out, capacity, written) }
    })
}

/// Realtime health counters: frames dropped on a busy renderer and
/// display-link ticks coalesced by the frame throttle. Each out-pointer is
/// optional; a null, stale, unresolved, or wrong-thread context leaves all
/// outputs untouched.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`;
/// call on the host main thread.
/// Out-count pointers must be null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_frame_stats(
    context: *mut AuContext,
    dropped: *mut usize,
    coalesced: *mut usize,
) {
    ffi_boundary((), || {
        if context.is_null() {
            return;
        }
        let Some((dropped_frames, coalesced_frames)) = with_context_window(context, |window| {
            (window.dropped_frames(), window.coalesced_frames())
        }) else {
            return;
        };
        if !dropped.is_null() {
            // SAFETY: `dropped` is null-checked; the host passes a writable
            // out counter.
            unsafe {
                *dropped = dropped_frames;
            }
        }
        if !coalesced.is_null() {
            // SAFETY: `coalesced` is null-checked; the host passes a writable
            // out counter.
            unsafe {
                *coalesced = coalesced_frames;
            }
        }
    });
}

/// Restore plugin state previously produced by `gpui_au_save_state`.
/// Returns false for a null context, null data, or a corrupt payload.
///
/// `data` must point to `len` readable bytes when non-null.
/// # Safety
///
/// `context` must be null or a live context from `gpui_au_create`.
/// `data` must be null or readable for `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_au_load_state(
    context: *mut AuContext,
    data: *const u8,
    len: usize,
) -> bool {
    ffi_boundary(false, || {
        if context.is_null() || data.is_null() {
            return false;
        }
        let Some(tree) = context_parameters(context) else {
            return false;
        };
        // SAFETY: `data` is null-checked above and documented readable for `len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(data, len) };
        tree.restore_state(bytes).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    #[gpui::test]
    async fn test_placeholder_root_renders(cx: &mut TestAppContext) {
        let _window = cx.add_window(|_window, _cx| PlaceholderRootView);
    }

    #[test]
    fn create_with_rejects_null_view() {
        // SAFETY: a null view is explicitly rejected without dereference.
        let context = unsafe {
            gpui_au_create_with(std::ptr::null_mut(), 320.0, 200.0, 2.0, "test", |_, cx| {
                cx.new(|_| PlaceholderRootView)
            })
        };
        assert!(context.is_null());
    }

    #[test]
    fn mac_key_codes_and_modifiers_map_to_gpui_keystrokes() {
        assert_eq!(mac_key_code_to_key(123), Some("left"));
        assert_eq!(mac_key_code_to_key(0), None);
        assert_eq!(mac_key_code_to_key(999), None);

        let modifiers = modifiers_from_ns_event((1 << 17) | (1 << 20));
        assert!(modifiers.shift);
        assert!(modifiers.platform);
        assert!(!modifiers.control);
    }

    #[test]
    fn modified_characters_keep_the_unmodified_binding_key() {
        let shifted = std::ffi::CString::new("P").unwrap();
        let unmodified = std::ffi::CString::new("p").unwrap();

        let keystroke = key_event(0, shifted.as_ptr(), unmodified.as_ptr(), 1 << 17);

        assert_eq!(keystroke.key, "p");
        assert_eq!(keystroke.key_char.as_deref(), Some("P"));
        assert!(keystroke.modifiers.shift);
    }

    #[test]
    fn exported_host_entry_points_are_null_safe() {
        // SAFETY: every call below passes only null pointers, which each
        // export's contract explicitly accepts as a no-op/query.
        unsafe {
            let context = std::ptr::null_mut();
            gpui_au_destroy(context);
            gpui_au_request_frame(context);
            gpui_au_resize(context, 320.0, 200.0, 2.0);
            gpui_au_set_active(context, false);
            gpui_au_set_hovered(context, false);
            gpui_au_mouse_down(context, 0.0, 0.0, 0, 1, 0);
            gpui_au_mouse_up(context, 0.0, 0.0, 0, 0);
            gpui_au_mouse_moved(context, 0.0, 0.0, 0);
            gpui_au_mouse_dragged(context, 0.0, 0.0, 0, 0);
            gpui_au_scroll_wheel(context, 0.0, 0.0, 0.0, 0.0, 0);
            gpui_au_key_down(context, 0, std::ptr::null(), std::ptr::null(), 0, false);
            gpui_au_key_up(context, 0, std::ptr::null(), std::ptr::null(), 0);
            gpui_au_insert_text(context, std::ptr::null());
            gpui_au_set_marked_text(context, std::ptr::null(), 0, 0);
            gpui_au_unmark_text(context);
            gpui_au_delete_backward(context);
            assert_eq!(gpui_au_parameter_count(context), 0);
            let mut ok = true;
            assert_eq!(gpui_au_parameter_value(context, 0, &raw mut ok), 0.0);
            assert!(!ok);
            assert_eq!(
                gpui_au_parameter_value(context, 0, std::ptr::null_mut()),
                0.0
            );
            assert!(!gpui_au_parameter_set(context, 0, 0.5));
            assert!(!gpui_au_parameter_register(
                context,
                0,
                0.0,
                1.0,
                0.5,
                std::ptr::null()
            ));
            let mut written = 0usize;
            assert_eq!(
                gpui_au_save_state(context, std::ptr::null_mut(), 0, &raw mut written),
                0
            );
            assert_eq!(written, 0);
            assert!(!gpui_au_load_state(context, std::ptr::null(), 0));
            let (mut dropped, mut coalesced) = (usize::MAX, usize::MAX);
            gpui_au_frame_stats(context, &raw mut dropped, &raw mut coalesced);
            assert_eq!((dropped, coalesced), (usize::MAX, usize::MAX));
            gpui_au_frame_stats(context, std::ptr::null_mut(), std::ptr::null_mut());
        }
    }

    #[test]
    fn multi_instance_contexts_stay_isolated_and_support_audio_thread_params() {
        // Build two independent headless AU instances on the current thread
        // (without NSViews or AppKit main-thread requirement so unit tests run
        // deterministically on cargo's worker threads).
        fn spawn_headless_instance(label: &str) -> *mut AuContext {
            let parameters = Arc::new(AuParameterTree::with_default_plugin_params());
            let window = Rc::new(crate::AuWindow::without_view_with_parameters(Arc::clone(
                &parameters,
            )));
            let handle = crate::window::register_au_window_instance(&window)
                .expect("test editor handle");
            clear_last_opened_instance();
            register_au_context(AuContext {
                _plugin_type: label.to_owned(),
                window_handle: Some(handle),
                parameters,
                _app_cell: window,
            })
        }

        let ctx_a = spawn_headless_instance("instance-a");
        let ctx_b = spawn_headless_instance("instance-b");
        assert_ne!(ctx_a, ctx_b);

        // SAFETY: `ctx_a` and `ctx_b` were allocated by `spawn_headless_instance` above
        // and each is destroyed once at the end of its lifecycle in this test.
        unsafe {
            // Resize only instance A; instance B must keep its initial 600x400 bounds.
            gpui_au_resize(ctx_a, 800.0, 500.0, 2.0);
            let bounds_a = with_context_window(ctx_a, gpui::PlatformWindow::bounds).unwrap();
            let bounds_b = with_context_window(ctx_b, gpui::PlatformWindow::bounds).unwrap();
            assert_eq!(bounds_a.size.width, px(800.0));
            assert_eq!(bounds_b.size.width, px(600.0));

            // Set gain on instance A and instance B from a background ("audio") thread!
            let addr_a = ctx_a as usize;
            let addr_b = ctx_b as usize;
            std::thread::spawn(move || {
                let a = addr_a as *mut AuContext;
                let b = addr_b as *mut AuContext;
                assert!(gpui_au_parameter_set(a, 0, 0.25));
                assert!(gpui_au_parameter_set(b, 0, 0.75));
                let mut ok_a = false;
                let mut ok_b = false;
                assert_eq!(gpui_au_parameter_value(a, 0, &raw mut ok_a), 0.25);
                assert_eq!(gpui_au_parameter_value(b, 0, &raw mut ok_b), 0.75);
                assert!(ok_a && ok_b);
            })
            .join()
            .expect("audio thread param access");

            // Destroy instance A; instance B must remain live and functional!
            gpui_au_destroy(ctx_a);
            // Double destroy is a no-op (token model), and the stale
            // token no longer resolves to parameters or a window.
            gpui_au_destroy(ctx_a);
            let mut ok_a = true;
            assert_eq!(gpui_au_parameter_value(ctx_a, 0, &raw mut ok_a), 0.0);
            assert!(!ok_a);
            assert!(!gpui_au_parameter_set(ctx_a, 0, 0.5));
            assert!(with_context_window(ctx_a, gpui::PlatformWindow::bounds).is_none());
            let mut ok_b = false;
            assert_eq!(gpui_au_parameter_value(ctx_b, 0, &raw mut ok_b), 0.75);
            assert!(ok_b);
            gpui_au_resize(ctx_b, 1024.0, 768.0, 2.0);
            let bounds_b_after = with_context_window(ctx_b, gpui::PlatformWindow::bounds).unwrap();
            assert_eq!(bounds_b_after.size.width, px(1024.0));

            gpui_au_destroy(ctx_b);
        }
    }

    #[test]
    fn frame_stats_leaves_outputs_untouched_for_unresolved_stale_or_wrong_thread_context() {
        let parameters = Arc::new(AuParameterTree::with_default_plugin_params());
        let window = Rc::new(crate::AuWindow::without_view_with_parameters(Arc::clone(
            &parameters,
        )));
        let handle =
            crate::window::register_au_window_instance(&window).expect("test editor handle");
        clear_last_opened_instance();
        let ctx = register_au_context(AuContext {
            _plugin_type: "stats-test".to_owned(),
            window_handle: Some(handle),
            parameters,
            _app_cell: window,
        });

        // SAFETY: `ctx` is a valid opaque token; forged tokens are never dereferenced.
        unsafe {
            // Forged/unresolved non-null token must leave out-pointers untouched.
            let forged = 0xDEAD_BEEF_usize as *mut AuContext;
            let (mut dropped, mut coalesced) = (41usize, 42usize);
            gpui_au_frame_stats(forged, &raw mut dropped, &raw mut coalesced);
            assert_eq!((dropped, coalesced), (41, 42));

            // Wrong-thread lookup of a live token must leave out-pointers untouched.
            let addr = ctx as usize;
            std::thread::spawn(move || {
                let (mut d, mut c) = (77usize, 88usize);
                gpui_au_frame_stats(addr as *mut AuContext, &raw mut d, &raw mut c);
                assert_eq!((d, c), (77, 88));
            })
            .join()
            .expect("wrong-thread frame_stats check");

            // Destroy `ctx`; the stale token must also leave out-pointers untouched.
            gpui_au_destroy(ctx);
            let (mut dropped, mut coalesced) = (91usize, 92usize);
            gpui_au_frame_stats(ctx, &raw mut dropped, &raw mut coalesced);
            assert_eq!((dropped, coalesced), (91, 92));
        }
    }

    #[test]
    fn param_tree_table_is_wait_free_under_concurrent_insert_lookup_remove() {
        let table = Arc::new(ParamTreeTable::new());
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));

        // Spawn two simulated real-time audio reader threads hammering `get`.
        let mut readers = Vec::new();
        for offset in [0usize, 17] {
            let table_r = Arc::clone(&table);
            let stop_r = Arc::clone(&stop);
            readers.push(std::thread::spawn(move || {
                let mut iter = 0usize;
                while !stop_r.load(Ordering::Relaxed) {
                    let tok = 10_000 + ((iter + offset) % 64) + 1;
                    if let Some(tree) = table_r.get(tok) {
                        let _ = tree.get_value(0);
                    }
                    iter = iter.wrapping_add(1);
                }
            }));
        }

        // UI writer inserts, updates, and removes 400 tokens (exercising slot reuse).
        for round in 0..8usize {
            let base = 10_000 + (round % 2) * 32;
            for i in 1..=32 {
                let tree = Arc::new(AuParameterTree::with_default_plugin_params());
                let _ = tree.set_value(0, 0.5);
                table.insert(base + i, tree);
            }
            for i in 1..=32 {
                assert!(table.get(base + i).is_some());
                table.remove(base + i);
                assert!(table.get(base + i).is_none());
            }
        }

        stop.store(true, Ordering::Relaxed);
        for reader in readers {
            reader.join().expect("reader thread must not panic");
        }
    }
}
