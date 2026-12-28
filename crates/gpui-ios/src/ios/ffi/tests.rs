use super::consts::ensure_window_list;
use super::consts::register_window;
use super::consts::unregister_window;
use super::consts::window_snapshot;
use super::gpui_mod::{
    gpui_ios_attach_to_view, gpui_ios_begin_metal_capture, gpui_ios_detach_view,
    gpui_ios_did_become_active, gpui_ios_did_enter_background, gpui_ios_did_finish_launching,
    gpui_ios_end_metal_capture, gpui_ios_finish_launching, gpui_ios_get_window,
    gpui_ios_handle_key_event, gpui_ios_handle_pencil_hover, gpui_ios_handle_text_input,
    gpui_ios_handle_touch, gpui_ios_lifecycle_forwarding_did_become_active,
    gpui_ios_lifecycle_forwarding_did_enter_background,
    gpui_ios_lifecycle_forwarding_will_enter_foreground,
    gpui_ios_lifecycle_forwarding_will_resign_active, gpui_ios_lifecycle_forwarding_will_terminate,
    gpui_ios_refresh_accessibility, gpui_ios_register_platform_view_factory,
    gpui_ios_request_current_frame, gpui_ios_request_frame, gpui_ios_scene_did_disconnect,
    gpui_ios_scene_will_connect, gpui_ios_will_enter_foreground, gpui_ios_will_resign_active,
    gpui_ios_will_terminate,
};

#[test]
fn test_register_and_unregister_window() {
    let _ = ensure_window_list();

    let dummy: *const crate::ios::window::IosWindow = 0x1234 as *const _;
    register_window(dummy);
    assert!(window_snapshot().contains(&(dummy as usize)));

    unregister_window(dummy);
    assert!(!window_snapshot().contains(&(dummy as usize)));
}

#[test]
fn exported_host_entry_points_ignore_unregistered_window_pointers() {
    let _ = ensure_window_list();
    // Never registered: every entry point must fail closed without
    // dereferencing the pointer (previously a raw cast + deref).
    let bogus = 0x1234 as *mut std::ffi::c_void;
    gpui_ios_detach_view(bogus);
    gpui_ios_handle_touch(bogus, bogus, bogus);
    gpui_ios_handle_text_input(bogus, bogus);
    gpui_ios_handle_key_event(bogus, 0, 0, 0);
    gpui_ios_handle_key_event(bogus, 0, 0, 2);
    gpui_ios_request_frame(bogus);
}

#[test]
fn exported_host_entry_points_are_null_safe_before_view_attach() {
    assert!(gpui_ios_get_window().is_null());
    assert!(gpui_ios_attach_to_view(std::ptr::null_mut()).is_null());
    gpui_ios_detach_view(std::ptr::null_mut());
    gpui_ios_request_frame(std::ptr::null_mut());
    gpui_ios_request_current_frame();
    gpui_ios_handle_touch(
        std::ptr::null_mut(),
        std::ptr::null_mut(),
        std::ptr::null_mut(),
    );
    gpui_ios_handle_text_input(std::ptr::null_mut(), std::ptr::null_mut());
    gpui_ios_handle_key_event(std::ptr::null_mut(), 0, 0, 0);
    gpui_ios_refresh_accessibility();
    gpui_ios_did_finish_launching(std::ptr::null_mut());
    gpui_ios_will_enter_foreground(std::ptr::null_mut());
    gpui_ios_did_become_active(std::ptr::null_mut());
    gpui_ios_will_resign_active(std::ptr::null_mut());
    gpui_ios_did_enter_background(std::ptr::null_mut());
    gpui_ios_will_terminate(std::ptr::null_mut());
    assert_eq!(
        unsafe {
            gpui_ios_register_platform_view_factory(
                std::ptr::null(),
                0,
                None,
                None,
                None,
                None,
                None,
            )
        },
        0
    );
    assert_eq!(
        gpui_ios_handle_pencil_hover(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
        0
    );
    // SAFETY: `null()` label falls back to the default `"gpui-ios"` capture label.
    let _ = unsafe { gpui_ios_begin_metal_capture(std::ptr::null()) };
    gpui_ios_end_metal_capture();
    gpui_ios_finish_launching();
    gpui_ios_scene_will_connect(std::ptr::null_mut());
    gpui_ios_scene_did_disconnect(std::ptr::null_mut());
    gpui_ios_lifecycle_forwarding_will_enter_foreground(std::ptr::null_mut());
    gpui_ios_lifecycle_forwarding_did_become_active(std::ptr::null_mut());
    gpui_ios_lifecycle_forwarding_will_resign_active(std::ptr::null_mut());
    gpui_ios_lifecycle_forwarding_did_enter_background(std::ptr::null_mut());
    gpui_ios_lifecycle_forwarding_will_terminate(std::ptr::null_mut());
}

#[test]
fn scene_lifecycle_template_names_only_real_exports() {
    for symbol in [
        "gpui_ios_scene_will_connect",
        "gpui_ios_scene_did_disconnect",
        "gpui_ios_get_window",
        "gpui_ios_request_current_frame",
        "gpui_ios_lifecycle_forwarding_will_enter_foreground",
        "gpui_ios_lifecycle_forwarding_did_become_active",
        "gpui_ios_lifecycle_forwarding_will_resign_active",
        "gpui_ios_lifecycle_forwarding_did_enter_background",
    ] {
        assert!(
            crate::IOS_SCENE_LIFECYCLE_TEMPLATE.contains(symbol),
            "template must call the exported {symbol}"
        );
    }
}
