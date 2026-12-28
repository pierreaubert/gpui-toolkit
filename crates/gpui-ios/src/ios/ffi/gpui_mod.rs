use super::consts::IOS_APP_STATE;
use super::consts::current_window;
use super::consts::ensure_window_list;
use super::consts::for_each_registered_window;
use super::consts::install_ios_panic_hook;
use super::consts::registered_window;
use super::ios_app_state::IosAppState;
use super::ios_app_state::run_app;
use super::misc::begin_platform_metal_capture;
use super::misc::end_platform_metal_capture;
use super::misc::panic_payload_message;
use super::misc::request_frame_for_window;
use std::ffi::{CStr, c_char, c_void};
use std::panic::{self, AssertUnwindSafe};

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_initialize() -> *mut c_void {
    gpui_foreign_parent::ffi_boundary(std::ptr::null_mut(), || {
        install_ios_panic_hook();
        log::info!("GPUI iOS: Initializing");
        if IOS_APP_STATE.set(IosAppState).is_err() {
            log::error!("GPUI iOS: Already initialized");
            return std::ptr::null_mut();
        }
        let _ = ensure_window_list();
        std::ptr::dangling_mut::<c_void>()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_get_window() -> *mut c_void {
    gpui_foreign_parent::ffi_boundary(std::ptr::null_mut(), || current_window() as *mut c_void)
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_attach_to_view(parent: *mut c_void) -> *mut c_void {
    gpui_foreign_parent::ffi_boundary(std::ptr::null_mut(), || {
        if parent.is_null() {
            return std::ptr::null_mut();
        }
        if let Some(window) = registered_window(current_window()) {
            window.attach_to_parent_view(parent);
            return (window as *const super::super::window::IosWindow) as *mut c_void;
        }
        std::ptr::null_mut()
    })
}

/// Validate a host-supplied window pointer against the registry.
///
/// Returns `None` (and logs) for null or unregistered pointers so FFI
/// entry points never dereference a stale or forged `window_ptr`.
fn validated_window(
    entry: &str,
    window_ptr: *mut c_void,
) -> Option<&'static super::super::window::IosWindow> {
    let window = registered_window(window_ptr as *const super::super::window::IosWindow);
    if window.is_none() && !window_ptr.is_null() {
        log::warn!("GPUI iOS: {entry} ignoring unregistered window {window_ptr:p}");
    }
    window
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_detach_view(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = validated_window("gpui_ios_detach_view", window_ptr) {
            window.detach_from_parent_view();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_did_finish_launching(_app_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        log::info!("GPUI iOS: Did finish launching");
        if let Some(callback) = super::ios_app_state::take_finish_launching_callback() {
            callback();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_will_enter_foreground(_app_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        log::info!("GPUI iOS: Will enter foreground");
        for_each_registered_window(|window| window.notify_active_status_change(true));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_did_become_active(_app_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        log::info!("GPUI iOS: Did become active");
        for_each_registered_window(|window| window.notify_active_status_change(true));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_will_resign_active(_app_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        log::info!("GPUI iOS: Will resign active");
        for_each_registered_window(|window| window.notify_active_status_change(false));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_did_enter_background(_app_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        log::info!("GPUI iOS: Did enter background");
        for_each_registered_window(|window| window.notify_active_status_change(false));
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_will_terminate(_app_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        log::info!("GPUI iOS: Will terminate");
    });
}

/// Scene-based launch entry point for hosts using `UIScene` life cycle
/// (mandatory from iOS/tvOS 27): create the GPUI platform and drain the
/// pending launch callback without entering the app-delegate `run_app`
/// path. Safe to call before `gpui_ios_set_app_callback`'s callback has
/// been delivered by `run_app`; later calls are no-ops.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_finish_launching() {
    gpui_foreign_parent::ffi_boundary((), || {
        super::consts::ensure_window_list();
        gpui_ios_did_finish_launching(std::ptr::null_mut());
    });
}

/// A `UIWindowScene` connected (scene-delegate `willConnectTo`).
///
/// Single-primary-scene policy: the first scene claims the GPUI
/// window — existing windows are attached to it, windows created
/// later initialize against it, and launching finishes. Later scenes
/// are logged and ignored until the primary disconnects. Call from
/// the scene delegate before any other scene setup; null is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_scene_will_connect(scene_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        install_ios_panic_hook();
        if scene_ptr.is_null() {
            return;
        }
        let claim = super::consts::primary_scene_state()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .claim(scene_ptr as usize);
        match claim {
            crate::scene_state::SceneClaim::Primary => {
                log::info!("GPUI iOS: primary scene connected {scene_ptr:p}");
                for_each_registered_window(|window| window.attach_to_scene(scene_ptr));
                gpui_ios_finish_launching();
            }
            crate::scene_state::SceneClaim::AlreadyPrimary => {
                log::info!("GPUI iOS: primary scene reconnected {scene_ptr:p}");
            }
            crate::scene_state::SceneClaim::Ignored => {
                log::warn!(
                    "GPUI iOS: ignoring non-primary scene {scene_ptr:p}; \
                     only the first connected scene owns the GPUI window"
                );
            }
        }
    });
}

/// A `UIWindowScene` disconnected (scene-delegate
/// `sceneDidDisconnect`). Disconnecting the primary frees the claim
/// so the next connected scene becomes primary; other scenes are
/// ignored. Null is a no-op.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_scene_did_disconnect(scene_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if scene_ptr.is_null() {
            return;
        }
        let released = super::consts::primary_scene_state()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .release(scene_ptr as usize);
        if released {
            log::info!("GPUI iOS: primary scene disconnected {scene_ptr:p}");
        }
    });
}

/// Resolve a scene lifecycle target: the given window when non-null
/// (validated against both registries), else the current window.
fn lifecycle_window(window_ptr: *mut c_void) -> Option<&'static super::super::window::IosWindow> {
    if window_ptr.is_null() {
        return registered_window(current_window())
            .or_else(super::foreign_parent::current_foreign_window);
    }
    let window = window_ptr as *const super::super::window::IosWindow;
    registered_window(window).or_else(|| super::foreign_parent::registered_foreign_window(window))
}

/// Scene lifecycle forwarding for one window (see
/// `IOS_SCENE_LIFECYCLE_TEMPLATE`). `window_ptr` may be null to target
/// the current window.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_lifecycle_forwarding_will_enter_foreground(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = lifecycle_window(window_ptr) {
            window.notify_active_status_change(true);
        }
    });
}

