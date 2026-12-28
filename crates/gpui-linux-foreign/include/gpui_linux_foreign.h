#ifndef GPUI_LINUX_FOREIGN_H
#define GPUI_LINUX_FOREIGN_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Opaque editor token: never dereference or free. Null, stale,
   wrong-backend, and wrong-thread tokens are no-ops. Boolean flags across
   the C ABI use uint8_t (0 = false, non-zero = true). */
typedef struct LinuxForeignContext LinuxForeignContext;

/* X11 (VST3, CLAP-x11) */
LinuxForeignContext *gpui_linux_x11_create(
    uint32_t parent,
    uint32_t width,
    uint32_t height,
    float scale,
    const char *label
);
void gpui_linux_x11_destroy(LinuxForeignContext *context);
void gpui_linux_x11_request_frame(LinuxForeignContext *context);
void gpui_linux_x11_resize(
    LinuxForeignContext *context,
    uint32_t width,
    uint32_t height,
    float scale
);
void gpui_linux_x11_set_active(LinuxForeignContext *context, uint8_t active);
void gpui_linux_x11_set_hovered(LinuxForeignContext *context, uint8_t hovered);

void gpui_linux_x11_mouse_move(
    LinuxForeignContext *context,
    float x,
    float y,
    uint16_t state_mask
);
void gpui_linux_x11_mouse_button(
    LinuxForeignContext *context,
    uint32_t detail,
    uint8_t pressed,
    float x,
    float y,
    uint16_t state_mask
);
void gpui_linux_x11_scroll(
    LinuxForeignContext *context,
    float x,
    float y,
    float delta_x,
    float delta_y,
    uint16_t state_mask
);
void gpui_linux_x11_key(
    LinuxForeignContext *context,
    uint32_t keysym,
    uint8_t pressed,
    uint8_t is_repeat,
    const char *text,
    uint16_t state_mask
);
void gpui_linux_x11_frame_stats(
    LinuxForeignContext *context,
    size_t *dropped,
    size_t *coalesced
);

/* Wayland (CLAP-wayland) */
LinuxForeignContext *gpui_linux_wayland_create(
    void *display,
    void *parent_surface,
    uint32_t width,
    uint32_t height,
    float scale,
    const char *label
);
void gpui_linux_wayland_destroy(LinuxForeignContext *context);
void gpui_linux_wayland_request_frame(LinuxForeignContext *context);
void gpui_linux_wayland_resize(
    LinuxForeignContext *context,
    uint32_t width,
    uint32_t height,
    float scale
);
void gpui_linux_wayland_set_active(LinuxForeignContext *context, uint8_t active);
void gpui_linux_wayland_set_hovered(LinuxForeignContext *context, uint8_t hovered);

void gpui_linux_wayland_mouse_move(
    LinuxForeignContext *context,
    float x,
    float y,
    uint8_t modifiers
);
void gpui_linux_wayland_mouse_button(
    LinuxForeignContext *context,
    uint32_t button_code,
    uint8_t pressed,
    float x,
    float y,
    uint8_t modifiers
);
void gpui_linux_wayland_scroll(
    LinuxForeignContext *context,
    float x,
    float y,
    float delta_x,
    float delta_y,
    uint8_t modifiers
);
void gpui_linux_wayland_key(
    LinuxForeignContext *context,
    uint32_t keysym,
    uint8_t pressed,
    uint8_t is_repeat,
    const char *text,
    uint8_t modifiers
);
void gpui_linux_wayland_frame_stats(
    LinuxForeignContext *context,
    size_t *dropped,
    size_t *coalesced
);

#ifdef __cplusplus
}
#endif

#endif
