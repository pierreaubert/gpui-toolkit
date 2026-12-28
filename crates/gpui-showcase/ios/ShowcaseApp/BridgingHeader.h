#ifndef BridgingHeader_h
#define BridgingHeader_h

#include <stdint.h>

// Rust FFI functions exported by the showcase_ios staticlib + gpui-ios

// Initialize and run the GPUI showcase app
void showcase_ios_start(void);

// Frame rendering — call from CADisplayLink
void gpui_ios_request_frame(void *window_ptr);
void gpui_ios_request_current_frame(void);

// Get the active GPUI window pointer
void *gpui_ios_get_window(void);

// GPUI-in-SwiftUI hosting
void *gpui_ios_attach_to_view(void *parent);
void gpui_ios_detach_view(void *window_ptr);

// Native platform views
typedef void *(*GPUIPlatformViewCreateCallback)(const char *view_type,
                                                const char *creation_params);
typedef void (*GPUIPlatformViewUpdateBoundsCallback)(void *view, float x,
                                                     float y, float width,
                                                     float height);
typedef void (*GPUIPlatformViewSetBoolCallback)(void *view, uint8_t value);
typedef void (*GPUIPlatformViewSetZIndexCallback)(void *view, int32_t z_index);
typedef void (*GPUIPlatformViewDisposeCallback)(void *view);

uint8_t gpui_ios_register_platform_view_factory(
    const char *view_type, int32_t kind, GPUIPlatformViewCreateCallback create,
    GPUIPlatformViewUpdateBoundsCallback update_bounds,
    GPUIPlatformViewSetBoolCallback set_visible,
    GPUIPlatformViewSetZIndexCallback set_z_index,
    GPUIPlatformViewDisposeCallback dispose);

// Debug instrumentation
uint8_t gpui_ios_begin_metal_capture(const char *label);
void gpui_ios_end_metal_capture(void);

// Touch event forwarding
void gpui_ios_handle_touch(void *window_ptr, void *touch_ptr, void *event_ptr);
uint8_t gpui_ios_handle_pencil_hover(float x, float y, float altitude_angle,
                                     float azimuth_angle, float distance,
                                     double timestamp_seconds);

// Scene life cycle (UISceneDelegate)
void gpui_ios_scene_will_connect(void *scene_ptr);
void gpui_ios_scene_did_disconnect(void *scene_ptr);
void gpui_ios_lifecycle_forwarding_will_enter_foreground(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_become_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_will_resign_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_enter_background(void *window_ptr);

// Lifecycle
void gpui_ios_will_enter_foreground(void *app_ptr);
void gpui_ios_did_become_active(void *app_ptr);
void gpui_ios_will_resign_active(void *app_ptr);
void gpui_ios_did_enter_background(void *app_ptr);
void gpui_ios_will_terminate(void *app_ptr);

// Keyboard
void gpui_ios_show_keyboard(void *window_ptr);
void gpui_ios_hide_keyboard(void *window_ptr);
void gpui_ios_handle_text_input(void *window_ptr, void *text_ptr);
void gpui_ios_handle_key_event(void *window_ptr, uint32_t key_code,
                                uint32_t modifiers, uint8_t is_key_down);

#endif
