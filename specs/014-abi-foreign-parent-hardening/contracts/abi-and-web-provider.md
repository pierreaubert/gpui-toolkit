# ABI and browser provider contracts: Track 4

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `014-abi-foreign-parent-hardening`
* **Specification:** `specs/014-abi-foreign-parent-hardening/spec.md`

## Apple C ABI signatures (`gpui-au` and `gpui-ios`) { #apple-c-abi }

All boolean parameters, out-pointers, and return values across `extern "C"` use `u8` (`uint8_t` in C and `UInt8` in Swift): inputs treat `value != 0` as `true`, and outputs emit `1u8` (`true`) or `0u8` (`false`).

### Updated `gpui-au` exports (`crates/gpui-au/src/ffi.rs` and `include/gpui_au.h`) { #gpui-au-exports }

```c
void gpui_au_set_active(AuContext *context, uint8_t is_active);
void gpui_au_set_hovered(AuContext *context, uint8_t is_hovered);
void gpui_au_key_down(
    AuContext *context,
    uint16_t key_code,
    const char *characters,
    const char *characters_ignoring_modifiers,
    uint32_t modifier_flags,
    uint8_t is_repeat
);
float gpui_au_parameter_value(AuContext *context, uint32_t id, uint8_t *ok);
uint8_t gpui_au_parameter_set(AuContext *context, uint32_t id, float value);
uint8_t gpui_au_parameter_register(
    AuContext *context,
    uint32_t id,
    float min_value,
    float max_value,
    float default_value,
    const char *name
);
size_t gpui_au_poll_parameter_observers(AuContext *context);
uint8_t gpui_au_load_state(AuContext *context, const uint8_t *data, size_t len);
```

### Updated `gpui-ios` exports (`crates/gpui-ios/include/gpui_ios.h` and `BridgingHeader.h`) { #gpui-ios-exports }

```c
typedef void (*GPUIPlatformViewSetBoolCallback)(void *view, uint8_t value);

uint8_t gpui_ios_register_platform_view_factory(
    const char *view_type,
    int32_t kind,
    GPUIPlatformViewCreateCallback create,
    GPUIPlatformViewUpdateBoundsCallback update_bounds,
    GPUIPlatformViewSetBoolCallback set_visible,
    GPUIPlatformViewSetZIndexCallback set_z_index,
    GPUIPlatformViewDisposeCallback dispose
);
uint8_t gpui_ios_begin_metal_capture(const char *label);
uint8_t gpui_ios_handle_pencil_hover(
    float x,
    float y,
    float altitude_angle,
    float azimuth_angle,
    float distance,
    double timestamp_seconds
);
void gpui_ios_handle_key_event(
    void *window_ptr,
    uint32_t key_code,
    uint32_t modifiers,
    uint8_t is_key_down
);
void gpui_ios_foreign_set_active(IosForeignContext *context, uint8_t is_active);
void gpui_ios_foreign_set_hovered(IosForeignContext *context, uint8_t is_hovered);
```

## Window-partitioned `gpui-macos-platform-view` API { #macos-platform-view-api }

```rust
pub fn register_view_for_window(window_id: gpui::WindowId, id: impl Into<String>, view: ViewHandle);
pub fn unregister_view_for_window(window_id: gpui::WindowId, id: &str) -> Option<ViewHandle>;
pub fn registered_view_for_window(window_id: gpui::WindowId, id: &str) -> Option<ViewHandle>;
pub fn snapshot_frames_for_window(window_id: gpui::WindowId) -> Vec<MacPlatformViewFrame>;
pub fn frame_for_window(window_id: gpui::WindowId, id: &str) -> Option<MacPlatformViewFrame>;
pub fn forget_frame_for_window(window_id: gpui::WindowId, id: &str) -> bool;
pub fn clear_window(window_id: gpui::WindowId);

// host.rs
pub fn register_window_view(window: &gpui::Window, id: impl Into<String>, view: ViewHandle);
pub fn unregister_window_view(window: &gpui::Window, id: &str) -> Option<ViewHandle>;
```

JSON C ABI element layout (`gpui_macos_platform_views_snapshot_json`):

```json
[
  {
    "id": "video",
    "window_id": 1,
    "x": 0.0,
    "y": 0.0,
    "width": 640.0,
    "height": 360.0,
    "z_index": 0,
    "visible": true,
    "scale_factor": 2.0
  }
]
```

## Browser `gpui-web-foreign` provider and upstream `gpui_web` §16 delta { #web-provider-contract }

In-tree `gpui-web-foreign::host` (`target_family = "wasm"`, `#![forbid(unsafe_code)]`) provides:

```rust
pub fn create_editor_with<V: gpui::Render + 'static>(
    canvas_id: &str,
    label: &str,
    build_root_view: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> gpui::Entity<V> + 'static,
) -> u32;

pub fn create_editor_with_backend<V: gpui::Render + 'static>(
    canvas_id: &str,
    label: &str,
    preference: gpui_wgpu::WebBackendPreference,
    build_root_view: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> gpui::Entity<V> + 'static,
) -> u32;
```

Provider trait and lifetime invariants on `GpuiWebForeignRenderer` and `WebForeignWindow`:

- `GpuiWebForeignRenderer` retains `_app_cell: Rc<gpui::AppCell>` from `app.clone_app_cell()` because `WebForeignPlatform::run` executes `on_finish_launching` synchronously.
- `WebForeignWindow::window_handle()` returns `Err(raw_window_handle::HandleError::Unavailable)` (requiring zero `unsafe` handle borrows because `WgpuRenderer::new_from_surface` already owns the surface), and `WebForeignWindow::display_handle()` returns `Ok(raw_window_handle::DisplayHandle::web())`.
- `WebForeignWindow::frame_waker()` invalidates the editor's `FrameScheduler` and calls `host::schedule_frame(editor_id)` so background tasks, timers, and animations wake the `requestAnimationFrame` pump.

Upstream `sotf-3rdparties` `gpui/crates/gpui_web` contract §16 patch specification (for when the external fork repository is updated):

1. Expose `WebTextSystem` (or `WebPlatform::new_foreign(canvas, preference, font_fallback)`) so foreign editors can reuse `gpui_web`'s canvas emoji fallback alongside `CosmicTextSystem`.
2. Add `WebWindow::new_foreign(handle, params, context, canvas, surface, ...)` bypassing `WebWindow::prepare_canvas` (no DOM `body.append_child` or full-page CSS styling) and skipping `WebWindow`'s own DOM listeners when driven by `gpui-web-foreign`.
3. Expose `WebWindow` surface resize (`update_drawable_size`) and `draw(&Scene)` hooks directly compatible with `gpui_web_foreign::host::ForeignRenderer`, preserving async `WgpuContext::new_web` initialization and one-frame-behind readback semantics.
