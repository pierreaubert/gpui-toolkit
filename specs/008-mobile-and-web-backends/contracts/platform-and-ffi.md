# Platform and FFI contracts: Partition 008

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 1.1.0
* **Partition:** `008-mobile-and-web-backends`

## iOS and tvOS Rust and C ABI contract (`gpui-ios`) { #ios-contract }

`crates/gpui-ios` (`publish = false`) exposes portable bridge modules on all host targets and target-gates its Objective-C, UIKit, CoreText, and Metal (`gpui_wgpu`) implementation behind `cfg(any(target_os = "ios", target_os = "tvos"))`. All Foreign Function Interface ([FFI](#glossary-ffi)) window callbacks run inside `gpui_foreign_parent::ffi_boundary`, validate host pointers against `IOS_WINDOW_LIST` or `FOREIGN_CONTEXTS`, use C-safe `u8` (`uint8_t`) boolean flags (`!= 0` true, `0`/`1` output), and enforce single-main-thread UIKit ownership (`IosWindow` is `!Send` and `!Sync`). Canonical C declarations appear in `crates/gpui-ios/include/gpui_ios.h`, and full C Application Binary Interface ([ABI](#glossary-abi)) export listings appear in [Annex A](#annex-a-ios-ffi).

```rust
// Portable host-compiled surface (crates/gpui-ios/src/lib.rs)
pub static TEXT_INPUT_DIRTY: AtomicBool;
pub static KEYBOARD_HEIGHT_BITS: AtomicU32;
pub const IOS_SCENE_LIFECYCLE_TEMPLATE: &str;

pub enum StatusBarContentStyle { Light, Dark }
pub enum KeyboardType { Default, EmailAddress, Phone, NumberPad, URL, Decimal }

pub fn set_text_input_callback(callback: Option<Box<dyn FnMut(&str)>>);
pub fn dispatch_text_input(text: &str) -> bool;
pub fn set_keyboard_layout_change_callback(callback: Option<Box<dyn FnMut()>>);
pub fn dispatch_keyboard_layout_change() -> bool;
pub fn set_thermal_state_change_callback(callback: Option<Box<dyn FnMut()>>);
pub fn dispatch_thermal_state_change() -> bool;
pub fn show_keyboard();
pub fn show_keyboard_with_type(keyboard_type: KeyboardType);
pub fn hide_keyboard();
pub fn keyboard_height() -> f32;
pub fn set_keyboard_height(height: f32);
pub fn safe_area_insets() -> (f32, f32, f32, f32);
pub fn scene_metrics() -> Option<native::IosSceneMetrics>;
pub fn native_bridge_report() -> native::NativeBridgeReport;
pub fn begin_metal_capture(label: &str) -> bool;
pub fn end_metal_capture();

// Target-gated iOS/tvOS entry points (crates/gpui-ios/src/ios/)
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform>;
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub fn ios::ffi::set_app_callback(cb: Box<dyn FnOnce(&mut gpui::App) + Send>);
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub fn ios::ffi::set_asset_source(source: impl gpui::AssetSource + 'static);
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub fn ios::ffi::run_app();
#[cfg(any(target_os = "ios", target_os = "tvos"))]
pub unsafe fn ios::ffi::gpui_ios_foreign_create_with<V: Render + 'static>(
    parent_view: *mut objc::runtime::Object,
    width: f32,
    height: f32,
    scale: f32,
    label: &str,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> *mut ios::ffi::IosForeignContext;
```

Portable modules (`accessibility`, `haptics`, `hot_reload`, `instrumentation`, `local_auth`, `momentum`, `native`, `notifications`, `pencil`, `platform_view`, `scene_state`, and `widget`) validate inputs identically across host and device builds and return explicit `false` or `*Error::Unsupported` off iOS/tvOS.

## Android Rust and JNI contract (`gpui-android`) { #android-contract }

`crates/gpui-android` (`publish = false`) exposes portable event-loop stage predicates (`event_stages`), fling inertia (`momentum`), optional package dispatchers (`packages::deeplink`, `packages::media_session`), and Flutter-style native view tracking (`platform_view`) on all hosts, while gating `android-activity`, Android Native Development Kit ([NDK](#glossary-ndk)), `gpui_wgpu`, and Java Native Interface ([JNI](#glossary-jni)) symbols behind `cfg(target_os = "android")`. Complete `Java_dev_gpui_mobile_*` JNI signatures appear in [Annex B](#annex-b-android-jni).

```rust
// Portable surface (crates/gpui-android/src/lib.rs)
pub static TEXT_INPUT_DIRTY: AtomicBool;
pub enum StatusBarContentStyle { Light, Dark }
pub struct SystemChromeStyle {
    pub status_bar_color: Option<u32>,
    pub status_bar_style: StatusBarContentStyle,
    pub navigation_bar_color: Option<u32>,
}
pub enum KeyboardType { Default, EmailAddress, Phone, NumberPad, URL, Decimal }

pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform>; // panics off Android
pub fn set_system_chrome(style: &SystemChromeStyle);
pub fn set_window_secure(secure: bool);
pub fn show_keyboard();
pub fn show_keyboard_with_type(keyboard_type: KeyboardType);
pub fn hide_keyboard();
pub fn set_text_input_callback(callback: Option<Box<dyn FnMut(&str)>>);
pub fn dispatch_text_input(text: &str) -> bool;

// Target-gated Android lifecycle and foreign-surface APIs
#[cfg(target_os = "android")]
pub fn run_android_app(app: AndroidApp, on_finish_launching: impl FnOnce(&mut gpui::App) + 'static);
#[cfg(target_os = "android")]
pub fn run_android_app_with_assets(
    app: AndroidApp,
    assets: impl gpui::AssetSource,
    on_finish_launching: impl FnOnce(&mut gpui::App) + 'static,
);
#[cfg(target_os = "android")]
pub fn android::window::set_low_latency_present_mode(enabled: bool);
#[cfg(target_os = "android")]
pub fn android::foreign_parent::android_foreign_create_with<V: Render + 'static>(
    label: &str,
    scale: f32,
    surface: ndk::native_window::NativeWindow,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> u64;
```

`android::jni::run_event_loop` structures every loop iteration as poll, decode, dispatch, and draw using `VsyncPacer` and `AChoreographer` for vertical synchronization ([VSync](#glossary-vsync)) pacing. Input Method Editor ([IME](#glossary-ime)) commits, composing updates, and surrounding-text deletions enqueue onto a lock-guarded `IME_EVENTS` queue and wake `ALooper`.

## macOS AppKit platform-view contract (`gpui-macos-platform-view`) { #macos-platform-view-contract }

`crates/gpui-macos-platform-view` (`publish = false`, `crate-type = ["rlib", "staticlib"]`) synchronizes host-owned AppKit `NSView` siblings with `MacPlatformView` placeholders laid out by the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) tree. `ViewHandle` is deliberately `!Send` and `!Sync`, every macOS AppKit entry point asserts `NSThread.isMainThread`, and non-macOS builds compile inert stubs returning `None`, `false`, or `0`.

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ViewHandle { /* !Send, !Sync raw *mut c_void */ }
impl ViewHandle {
    pub unsafe fn from_ptr(view: *mut c_void) -> Option<Self>;
    pub fn as_ptr(self) -> *mut c_void;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MacRect { pub x: f32, pub y: f32, pub width: f32, pub height: f32 }
impl MacRect { pub fn to_appkit(self, host_height: f32) -> MacRect; }

#[derive(Debug, Clone, PartialEq)]
pub struct MacPlatformViewFrame {
    pub id: SharedString,
    pub window_id: Option<u64>,
    pub frame: MacRect,
    pub z_index: i32,
    pub visible: bool,
    pub scale_factor: f32,
}

pub fn frames_revision() -> u64;
pub fn register_view(id: impl Into<String>, view: ViewHandle);
pub fn register_view_for_window(window_id: WindowId, id: impl Into<String>, view: ViewHandle);
pub fn unregister_view(id: &str) -> Option<ViewHandle>;
pub fn unregister_view_for_window(window_id: WindowId, id: &str) -> Option<ViewHandle>;
pub fn registered_view(id: &str) -> Option<ViewHandle>;
pub fn registered_view_for_window(window_id: WindowId, id: &str) -> Option<ViewHandle>;
pub fn forget_frame(id: &str) -> bool;
pub fn forget_frame_for_window(window_id: WindowId, id: &str) -> bool;
pub fn prune_stale_frames(max_age: Duration) -> usize;
pub fn snapshot_frames() -> Vec<MacPlatformViewFrame>;
pub fn snapshot_frames_for_window(window_id: WindowId) -> Vec<MacPlatformViewFrame>;
pub fn frame_for(id: &str) -> Option<MacPlatformViewFrame>;
pub fn frame_for_window(window_id: WindowId, id: &str) -> Option<MacPlatformViewFrame>;
pub fn clear_window(window_id: WindowId);
pub fn clear_frames();

// Host integration (crates/gpui-macos-platform-view/src/host.rs)
pub fn gpui_view(window: &Window) -> Option<ViewHandle>;
pub fn ns_window(window: &Window) -> Option<*mut c_void>;
pub fn window_number(window: &Window) -> Option<isize>;
pub fn insert_below_gpui(window: &Window, view: ViewHandle) -> bool;
pub fn insert_above_gpui(window: &Window, view: ViewHandle) -> bool;
pub fn remove_from_superview(view: ViewHandle);
pub fn set_view_frame_appkit(view: ViewHandle, frame: MacRect);
pub fn set_view_hidden(view: ViewHandle, hidden: bool);
pub fn make_first_responder(window: &Window, view: ViewHandle) -> bool;
pub fn register_window_view(window: &Window, id: impl Into<String>, view: ViewHandle);
pub fn unregister_window_view(window: &Window, id: &str) -> Option<ViewHandle>;
pub fn apply_snapshot(window: &Window) -> usize;

// C ABI (include/gpui_macos_platform_view.h)
#[unsafe(no_mangle)]
pub extern "C" fn gpui_macos_platform_views_snapshot_json() -> *mut c_char;
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gpui_macos_platform_views_free_string(ptr: *mut c_char);
```

Each JSON array element emitted by `gpui_macos_platform_views_snapshot_json` carries fields `{"id", "window_id", "x", "y", "width", "height", "z_index", "visible", "scale_factor"}` sorted by `(z_index, id, window_id)`. Both C ABI exports execute inside `std::panic::catch_unwind`, returning null or performing a no-op on unwind, and `gpui_macos_platform_views_snapshot_json` also returns null when called off the main thread on macOS.

## Cross-platform shell and WebGPU WASM contract (`gpui-miniapp`, `gpui-hello-web`) { #miniapp-and-web-contract }

`crates/gpui-miniapp` (`publish = false`) and `crates/gpui-hello-web` (`publish = false`) enforce `#![forbid(unsafe_code)]` and define the compile-time backend selector, embedded font bundles, and WebAssembly ([WASM](#glossary-wasm)) browser startup protocol. Feature flags and target bindings appear in [Annex C](#annex-c-miniapp-web).

```rust
// crates/gpui-miniapp/src/
pub fn current_platform() -> Result<Rc<dyn gpui::Platform>, String>;
pub fn bundled_ui_fonts() -> Vec<Cow<'static, [u8]>>;
pub fn design_language_from_param(value: Option<&str>) -> Option<gpui_design::DesignLanguage>;

// Session state persistence (key=value file)
pub struct MiniAppState {
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub theme: Option<ThemeVariant>,
    pub follow_system_theme: Option<bool>,
    pub language: Option<Language>,
}
pub fn load_miniapp_state(path: &Path) -> Option<MiniAppState>;
pub fn save_miniapp_state(path: &Path, state: &MiniAppState) -> std::io::Result<()>;
pub fn theme_from_name(name: &str) -> Option<ThemeVariant>;
pub fn language_from_code(code: &str) -> Option<Language>;

// Application runner
impl MiniApp {
    pub fn run<V: Render + 'static, F: FnOnce(&mut App) -> Entity<V> + 'static>(
        config: MiniAppConfig,
        build_view: F,
    );
    pub fn run_with_close_handler<V, F, H>(config: MiniAppConfig, on_close: H, build_view: F)
    where
        V: Render + 'static,
        F: FnOnce(&mut App) -> Entity<V> + 'static,
        H: FnMut(&mut App, WindowId) + 'static;
    pub fn run_multi<V, F>(configs: Vec<MiniAppConfig>, build_view: F)
    where
        V: Render + 'static,
        F: FnMut(&mut App, usize) -> Entity<V> + 'static;
    pub fn run_default<V: Render + 'static, F: FnOnce(&mut App) -> Entity<V> + 'static>(
        build_view: F,
    );
}

// WASM-only browser helpers (cfg(target_family = "wasm"))
pub fn web_init();
pub fn web_query_param(name: &str) -> Option<String>;
pub fn web_initial_theme() -> gpui_ui_kit::theme::ThemeVariant;
pub fn web_initial_design_style() -> Option<gpui_design::DesignLanguage>;
pub fn web_mark_ready();
```

`gpui-hello-web` requires Cross-Origin Opener Policy ([COOP](#glossary-coop)) `same-origin` and Cross-Origin Embedder Policy ([COEP](#glossary-coep)) `require-corp` headers in `Trunk.toml`, sets `html[data-gpui-ready='true']` after opening its window so `index.html` dismisses `#gpui-splash` and `scripts/qa_wasm_screenshot.py` captures deterministically, and renders `#gpui-hello-web-boot-error` if WebGPU platform startup fails.

---

## Annex A: Exported C ABI symbols in `gpui-ios` { #annex-a-ios-ffi }

| Symbol | Source file | Panic guard | Validation and behavior |
| :--- | :--- | :---: | :--- |
| `gpui_ios_initialize` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Installs panic hook and initializes `IOS_APP_STATE` once; returns non-null sentinel or null if already initialized. |
| `gpui_ios_get_window` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Returns latest registered `*const IosWindow` or null. |
| `gpui_ios_attach_to_view` / `gpui_ios_detach_view` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Attaches current registered window to a non-null `UIView` or detaches a validated window pointer. |
| `gpui_ios_did_finish_launching`, `gpui_ios_will_enter_foreground`, `gpui_ios_did_become_active`, `gpui_ios_will_resign_active`, `gpui_ios_did_enter_background`, `gpui_ios_will_terminate` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | App-delegate lifecycle forwarding across snapshotted registered windows. |
| `gpui_ios_finish_launching`, `gpui_ios_scene_will_connect`, `gpui_ios_scene_did_disconnect` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | `UIScene` primary-scene claim/release and launch drain. |
| `gpui_ios_lifecycle_forwarding_{will_enter_foreground,did_become_active,will_resign_active,did_enter_background,will_terminate}` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Per-window scene lifecycle forwarding (null targets current app or foreign window). |
| `gpui_ios_request_frame` / `gpui_ios_request_current_frame` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Validates registered window, skips idle frames in `O(1)`, and poisons only the panicking window via inner `catch_unwind`. |
| `gpui_ios_handle_touch`, `gpui_ios_handle_text_input`, `gpui_ios_handle_key_event` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Validates `window_ptr` via `validated_window` before forwarding touch, text, or hardware key events (`is_key_down: u8`). |
| `gpui_ios_register_platform_view_factory` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Registers Swift `UIView` callbacks by view type (`0..=4` + custom; `SwiftPlatformViewSetBoolCallback` takes `u8`) and returns `u8` (`0`/`1`). |
| `gpui_ios_refresh_accessibility` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Refreshes UIKit VoiceOver elements across all registered windows. |
| `gpui_ios_begin_metal_capture` / `gpui_ios_end_metal_capture` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Starts/stops Xcode `MTLCaptureManager` capture scoped to label (`begin_metal_capture` returns `u8`). |
| `gpui_ios_handle_pencil_hover` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Dispatches normalized Apple Pencil hover side-channel sample and returns `u8` (`0`/`1`). |
| `gpui_ios_run_demo` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Invokes `run_app()`. |
| `gpui_ios_notify_thermal_state_changed` / `gpui_ios_thermal_state` | `ios/ffi/gpui_mod.rs` | `ffi_boundary` | Dispatches `NSProcessInfo` thermal change callbacks and queries `0..=3`. |
| `gpui_ios_foreign_{create,destroy,request_frame,resize,set_active,set_hovered,frame_stats}` | `ios/ffi/foreign_parent.rs` | `ffi_boundary` | Opaque editor-id token lifecycle, throttled/debounced foreign rendering, `u8` focus/hover flags, deferred context drop past active leases. |

## Annex B: Exported JNI symbols in `gpui-android` { #annex-b-android-jni }

| Symbol (`Java_dev_gpui_mobile_*`) | Source file | Feature gate | Panic guard | Contract summary |
| :--- | :--- | :--- | :---: | :--- |
| `GpuiActivity_nativeIsInitialized` | `android/jni.rs` | `android` | `jni_boundary` | Returns `u8` (`0` or `1`) indicating whether the first frame rendered (AndroidX SplashScreen hook). |
| `GpuiActivity_nativeOnDeepLink` | `android/jni.rs` | `android` (`deeplink` enables callback) | `jni_boundary` | Enqueues non-empty intent URL into `PENDING_OPEN_URLS`, notifies `packages::deeplink`, and wakes `ALooper`. |
| `GpuiActivity_nativeCommitText`, `nativeSetComposingText`, `nativeFinishComposingText`, `nativeDeleteSurroundingText` | `android/jni.rs` | `android` | `jni_boundary` | Enqueues Android `InputConnection` edits into `IME_EVENTS`, sets `TEXT_INPUT_DIRTY`, and wakes main thread. |
| `GpuiActivity_nativeAccessibilitySnapshot` / `nativeAccessibilityAction` | `android/jni.rs` | `android` | `jni_boundary` | Returns JSON snapshot with 16-hex-digit `u64` IDs; dispatches action codes `1=Click`, `2=Focus`, `3=Increment`, `4=Decrement`. |
| `GpuiMediaSession_nativeMediaAction` / `nativeMediaSeek` | `android/jni.rs` | `android` + `media_session` | `jni_boundary` | Parses `"play"`, `"pause"`, `"stop"`, `"next"`, `"previous"` or seek ms (clamped `>= 0`) and dispatches to `packages::media_session`. |
| `GpuiActivity_nativeSetThermalStatus` / `nativeOnVsync` | `android/jni.rs` | `android` | `jni_boundary` | Updates `PowerManager` thermal band (`0..=6`) and forwards optional Java `Choreographer` VSync timestamps. |
| `GpuiForeign_nativeCreate` / `nativeDestroy` | `android/foreign_parent.rs` | `android` | `ffi_boundary` | Creates/destroys foreign `Surface` editor returning non-zero `jlong` editor id (`0` on failure). |
| `GpuiForeign_nativeRequestFrame`, `nativeResize`, `nativeSetActive`, `nativeTouch`, `nativeKey` | `android/foreign_parent.rs` | `android` | `ffi_boundary` | Drives foreign editor frame, debounced resize, `u8` active transition, pointer input, and key down/up (`0`/`1`). |
| `GpuiForeign_nativeSurfaceCreated` / `nativeSurfaceDestroyed` | `android/foreign_parent.rs` | `android` | `ffi_boundary` | Re-attaches or detaches `ANativeWindow` across rotation/backgrounding while preserving logical window state. |
| `GpuiForeign_nativeDroppedFrames` / `nativeCoalescedFrames` | `android/foreign_parent.rs` | `android` | `ffi_boundary` | Reports headless dropped frames and throttled `Choreographer` ticks (`0` for unknown ids). |

## Annex C: Target selection and feature matrix in `gpui-miniapp` and `gpui-hello-web` { #annex-c-miniapp-web }

| Target or feature | Implementation / effect | Embedded font payload |
| :--- | :--- | :--- |
| `target_os = "macos"` | `gpui_macos::MacPlatform::new(false)` | Per font feature below |
| `target_os = "linux"` | `gpui_linux::current_platform(false)` (`wayland` + `x11`) | Per font feature below |
| `target_os = "windows"` | `gpui_windows::WindowsPlatform::new(false)` + bundled `libsqlite3-sys` | Per font feature below |
| `target_os = "ios"` / `"tvos"` | `gpui_ios::current_platform(false)` | Per font feature below |
| `target_os = "android"` | `gpui_android::current_platform(false)` | Per font feature below |
| `target_family = "wasm"` | `gpui_web::WebPlatform::new(true)` + `console_error_panic_hook` | Per font feature below |
| `gpui-miniapp` feature `bundled-fonts` (default) | Registers 9 TTFs (`DejaVuSans`, 4 IBM Plex Sans, 4 Lilex) via `bundled_ui_fonts()`; `BrowserFonts` serves 2 TTF paths | ~2.3 MB |
| `gpui-miniapp` feature `minimal-font` (used by `gpui-hello-web`) | Registers `IBMPlexSans-Regular.ttf` only; `BrowserFonts` serves 1 TTF path | ~196 KB |
| `gpui-miniapp` feature `builder` | Enables optional `gpui-builder` dependency | unchanged |
| `gpui-hello-web` `Trunk.toml` | Binds `127.0.0.1:8080`, sets COOP `same-origin` and COEP `require-corp`, runs `data-wasm-opt="z"` | ~196 KB (`minimal-font`) |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the binary calling convention and layout contract across C, Objective-C, Swift, and JNI boundaries. | [iOS and tvOS Rust and C ABI contract (`gpui-ios`)](#ios-contract) |
| <a id="glossary-coep"></a>**COEP** | Cross-Origin Embedder Policy (`require-corp`), required by `Trunk.toml` for browser WASM execution. | [Cross-platform shell and WebGPU WASM contract (`gpui-miniapp`, `gpui-hello-web`)](#miniapp-and-web-contract) |
| <a id="glossary-coop"></a>**COOP** | Cross-Origin Opener Policy (`same-origin`), paired with COEP for cross-origin isolated browser pages. | [Cross-platform shell and WebGPU WASM contract (`gpui-miniapp`, `gpui-hello-web`)](#miniapp-and-web-contract) |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the boundary where Rust exports or invokes C, Objective-C, Swift, or JNI symbols. | [iOS and tvOS Rust and C ABI contract (`gpui-ios`)](#ios-contract) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework vendored from Zed `v1.25.2` in `sotf-3rdparties`. | [macOS AppKit platform-view contract (`gpui-macos-platform-view`)](#macos-platform-view-contract) |
| <a id="glossary-ime"></a>**IME** | Input Method Editor, handling software keyboards and marked/composing text sessions. | [Android Rust and JNI contract (`gpui-android`)](#android-contract) |
| <a id="glossary-jni"></a>**JNI** | Java Native Interface, bridging Android JVM activities and system services to `gpui-android`. | [Android Rust and JNI contract (`gpui-android`)](#android-contract) |
| <a id="glossary-ndk"></a>**NDK** | Native Development Kit, Android's native C runtime layer (`ALooper`, `ANativeWindow`, `AChoreographer`). | [Android Rust and JNI contract (`gpui-android`)](#android-contract) |
| <a id="glossary-vsync"></a>**VSync** | Vertical Synchronization, display refresh cadence delivered via `CADisplayLink` or `AChoreographer`. | [Android Rust and JNI contract (`gpui-android`)](#android-contract) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting WebGPU browsers via `gpui_web` and Trunk. | [Cross-platform shell and WebGPU WASM contract (`gpui-miniapp`, `gpui-hello-web`)](#miniapp-and-web-contract) |
