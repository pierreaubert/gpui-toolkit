# C ABI and core policy contracts: Partition 009

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 1.1.0
* **Partition:** `009-foreign-parent-embedding`

## Platform-neutral core contract (`gpui-foreign-parent`) { #core-contract }

`crates/gpui-foreign-parent` (`publish = false`, dependencies `web-time` and `log` only) defines the shared single-thread and multi-thread policies for every foreign-parent host binding. The crate declares `#![deny(unsafe_code)]` with `#![allow(unsafe_code)]` confined to `src/ffi.rs`.

```rust
pub const DEFAULT_FRAME_MIN_INTERVAL: std::time::Duration = std::time::Duration::from_millis(4);
pub const DEFAULT_RESIZE_DEBOUNCE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct EditorHandle(std::num::NonZeroUsize);
impl EditorHandle {
    pub fn from_usize(value: usize) -> Option<Self>;
    pub fn as_usize(self) -> usize;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditorHandleExhausted;

pub struct OwnedEditorRegistry<T> { /* !Send, !Sync; RefCell<HashMap<EditorHandle, Rc<T>>> */ }
impl<T> OwnedEditorRegistry<T> {
    pub fn new() -> Self;
    pub fn insert(&self, instance: T) -> Result<EditorHandle, EditorHandleExhausted>;
    pub fn with<R>(&self, handle: EditorHandle, callback: impl FnOnce(&T) -> R) -> Option<R>;
    pub fn close(&self, handle: EditorHandle) -> bool;
    pub fn clear(&self);
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameDecision { RenderNow, Coalesced, Idle }

pub struct FrameScheduler<S: Copy> { /* dirty + FrameThrottle + ResizeDebounce<S> */ }
impl<S: Copy> FrameScheduler<S> {
    pub fn new() -> Self;
    pub fn with_intervals(frame_min_interval: Duration, resize_debounce: Duration) -> Self;
    pub fn invalidate(&self);
    pub fn is_dirty(&self) -> bool;
    pub fn resize(&self, size: S, apply: impl FnOnce(S) -> bool);
    pub fn poll_resize(&self, apply: impl FnOnce(S) -> bool);
    pub fn next_frame(&self) -> FrameDecision;
    pub fn rendered(&self) -> u64;
    pub fn idle_ticks(&self) -> u64;
    pub fn coalesced(&self) -> usize;
}

pub struct FrameThrottle { /* Cell + AtomicUsize */ }
impl FrameThrottle {
    pub fn new(min_interval: Duration) -> Self;
    pub fn should_forward(&self) -> bool;
    pub fn coalesced(&self) -> usize;
}

pub struct ResizeDebounce<S: Copy> { /* Cell-only; re-entrant safe */ }
impl<S: Copy> ResizeDebounce<S> {
    pub fn new(interval: Duration) -> Self;
    pub fn submit(&self, size: S, apply: impl FnOnce(S) -> bool);
    pub fn poll(&self, apply: impl FnOnce(S) -> bool);
    pub fn pending(&self) -> Option<S>;
}

pub struct CallbackSlot<A, R = ()> { /* RefCell<Option<Box<dyn FnMut(A) -> R>>> */ }
impl<A, R> CallbackSlot<A, R> {
    pub fn new() -> Self;
    pub fn set(&self, callback: impl FnMut(A) -> R + 'static);
    pub fn is_set(&self) -> bool;
    pub fn emit_with(&self, arg: A) -> Option<R>;
}
impl<A> CallbackSlot<A, ()> {
    pub fn emit(&self, arg: A);
}

pub struct TransitionCell { /* Cell<bool> + CallbackSlot<bool> */ }
impl TransitionCell {
    pub fn new(initial: bool) -> Self;
    pub fn on_change(&self, callback: impl FnMut(bool) + 'static);
    pub fn update(&self, value: bool);
    pub fn get(&self) -> bool;
}

pub mod sync {
    pub struct SyncFrameThrottle { /* AtomicU64 CAS + AtomicUsize */ }
    pub struct SyncResizeDebounce<S: Copy + Send> { /* AtomicBool fast path + Mutex + generation */ }
}

pub fn ffi_boundary<R: Copy>(fallback: R, callback: impl FnOnce() -> R) -> R;
pub unsafe fn optional_c_string(value: *const std::ffi::c_char) -> Option<String>;
pub unsafe fn fill_out_buffer(
    bytes: &[u8],
    out: *mut u8,
    capacity: usize,
    written: *mut usize,
) -> usize;
```

