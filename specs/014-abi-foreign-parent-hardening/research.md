# Phase 0 research: Swift/C ABI and foreign-parent plugin hardening

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `014-abi-foreign-parent-hardening`
* **Specification:** `specs/014-abi-foreign-parent-hardening/spec.md`

## Apple `extern "C"` Rust `bool` signatures and headers { #research-apple-abi }

Scanning `crates/gpui-au/`, `crates/gpui-ios/`, `crates/gpui-showcase/`, `crates/gpui-python-runtime/mobile/ios/`, `crates/gpui-scaffolder/`, `Justfile`, and `crates/gpui-linux-foreign` / `crates/gpui-win-foreign` established the complete ABI inventory:

1. **`gpui-au` (`crates/gpui-au/src/ffi.rs` and `include/gpui_au.h`):** Seven exported `extern "C"` functions still pass or return Rust `bool` or `*mut bool`:
   - `gpui_au_set_active(context, is_active: bool)`
   - `gpui_au_set_hovered(context, is_hovered: bool)`
   - `gpui_au_key_down(..., is_repeat: bool)`
   - `gpui_au_parameter_value(context, id, ok: *mut bool) -> f32`
   - `gpui_au_parameter_set(context, id, value) -> bool`
   - `gpui_au_parameter_register(..., name) -> bool`
   - `gpui_au_load_state(context, data, len) -> bool`
   In addition, `crates/gpui-au/README.md` line 66 shows a Swift snippet calling `gpui_au_key_down` with `event.isARepeat` (`Bool`) and omitting `characters_ignoring_modifiers`.
2. **`gpui-ios` (`crates/gpui-ios/src/` and Swift bridging headers):** Seven ABI surfaces still use Rust `bool` across `extern "C"`:
   - `crates/gpui-ios/src/ios/ffi/gpui_mod.rs`: `gpui_ios_register_platform_view_factory(...) -> bool`, `gpui_ios_begin_metal_capture(...) -> bool`, `gpui_ios_handle_pencil_hover(...) -> bool`, `gpui_ios_handle_key_event(..., is_key_down: bool)`.
   - `crates/gpui-ios/src/platform_view/types.rs` and `swift_platform_view.rs`: `SwiftPlatformViewSetBoolCallback = extern "C" fn(view: *mut c_void, value: bool)`.
   - `crates/gpui-ios/src/ios/ffi/foreign_parent.rs`: `gpui_ios_foreign_set_active(..., is_active: bool)` and `gpui_ios_foreign_set_hovered(..., is_hovered: bool)`.
   - `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h` declares `GPUIPlatformViewSetBoolCallback`, `gpui_ios_register_platform_view_factory`, `gpui_ios_begin_metal_capture`, `gpui_ios_handle_pencil_hover`, and `gpui_ios_handle_key_event` with `bool` / `_Bool`. No Swift source file in `crates/gpui-showcase/` or `crates/gpui-python-runtime/` currently invokes those four symbols, and `ShowcaseTV/BridgingHeader.h`, `PythonMobileApp/BridgingHeader.h`, and `gpui-scaffolder/src/lib.rs` omit them. `crates/gpui-ios` currently lacks a canonical `include/gpui_ios.h` header.

Decision: Align `gpui-au` and `gpui-ios` with the `u8` / `uint8_t` (`!= 0` true, `0`/`1` returned) convention already used in `gpui-linux-foreign` and `gpui-win-foreign`. Add `crates/gpui-ios/include/gpui_ios.h` covering all `gpui_ios_*` and `gpui_ios_foreign_*` exports, update `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h` and `crates/gpui-au/include/gpui_au.h` to `uint8_t`, and extend `Justfile` `qa-apple-host-contracts` to run `clang -fsyntax-only -x c` on `gpui_au.h`, `gpui_ios.h`, and `ShowcaseApp/BridgingHeader.h`.

## Wait-free `gpui_au_parameter_set` and `ParamTreeTable` { #research-au-params }

Inspecting `crates/gpui-au/src/params.rs`, `src/ffi.rs`, `src/window/au_window.rs`, and `src/safety_report.rs` revealed two real-time audio-thread blocking paths:

1. `AuParameterTree::set_value` (`params.rs:514-540`) checks `self.observer_count.load(Ordering::Acquire) > 0` and immediately acquires `self.observers.lock()`, clones the observer `Vec` into a `SmallVec`, and invokes every observer closure synchronously on the calling thread. Because CoreAudio render/automation threads invoke `gpui_au_parameter_set`, registering any observer makes audio-thread parameter writes lock and execute arbitrary UI callbacks.
2. `ParamTreeTable::get` (`ffi.rs:175-204`) uses a wait-free 256-slot Dekker `SeqCst` active-reader hazard table for the first 256 live instances, then falls back to `self.overflow.lock()` (`Mutex<HashMap<usize, Arc<AuParameterTree>>>`) when `overflow_count > 0`.