/// Scene lifecycle forwarding for one window; see
/// `gpui_ios_lifecycle_forwarding_will_enter_foreground`.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_lifecycle_forwarding_did_become_active(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = lifecycle_window(window_ptr) {
            window.notify_active_status_change(true);
        }
    });
}

/// Scene lifecycle forwarding for one window; see
/// `gpui_ios_lifecycle_forwarding_will_enter_foreground`.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_lifecycle_forwarding_will_resign_active(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = lifecycle_window(window_ptr) {
            window.notify_active_status_change(false);
        }
    });
}

/// Scene lifecycle forwarding for one window; see
/// `gpui_ios_lifecycle_forwarding_will_enter_foreground`.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_lifecycle_forwarding_did_enter_background(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = lifecycle_window(window_ptr) {
            window.notify_active_status_change(false);
        }
    });
}

/// Scene lifecycle forwarding for one window; see
/// `gpui_ios_lifecycle_forwarding_will_enter_foreground`.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_lifecycle_forwarding_will_terminate(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = lifecycle_window(window_ptr) {
            window.notify_active_status_change(false);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_handle_touch(
    window_ptr: *mut c_void,
    touch_ptr: *mut c_void,
    event_ptr: *mut c_void,
) {
    if touch_ptr.is_null() {
        return;
    }
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = validated_window("gpui_ios_handle_touch", window_ptr) {
            window.handle_touch(
                touch_ptr as *mut objc::runtime::Object,
                event_ptr as *mut objc::runtime::Object,
            );
        }
    });
}

#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_request_frame(window_ptr: *mut c_void) {
    gpui_foreign_parent::ffi_boundary((), || {
        if window_ptr.is_null() {
            return;
        }
        let Some(window) =
            registered_window(window_ptr as *const super::super::window::IosWindow)
        else {
            log::warn!(
                "GPUI iOS: Ignoring frame request for unregistered window {:p}",
                window_ptr
            );
            return;
        };
        if window.frame_requests_disabled.get() {
            return;
        }

        let result = panic::catch_unwind(AssertUnwindSafe(|| {
            request_frame_for_window(window);
        }));

        if let Err(payload) = result {
            window.frame_requests_disabled.set(true);
            log::error!(
                "GPUI iOS: request frame panicked; disabling frame requests for this window: {}",
                panic_payload_message(payload.as_ref())
            );
        }
    });
}

#[inline(never)]
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_request_current_frame() {
    gpui_foreign_parent::ffi_boundary((), || {
        let window = gpui_ios_get_window();
        if !window.is_null() {
            gpui_ios_request_frame(window);
        }
    });
}

