//! Embed `AppKit` `NSView`s next to GPUI content on macOS.
//!
//! Hosting a native view (`WebKit`, `AVPlayer`, a vendor SDK view) inside a
//! GPUI window is a positioning problem, not a rendering one: the native
//! view is a sibling in the same window, so this crate reports where GPUI
//! laid out each [`MacPlatformView`] placeholder and the host moves its
//! `NSView` to match — the "follows-the-view" loop:
//!
//! 1. Place [`MacPlatformView`] elements in the GPUI tree and
//!    [`register_view`] each native view under the same id.
//! 2. Insert each native view once: [`insert_above_gpui`] for interactive
//!    views (they receive clicks directly), or [`insert_below_gpui`] for
//!    display content (video, 3D) that a transparent GPUI region reveals
//!    (`WindowBackgroundAppearance::Transparent` plus no GPUI background
//!    painted over the placeholder).
//! 3. Each frame (e.g. from your display link), call [`apply_snapshot`]
//!    to move every registered view to its placeholder's frame, and
//!    [`unregister_view`] when a placeholder leaves the tree.
//!
//! [`ns_window`] / [`window_number`] expose the hosting `NSWindow` for
//! hosts that need it directly, and [`make_first_responder`] hands the
//! keyboard to a native view. Pointer events still land on the topmost
//! sibling: GPUI receives them over below-GPUI views, so below-GPUI
//! hosting is for display plus programmatic focus, while interactive
//! native views belong above. [`VerticalStack`] plus one
//! `MacPlatformView` per section covers the common settings/editor UI.

// Rust guideline compliant 2026-10-09

mod host;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ffi::{CString, c_char, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub use host::{
    apply_snapshot, gpui_view, insert_above_gpui, insert_below_gpui, make_first_responder,
    ns_window, register_window_view, remove_from_superview, set_view_frame_appkit, set_view_hidden,
    unregister_window_view, window_number,
};

use gpui::{
    AnyElement, App, Bounds, IntoElement, ParentElement, Pixels, RenderOnce, SharedString, Styled,
    Subscription, Window, WindowId, canvas, div, px,
};

/// Opaque wrapper around a host-owned `NSView` pointer.
///
/// The view stays owned (and retained) by the host/AppKit view hierarchy;
/// this handle never retains or releases it. It exists so app code can
/// pass views around without juggling raw pointers at every call site.
///
/// # Safety
///
/// The pointer must be a live `NSView` for as long as the handle is used,
/// and — like all `AppKit` objects — it may only be used on the main thread.
/// The handle is deliberately `!Send` and `!Sync` (it wraps a raw pointer
/// with no `unsafe impl`), so safe code cannot move or share it to another
/// thread; the host functions additionally assert the main thread before
/// every `AppKit` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewHandle {
    view: *mut c_void,
}

/// Whether the current thread is the main thread (`NSThread.isMainThread`).
#[cfg(target_os = "macos")]
pub(crate) fn is_main_thread() -> bool {
    // SAFETY: `NSThread` and its `isMainThread` class method always exist;
    // the message takes no arguments and returns a `BOOL`.
    unsafe { objc2::msg_send![objc2::class!(NSThread), isMainThread] }
}

/// Panic unless called on the main thread; `what` names the entry point.
///
/// # Panics
///
/// Panics on macOS when called from any thread other than the main thread,
/// because `AppKit` objects must not be touched there.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn assert_main_thread(what: &str) {
    #[cfg(target_os = "macos")]
    assert!(
        is_main_thread(),
        "{what} must be called on the main thread (AppKit is main-thread-only)"
    );
    #[cfg(not(target_os = "macos"))]
    let _ = what;
}

impl ViewHandle {
    /// Wrap a raw `NSView` pointer, returning `None` for null.
    ///
    /// # Safety
    ///
    /// `view` must be null or a live `NSView` that outlives the handle.
    pub unsafe fn from_ptr(view: *mut c_void) -> Option<Self> {
        if view.is_null() {
            None
        } else {
            Some(Self { view })
        }
    }

    /// The raw `NSView` pointer, for handing to Objective-C/Swift code.
    pub fn as_ptr(self) -> *mut c_void {
        self.view
    }
}

/// A rectangle in GPUI points (top-left origin), as reported to the host.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MacRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl MacRect {
    /// Convert to `AppKit` coordinates (bottom-left origin) for a host view
    /// of the given height.
    pub fn to_appkit(self, host_height: f32) -> MacRect {
        MacRect {
            x: self.x,
            y: host_height - (self.y + self.height),
            width: self.width,
            height: self.height,
        }
    }
}

impl From<Bounds<Pixels>> for MacRect {
    fn from(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
        }
    }
}