Decision:

- Add an `observer_dirty: AtomicBool` field to `AuParameter` and a bounded wait-free MPMC sequence ring (`ParamObserverRing` of `256` slots, each storing `(seq: AtomicUsize, id: AtomicU32)`) plus `observer_overflow: AtomicBool` on `AuParameterTree`.
  - In `set_value(id, value)`, after storing the clamped `f32` bits with `Ordering::Release` (`AuParameter::set_with_changed`) and bumping `change_generation` on change, if `observer_count > 0`, perform `param.observer_dirty.swap(true, Ordering::AcqRel)`. If it transitioned from `false` to `true`, call `ring.try_push(id)` (capped at 8 CAS retries so contended multi-producer pushes never spin), setting `observer_overflow.store(true, Ordering::Release)` if the ring is full or contended. `AuParameter::get` loads `value_bits` with `Ordering::Acquire` so `poll_observers()` synchronizes-with the latest audio-thread write even when bursts coalesce on an already-dirty parameter. Zero locks and zero heap allocations occur on `set_value`.
  - Add `AuParameterTree::poll_observers(&self) -> usize` (and export `gpui_au_poll_parameter_observers(context: *mut AuContext) -> usize` in `ffi.rs` and `gpui_au.h`) for the host main thread. `poll_observers` drains IDs from `ring` (and scans `read_lookup().sorted_by_id` whenever `observer_overflow.swap(false, Ordering::AcqRel)` is true), atomically clears `param.observer_dirty`, reads `param.get()` (`Ordering::Acquire`), and invokes snapshotted observers outside `self.observers.lock()`.
  - Call `self.parameters.poll_observers()` inside `AuWindow::request_frame()` whenever `self.parameters.has_pending_observers()` is true before its `!needs_render && !params_changed` and `frame_throttle.should_forward()` early returns, so display-link hosts drain observers even on throttled ticks or before `request_frame_callback` is installed.
- Replace `ParamTreeTable::overflow: Mutex<HashMap<...>>` in `ffi.rs` with a linked list of `ParamTreePage` (256-slot `ParamTreeSlot` array plus `next: AtomicPtr<ParamTreePage>`) and implement `Drop` for `ParamTreeTable` to reclaim heap-allocated pages and remaining `Arc` entries. UI-thread `insert` allocates a fresh page under `writer_lock` only when all existing pages are full and publishes it with `Release`, while audio-thread `get` walks pages via `Acquire` loads using the existing Dekker `SeqCst` active-reader hazard guard. `ParamTreeTable::get` never locks at any instance count.
- Update `crates/gpui-au/src/safety_report.rs` (`parameter-tree-realtime-safety` moved from `FollowUpRequired` to `HostValidationRequired` with accurate lock-free Rust invariants) and `crates/gpui-au/AGENTS.md`.

## `WindowId` partitioning in `gpui-macos-platform-view` { #research-macos-platform-view }

Inspecting `crates/gpui-macos-platform-view/src/{lib,host}.rs` and `sotf-3rdparties` `gpui/crates/gpui/src/window.rs` established:

1. `gpui::WindowId` is a `slotmap::new_key_type!` (`Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug`) with `as_u64(&self) -> u64` and `From<u64>`, obtained from `window.window_handle().window_id()`. `cx.on_window_closed(move |_cx, closed_id| ...)` is the standard workspace window-teardown hook (`gpui-ui-kit` and `gpui-scene3d`).
2. Searching the entire repository for `MacPlatformViewFrame` confirmed that zero callers outside `crates/gpui-macos-platform-view/src/lib.rs` construct `MacPlatformViewFrame` directly, so adding `pub window_id: Option<u64>` causes no external compile breakage.
3. Single-window callers (`examples/below_gpui.rs`) call `register_view("video", handle)` without passing `&Window`, while `MacPlatformView::render` receives `(window, cx)` and `apply_snapshot` receives `window`.

