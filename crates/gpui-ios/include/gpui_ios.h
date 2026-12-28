#ifndef GPUI_IOS_H
#define GPUI_IOS_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Boolean flags across the C ABI use uint8_t (0 = false, non-zero = true). */

/* Application and window lifecycle */
void *gpui_ios_initialize(void);
void *gpui_ios_get_window(void);
void *gpui_ios_attach_to_view(void *parent);
void gpui_ios_detach_view(void *window_ptr);

void gpui_ios_did_finish_launching(void *app_ptr);
void gpui_ios_will_enter_foreground(void *app_ptr);
void gpui_ios_did_become_active(void *app_ptr);
void gpui_ios_will_resign_active(void *app_ptr);
void gpui_ios_did_enter_background(void *app_ptr);
void gpui_ios_will_terminate(void *app_ptr);
void gpui_ios_finish_launching(void);
uint8_t gpui_ios_handle_open_urls(const char *const *urls, size_t count);
uint8_t gpui_ios_request_quit(void);

/* UIScene lifecycle forwarding */
void gpui_ios_scene_will_connect(void *scene_ptr);
void gpui_ios_scene_did_disconnect(void *scene_ptr);
void gpui_ios_lifecycle_forwarding_will_enter_foreground(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_become_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_will_resign_active(void *window_ptr);
void gpui_ios_lifecycle_forwarding_did_enter_background(void *window_ptr);
void gpui_ios_lifecycle_forwarding_will_terminate(void *window_ptr);

/* Frame pumping and demo runner */
void gpui_ios_request_frame(void *window_ptr);
void gpui_ios_request_current_frame(void);
void gpui_ios_run_demo(void);

/* Input, touch, Pencil hover, and accessibility */
void gpui_ios_handle_touch(void *window_ptr, void *touch_ptr, void *event_ptr);
uint8_t gpui_ios_handle_pencil_hover(
    float x,
    float y,
    float altitude_angle,
    float azimuth_angle,
    float distance,
    double timestamp_seconds
);
void gpui_ios_handle_text_input(void *window_ptr, void *text_ptr);
void gpui_ios_handle_key_event(
    void *window_ptr,
    uint32_t key_code,
    uint32_t modifiers,
    uint8_t is_key_down
);
void gpui_ios_refresh_accessibility(void);

/* Native platform views */
typedef void *(*GPUIPlatformViewCreateCallback)(
    const char *view_type,
    const char *creation_params
);
typedef void (*GPUIPlatformViewUpdateBoundsCallback)(
    void *view,
    float x,
    float y,
    float width,
    float height
);
typedef void (*GPUIPlatformViewSetBoolCallback)(void *view, uint8_t value);
typedef void (*GPUIPlatformViewSetZIndexCallback)(void *view, int32_t z_index);
typedef void (*GPUIPlatformViewDisposeCallback)(void *view);

uint8_t gpui_ios_register_platform_view_factory(
    const char *view_type,
    int32_t kind,
    GPUIPlatformViewCreateCallback create,
    GPUIPlatformViewUpdateBoundsCallback update_bounds,
    GPUIPlatformViewSetBoolCallback set_visible,
    GPUIPlatformViewSetZIndexCallback set_z_index,
    GPUIPlatformViewDisposeCallback dispose
);

/* Debug instrumentation and thermal state */
uint8_t gpui_ios_begin_metal_capture(const char *label);
void gpui_ios_end_metal_capture(void);
void gpui_ios_notify_thermal_state_changed(void);
int32_t gpui_ios_thermal_state(void);

/* Foreign-parent editor embedding (opaque token; never dereference) */
typedef struct IosForeignContext IosForeignContext;

IosForeignContext *gpui_ios_foreign_create(
    void *parent_view,
    float width,
    float height,
    float scale,
    const char *label
);
void gpui_ios_foreign_destroy(IosForeignContext *context);
void gpui_ios_foreign_request_frame(IosForeignContext *context);
void gpui_ios_foreign_resize(
    IosForeignContext *context,
    float width,
    float height,
    float scale
);
void gpui_ios_foreign_set_active(IosForeignContext *context, uint8_t is_active);
void gpui_ios_foreign_set_hovered(IosForeignContext *context, uint8_t is_hovered);
void gpui_ios_foreign_frame_stats(
    IosForeignContext *context,
    size_t *dropped,
    size_t *coalesced
);

#ifdef __cplusplus
}
#endif

#endif
