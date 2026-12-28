//! `AppKit` host integration: reach the `NSWindow`, insert native views
//! below or above the GPUI view, and drive their frames from
//! [`snapshot_frames`](crate::snapshot_frames).
//!
//! All functions must be called on the main thread (like GPUI itself).
//! Off macOS they are inert stubs returning `None`/`false`/`0` so
//! cross-platform hosts can call them unconditionally.

// Rust guideline compliant 2026-10-09

use std::ffi::c_void;

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::{MacRect, ViewHandle, invalidate_applied_state};
#[cfg(target_os = "macos")]
use crate::{
    assert_main_thread, claim_applied_state, frames_revision, mark_snapshot_applied,
    resolve_view_for_window, snapshot_frames_for_window, snapshot_is_current,
};

#[cfg(target_os = "macos")]
use objc2_app_kit::{NSView, NSWindow, NSWindowOrderingMode};

/// The GPUI view itself (`GPUIView`), as reported by the window's
/// `raw_window_handle`. Its superview is the window's content view.
pub fn gpui_view(window: &Window) -> Option<ViewHandle> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    // SAFETY: the AppKit handle of a live GPUI window is its NSView,
    // and this runs on the main thread.
    unsafe { ViewHandle::from_ptr(appkit.ns_view.as_ptr()) }
}

#[cfg(target_os = "macos")]
fn ns_view(handle: ViewHandle) -> &'static NSView {
    // Every AppKit dereference in this module goes through here, so this
    // is the single main-thread gate for the safe host functions.
    assert_main_thread("gpui-macos-platform-view host functions");
    // SAFETY: the handle contract requires a live NSView, asserted to be
    // on the main thread above; the reference is only used for immediate
    // AppKit calls within the calling function.
    unsafe { &*handle.as_ptr().cast::<NSView>() }
}

#[cfg(target_os = "macos")]
fn ns_window_retained(window: &Window) -> Option<objc2::rc::Retained<NSWindow>> {
    ns_view(gpui_view(window)?).window()
}

/// The raw `NSWindow*` hosting this GPUI window, if any.
///
/// Non-owning: the window is owned by GPUI/AppKit and must not be
/// retained or released by the caller.
pub fn ns_window(window: &Window) -> Option<*mut c_void> {
    #[cfg(target_os = "macos")]
    {
        let ns_window = ns_window_retained(window)?;
        Some(objc2::rc::Retained::as_ptr(&ns_window) as *mut c_void)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        None
    }
}

/// The `NSWindow.windowNumber` of the hosting window, if any.
pub fn window_number(window: &Window) -> Option<isize> {
    #[cfg(target_os = "macos")]
    {
        Some(ns_window_retained(window)?.windowNumber())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        None
    }
}

/// Content view height (for [`MacRect::to_appkit`] conversion) and
/// `windowNumber` for the hosting `AppKit` window, if any.
#[cfg(target_os = "macos")]
fn content_metrics(window: &Window) -> Option<(f32, isize)> {
    let ns_window = ns_window_retained(window)?;
    let content = ns_window.contentView()?;
    #[allow(clippy::cast_possible_truncation)]
    let height = content.bounds().size.height as f32;
    Some((height, ns_window.windowNumber()))
}

#[cfg(target_os = "macos")]
fn insert(window: &Window, view: ViewHandle, mode: NSWindowOrderingMode) -> bool {
    let Some(gpui_handle) = gpui_view(window) else {
        return false;
    };
    let gpui_ns_view = ns_view(gpui_handle);
    // SAFETY: GPUIView was added to the content view at window
    // creation; `superview` is only unsafe to *store* unretained,
    // and the retained value is used immediately.
    let Some(content_view) = (unsafe { gpui_ns_view.superview() }) else {
        return false;
    };
    content_view.addSubview_positioned_relativeTo(ns_view(view), mode, Some(gpui_ns_view));
    true
}

/// Insert `view` into the window's content view directly **below**
/// the GPUI view, so transparent GPUI regions reveal it. Pair with a
/// window created with a transparent background appearance and no
/// GPUI background painted over the placeholder. Returns `false` if
/// the window is not AppKit-backed (or has no content view yet).
///
/// For several below-GPUI views, insert them back-to-front
/// ([`crate::snapshot_frames`] order): each insertion lands directly below
/// the GPUI view, in front of previously inserted ones.
pub fn insert_below_gpui(window: &Window, view: ViewHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        insert(window, view, NSWindowOrderingMode::Below)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, view);
        false
    }
}

/// Insert `view` into the window's content view directly **above**
/// the GPUI view (the M1 sibling-overlay arrangement: the native view
/// receives pointer events itself). Returns `false` under the same
/// conditions as [`insert_below_gpui`].
pub fn insert_above_gpui(window: &Window, view: ViewHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        insert(window, view, NSWindowOrderingMode::Above)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, view);
        false
    }
}