/// One laid-out platform view, as of the last completed frame.
#[derive(Debug, Clone, PartialEq)]
pub struct MacPlatformViewFrame {
    /// Placeholder id; `SharedString` keeps per-paint recording
    /// allocation-free for typical short ids (inline storage) and doubles
    /// as the frame-store key without cloning to a `String`.
    pub id: SharedString,
    /// GPUI window identifier (`WindowId::as_u64()`) that painted this
    /// frame, or `None` for unpartitioned legacy callers.
    pub window_id: Option<u64>,
    pub frame: MacRect,
    pub z_index: i32,
    pub visible: bool,
    /// Window backing scale factor when the frame was painted, for
    /// hosts sizing layer-backed content (`CAMetalLayer.drawableSize`).
    pub scale_factor: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum FrameScopeKey {
    Unscoped,
    Window(u64),
}

impl FrameScopeKey {
    fn from_window_id(window_id: Option<u64>) -> Self {
        match window_id {
            Some(id) => Self::Window(id),
            None => Self::Unscoped,
        }
    }
}

struct FrameRecord {
    frame: MacPlatformViewFrame,
    painted_at: Instant,
}

/// Recorded frames are plain data painted on the main thread but read
/// by the host's follows-the-view loop, so they live in one locked store
/// every thread reads correctly. (A `thread_local` here made off-main
/// reads silently return an empty snapshot.) The view registry below
/// stays thread-local: `ViewHandle` is `!Send` by design.
static FRAMES: Mutex<BTreeMap<(FrameScopeKey, SharedString), FrameRecord>> =
    Mutex::new(BTreeMap::new());

/// Monotonic revision bumped whenever the frame store actually changes
/// (new frame, modified frame fields, removed/pruned/cleared frame).
/// Allows `apply_snapshot` on 120 Hz ticks to skip locking, cloning, and
/// sorting in O(1) when nothing changed.
static FRAMES_REVISION: AtomicU64 = AtomicU64::new(1);

fn bump_frames_revision() {
    FRAMES_REVISION.fetch_add(1, Ordering::Release);
}

/// Current monotonic revision of the recorded frame store.
#[must_use]
pub fn frames_revision() -> u64 {
    FRAMES_REVISION.load(Ordering::Acquire)
}

fn frames() -> std::sync::MutexGuard<'static, BTreeMap<(FrameScopeKey, SharedString), FrameRecord>>
{
    FRAMES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

thread_local! {
    static REGISTRY: RefCell<BTreeMap<(FrameScopeKey, String), ViewHandle>> =
        const { RefCell::new(BTreeMap::new()) };
    static LAST_APPLIED: RefCell<HashMap<ViewHandle, (MacRect, bool)>> =
        RefCell::new(HashMap::new());
    /// `(frames_revision, content_height.to_bits(), ns_window_number)` last
    /// applied on this thread by `apply_snapshot`, keyed by `WindowId::as_u64()`.
    static LAST_APPLIED_SNAPSHOT: RefCell<HashMap<u64, (u64, u32, isize)>> =
        RefCell::new(HashMap::new());
    /// Active `cx.on_window_closed` cleanup subscriptions keyed by `WindowId::as_u64()`.
    static WINDOW_CLOSE_HOOKS: RefCell<HashMap<u64, Subscription>> =
        RefCell::new(HashMap::new());
}

fn invalidate_applied_snapshot() {
    LAST_APPLIED_SNAPSHOT.with(|last| last.borrow_mut().clear());
}

fn invalidate_applied_snapshot_for_window(window_id: WindowId) {
    let key = window_id.as_u64();
    LAST_APPLIED_SNAPSHOT.with(|last| {
        last.borrow_mut().remove(&key);
    });
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn snapshot_is_current(
    window_id: WindowId,
    revision: u64,
    height: f32,
    ns_window_number: isize,
) -> bool {
    let key = window_id.as_u64();
    LAST_APPLIED_SNAPSHOT.with(|last| {
        last.borrow().get(&key).copied() == Some((revision, height.to_bits(), ns_window_number))
    })
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn mark_snapshot_applied(
    window_id: WindowId,
    revision: u64,
    height: f32,
    ns_window_number: isize,
) {
    let key = window_id.as_u64();
    LAST_APPLIED_SNAPSHOT.with(|last| {
        last.borrow_mut()
            .insert(key, (revision, height.to_bits(), ns_window_number));
    });
}

pub(crate) fn invalidate_applied_state(view: ViewHandle) {
    invalidate_applied_snapshot();
    LAST_APPLIED.with(|applied| {
        applied.borrow_mut().remove(&view);
    });
}

fn invalidate_applied_state_for_window(window_id: WindowId, view: ViewHandle) {
    invalidate_applied_snapshot_for_window(window_id);
    LAST_APPLIED.with(|applied| {
        applied.borrow_mut().remove(&view);
    });
}

fn ensure_window_cleanup(window_id: WindowId, cx: &mut App) {
    let key = window_id.as_u64();
    let needs_hook = WINDOW_CLOSE_HOOKS.with(|hooks| !hooks.borrow().contains_key(&key));
    if needs_hook {
        let subscription = cx.on_window_closed(move |_cx, closed_id| {
            if closed_id == window_id {
                clear_window(closed_id);
            }
        });
        WINDOW_CLOSE_HOOKS.with(|hooks| {
            hooks.borrow_mut().insert(key, subscription);
        });
    }
}

/// Record `(appkit_frame, hidden)` for `view` and report which properties
/// actually changed (`(frame_changed, hidden_changed)`).
#[cfg(any(target_os = "macos", test))]
pub(crate) fn claim_applied_state(
    view: ViewHandle,
    appkit_frame: MacRect,
    hidden: bool,
) -> (bool, bool) {
    LAST_APPLIED.with(|applied| {
        let mut applied = applied.borrow_mut();
        if let Some((prev_frame, prev_hidden)) = applied.get(&view).copied() {
            let frame_changed = prev_frame != appkit_frame;
            let hidden_changed = prev_hidden != hidden;
            if frame_changed || hidden_changed {
                applied.insert(view, (appkit_frame, hidden));
            }
            (frame_changed, hidden_changed)
        } else {
            applied.insert(view, (appkit_frame, hidden));
            (true, true)
        }
    })
}

fn record_frame(frame: MacPlatformViewFrame) {
    record_frame_at(frame, Instant::now());
}

fn record_frame_at(frame: MacPlatformViewFrame, painted_at: Instant) {
    let key = (
        FrameScopeKey::from_window_id(frame.window_id),
        frame.id.clone(),
    );
    let mut store = frames();
    let changed = if let Some(existing) = store.get_mut(&key) {
        existing.painted_at = painted_at;
        if existing.frame == frame {
            false
        } else {
            existing.frame = frame;
            true
        }
    } else {
        store.insert(key, FrameRecord { frame, painted_at });
        true
    };
    if changed {
        bump_frames_revision();
    }
}

/// Register the native `view` for the [`MacPlatformView`] placeholder
/// with this `id`, replacing any previous unpartitioned registration.
/// Prefer [`register_view_for_window`] or [`register_window_view`] in
/// multi-window apps so placeholders in different windows do not collide.
/// Insertion into the window's view hierarchy is separate: see
/// [`insert_below_gpui`] and [`insert_above_gpui`].
pub fn register_view(id: impl Into<String>, view: ViewHandle) {
    invalidate_applied_state(view);
    let prev = REGISTRY.with(|registry| {
        registry
            .borrow_mut()
            .insert((FrameScopeKey::Unscoped, id.into()), view)
    });
    if let Some(prev) = prev {
        invalidate_applied_state(prev);
    }
}

/// Register the native `view` for the [`MacPlatformView`] placeholder
/// with `id` scoped to `window_id`, replacing any previous registration
/// for that `(window_id, id)` pair without affecting sibling windows.
pub fn register_view_for_window(window_id: WindowId, id: impl Into<String>, view: ViewHandle) {
    invalidate_applied_state_for_window(window_id, view);
    let key = (FrameScopeKey::Window(window_id.as_u64()), id.into());
    let prev = REGISTRY.with(|registry| registry.borrow_mut().insert(key, view));
    if let Some(prev) = prev {
        invalidate_applied_state_for_window(window_id, prev);
    }
}

/// Unregister `id` from the unpartitioned registry and forget its
/// unpartitioned (or unambiguous single-window) recorded frame.
/// The native view stays in the window hierarchy until the host removes
/// it ([`remove_from_superview`]). Returns the previously registered
/// view, if any.
pub fn unregister_view(id: &str) -> Option<ViewHandle> {
    forget_frame(id);
    let removed = REGISTRY.with(|registry| {
        registry
            .borrow_mut()
            .remove(&(FrameScopeKey::Unscoped, id.to_owned()))
    });
    if let Some(view) = removed {
        invalidate_applied_state(view);
    }
    removed
}

/// Unregister `id` for `window_id` and forget its recorded frame for
/// that window without affecting sibling windows. Returns the previously
/// registered view, if any.
pub fn unregister_view_for_window(window_id: WindowId, id: &str) -> Option<ViewHandle> {
    forget_frame_for_window(window_id, id);
    let key = (FrameScopeKey::Window(window_id.as_u64()), id.to_owned());
    let removed = REGISTRY.with(|registry| registry.borrow_mut().remove(&key));
    if let Some(view) = removed {
        invalidate_applied_state_for_window(window_id, view);
    }
    removed
}

/// The native view registered for `id` in the unpartitioned registry, if any.
pub fn registered_view(id: &str) -> Option<ViewHandle> {
    REGISTRY.with(|registry| {
        registry
            .borrow()
            .iter()
            .find(|((scope, key), _)| *scope == FrameScopeKey::Unscoped && key == id)
            .map(|(_, &view)| view)
    })
}

/// The native view registered for `(window_id, id)`, if any.
pub fn registered_view_for_window(window_id: WindowId, id: &str) -> Option<ViewHandle> {
    let target = FrameScopeKey::Window(window_id.as_u64());
    REGISTRY.with(|registry| {
        registry
            .borrow()
            .iter()
            .find(|((scope, key), _)| *scope == target && key == id)
            .map(|(_, &view)| view)
    })
}

/// Resolve the native view for `(window_id, id)`, preferring the
/// window-scoped registration and falling back to the unpartitioned
/// registration only when `belongs_to_window` confirms ownership.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_view_for_window(
    window_id: WindowId,
    id: &str,
    belongs_to_window: impl FnOnce(ViewHandle) -> bool,
) -> Option<ViewHandle> {
    if let Some(view) = registered_view_for_window(window_id, id) {
        return Some(view);
    }
    registered_view(id).filter(|&view| belongs_to_window(view))
}

/// Forget the unpartitioned (or unambiguous single-window) recorded frame
/// for `id`. Returns whether a frame was removed.
pub fn forget_frame(id: &str) -> bool {
    let mut store = frames();
    let unscoped_key = store
        .keys()
        .find(|(scope, key)| *scope == FrameScopeKey::Unscoped && key.as_str() == id)
        .cloned();
    if let Some(key) = unscoped_key {
        store.remove(&key);
        bump_frames_revision();
        return true;
    }

    let mut matching_windows = store
        .keys()
        .filter(|(scope, key)| matches!(scope, FrameScopeKey::Window(_)) && key.as_str() == id);
    let Some(first) = matching_windows.next().cloned() else {
        return false;
    };
    if matching_windows.next().is_some() {
        return false;
    }
    store.remove(&first);
    bump_frames_revision();
    true
}

/// Forget the recorded frame for `(window_id, id)` without affecting
/// sibling windows. Returns whether a frame was recorded.
pub fn forget_frame_for_window(window_id: WindowId, id: &str) -> bool {
    let target = FrameScopeKey::Window(window_id.as_u64());
    let mut store = frames();
    let key = store
        .keys()
        .find(|(scope, key)| *scope == target && key.as_str() == id)
        .cloned();
    if let Some(key) = key {
        store.remove(&key);
        bump_frames_revision();
        true
    } else {
        false
    }
}

/// Drop frames not repainted within `max_age` and return how many
/// were dropped. Hosts driving views from [`snapshot_frames`] should
/// call this once per tick so unmounted placeholders do not linger.
pub fn prune_stale_frames(max_age: Duration) -> usize {
    let mut store = frames();
    let before = store.len();
    let now = Instant::now();
    store.retain(|_, record| now.duration_since(record.painted_at) <= max_age);
    let dropped = before - store.len();
    if dropped > 0 {
        bump_frames_revision();
    }
    dropped
}

/// Frames of every live [`MacPlatformView`], sorted back-to-front
/// (`z_index`, then `id`, then `window_id`). Call once per host frame tick.
pub fn snapshot_frames() -> Vec<MacPlatformViewFrame> {
    let mut snapshot: Vec<MacPlatformViewFrame> = frames()
        .values()
        .map(|record| record.frame.clone())
        .collect();
    snapshot.sort_by(|left, right| {
        left.z_index
            .cmp(&right.z_index)
            .then_with(|| left.id.cmp(&right.id))
            .then_with(|| left.window_id.cmp(&right.window_id))
    });
    snapshot
}

/// Frames of every live [`MacPlatformView`] painted in `window_id`,
/// sorted back-to-front (`z_index`, then `id`).
pub fn snapshot_frames_for_window(window_id: WindowId) -> Vec<MacPlatformViewFrame> {
    let target = FrameScopeKey::Window(window_id.as_u64());
    let mut snapshot: Vec<MacPlatformViewFrame> = frames()
        .iter()
        .filter(|((scope, _), _)| *scope == target)
        .map(|(_, record)| record.frame.clone())
        .collect();
    snapshot.sort_by(|left, right| {
        left.z_index
            .cmp(&right.z_index)
            .then_with(|| left.id.cmp(&right.id))
    });
    snapshot
}

/// The latest frame recorded for `id`, if that view has painted.
/// Prefers an unpartitioned entry before checking window-scoped entries.
pub fn frame_for(id: &str) -> Option<MacPlatformViewFrame> {
    let store = frames();
    if let Some((_, record)) = store
        .iter()
        .find(|((scope, key), _)| *scope == FrameScopeKey::Unscoped && key.as_str() == id)
    {
        return Some(record.frame.clone());
    }
    store
        .iter()
        .find(|((_, key), _)| key.as_str() == id)
        .map(|(_, record)| record.frame.clone())
}

/// The latest frame recorded for `(window_id, id)`, if that view has painted.
pub fn frame_for_window(window_id: WindowId, id: &str) -> Option<MacPlatformViewFrame> {
    let target = FrameScopeKey::Window(window_id.as_u64());
    frames()
        .iter()
        .find(|((scope, key), _)| *scope == target && key.as_str() == id)
        .map(|(_, record)| record.frame.clone())
}

/// Drop all recorded frames, view registrations, cached apply states, and
/// close hooks belonging to `window_id` without affecting sibling windows.
pub fn clear_window(window_id: WindowId) {
    let wid = window_id.as_u64();
    let target = FrameScopeKey::Window(wid);

    {
        let mut store = frames();
        let before = store.len();
        store.retain(|(scope, _), _| *scope != target);
        if store.len() != before {
            bump_frames_revision();
        }
    }

    let removed_views: Vec<ViewHandle> = REGISTRY.with(|registry| {
        let mut registry = registry.borrow_mut();
        let mut removed = Vec::new();
        registry.retain(|(scope, _), view| {
            if *scope == target {
                removed.push(*view);
                false
            } else {
                true
            }
        });
        removed
    });

    if !removed_views.is_empty() {
        LAST_APPLIED.with(|applied| {
            let mut applied = applied.borrow_mut();
            for view in removed_views {
                applied.remove(&view);
            }
        });
    }

    invalidate_applied_snapshot_for_window(window_id);
    let removed_hook = WINDOW_CLOSE_HOOKS.with(|hooks| hooks.borrow_mut().remove(&wid));
    drop(removed_hook);
}

/// Drop all recorded frames and view registrations (host teardown;
/// also used by tests).
pub fn clear_frames() {
    let mut store = frames();
    store.clear();
    bump_frames_revision();
    drop(store);
    REGISTRY.with(|registry| registry.borrow_mut().clear());
    LAST_APPLIED.with(|applied| applied.borrow_mut().clear());
    invalidate_applied_snapshot();
    let hooks = WINDOW_CLOSE_HOOKS.with(|hooks| std::mem::take(&mut *hooks.borrow_mut()));
    drop(hooks);
}

/// A GPUI placeholder for a host-owned `NSView`.
///
/// Paints nothing itself; on every frame it records its window-space
/// bounds for [`snapshot_frames`]. Size it with normal GPUI layout (it
/// fills the space its parent gives it by default).
#[derive(IntoElement)]
pub struct MacPlatformView {
    id: SharedString,
    #[allow(dead_code, reason = "held for the host to retrieve via view()")]
    view: ViewHandle,
    z_index: i32,
    visible: bool,
}

impl MacPlatformView {
    pub fn new(id: impl Into<SharedString>, view: ViewHandle) -> Self {
        Self {
            id: id.into(),
            view,
            z_index: 0,
            visible: true,
        }
    }

    /// Stacking order among platform views (back-to-front in snapshots).
    pub fn z_index(mut self, z_index: i32) -> Self {
        self.z_index = z_index;
        self
    }

    /// Report the view hidden without removing it from the tree.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// The host view this placeholder stands for.
    pub fn view(&self) -> ViewHandle {
        self.view
    }
}

impl RenderOnce for MacPlatformView {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        // Move the id instead of converting it: the frame field and the
        // frame-store key are both `SharedString`, so recording a frame
        // no longer allocates for typical short ids.
        let window_id = Window::window_handle(window).window_id();
        ensure_window_cleanup(window_id, cx);
        let window_id_u64 = window_id.as_u64();
        let id = self.id;
        let z_index = self.z_index;
        let visible = self.visible;
        canvas(
            move |bounds, window, _cx| {
                record_frame(MacPlatformViewFrame {
                    id,
                    window_id: Some(window_id_u64),
                    frame: bounds.into(),
                    z_index,
                    visible,
                    scale_factor: window.scale_factor(),
                });
            },
            |_bounds, _state, _window, _cx| {},
        )
        .size_full()
    }
}

/// Y offsets for a simple top-to-bottom stack of fixed-height sections.
///
/// Pure layout math for hosts stacking platform views manually; the first
/// section sits at `0` and each later one below the previous plus
/// `spacing` points of gap.
pub fn vertical_stack_offsets(heights: &[f32], spacing: f32) -> Vec<f32> {
    let mut offsets = Vec::with_capacity(heights.len());
    let mut y = 0.0;
    for height in heights {
        offsets.push(y);
        y += height + spacing;
    }
    offsets
}

/// A fixed-height vertical stack for settings/editor-style UIs.
///
/// Pairs well with one [`MacPlatformView`] per section: GPUI content and
/// native sections share one predictable top-to-bottom flow.
#[derive(IntoElement)]
pub struct VerticalStack {
    children: Vec<AnyElement>,
    spacing: Pixels,
}

impl Default for VerticalStack {
    fn default() -> Self {
        Self::new()
    }
}

impl VerticalStack {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
            spacing: px(0.0),
        }
    }