## macOS AUv3 C ABI, parameter, and safety contracts (`gpui-au`) { #au-contract }

`crates/gpui-au` (`target_os = "macos"`, `publish = false`) exposes 25 `#[unsafe(no_mangle)]` `extern "C"` functions declared in [gpui_au.h](../../../crates/gpui-au/include/gpui_au.h), plus Rust-native content injection (`gpui_au_create_with`), the parameter and `fullState` bridge (`params.rs`), and the 10-boundary safety audit ledger (`au_safety_report()`). Every `*mut AuContext` crossing the Application Binary Interface ([ABI](#glossary-abi)) is an opaque `EditorHandle` token stored in thread-local `AU_CONTEXTS`, never a dereferenceable heap pointer, and every boolean flag or out-pointer uses C-safe `u8` / `uint8_t` (`!= 0` true, `0`/`1` output). The full C export table appears in [Annex A](#annex-a-au-c-abi).

```rust
pub const AU_STATE_MAGIC: u32 = 0x3150_5541; // little-endian "AUP1"
pub const AU_STATE_VERSION: u32 = 1;
pub const AU_STATE_MAX_ENTRIES: u32 = 4096;

pub const AU_SAFETY_REPORT_SCHEMA_VERSION: u32 = 1;
pub const AU_SAFETY_REPORT_TYPE: &str = "gpui-au-safety-audit";
pub const fn au_safety_report() -> AuSafetyReport;

pub unsafe fn gpui_au_create_with<V: gpui::Render + 'static>(
    ns_view: *mut objc::runtime::Object,
    width: f32,
    height: f32,
    scale: f32,
    plugin_type: &str,
    build_root_view: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> gpui::Entity<V> + 'static,
) -> *mut AuContext;
```

Binary `AuFullState` wire layout (all fields little-endian, 12-byte header followed by exactly `8 * count` payload bytes, with any trailing bytes rejected via `AuStateError::TrailingBytes`):

```text
Offset  Size  Type   Field
0       4     u32    magic   (0x31505541 == ASCII "AUP1")
4       4     u32    version (1)
8       4     u32    count   (0..=4096; larger values return AuStateError::TooManyEntries)
12+8*i  4     u32    param_id
16+8*i  4     f32    param_value (IEEE-754 bits; clamped on restore; unknown IDs skipped)
```

Real-time threading contract (updated in Track 4, `specs/014-abi-foreign-parent-hardening/spec.md`): `ParamTreeTable::get` is wait-free at any concurrent Audio Unit v3 ([AUv3](#glossary-auv3)) instance count via atomic linked `ParamTreePage` slabs under Dekker `SeqCst` active-reader hazard guards (and `ParamTreeTable::drop` reclaims slabs on teardown). `AuParameterTree::get_value` is wait-free (`O(1)` dense for `id < 256`, `O(log N)` sparse) using `Ordering::Acquire` loads. `AuParameterTree::set_value` uses `Ordering::Release` stores and latches `observer_dirty` into a bounded wait-free `ParamObserverRing` (setting an atomic `observer_overflow` rescan bit under saturation) without locking `self.observers` or invoking observer callbacks on audio threads. Pending observers drain on the host UI thread via `AuWindow::request_frame` or `gpui_au_poll_parameter_observers`.

## Linux X11 and Wayland contracts (`gpui-linux-foreign`) { #linux-contract }

`crates/gpui-linux-foreign` (`publish = false`) exposes portable `geometry` (`ForeignBounds`, `validate_scale`, `drawable_size`) and `input` (`x11_button_to_gpui`, `x11_state_to_modifiers`, `x11_state_capslock`, `wayland_button_to_gpui`, `modifiers_from_bits`, `resolve_key_name`, `next_click_count`, `utf16_backspace_len`, `clamp_mark_range`) on every OS, and Linux-only `editor`, `x11`, `wayland`, and `ffi` modules exporting 22 C ABI functions. Every `*mut LinuxForeignContext` is an opaque provenance-free numeric `EditorHandle` tagged with `ForeignBackend::X11` or `ForeignBackend::Wayland`. All boolean ABI parameters use `u8` (`!= 0`). Complete export signatures appear in [Annex B](#annex-b-linux-win-c-abi).

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForeignBackend { X11, Wayland }

#[repr(C)]
pub struct LinuxForeignContext { _private: [u8; 0] }

pub fn linux_x11_create_with<V: gpui::Render + 'static>(
    parent: u32,
    width: u32,
    height: u32,
    scale: f32,
    label: &str,
    build_root_view: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> gpui::Entity<V> + 'static,
) -> *mut LinuxForeignContext;

pub unsafe fn linux_wayland_create_with<V: gpui::Render + 'static>(
    display: *mut std::ffi::c_void,
    parent_surface: *mut std::ffi::c_void,
    width: u32,
    height: u32,
    scale: f32,
    label: &str,
    build_root_view: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> gpui::Entity<V> + 'static,
) -> *mut LinuxForeignContext;
```

## Windows `HWND` `WS_CHILD` contracts (`gpui-win-foreign`) { #win-contract }

`crates/gpui-win-foreign` (`publish = false`) exposes portable `policy` (`ForeignGeometry`, `validate_geometry`, `should_apply_resize`, `drawable_size`, `valid_editor_id`, `allocate_editor_id`) on every OS, and Windows-only `foreign_parent` exporting 9 C ABI functions plus `gpui_win_create_with`. Because the host Win32 `GetMessage` loop dispatches pointer, keyboard, wheel, and Input Method Editor ([IME](#glossary-ime)) messages directly to the `WS_CHILD` Window Handle ([HWND](#glossary-hwnd)), no input-forwarding Foreign Function Interface ([FFI](#glossary-ffi)) exists. Focus and hover flags use C-safe `u8` (`!= 0`), and `resize_editor` verifies actual child client dimensions via `GetClientRect` before acknowledging convergence. Complete export signatures appear in [Annex B](#annex-b-linux-win-c-abi).

```rust
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ForeignGeometry {
    pub width: i32,  // physical pixels, always >= 1
    pub height: i32, // physical pixels, always >= 1
    pub scale: f32,  // finite and > 0.0
}

#[repr(C)]
pub struct WinContext { _private: [u8; 0] }

pub unsafe fn gpui_win_create_with<V: gpui::Render + 'static>(
    parent: *mut std::ffi::c_void,
    width: f32,
    height: f32,
    scale: f32,
    label: &str,
    build_root_view: impl FnOnce(&mut gpui::Window, &mut gpui::App) -> gpui::Entity<V> + 'static,
) -> *mut WinContext;
```

## Browser page-owned canvas contracts (`gpui-web-foreign`) { #web-contract }

`crates/gpui-web-foreign` (`publish = false`, `#![forbid(unsafe_code)]`) exposes portable DOM normalization tables (`input`) on every host and WebAssembly ([WASM](#glossary-wasm))-only `host` and `renderer` exports (`#[wasm_bindgen]`), the `ForeignRenderer` provider trait, and the in-tree `GpuiWebForeignRenderer` implementation (`create_editor_with`, `create_editor_with_backend`). Companion upstream `gpui_web` §16 constructor parity (`WebPlatform::new_foreign` / `WebTextSystem` emoji fallback and `ImeMirror`) remains tracked in `specs/014-abi-foreign-parent-hardening/contracts/abi-and-web-provider.md`, while `create_editor` stays headless unless paired with a renderer. Re-entrant provider calls serialize FIFO through `SerializedProvider` with hard limits (`MAX_PENDING = 256`, `MAX_PENDING_BYTES = 1 MiB`, `MAX_DRAIN_WORK = 256`).

```rust
// target_family = "wasm" (crates/gpui-web-foreign/src/host.rs & src/renderer.rs)
pub trait ForeignRenderer {
    fn request_frame(&mut self);
    fn resize(&mut self, physical: (u32, u32));
    fn input(&mut self, input: gpui::PlatformInput);
    fn composition(&mut self, op: crate::input::CompositionOp);
    fn set_active(&mut self, active: bool);
    fn set_hovered(&mut self, hovered: bool);
}

#[wasm_bindgen] pub fn create_editor(canvas_id: &str, label: &str) -> u32;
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
pub fn create_editor_with_renderer(
    canvas_id: &str,
    label: &str,
    renderer: impl ForeignRenderer + 'static,
) -> u32;
pub fn set_renderer(editor_id: u32, renderer: impl ForeignRenderer + 'static);
#[wasm_bindgen] pub fn destroy_editor(editor_id: u32);
#[wasm_bindgen] pub fn dropped_frames(editor_id: u32) -> Option<usize>;
#[wasm_bindgen] pub fn coalesced_frames(editor_id: u32) -> Option<usize>;
```

---

## Annex A: Exported C ABI table for `gpui-au` { #annex-a-au-c-abi }

All 25 symbols are declared in `crates/gpui-au/include/gpui_au.h` and wrapped in `ffi_boundary`.

| Export symbol | Signature (C / Rust ABI) | Thread affinity | Null / invalid behavior |
| :--- | :--- | :--- | :--- |
| `gpui_au_create` | `(void *ns_view, f32 w, f32 h, f32 scale, const char *plugin_type) -> *mut AuContext` | Main thread | Returns null on null view/string, invalid UTF-8, `open_window` failure, or token exhaustion |
| `gpui_au_destroy` | `(*mut AuContext)` | Main thread | Removes `PARAM_TREES` entry, unregisters window, defers context close past active leases; double/null no-op |
| `gpui_au_request_frame` | `(*mut AuContext)` | Main thread | Drains pending parameter observers, applies debounced resize; returns immediately if clean and `change_generation` unchanged; throttles at 4 ms |
| `gpui_au_resize` | `(*mut AuContext, f32 w, f32 h, f32 scale)` | Main thread | Rejects non-finite or `<= 0.0` args; updates bounds/layer immediately; debounces `surface.configure` at 16 ms |
| `gpui_au_set_active` | `(*mut AuContext, u8 is_active)` | Main thread | Transition-only active notification (`is_active != 0`) |
| `gpui_au_set_hovered` | `(*mut AuContext, u8 is_hovered)` | Main thread | Transition-only hover notification (`is_hovered != 0`) |
| `gpui_au_mouse_down` | `(*mut AuContext, f32 x, f32 y, i32 button, i32 click_count, u32 mods)` | Main thread | Rejects null context or non-finite `(x, y)`; unknown button maps to `Left` |
| `gpui_au_mouse_up` | `(*mut AuContext, f32 x, f32 y, i32 button, u32 mods)` | Main thread | Rejects null context or non-finite `(x, y)`; unknown button maps to `Left` |
| `gpui_au_mouse_moved` | `(*mut AuContext, f32 x, f32 y, u32 mods)` | Main thread | Rejects null context or non-finite `(x, y)`; `pressed_button = None` |
| `gpui_au_mouse_dragged` | `(*mut AuContext, f32 x, f32 y, i32 button, u32 mods)` | Main thread | Rejects null context or non-finite `(x, y)`; `pressed_button = Some(...)` |
| `gpui_au_scroll_wheel` | `(*mut AuContext, f32 x, f32 y, f32 dx, f32 dy, u32 mods)` | Main thread | Rejects null context or non-finite floats; emits pixel delta with `TouchPhase::Moved` |
| `gpui_au_key_down` | `(*mut AuContext, u16 code, const char *chars, const char *unmod, u32 mods, u8 is_repeat)` | Main thread | Maps macOS keycode or lowercased unmodified char else `"unknown"` (`is_repeat != 0`) |
| `gpui_au_key_up` | `(*mut AuContext, u16 code, const char *chars, const char *unmod, u32 mods)` | Main thread | Same key normalization as `key_down` |
| `gpui_au_insert_text` | `(*mut AuContext, const char *text)` | Main thread | Validates UTF-8; calls `replace_text_in_range(None, text)` |
| `gpui_au_set_marked_text` | `(*mut AuContext, const char *text, usize loc, usize len)` | Main thread | Clamps UTF-16 selection into `text`; calls `replace_and_mark_text_in_range` |
| `gpui_au_unmark_text` | `(*mut AuContext)` | Main thread | Calls `unmark_text()` |
| `gpui_au_delete_backward` | `(*mut AuContext)` | Main thread | Deletes active selection or one complete UTF-16 code point (surrogate-pair aware) |
| `gpui_au_parameter_count` | `(*mut AuContext) -> usize` | Any thread | Returns `0` for null/stale token |
| `gpui_au_parameter_value` | `(*mut AuContext, u32 id, u8 *ok) -> f32` | Any thread (wait-free at any instance count) | Returns `0.0` and sets `*ok = 0` or `1` (when non-null) on null/unknown ID |
| `gpui_au_parameter_set` | `(*mut AuContext, u32 id, f32 value) -> u8` | Any thread (wait-free and lock-free) | Clamps finite value; latches dirty observer ring; ignores NaN/inf; returns `0` on null/unknown ID, `1` on valid ID |
| `gpui_au_parameter_register` | `(*mut AuContext, u32 id, f32 min, f32 max, f32 def, const char *name) -> u8` | Non-RT thread | Null or invalid-UTF-8 `name` defaults to `"param-{id}"`; returns `0` on duplicate ID or invalid range, `1` on success |
| `gpui_au_poll_parameter_observers` | `(*mut AuContext) -> usize` | Main thread | Drains dirty parameter observers without holding `observers` across callbacks; returns notified count (`0` for null/stale) |
| `gpui_au_frame_stats` | `(*mut AuContext, usize *dropped, usize *coalesced)` | Main thread | Null, stale, unresolved, or wrong-thread context leaves out-pointers untouched; optional out-pointers |
| `gpui_au_save_state` | `(*mut AuContext, u8 *out, usize capacity, usize *written) -> usize` | Any thread | Two-phase `fill_out_buffer` query/fill; returns `0` for null/stale token |
| `gpui_au_load_state` | `(*mut AuContext, const u8 *data, usize len) -> u8` | Non-RT thread | Validates `"AUP1"` v1 header, entry cap, and exact byte length (rejects trailing bytes); returns `0` on null or corrupt buffer, `1` on success |

Note: `gpui-au` exports 25 symbols when counting all four IME functions alongside lifecycle (2), render/focus (4), pointer (5), key (2), parameters and observer drain (5), stats (1), and state (2) — 25 `#[unsafe(no_mangle)]` C exports total in `crates/gpui-au/src/ffi.rs` and `include/gpui_au.h`.

## Annex B: Exported C ABI tables for `gpui-linux-foreign` and `gpui-win-foreign` { #annex-b-linux-win-c-abi }

All exports below execute inside `ffi_boundary`, decode opaque `EditorHandle` tokens without dereferencing caller memory, and use C-safe `u8` flags (`!= 0`).

### Linux X11 (`gpui_linux_x11_*`, 11 exports) and Wayland (`gpui_linux_wayland_*`, 11 exports)

| Transition | X11 export signature | Wayland export signature |
| :--- | :--- | :--- |
| Create | `gpui_linux_x11_create(u32 parent, u32 w, u32 h, f32 scale, *const c_char label) -> *mut LinuxForeignContext` | `gpui_linux_wayland_create(*mut c_void display, *mut c_void parent_surface, u32 w, u32 h, f32 scale, *const c_char label) -> *mut LinuxForeignContext` |
| Destroy | `gpui_linux_x11_destroy(*mut LinuxForeignContext)` | `gpui_linux_wayland_destroy(*mut LinuxForeignContext)` |
| Frame pump | `gpui_linux_x11_request_frame(*mut LinuxForeignContext)` | `gpui_linux_wayland_request_frame(*mut LinuxForeignContext)` |
| Resize | `gpui_linux_x11_resize(*mut LinuxForeignContext, u32 w, u32 h, f32 scale)` | `gpui_linux_wayland_resize(*mut LinuxForeignContext, u32 w, u32 h, f32 scale)` |
| Focus | `gpui_linux_x11_set_active(*mut LinuxForeignContext, u8 active)` | `gpui_linux_wayland_set_active(*mut LinuxForeignContext, u8 active)` |
| Hover | `gpui_linux_x11_set_hovered(*mut LinuxForeignContext, u8 hovered)` | `gpui_linux_wayland_set_hovered(*mut LinuxForeignContext, u8 hovered)` |
| Mouse move | `gpui_linux_x11_mouse_move(*mut LinuxForeignContext, f32 x, f32 y, u16 state_mask)` | `gpui_linux_wayland_mouse_move(*mut LinuxForeignContext, f32 x, f32 y, u8 modifiers)` |
| Mouse button | `gpui_linux_x11_mouse_button(*mut LinuxForeignContext, u32 detail, u8 pressed, f32 x, f32 y, u16 state_mask)` | `gpui_linux_wayland_mouse_button(*mut LinuxForeignContext, u32 button_code, u8 pressed, f32 x, f32 y, u8 modifiers)` |
| Scroll | `gpui_linux_x11_scroll(*mut LinuxForeignContext, f32 x, f32 y, f32 dx, f32 dy, u16 state_mask)` | `gpui_linux_wayland_scroll(*mut LinuxForeignContext, f32 x, f32 y, f32 dx, f32 dy, u8 modifiers)` |
| Key | `gpui_linux_x11_key(*mut LinuxForeignContext, u32 keysym, u8 pressed, u8 is_repeat, *const c_char text, u16 state_mask)` | `gpui_linux_wayland_key(*mut LinuxForeignContext, u32 keysym, u8 pressed, u8 is_repeat, *const c_char text, u8 modifiers)` |
| Stats | `gpui_linux_x11_frame_stats(*mut LinuxForeignContext, *mut usize dropped, *mut usize coalesced)` | `gpui_linux_wayland_frame_stats(*mut LinuxForeignContext, *mut usize dropped, *mut usize coalesced)` |

Note: each Linux backend exports 11 symbols (22 C ABI exports total across `gpui-linux-foreign/src/ffi.rs`).

### Windows `HWND` `WS_CHILD` (`gpui_win_*`, 9 exports)

| Export symbol | Signature | Notes |
| :--- | :--- | :--- |
| `gpui_win_create` | `(*mut c_void parent, f32 w, f32 h, f32 scale, *const c_char label) -> *mut WinContext` | Rejects null parent/label, invalid UTF-8, negative extent, or non-positive scale |
| `gpui_win_destroy` | `(*mut WinContext)` | Closes token immediately; defers child `HWND` and GPUI window drop past active callbacks |
| `gpui_win_request_frame` | `(*mut WinContext)` | Flushes verified debounced resize, skips clean ticks, counts dropped frames if child gone |
| `gpui_win_invalidate` | `(*mut WinContext)` | Marks `FrameScheduler` dirty for external host/animation wakeups |
| `gpui_win_resize` | `(*mut WinContext, f32 w, f32 h, f32 scale)` | Short-circuits identical geometry; verifies convergence via `GetClientRect` |
| `gpui_win_set_active` | `(*mut WinContext, u8 is_active)` | Transition-only focus update (`is_active != 0`) |
| `gpui_win_set_hovered` | `(*mut WinContext, u8 is_hovered)` | Transition-only hover update (`is_hovered != 0`) |
| `gpui_win_frame_stats` | `(*mut WinContext, *mut usize dropped, *mut usize coalesced)` | Null, stale, unresolved, or wrong-thread context leaves out-pointers untouched |
| `gpui_win_child_hwnd` | `(*mut WinContext) -> *mut c_void` | Returns child `HWND` for host z-order/show/hide plumbing, or null |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the C calling convention and type layout exported across FFI boundaries. | [macOS AUv3 C ABI, parameter, and safety contracts](#au-contract) |
| <a id="glossary-auv3"></a>**AUv3** | Audio Unit version 3, Apple's macOS audio plugin hosting format implemented in `gpui-au`. | [macOS AUv3 C ABI, parameter, and safety contracts](#au-contract) |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the native C or JS bridge connecting host processes to Rust bindings. | [Windows `HWND` `WS_CHILD` contracts](#win-contract) |
| <a id="glossary-hwnd"></a>**HWND** | Win32 Window Handle, the native window identifier for Windows hosts and `WS_CHILD` GPUI windows. | [Windows `HWND` `WS_CHILD` contracts](#win-contract) |
| <a id="glossary-ime"></a>**IME** | Input Method Editor, the OS or browser text-composition pipeline. | [Windows `HWND` `WS_CHILD` contracts](#win-contract) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), the browser target for `gpui-web-foreign`. | [Browser page-owned canvas contracts](#web-contract) |