Decision: Key `FRAMES` by `(FrameScopeKey, SharedString)` and `REGISTRY` by `(FrameScopeKey, String)` where `FrameScopeKey(Option<u64>)` separates `Some(window_id.as_u64())` per GPUI window from `None` (legacy unpartitioned callers). `MacPlatformView::render` records under `Some(window.window_handle().window_id().as_u64())` and registers one `cx.on_window_closed` cleanup hook per `WindowId`. `LAST_APPLIED_SNAPSHOT` changes from a single `Cell` to a thread-local `HashMap<u64, (u64, u32, isize)>` keyed by GPUI `WindowId` so two windows never thrash each other's snapshot cache. `apply_snapshot(window)` reads only `snapshot_frames_for_window(gpui_wid)` and resolves `registered_view_for_window(gpui_wid, id)` first, falling back to unpartitioned `registered_view(id)` only when `view` belongs to `window`'s `NSWindow` (on macOS) so single-window legacy apps keep working while multi-window apps stay isolated.

## Contract §16 `gpui_web` foreign-canvas renderer provider { #research-web-provider }

Inspecting `crates/gpui-web-foreign/src/{lib,host,dispatch,input}.rs` and the read-only `sotf-3rdparties` checkout at `$CARGO_HOME/git/checkouts/sotf-3rdparties-0caf45676cb6921b/e2bd32e/gpui/crates/` revealed:

1. No writable local `sotf-3rdparties` checkout exists in the workspace, and `gpui_web` (`e2bd32e`) exposes `WebPlatform`, `WebWindow`, `WebDispatcher`, `WebDisplay`, `WebKeyboardLayout`, `FetchHttpClient`, `WebBackendPreference`, `CanvasFontFallback`, `WebWindowError`, and `init_logging` (without `WebTextSystem` or a foreign-canvas constructor).
2. However, `gpui_wgpu` (`e2bd32e`) already exports `WgpuContext::new_web(canvas: &web_sys::HtmlCanvasElement, preference: WebBackendPreference)` (async) and `WgpuRenderer::new_from_surface(context: &WgpuContext, surface: wgpu::Surface<'static>, config: WgpuSurfaceConfig)` (safe Rust, requiring zero `raw-window-handle` `unsafe` code!) plus `CosmicTextSystem::new_without_system_fonts`.
3. `crates/gpui-web-foreign/src/host.rs:675-678` skips `event.prevent_default()` on `Ctrl+V` / `Cmd+V` during `keydown` so the browser triggers a native `paste` event, yet no `paste` listener exists on the hidden `<input>` (`009` `GAP-006`) and `Cargo.toml` omits `ClipboardEvent` / `DataTransfer` `web-sys` features and `raw-window-handle`.

Decision: Implement `GpuiWebForeignRenderer` (holding `_app_cell: Rc<gpui::AppCell>`), `WebForeignPlatform`, `WebForeignWindow` (returning `HandleError::Unavailable` from `window_handle()` and `DisplayHandle::web()` from `display_handle()`, with `frame_waker()` invalidating `scheduler` and calling `host::schedule_frame(editor_id)`), and `create_editor_with` / `create_editor_with_backend` directly in `crates/gpui-web-foreign/src/renderer.rs` using `gpui_wgpu` and `gpui_web`, keeping `#![forbid(unsafe_code)]`, using async `wasm_bindgen_futures::spawn_local` (zero blocking `device.poll(Wait)` or `pollster`), handling cancel-before-ready teardown, keeping `keydown` from calling `prevent_default()` on paste while installing a DOM `paste` listener in `src/host.rs` (backed by `ClipboardEvent` and `DataTransfer` features in `Cargo.toml`), and specifying the companion upstream `sotf-3rdparties` `gpui_web` §16 constructor patch in `contracts/abi-and-web-provider.md`.

## Local buildability baseline probes { #research-buildability }

Running the target verification commands before editing established the exact local environment baseline:

- `cargo test -p gpui-au`: 62 passed, 0 failed.
- `cargo test -p gpui-ios --lib`: 63 passed, 0 failed.
- `cargo check -p gpui-ios --tests --target aarch64-apple-ios-sim`: passed.
- `clang -fsyntax-only -x c crates/gpui-au/include/gpui_au.h`: passed.
- `clang -fsyntax-only -x c crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h`: passed.
- `clang -fsyntax-only -x c` on all three `BridgingHeader.h` files (`gpui-showcase/ios`, `gpui-showcase/tvos`, `gpui-python-runtime/mobile/ios`): passed.
- `cargo test -p gpui-web-foreign`: 19 passed, 0 failed.
- `cargo test -p gpui-foreign-parent`: 49 passed + 1 doc-test passed, 0 failed.
- `just wasm-check`: passed across all 11 WASM crates.
- `cargo check -p gpui-macos-platform-view --lib`: passed.
- `cargo test -p gpui-macos-platform-view`: blocked locally only by `[dev-dependencies] gpui_macos` -> `gpui_apple` (`cannot execute tool 'metal' due to missing Metal Toolchain`).
- `python3 scripts/qa_unsafe_policy.py`: passed (0 violations).