    pub fn spacing(mut self, spacing: Pixels) -> Self {
        self.spacing = spacing;
        self
    }

    pub fn child(mut self, child: impl gpui::IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }
}

impl RenderOnce for VerticalStack {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(self.spacing)
            .children(self.children)
    }
}

struct SnapshotJsonEntry {
    id: SharedString,
    window_id: Option<u64>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    z_index: i32,
    visible: bool,
    scale_factor: f32,
}

impl gpui::private::serde::Serialize for SnapshotJsonEntry {
    fn serialize<S: gpui::private::serde::Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        use gpui::private::serde::ser::SerializeStruct;
        let mut state = serializer.serialize_struct("SnapshotJsonEntry", 9)?;
        state.serialize_field("id", self.id.as_str())?;
        state.serialize_field("window_id", &self.window_id)?;
        state.serialize_field("x", &self.x)?;
        state.serialize_field("y", &self.y)?;
        state.serialize_field("width", &self.width)?;
        state.serialize_field("height", &self.height)?;
        state.serialize_field("z_index", &self.z_index)?;
        state.serialize_field("visible", &self.visible)?;
        state.serialize_field("scale_factor", &self.scale_factor)?;
        state.end()
    }
}

/// Snapshot minimal entries under the lock, release the mutex, then sort and
/// serialize directly into a single pre-sized buffer with one spare byte for
/// `CString`'s NUL terminator.
fn snapshot_json_bytes() -> Option<Vec<u8>> {
    let mut entries: Vec<SnapshotJsonEntry> = {
        let store = frames();
        if store.is_empty() {
            drop(store);
            let mut buf = Vec::with_capacity(3);
            buf.extend_from_slice(b"[]");
            return Some(buf);
        }
        store
            .values()
            .map(|record| {
                let frame = &record.frame;
                SnapshotJsonEntry {
                    id: frame.id.clone(),
                    window_id: frame.window_id,
                    x: frame.frame.x,
                    y: frame.frame.y,
                    width: frame.frame.width,
                    height: frame.frame.height,
                    z_index: frame.z_index,
                    visible: frame.visible,
                    scale_factor: frame.scale_factor,
                }
            })
            .collect()
    };

    entries.sort_by(|left, right| {
        left.z_index
            .cmp(&right.z_index)
            .then_with(|| left.id.cmp(&right.id))
            .then_with(|| left.window_id.cmp(&right.window_id))
    });

    let mut buf = Vec::with_capacity(entries.len().saturating_mul(128).saturating_add(3));
    serde_json::to_writer(&mut buf, &entries).ok()?;
    Some(buf)
}