/// Register a Swift `UIView` factory callable from GPUI platform views.
///
/// # Safety
///
/// `view_type` must be null or point to a valid NUL-terminated C string for
/// the duration of this call. The `create`/`update_bounds`/`set_visible`/
/// `set_z_index`/`dispose` callbacks must be valid function pointers (or
/// null) with the signatures declared in `platform_view.rs`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_ios_register_platform_view_factory(
    view_type: *const c_char,
    kind: i32,
    create: Option<crate::platform_view::SwiftPlatformViewCreateCallback>,
    update_bounds: Option<crate::platform_view::SwiftPlatformViewUpdateBoundsCallback>,
    set_visible: Option<crate::platform_view::SwiftPlatformViewSetBoolCallback>,
    set_z_index: Option<crate::platform_view::SwiftPlatformViewSetZIndexCallback>,
    dispose: Option<crate::platform_view::SwiftPlatformViewDisposeCallback>,
) -> u8 {
    gpui_foreign_parent::ffi_boundary(0, || {
        // SAFETY: Swift passes a valid NUL-terminated view type string during this
        // registration call.
        let Some(view_type) = (unsafe { crate::platform_view::c_str_to_string(view_type) }) else {
            return 0;
        };
        let Some(create) = create else {
            return 0;
        };
        let kind = match kind {
            0 => crate::platform_view::PlatformViewKind::SwiftUi,
            1 => crate::platform_view::PlatformViewKind::UiKit,
            2 => crate::platform_view::PlatformViewKind::WebView,
            3 => crate::platform_view::PlatformViewKind::Map,
            4 => crate::platform_view::PlatformViewKind::Camera,
            _ => crate::platform_view::PlatformViewKind::Custom,
        };

        crate::platform_view::PlatformViewRegistry::global().register_swift_factory(
            view_type,
            kind,
            crate::platform_view::SwiftPlatformViewCallbacks {
                create,
                update_bounds,
                set_visible,
                set_z_index,
                dispose,
            },
        );
        crate::instrumentation::emit_signpost(
            crate::instrumentation::IosSignpostCategory::PlatformView,
            "register_factory",
        );
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_refresh_accessibility() {
    gpui_foreign_parent::ffi_boundary((), || {
        crate::instrumentation::emit_signpost(
            crate::instrumentation::IosSignpostCategory::Accessibility,
            "refresh_snapshot",
        );
        for_each_registered_window(|window| window.refresh_accessibility());
    });
}

/// Begin an Xcode Metal frame capture scoped to `label`.
///
/// # Safety
///
/// `label` must be null or point to a valid NUL-terminated C string for the
/// duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_ios_begin_metal_capture(label: *const c_char) -> u8 {
    gpui_foreign_parent::ffi_boundary(0, || {
        let label = if label.is_null() {
            "gpui-ios".to_string()
        } else {
            // SAFETY: Swift passes a NUL-terminated UTF-8 C string for the duration
            // of this call; invalid UTF-8 falls back to a stable label.
            unsafe { CStr::from_ptr(label) }
                .to_str()
                .unwrap_or("gpui-ios")
                .to_string()
        };
        if !crate::instrumentation::begin_metal_capture(label) {
            return 0;
        }
        if !begin_platform_metal_capture() {
            crate::instrumentation::end_metal_capture();
            return 0;
        }
        1
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_end_metal_capture() {
    gpui_foreign_parent::ffi_boundary((), || {
        end_platform_metal_capture();
        crate::instrumentation::end_metal_capture();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_handle_pencil_hover(
    x: f32,
    y: f32,
    altitude_angle: f32,
    azimuth_angle: f32,
    distance: f32,
    timestamp_seconds: f64,
) -> u8 {
    gpui_foreign_parent::ffi_boundary(0, || {
        u8::from(crate::pencil::dispatch_hover_sample(
            crate::pencil::IosHoverSample {
                x,
                y,
                altitude_angle,
                azimuth_angle,
                distance,
                timestamp_seconds,
                device: crate::pencil::IosPointerDevice::Pencil,
            },
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_handle_text_input(window_ptr: *mut c_void, text_ptr: *mut c_void) {
    if text_ptr.is_null() {
        return;
    }
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = validated_window("gpui_ios_handle_text_input", window_ptr) {
            window.handle_text_input(text_ptr as *mut objc::runtime::Object);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_handle_key_event(
    window_ptr: *mut c_void,
    key_code: u32,
    modifiers: u32,
    is_key_down: u8,
) {
    gpui_foreign_parent::ffi_boundary((), || {
        if let Some(window) = validated_window("gpui_ios_handle_key_event", window_ptr) {
            window.handle_key_event(key_code, modifiers, is_key_down != 0);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_run_demo() {
    gpui_foreign_parent::ffi_boundary((), || {
        run_app();
    });
}

/// Notify Rust that the system thermal state changed.
///
/// Swift hosts register for `NSProcessInfoThermalStateDidChange` and
/// call this from that observer; the GPUI platform callback registered
/// through `on_thermal_state_change` then fires and re-reads the live
/// state. Takes no pointers and never unwinds across the boundary.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_notify_thermal_state_changed() {
    gpui_foreign_parent::ffi_boundary((), || {
        crate::dispatch_thermal_state_change();
    });
}

/// Current system thermal state: 0 nominal, 1 fair, 2 serious, 3 critical.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_thermal_state() -> i32 {
    gpui_foreign_parent::ffi_boundary(0, || {
        match super::super::platform::current_thermal_state() {
            gpui::ThermalState::Nominal => 0,
            gpui::ThermalState::Fair => 1,
            gpui::ThermalState::Serious => 2,
            gpui::ThermalState::Critical => 3,
        }
    })
}

/// Deliver one or more URLs opened by the iOS/tvOS host to the registered
/// GPUI `on_open_urls` callback.
///
/// Returns `1` when at least one valid URL was dispatched to a registered
/// callback, or `0` when the input is null/empty or no callback is registered.
///
/// # Safety
///
/// `urls` must be null or point to `count` readable C-string pointers, each of
/// which is null or points to a NUL-terminated UTF-8 string for the duration of
/// this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_ios_handle_open_urls(
    urls: *const *const c_char,
    count: usize,
) -> u8 {
    gpui_foreign_parent::ffi_boundary(0, || {
        if urls.is_null() || count == 0 {
            return 0;
        }
        let count = count.min(1024);
        // SAFETY: `urls` is null-checked above and the caller guarantees
        // `count` readable pointers for the duration of this call.
        let url_ptrs = unsafe { std::slice::from_raw_parts(urls, count) };
        let mut collected = Vec::with_capacity(count);
        for &ptr in url_ptrs {
            if ptr.is_null() {
                continue;
            }
            // SAFETY: non-null pointer guaranteed NUL-terminated by contract.
            if let Ok(url) = unsafe { CStr::from_ptr(ptr) }.to_str()
                && !url.is_empty()
            {
                collected.push(url.to_owned());
            }
        }
        if collected.is_empty() {
            return 0;
        }
        u8::from(crate::dispatch_open_urls(collected))
    })
}

/// Request application shutdown via the registered GPUI `on_quit` callback.
///
/// Returns `1` when a quit callback is registered and allows shutdown, or `0`
/// otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn gpui_ios_request_quit() -> u8 {
    gpui_foreign_parent::ffi_boundary(0, || u8::from(crate::dispatch_quit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::ffi::CString;
    use std::rc::Rc;

    #[test]
    fn open_urls_and_request_quit_ffi_are_null_safe_and_dispatch() {
        crate::set_open_urls_callback(None);
        crate::set_quit_callback(None);

        assert_eq!(
            unsafe { gpui_ios_handle_open_urls(std::ptr::null(), 0) },
            0
        );
        assert_eq!(
            unsafe { gpui_ios_handle_open_urls(std::ptr::null(), 3) },
            0
        );
        assert_eq!(gpui_ios_request_quit(), 0);

        let received = Rc::new(RefCell::new(Vec::<String>::new()));
        let received_clone = Rc::clone(&received);
        crate::set_open_urls_callback(Some(Box::new(move |urls| {
            received_clone.borrow_mut().extend(urls);
        })));

        let url1 = CString::new("gpui://open/first").unwrap();
        let url2 = CString::new("gpui://open/second").unwrap();
        let ptrs = [url1.as_ptr(), std::ptr::null(), url2.as_ptr()];
        assert_eq!(
            unsafe { gpui_ios_handle_open_urls(ptrs.as_ptr(), ptrs.len()) },
            1
        );
        assert_eq!(
            *received.borrow(),
            vec![
                "gpui://open/first".to_owned(),
                "gpui://open/second".to_owned(),
            ]
        );
        crate::set_open_urls_callback(None);

        crate::set_quit_callback(Some(Box::new(|| true)));
        assert_eq!(gpui_ios_request_quit(), 1);
        crate::set_quit_callback(Some(Box::new(|| false)));
        assert_eq!(gpui_ios_request_quit(), 0);
        crate::set_quit_callback(None);
    }
}