/// Remove `view` from its superview, if it has one.
pub fn remove_from_superview(view: ViewHandle) {
    invalidate_applied_state(view);
    #[cfg(target_os = "macos")]
    ns_view(view).removeFromSuperview();
    #[cfg(not(target_os = "macos"))]
    let _ = view;
}

#[cfg(target_os = "macos")]
fn set_ns_view_frame(view: ViewHandle, frame: MacRect) {
    ns_view(view).setFrame(objc2_foundation::NSRect {
        origin: objc2_foundation::NSPoint {
            x: f64::from(frame.x),
            y: f64::from(frame.y),
        },
        size: objc2_foundation::NSSize {
            width: f64::from(frame.width),
            height: f64::from(frame.height),
        },
    });
}

#[cfg(target_os = "macos")]
fn set_ns_view_hidden(view: ViewHandle, hidden: bool) {
    ns_view(view).setHidden(hidden);
}

/// Set `view`'s frame, in `AppKit` coordinates (bottom-left origin, as
/// produced by [`MacRect::to_appkit`]).
pub fn set_view_frame_appkit(view: ViewHandle, frame: MacRect) {
    invalidate_applied_state(view);
    #[cfg(target_os = "macos")]
    set_ns_view_frame(view, frame);
    #[cfg(not(target_os = "macos"))]
    let _ = (view, frame);
}

/// Show or hide `view` without removing it from the hierarchy.
pub fn set_view_hidden(view: ViewHandle, hidden: bool) {
    invalidate_applied_state(view);
    #[cfg(target_os = "macos")]
    set_ns_view_hidden(view, hidden);
    #[cfg(not(target_os = "macos"))]
    let _ = (view, hidden);
}

/// Make `view` the window's first responder, returning whether `AppKit`
/// accepted it.
pub fn make_first_responder(window: &Window, view: ViewHandle) -> bool {
    #[cfg(target_os = "macos")]
    {
        let Some(ns_window) = ns_window_retained(window) else {
            return false;
        };
        ns_window.makeFirstResponder(Some(ns_view(view)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, view);
        false
    }
}

#[cfg(target_os = "macos")]
fn view_belongs_to_window(view: ViewHandle, window: &Window) -> bool {
    let Some(target_window) = ns_window_retained(window) else {
        return false;
    };
    let Some(view_window) = ns_view(view).window() else {
        return false;
    };
    objc2::rc::Retained::as_ptr(&view_window) == objc2::rc::Retained::as_ptr(&target_window)
}

/// Register `view` for the [`MacPlatformView`](crate::MacPlatformView)
/// placeholder `id` within `window`, isolating it from sibling windows
/// that may reuse the same placeholder id.
pub fn register_window_view(window: &Window, id: impl Into<String>, view: ViewHandle) {
    crate::register_view_for_window(Window::window_handle(window).window_id(), id, view);
}

/// Unregister the placeholder `id` within `window` and forget its
/// recorded frame for that window. Returns the previously registered
/// view, if any.
pub fn unregister_window_view(window: &Window, id: &str) -> Option<ViewHandle> {
    crate::unregister_view_for_window(Window::window_handle(window).window_id(), id)
}

/// Drive every registered view in `window` to its placeholder's latest
/// frame: converts to `AppKit` coordinates with the content view's height
/// and applies visibility. Call once per host frame tick (display link,
/// GPUI task, ...). Returns how many views were updated.
pub fn apply_snapshot(window: &Window) -> usize {
    #[cfg(target_os = "macos")]
    {
        let Some((height, ns_window_number)) = content_metrics(window) else {
            return 0;
        };
        let gpui_window_id = Window::window_handle(window).window_id();
        let revision = frames_revision();
        if snapshot_is_current(gpui_window_id, revision, height, ns_window_number) {
            return 0;
        }
        let mut applied = 0;
        for frame in snapshot_frames_for_window(gpui_window_id) {
            let Some(view) = resolve_view_for_window(gpui_window_id, &frame.id, |candidate| {
                view_belongs_to_window(candidate, window)
            }) else {
                continue;
            };
            let appkit_frame = frame.frame.to_appkit(height);
            let hidden = !frame.visible;
            let (frame_changed, hidden_changed) = claim_applied_state(view, appkit_frame, hidden);
            if frame_changed {
                set_ns_view_frame(view, appkit_frame);
            }
            if hidden_changed {
                set_ns_view_hidden(view, hidden);
            }
            if frame_changed || hidden_changed {
                applied += 1;
            }
        }
        mark_snapshot_applied(gpui_window_id, revision, height, ns_window_number);
        applied
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        0
    }
}