/// Serialize the current frames as JSON, or `None` on serialization failure.
#[cfg(test)]
fn snapshot_json_string() -> Option<String> {
    snapshot_json_bytes().and_then(|bytes| String::from_utf8(bytes).ok())
}

/// JSON snapshot of [`snapshot_frames`] for Swift/ObjC hosts.
///
/// The caller owns the returned string and must release it with
/// `gpui_macos_platform_views_free_string`. Returns null on
/// allocation/serialization failure, and on macOS when called from any
/// thread other than the main thread: frames are recorded on the main
/// thread, so another thread would silently see an empty registry.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_macos_platform_views_snapshot_json() -> *mut c_char {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        #[cfg(target_os = "macos")]
        if !is_main_thread() {
            return std::ptr::null_mut();
        }
        let Some(bytes) = snapshot_json_bytes() else {
            return std::ptr::null_mut();
        };
        CString::new(bytes).map_or(std::ptr::null_mut(), CString::into_raw)
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// Free a string returned by `gpui_macos_platform_views_snapshot_json`.
///
/// # Safety
///
/// `ptr` must be null or a live pointer from that function, freed once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_macos_platform_views_free_string(ptr: *mut c_char) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if ptr.is_null() {
            return;
        }
        // SAFETY: per this function's contract the pointer came from
        // `CString::into_raw` in `gpui_macos_platform_views_snapshot_json`.
        drop(unsafe { CString::from_raw(ptr) });
    }));
}

