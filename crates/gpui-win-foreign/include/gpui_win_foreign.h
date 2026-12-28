#ifndef GPUI_WIN_FOREIGN_H
#define GPUI_WIN_FOREIGN_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Opaque editor token: never dereference or free. Null, stale,
   double-destroyed, and wrong-thread contexts are accepted by every entry
   point as no-ops. Boolean flags across the C ABI use uint8_t
   (0 = false, non-zero = true). */
typedef struct WinContext WinContext;

WinContext *gpui_win_create(
    void *parent,
    float width,
    float height,
    float scale,
    const char *label
);
void gpui_win_destroy(WinContext *context);
void gpui_win_request_frame(WinContext *context);
void gpui_win_invalidate(WinContext *context);
void gpui_win_resize(
    WinContext *context,
    float width,
    float height,
    float scale
);
void gpui_win_set_active(WinContext *context, uint8_t is_active);
void gpui_win_set_hovered(WinContext *context, uint8_t is_hovered);

/* Realtime health counters. Each out-pointer is optional; a null, stale,
   or wrong-thread context leaves all outputs untouched. */
void gpui_win_frame_stats(WinContext *context, size_t *dropped, size_t *coalesced);

/* Query the GPUI child HWND (as void *) for z-order or diagnostics. */
void *gpui_win_child_hwnd(WinContext *context);

#ifdef __cplusplus
}
#endif

#endif