#[cfg(test)]
mod tests {
    /// The frame store is process-global; serialize tests that mutate it.
    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    use super::*;

    #[test]
    fn appkit_conversion_flips_y() {
        let rect = MacRect {
            x: 10.0,
            y: 20.0,
            width: 100.0,
            height: 50.0,
        };
        let flipped = rect.to_appkit(600.0);
        assert_eq!(flipped.y, 530.0);
        assert_eq!(flipped.x, rect.x);
    }

    #[test]
    fn vertical_stack_offsets_accumulate_heights_and_spacing() {
        assert_eq!(
            vertical_stack_offsets(&[100.0, 50.0, 25.0], 10.0),
            vec![0.0, 110.0, 170.0]
        );
        assert!(vertical_stack_offsets(&[], 10.0).is_empty());
    }

    #[test]
    fn snapshot_sorts_back_to_front() {
        let _serialized = serial();
        clear_frames();
        record_frame(MacPlatformViewFrame {
            id: "front".into(),
            window_id: None,
            frame: MacRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            z_index: 2,
            visible: true,
            scale_factor: 2.0,
        });
        record_frame(MacPlatformViewFrame {
            id: "back".into(),
            window_id: None,
            frame: MacRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            z_index: -1,
            visible: false,
            scale_factor: 2.0,
        });

        let snapshot = snapshot_frames();
        assert_eq!(snapshot.len(), 2);
        assert_eq!(snapshot[0].id, "back");
        assert_eq!(snapshot[1].id, "front");
        assert_eq!(frame_for("front").map(|frame| frame.z_index), Some(2));
        clear_frames();
        assert!(snapshot_frames().is_empty());
    }

    #[test]
    fn snapshot_json_round_trips() {
        let _serialized = serial();
        clear_frames();
        record_frame(MacPlatformViewFrame {
            id: "web".into(),
            window_id: None,
            frame: MacRect {
                x: 1.5,
                y: 2.5,
                width: 30.0,
                height: 40.0,
            },
            z_index: 1,
            visible: true,
            scale_factor: 2.0,
        });

        // Tests run off the main thread, so exercise the serializer the
        // FFI wrapper delegates to instead of the FFI entry itself.
        let json = snapshot_json_string().expect("snapshot serializes");

        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed[0]["id"], "web");
        assert_eq!(parsed[0]["window_id"], serde_json::Value::Null);
        assert_eq!(parsed[0]["z_index"], 1);
        clear_frames();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn snapshot_json_ffi_returns_null_off_main_thread() {
        let _serialized = serial();
        // A spawned thread is never the main thread; the FFI must fail
        // closed with null instead of a silently empty snapshot.
        let is_null = std::thread::spawn(|| gpui_macos_platform_views_snapshot_json().is_null())
            .join()
            .expect("snapshot thread panicked");
        assert!(is_null);
    }

    #[test]
    fn free_string_accepts_null() {
        // SAFETY: null is the documented no-op case.
        unsafe { gpui_macos_platform_views_free_string(std::ptr::null_mut()) };
    }

    #[test]
    fn view_handle_rejects_null() {
        // SAFETY: null is the documented rejection case.
        assert!(unsafe { ViewHandle::from_ptr(std::ptr::null_mut()) }.is_none());
    }

    fn test_frame(id: &str) -> MacPlatformViewFrame {
        MacPlatformViewFrame {
            id: id.into(),
            window_id: None,
            frame: MacRect {
                x: 0.0,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            z_index: 0,
            visible: true,
            scale_factor: 1.0,
        }
    }

    fn test_frame_for_window(window_id: WindowId, id: &str, x: f32) -> MacPlatformViewFrame {
        MacPlatformViewFrame {
            id: id.into(),
            window_id: Some(window_id.as_u64()),
            frame: MacRect {
                x,
                y: 0.0,
                width: 10.0,
                height: 10.0,
            },
            z_index: 0,
            visible: true,
            scale_factor: 2.0,
        }
    }

    #[test]
    fn registry_round_trips_and_unregister_forgets_frame() {
        let _serialized = serial();
        clear_frames();
        // SAFETY: the registry never dereferences the handle; the
        // dangling pointer is only compared for identity here.
        let view = unsafe { ViewHandle::from_ptr(std::ptr::dangling_mut::<c_void>()) }.unwrap();
        register_view("web", view);
        record_frame(test_frame("web"));

        assert_eq!(registered_view("web"), Some(view));
        assert_eq!(unregister_view("web"), Some(view));
        assert_eq!(registered_view("web"), None);
        assert_eq!(frame_for("web"), None);
        assert_eq!(unregister_view("web"), None);
    }

    #[test]
    fn prune_stale_frames_drops_only_unpainted() {
        let _serialized = serial();
        clear_frames();
        let past = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        record_frame_at(test_frame("stale"), past);
        record_frame(test_frame("fresh"));

        assert_eq!(prune_stale_frames(Duration::from_secs(1)), 1);
        assert_eq!(frame_for("stale"), None);
        assert!(frame_for("fresh").is_some());
        assert!(forget_frame("fresh"));
        assert!(!forget_frame("fresh"));
        clear_frames();
    }

    #[test]
    fn frames_recorded_on_one_thread_are_visible_from_another() {
        let _serialized = serial();
        clear_frames();
        record_frame(test_frame("web"));

        // The host's follows-the-view loop may read from a different
        // thread than the one paint recorded on; it must see the frame,
        // not an empty snapshot.
        let seen = std::thread::spawn(|| frame_for("web").map(|frame| frame.id))
            .join()
            .expect("reader thread");
        assert_eq!(seen.as_ref().map(SharedString::as_str), Some("web"));
        clear_frames();
    }

    #[test]
    fn snapshot_json_includes_scale_factor() {
        let _serialized = serial();
        clear_frames();
        record_frame(test_frame("web"));

        let json = snapshot_json_string().expect("snapshot serializes");

        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        assert_eq!(parsed[0]["scale_factor"], 1.0);
        clear_frames();
    }

    #[test]
    fn claim_applied_state_skips_unchanged_and_resets_on_unregister() {
        // Mutates the global FRAMES store (clear_frames + unregister_view's
        // forget_frame); serialize like every other frame-mutating test.
        let _serialized = serial();
        clear_frames();
        // SAFETY: only pointer identity is used in tests; never dereferenced.
        let view = unsafe { ViewHandle::from_ptr(std::ptr::dangling_mut::<c_void>()) }.unwrap();
        register_view("web", view);
        let rect_a = MacRect {
            x: 10.0,
            y: 20.0,
            width: 300.0,
            height: 200.0,
        };
        let rect_b = MacRect {
            x: 12.0,
            y: 20.0,
            width: 300.0,
            height: 200.0,
        };

        // Initial apply updates both frame and hidden state.
        assert_eq!(claim_applied_state(view, rect_a, false), (true, true));
        // Steady-state 120Hz tick with identical frame and visibility skips both.
        assert_eq!(claim_applied_state(view, rect_a, false), (false, false));
        // Moving only the frame updates frame without redundant setHidden:.
        assert_eq!(claim_applied_state(view, rect_b, false), (true, false));
        // Toggling only visibility updates hidden without redundant setFrame:.
        assert_eq!(claim_applied_state(view, rect_b, true), (false, true));
        // Unregistering clears cached state so re-registering applies cleanly.
        assert_eq!(unregister_view("web"), Some(view));
        assert_eq!(claim_applied_state(view, rect_b, true), (true, true));
        clear_frames();
    }

    #[test]
    fn frames_revision_only_bumps_on_actual_changes_and_gates_snapshot_apply() {
        let _serialized = serial();
        clear_frames();
        let win1 = WindowId::from(1);
        let win2 = WindowId::from(2);
        let rev0 = frames_revision();
        assert!(!snapshot_is_current(win1, rev0, 600.0, 1));
        mark_snapshot_applied(win1, rev0, 600.0, 1);
        assert!(snapshot_is_current(win1, rev0, 600.0, 1));
        // Content height, NSWindow number, or GPUI WindowId change must not hit the stale cache.
        assert!(!snapshot_is_current(win1, rev0, 620.0, 1));
        assert!(!snapshot_is_current(win1, rev0, 600.0, 2));
        assert!(!snapshot_is_current(win2, rev0, 600.0, 1));

        // Recording a new frame bumps the revision.
        record_frame(test_frame("web"));
        let rev1 = frames_revision();
        assert!(rev1 > rev0);
        assert!(!snapshot_is_current(win1, rev1, 600.0, 1));
        mark_snapshot_applied(win1, rev1, 600.0, 1);
        assert!(snapshot_is_current(win1, rev1, 600.0, 1));

        // Re-reporting an identical frame refreshes painted_at without bumping revision.
        record_frame(test_frame("web"));
        assert_eq!(frames_revision(), rev1);
        assert!(snapshot_is_current(win1, rev1, 600.0, 1));

        // Modifying a field bumps the revision.
        let mut moved = test_frame("web");
        moved.frame.x = 42.0;
        record_frame(moved);
        let rev2 = frames_revision();
        assert!(rev2 > rev1);
        mark_snapshot_applied(win1, rev2, 600.0, 1);

        // Registering a view invalidates the cached applied snapshot even without a frame change.
        // SAFETY: only pointer identity is used in tests; never dereferenced.
        let view = unsafe { ViewHandle::from_ptr(std::ptr::dangling_mut::<c_void>()) }.unwrap();
        register_view("web", view);
        assert!(!snapshot_is_current(win1, rev2, 600.0, 1));
        mark_snapshot_applied(win1, rev2, 600.0, 1);

        // Forgetting a present frame bumps the revision; forgetting an absent one does not.
        assert!(forget_frame("web"));
        let rev3 = frames_revision();
        assert!(rev3 > rev2);
        assert!(!forget_frame("web"));
        assert_eq!(frames_revision(), rev3);
        clear_frames();
    }

    #[test]
    fn snapshot_json_handles_empty_and_sorts_entries() {
        let _serialized = serial();
        clear_frames();
        assert_eq!(snapshot_json_string().as_deref(), Some("[]"));

        let mut front = test_frame("front");
        front.z_index = 5;
        let mut back = test_frame("back");
        back.z_index = -2;
        record_frame(front);
        record_frame(back);

        let json = snapshot_json_string().expect("snapshot serializes");
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        let array = parsed.as_array().expect("JSON array");
        assert_eq!(array.len(), 2);
        assert_eq!(array[0]["id"], "back");
        assert_eq!(array[1]["id"], "front");
        clear_frames();
    }

    #[test]
    fn multi_window_frames_and_registry_stay_isolated() {
        let _serialized = serial();
        clear_frames();
        let win_a = WindowId::from(10);
        let win_b = WindowId::from(20);
        // SAFETY: pointer values are never dereferenced; distinct non-null identities only.
        let view_a =
            unsafe { ViewHandle::from_ptr(std::ptr::without_provenance_mut(0x1000)) }.unwrap();
        // SAFETY: distinct non-null identity.
        let view_b =
            unsafe { ViewHandle::from_ptr(std::ptr::without_provenance_mut(0x2000)) }.unwrap();

        register_view_for_window(win_a, "video", view_a);
        register_view_for_window(win_b, "video", view_b);
        record_frame(test_frame_for_window(win_a, "video", 10.0));
        record_frame(test_frame_for_window(win_b, "video", 200.0));

        assert_eq!(registered_view_for_window(win_a, "video"), Some(view_a));
        assert_eq!(registered_view_for_window(win_b, "video"), Some(view_b));
        assert_eq!(registered_view("video"), None);

        let snap_a = snapshot_frames_for_window(win_a);
        let snap_b = snapshot_frames_for_window(win_b);
        assert_eq!(snap_a.len(), 1);
        assert_eq!(snap_b.len(), 1);
        assert_eq!(snap_a[0].frame.x, 10.0);
        assert_eq!(snap_a[0].window_id, Some(win_a.as_u64()));
        assert_eq!(snap_b[0].frame.x, 200.0);
        assert_eq!(snap_b[0].window_id, Some(win_b.as_u64()));

        assert_eq!(
            frame_for_window(win_a, "video").map(|f| f.frame.x),
            Some(10.0)
        );
        assert_eq!(
            frame_for_window(win_b, "video").map(|f| f.frame.x),
            Some(200.0)
        );

        // Legacy forget_frame must not guess when two windows own the same id.
        assert!(!forget_frame("video"));
        assert!(frame_for_window(win_a, "video").is_some());
        assert!(frame_for_window(win_b, "video").is_some());

        // Window-scoped unregister removes only Window A without disturbing Window B.
        assert_eq!(unregister_view_for_window(win_a, "video"), Some(view_a));
        assert_eq!(registered_view_for_window(win_a, "video"), None);
        assert_eq!(frame_for_window(win_a, "video"), None);
        assert_eq!(registered_view_for_window(win_b, "video"), Some(view_b));
        assert_eq!(
            frame_for_window(win_b, "video").map(|f| f.frame.x),
            Some(200.0)
        );

        assert!(forget_frame_for_window(win_b, "video"));
        assert_eq!(frame_for_window(win_b, "video"), None);
        clear_frames();
    }

    #[test]
    fn multi_window_snapshot_cache_and_resolve_fallback() {
        let _serialized = serial();
        clear_frames();
        let win_a = WindowId::from(101);
        let win_b = WindowId::from(202);
        // SAFETY: pointer values are never dereferenced; distinct non-null identities only.
        let legacy_view =
            unsafe { ViewHandle::from_ptr(std::ptr::without_provenance_mut(0x3000)) }.unwrap();
        // SAFETY: distinct non-null identity.
        let view_b =
            unsafe { ViewHandle::from_ptr(std::ptr::without_provenance_mut(0x4000)) }.unwrap();

        register_view("video", legacy_view);
        register_view_for_window(win_b, "video", view_b);

        // Window A falls back to legacy_view only when ownership confirms it belongs to Window A.
        assert_eq!(
            resolve_view_for_window(win_a, "video", |v| v == legacy_view),
            Some(legacy_view)
        );
        assert_eq!(resolve_view_for_window(win_a, "video", |_| false), None);
        // Window B prefers its window-scoped registration over legacy fallback.
        assert_eq!(
            resolve_view_for_window(win_b, "video", |_| false),
            Some(view_b)
        );

        // Alternating 120 Hz ticks keep independent LAST_APPLIED_SNAPSHOT entries per WindowId.
        let rev = frames_revision();
        mark_snapshot_applied(win_a, rev, 600.0, 1);
        mark_snapshot_applied(win_b, rev, 800.0, 2);
        assert!(snapshot_is_current(win_a, rev, 600.0, 1));
        assert!(snapshot_is_current(win_b, rev, 800.0, 2));

        // Registering a view in Window B invalidates only Window B's snapshot cache.
        register_view_for_window(win_b, "other", view_b);
        assert!(snapshot_is_current(win_a, rev, 600.0, 1));
        assert!(!snapshot_is_current(win_b, rev, 800.0, 2));
        clear_frames();
    }

    #[test]
    fn snapshot_json_includes_window_id_and_null_for_unscoped() {
        let _serialized = serial();
        clear_frames();
        let win_a = WindowId::from(7);
        record_frame(test_frame("legacy"));
        record_frame(test_frame_for_window(win_a, "scoped", 25.0));

        let json = snapshot_json_string().expect("snapshot serializes");
        let parsed: serde_json::Value = serde_json::from_str(&json).expect("valid JSON");
        let array = parsed.as_array().expect("JSON array");
        assert_eq!(array.len(), 2);

        let legacy_entry = array
            .iter()
            .find(|entry| entry["id"] == "legacy")
            .expect("legacy entry");
        assert_eq!(legacy_entry["window_id"], serde_json::Value::Null);

        let scoped_entry = array
            .iter()
            .find(|entry| entry["id"] == "scoped")
            .expect("scoped entry");
        assert_eq!(scoped_entry["window_id"], win_a.as_u64());
        assert_eq!(scoped_entry["scale_factor"], 2.0);
        clear_frames();
    }

    #[test]
    fn clear_window_removes_only_target_window_state() {
        let _serialized = serial();
        clear_frames();
        let win_a = WindowId::from(31);
        let win_b = WindowId::from(32);
        // SAFETY: pointer values are never dereferenced; distinct non-null identities only.
        let view_a =
            unsafe { ViewHandle::from_ptr(std::ptr::without_provenance_mut(0x5000)) }.unwrap();
        // SAFETY: distinct non-null identity.
        let view_b =
            unsafe { ViewHandle::from_ptr(std::ptr::without_provenance_mut(0x6000)) }.unwrap();

        register_view_for_window(win_a, "video", view_a);
        register_view_for_window(win_b, "video", view_b);
        record_frame(test_frame_for_window(win_a, "video", 15.0));
        record_frame(test_frame_for_window(win_b, "video", 30.0));
        record_frame(test_frame("unscoped"));

        let rect = MacRect {
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        };
        assert_eq!(claim_applied_state(view_a, rect, false), (true, true));
        assert_eq!(claim_applied_state(view_b, rect, false), (true, true));
        let rev = frames_revision();
        mark_snapshot_applied(win_a, rev, 600.0, 1);
        mark_snapshot_applied(win_b, rev, 600.0, 2);

        clear_window(win_a);

        // Window A frames, registry, applied state, and snapshot cache are gone.
        assert!(snapshot_frames_for_window(win_a).is_empty());
        assert_eq!(registered_view_for_window(win_a, "video"), None);
        assert_eq!(claim_applied_state(view_a, rect, false), (true, true));
        let new_rev = frames_revision();
        assert!(new_rev > rev);
        assert!(!snapshot_is_current(win_a, rev, 600.0, 1));

        // Window B and unscoped entries remain intact.
        assert_eq!(snapshot_frames_for_window(win_b).len(), 1);
        assert_eq!(registered_view_for_window(win_b, "video"), Some(view_b));
        assert_eq!(claim_applied_state(view_b, rect, false), (false, false));
        assert!(snapshot_is_current(win_b, rev, 600.0, 2));
        assert!(frame_for("unscoped").is_some());
        clear_frames();
    }
}
