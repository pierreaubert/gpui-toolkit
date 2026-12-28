# Specification: Swift/C ABI and foreign-parent plugin hardening

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Status:** Draft
* **Partition / branch:** `014-abi-foreign-parent-hardening`
* **Owning crates:** `crates/gpui-au`, `crates/gpui-ios`, `crates/gpui-showcase/ios`, `crates/gpui-macos-platform-view`, `crates/gpui-web-foreign`

## Scope and architectural role { #scope-and-role }

Feature `014` executes Track 4 of the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit priority backlog (`SPECS.md` v1.4.0) across Partitions `008` (`specs/008-mobile-and-web-backends/spec.md`) and `009` (`specs/009-foreign-parent-embedding/spec.md`). It closes the open C Application Binary Interface ([ABI](#glossary-abi)), real-time audio threading, multi-window platform-view collision, and browser foreign-canvas rendering gaps without altering external pinned `sotf-3rdparties` checkouts.

Four workstreams are in scope:

1. **C-ABI-safe Apple signatures and headers (`008` `GAP-001`, `009` `GAP-002`):** Replace Rust `bool` and `*mut bool` parameters and return types across every `extern "C"` boundary in `gpui-au` (`crates/gpui-au/src/ffi.rs`, `crates/gpui-au/include/gpui_au.h`, `crates/gpui-au/README.md`) and `gpui-ios` (`crates/gpui-ios/src/ios/ffi/gpui_mod.rs`, `crates/gpui-ios/src/ios/ffi/foreign_parent.rs`, `crates/gpui-ios/src/platform_view/{types,swift_platform_view}.rs`, `crates/gpui-ios/include/gpui_ios.h`, `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h`) with `u8` / `uint8_t` (`0` false, non-zero true).
2. **Wait-free AU parameter notifications and lookup (`009` `GAP-003`):** Remove blocking observer locks (`self.observers.lock()`) and inline observer callbacks from `gpui_au_parameter_set` and `AuParameterTree::set_value` (`crates/gpui-au/src/params.rs`) by queueing dirty parameter notifications atomically for main-thread UI draining (`AuWindow::request_frame` and `gpui_au_poll_parameter_observers`), and replace the >256-instance `ParamTreeTable` overflow `Mutex<HashMap>` (`crates/gpui-au/src/ffi.rs`) with atomic linked pages so `get` never locks on real-time audio threads.
3. **`WindowId` partitioning in `gpui-macos-platform-view` (`008` `GAP-001`):** Partition `FRAMES`, `REGISTRY`, and `LAST_APPLIED_SNAPSHOT` (`crates/gpui-macos-platform-view/src/lib.rs`, `crates/gpui-macos-platform-view/src/host.rs`) by `gpui::WindowId`, attach automatic `cx.on_window_closed` cleanup, include `window_id` in frame snapshots and JSON C ABI output (`crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h`), and preserve compatibility for single-window callers.
4. **Browser foreign-canvas renderer provider (`009` `GAP-001`, `GAP-006`):** Implement an in-tree WebGPU/WebGL2 `ForeignRenderer` provider (`GpuiWebForeignRenderer`) in `crates/gpui-web-foreign/` using `gpui_wgpu` (`WgpuContext::new_web` and `WgpuRenderer::new_from_surface`), `gpui_web` (`WebDispatcher`, `WebDisplay`, `WebKeyboardLayout`), and `gpui_wgpu::CosmicTextSystem`, add a DOM `paste` listener on the hidden `<input>` (`009` `GAP-006`), keep `#![forbid(unsafe_code)]`, and document the companion contract §16 fork delta for `sotf-3rdparties` (`gpui_web`).

Android JNI/NDK backends (`gpui-android`), Linux/Windows foreign-parent bindings (`gpui-linux-foreign`, `gpui-win-foreign`), widget state migrations (`specs/012-*`), and Python runtime parity (`specs/013-*`) are out of scope.

## Developer and consumer scenarios { #scenarios }

### Scenario 1: C-ABI-safe Apple `extern "C"` signatures and synchronized Swift/ObjC headers (Priority: P1) { #scenario-1 }

A Swift or Objective-C host on macOS (Audio Unit v3 ([AUv3](#glossary-auv3))) or iOS/tvOS compiles against `gpui_au.h`, `gpui_ios.h`, and `BridgingHeader.h` and passes arbitrary C integers (`0`, `1`, or `255`) or receives `uint8_t` flags without risking Rust Undefined Behavior ([UB](#glossary-ub)) on non-`0`/`1` bytes.

- **Priority rationale:** Passing a non-`0`/`1` byte from C or Objective-C into a Rust `extern "C" fn` parameter typed as `bool` is immediate UB under the Rust ABI contract (`CONST-06`).
- **Independent test:** `just qa-apple-host-contracts` (`cargo test -p gpui-au`, `clang -fsyntax-only -x c crates/gpui-au/include/gpui_au.h`, `clang -fsyntax-only -x c crates/gpui-ios/include/gpui_ios.h`, `clang -fsyntax-only -x c crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h`, and `cargo check -p gpui-ios --tests --target aarch64-apple-ios-sim`), plus `cargo test -p gpui-ios --lib`.
- **Acceptance criteria:**
  1. **Given** `gpui_au_set_active`, `gpui_au_set_hovered`, `gpui_au_key_down`, `gpui_au_parameter_value`, `gpui_au_parameter_set`, `gpui_au_parameter_register`, and `gpui_au_load_state` in `crates/gpui-au/src/ffi.rs` and `crates/gpui-au/include/gpui_au.h`, **When** inspected at the ABI boundary or called from C/tests with `0`, `1`, or `2` as `u8`, **Then** every boolean parameter, out-pointer, and return value uses `u8` / `uint8_t` (`!= 0` true, `0`/`1` returned) and zero Rust `bool` types cross `extern "C"`.
  2. **Given** `gpui_ios_register_platform_view_factory`, `gpui_ios_begin_metal_capture`, `gpui_ios_handle_pencil_hover`, `gpui_ios_handle_key_event`, `SwiftPlatformViewSetBoolCallback`, `gpui_ios_foreign_set_active`, and `gpui_ios_foreign_set_hovered`, **When** declared in `crates/gpui-ios/include/gpui_ios.h` and `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h`, **Then** all exported `extern "C"` signatures and function-pointer typedefs use `u8` / `uint8_t` instead of `bool`, and `clang -fsyntax-only -x c` passes on every Apple header.

### Scenario 2: Lock-free audio-thread `gpui_au_parameter_set` and multi-instance lookup (Priority: P1) { #scenario-2 }

A CoreAudio real-time render or automation thread calls `gpui_au_parameter_set` and `gpui_au_parameter_value` while parameter observers are registered and while more than 256 Audio Unit instances are active, without acquiring any mutex, allocating on the heap, or invoking UI callbacks on the audio thread.

- **Priority rationale:** Blocking a real-time audio thread on `self.observers.lock()` or `ParamTreeTable::overflow.lock()` risks audio dropouts and priority inversion (`CONST-06`).
- **Independent test:** `cargo test -p gpui-au` (deterministic multi-threaded audio-setter and UI-drainer tests, >256-instance lookup tests, and `au_safety_report()` tests).
- **Acceptance criteria:**
  1. **Given** an `AuParameterTree` with one or more registered observers, **When** an audio thread calls `gpui_au_parameter_set` or `AuParameterTree::set_value` with a finite value, **Then** the call updates the atomic parameter value, bumps `change_generation` on change, marks the parameter dirty for observers using wait-free atomic operations without locking `self.observers` or invoking any observer closure on the calling thread, and returns `1`.
  2. **Given** pending parameter updates enqueued from an audio thread, **When** the host main thread calls `AuWindow::request_frame` (via `gpui_au_request_frame`) or `gpui_au_poll_parameter_observers`, **Then** `AuParameterTree::poll_observers` drains every dirty parameter once (reading its latest atomic value) and notifies snapshotted observers on the UI thread without holding `self.observers` across callbacks.
  3. **Given** more than 256 concurrent registered `AuContext` instances in `ParamTreeTable`, **When** a background audio thread calls `gpui_au_parameter_value` or `gpui_au_parameter_set`, **Then** `ParamTreeTable::get` traverses atomic linked pages under Dekker active-reader guards without taking any mutex.

### Scenario 3: Multi-window `WindowId` partitioning in `gpui-macos-platform-view` (Priority: P2) { #scenario-3 }

A macOS GPUI application opens two windows that both embed native `NSView` siblings using identical placeholder identifiers (such as `"video"` or `"webview"`), resizes or hides views independently, and closes one window without colliding frames or leaking stale registrations.

- **Priority rationale:** Keying `FRAMES` and `REGISTRY` by raw placeholder string alone corrupts layout and view frames whenever two windows share a placeholder id (`008` `GAP-001`).
- **Independent test:** `cargo check -p gpui-macos-platform-view --lib`, `clang -fsyntax-only -x c crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h`, and `cargo test -p gpui-macos-platform-view` (when `MetalToolchain` is present locally or in CI).
- **Acceptance criteria:**
  1. **Given** two distinct `gpui::WindowId` keys registering `"video"` via `register_view_for_window(window_id, "video", view)` and painting `MacPlatformView::new("video", view)`, **When** `snapshot_frames_for_window` or `apply_snapshot(window)` executes for Window A, **Then** Window A reads and mutates only Window A's `"video"` frame and `ViewHandle`, leaving Window B's `"video"` intact, and per-window `LAST_APPLIED_SNAPSHOT` caching avoids thrashing across alternating 120 Hz window ticks.
  2. **Given** a window closing after rendering `MacPlatformView` elements, **When** `cx.on_window_closed` fires (or `clear_window(window_id)` runs), **Then** all recorded frames, view registrations, and applied-state entries for that `WindowId` are removed, while single-window callers using legacy `register_view` continue to function through the unpartitioned fallback only when no conflicting window owns the placeholder.

### Scenario 4: Browser page-owned canvas `ForeignRenderer` provider and DOM paste (Priority: P1) { #scenario-4 }

A WebAssembly ([WASM](#glossary-wasm)) web page embeds a GPUI editor inside a page-owned `<canvas id="...">` via `gpui-web-foreign` (`create_editor_with` or `attach_gpui_renderer`), receiving WebGPU/WebGL2 rendering, asynchronous device initialization, debounced canvas resizing, normalized keyboard/pointer/IME events, and clipboard `paste` text without taking over the full page or blocking the browser thread.

- **Priority rationale:** `gpui-web-foreign` previously shipped only a headless shell that dropped every frame (`009` `GAP-001`) and dropped browser paste shortcuts (`009` `GAP-006`).
- **Independent test:** `cargo test -p gpui-web-foreign`, `just wasm-check`, `python3 scripts/qa_unsafe_policy.py`, and static contract inspection against `docs/foreign-parent-editor-embedding.md` §16.
- **Acceptance criteria:**
  1. **Given** a page-owned `<canvas>` id and a GPUI root-view factory passed to `gpui_web_foreign::host::create_editor_with` (or `create_editor_with_backend`), **When** `wasm_bindgen_futures::spawn_local` completes `WgpuContext::new_web` and `WgpuRenderer::new_from_surface` without calling blocking `device.poll` or `pollster`, **Then** `GpuiWebForeignRenderer` attaches via `set_renderer`, paints GPUI `Scene` output onto the host canvas, applies debounced physical `(width, height)` resizes, forwards input/IME/focus/hover callbacks, and cancels safely if `destroy_editor` ran before async GPU init completed.
  2. **Given** a DOM `paste` event fired on the editor's hidden `<input>` element, **When** `clipboardData.getData("text/plain")` contains non-empty UTF-8 text, **Then** the paste listener delivers the text through `ForeignRenderer::composition(CompositionOp::Commit(text))` while keeping `crates/gpui-web-foreign` free of `unsafe` code (`#![forbid(unsafe_code)]`).

### Edge cases and failure modes { #edge-cases }

- **Non-`0`/`1` integers from C/Swift callers:** All `u8` boolean FFI parameters convert with `value != 0` and all `u8` boolean returns emit `0` or `1`, preventing UB even if a C caller passes `2` or `0xFF`.
- **Audio-thread observer saturation (>256 distinct parameters dirtied in one tick):** When the bounded wait-free ring buffer fills or experiences extreme multi-producer CAS contention, `set_value` sets an atomic `observer_overflow` bit while keeping `param.observer_dirty` set, and the UI thread drains every dirty parameter via an atomic scan so zero updates are lost.
- **Observer registration or removal during drain:** `poll_observers` snapshots active observer `Arc` closures under `self.observers` and releases the mutex before invoking them, so observers can call `observe`, `remove_observer`, `get_value`, or `set_value` re-entrantly without deadlocking.
- **Destroying an editor while WebGPU init is awaiting:** `create_editor_with` checks editor liveness before and after `.await` points and discards the initialized graphics surface without calling `set_renderer` if `destroy_editor` already closed the handle.
- **Missing local `MetalToolchain` or external `sotf-3rdparties` checkout:** Running `cargo test -p gpui-macos-platform-view` invokes `gpui_macos` dev-dependencies (`gpui_apple` Metal shader compilation), which fails locally when `MetalToolchain` is absent. In that case `cargo check -p gpui-macos-platform-view --lib` and `clang -fsyntax-only` verify compilation and C header syntax locally, while `gpui_web`'s companion §16 fork API (`WebPlatform::new_foreign`) is documented as a contract patch because the local `sotf-3rdparties` Cargo cache is read-only.

## Functional requirements { #functional-requirements }

- **FR-001:** `gpui-au` (`crates/gpui-au/src/ffi.rs` and `crates/gpui-au/include/gpui_au.h`) `MUST` replace every `bool` and `*mut bool` across `extern "C"` boundaries (`gpui_au_set_active`, `gpui_au_set_hovered`, `gpui_au_key_down`, `gpui_au_parameter_value`, `gpui_au_parameter_set`, `gpui_au_parameter_register`, `gpui_au_load_state`) with `u8` / `uint8_t` (`!= 0` true, `0`/`1` output), and `crates/gpui-au/README.md` `MUST` match the updated signature.
- **FR-002:** `gpui-ios` (`crates/gpui-ios/src/ios/ffi/gpui_mod.rs`, `crates/gpui-ios/src/ios/ffi/foreign_parent.rs`, `crates/gpui-ios/src/platform_view/{types,swift_platform_view}.rs`) `MUST` replace every `bool` across `extern "C"` (`gpui_ios_register_platform_view_factory`, `gpui_ios_begin_metal_capture`, `gpui_ios_handle_pencil_hover`, `gpui_ios_handle_key_event`, `SwiftPlatformViewSetBoolCallback`, `gpui_ios_foreign_set_active`, `gpui_ios_foreign_set_hovered`) with `u8`, `MUST` keep `crates/gpui-ios/include/gpui_ios.h` and `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h` synchronized (`uint8_t`), and `Justfile` (`qa-apple-host-contracts`) `MUST` run `clang -fsyntax-only -x c` on `gpui_au.h`, `gpui_ios.h`, and `ShowcaseApp/BridgingHeader.h`.
- **FR-003:** `AuParameterTree::set_value` (`crates/gpui-au/src/params.rs`) `MUST NOT` acquire `self.observers.lock()`, allocate on the heap, or invoke observer closures on the calling thread. `AuParameter::set_with_changed` `MUST` store `value_bits` with `Ordering::Release` and `AuParameter::get` `MUST` load `value_bits` with `Ordering::Acquire` so `poll_observers()` synchronizes-with the latest audio-thread write even when bursts coalesce onto an already-dirty parameter. When `observer_count > 0`, `set_value` `MUST` mark the updated `AuParameter` dirty atomically and enqueue its parameter ID into a bounded wait-free atomic ring buffer (setting an atomic `observer_overflow` fallback flag if full or contended).
- **FR-004:** `AuParameterTree::poll_observers(&self) -> usize` `MUST` drain pending dirty parameters on the UI thread, snapshotting observers before releasing `self.observers.lock()`. `AuWindow::request_frame` (`crates/gpui-au/src/window/au_window.rs`) `MUST` invoke `self.parameters.poll_observers()` whenever `self.parameters.has_pending_observers()` is true before its `!needs_render && !params_changed` and `frame_throttle.should_forward()` early returns, and `gpui_au_poll_parameter_observers(context: *mut AuContext) -> usize` (`crates/gpui-au/src/ffi.rs` and `include/gpui_au.h`) `MUST` expose the same drain to C hosts.
- **FR-005:** `ParamTreeTable` (`crates/gpui-au/src/ffi.rs`) `MUST` replace the blocking `overflow: Mutex<HashMap<...>>` fallback with lock-free atomic linked slab pages so `ParamTreeTable::get` performs zero locks and zero heap allocations at any concurrent AU instance count, `MUST` implement `Drop` to reclaim heap-allocated `ParamTreePage` slabs and remaining `Arc<AuParameterTree>` entries without leaks, and `crates/gpui-au/src/safety_report.rs` `MUST` update `parameter-tree-realtime-safety` (`HostValidationRequired` with accurate lock-free invariants) and `crates/gpui-au/AGENTS.md`.
- **FR-006:** `gpui-macos-platform-view` (`crates/gpui-macos-platform-view/src/{lib,host}.rs` and `include/gpui_macos_platform_view.h`) `MUST` partition `FRAMES`, `REGISTRY`, and `LAST_APPLIED_SNAPSHOT` by `gpui::WindowId`, expose window-scoped APIs (`register_view_for_window`, `unregister_view_for_window`, `registered_view_for_window`, `snapshot_frames_for_window`, `frame_for_window`, `forget_frame_for_window`, `clear_window`, `register_window_view`, `unregister_window_view`), record `window_id: Option<u64>` in `MacPlatformViewFrame` and JSON C ABI entries, clean up automatically via `cx.on_window_closed`, and preserve compatibility for single-window callers.
- **FR-007:** `gpui-web-foreign` (`crates/gpui-web-foreign/Cargo.toml` and `src/{host,renderer,input}.rs`) `MUST` implement `GpuiWebForeignRenderer` (retaining `_app_cell: Rc<gpui::AppCell>` so synchronous `Platform::run` never drops the window), `WebForeignPlatform` (`gpui::Platform`), `WebForeignWindow` (`gpui::PlatformWindow`, returning `Err(raw_window_handle::HandleError::Unavailable)` from `window_handle()` and `Ok(raw_window_handle::DisplayHandle::web())` from `display_handle()`, with `frame_waker()` invalidating `scheduler` and calling `host::schedule_frame(editor_id)`), and `create_editor_with` / `create_editor_with_backend` against `gpui_wgpu` (`WgpuContext::new_web`, `WgpuRenderer::new_from_surface`, `CosmicTextSystem`) and `gpui_web` (`WebDispatcher`, `WebDisplay`, `WebKeyboardLayout`) with asynchronous WebGPU init (zero blocking `device.poll(Wait)` or `pollster`), debounced resize forwarding, safe async cancellation on destroy, and `#![forbid(unsafe_code)]`.
- **FR-008:** `gpui-web-foreign` (`crates/gpui-web-foreign/Cargo.toml` and `src/{host,input}.rs`) `MUST` enable `ClipboardEvent` and `DataTransfer` in `web-sys`, keep `keydown` from calling `event.prevent_default()` on `Ctrl+V` / `Cmd+V` so the browser fires its native `paste` event, install a DOM `paste` listener on the hidden `<input>` element (`009` `GAP-006`) delivering non-empty plain text via `CompositionOp::Commit`, and keep `input` / `dispatch` helpers unit-testable on native hosts.
- **FR-009:** `specs/014-abi-foreign-parent-hardening/contracts/abi-and-web-provider.md`, `docs/foreign-parent-editor-embedding.md`, `specs/008-mobile-and-web-backends/spec.md`, and `specs/009-foreign-parent-embedding/spec.md` `MUST` document the resolved gaps alongside the upstream `sotf-3rdparties` `gpui_web` §16 patch specification and exact local toolchain blockers (`MetalToolchain` for `gpui-macos-platform-view` tests and read-only external `sotf-3rdparties` cache).

## Key entities and public contracts { #entities-and-contracts }

Detailed C declarations, struct layouts, and upstream `gpui_web` patch signatures appear in [Annex A](#annex-a-contracts) and [contracts/abi-and-web-provider.md](contracts/abi-and-web-provider.md).

- **C-ABI-safe Apple flags (`u8` / `uint8_t`):** Replaces all 7 `gpui_au_*` and 7 `gpui_ios_*` / `SwiftPlatformViewSetBoolCallback` boolean ABI boundaries so any byte value maps deterministically to `bool` (`!= 0`) without UB.
- **Wait-free parameter notification ring (`ParamObserverRing` + `AuParameter::observer_dirty`):** Fixed-capacity atomic MPMC ring (`256` slots) plus `observer_overflow: AtomicBool` bridging audio-thread `AuParameterTree::set_value` to UI-thread `AuParameterTree::poll_observers`.
- **Atomic linked `ParamTreeTable` slabs (`ParamTreePage`):** Linked list of 256-slot atomic hazard-guarded pages eliminating `Mutex<HashMap>` locks in `ParamTreeTable::get` above 256 AU instances.
- **Window-partitioned platform-view keys (`FrameScopeKey`, `MacPlatformViewFrame::window_id`):** Separates `FRAMES`, `REGISTRY`, and `LAST_APPLIED_SNAPSHOT` per `gpui::WindowId` while preserving an unpartitioned fallback scope for single-window callers.
- **Browser foreign-canvas provider (`GpuiWebForeignRenderer`, `WebForeignPlatform`, `WebForeignWindow`):** Implements `ForeignRenderer` inside `gpui-web-foreign` using `gpui_wgpu` async surface APIs while remaining 100% safe Rust.

## Architectural invariants and platform constraints { #invariants-and-platforms }

- **Safety and threading (`CONST-05`, `CONST-06`):** `crates/gpui-web-foreign` preserves `#![forbid(unsafe_code)]` with zero additions to `scripts/qa_unsafe_policy.py`. `gpui-au`, `gpui-ios`, and `gpui-macos-platform-view` remain inside existing `qa_unsafe_policy.py` allowlists, accept only C-safe `u8` flags across `extern "C"`, and execute audio-thread parameter paths (`gpui_au_parameter_value`, `gpui_au_parameter_set`) lock-free and allocation-free.
- **Browser WebGPU boundary (`CONST-08`):** `GpuiWebForeignRenderer` initializes `WgpuContext::new_web` asynchronously under `wasm_bindgen_futures::spawn_local` and never calls blocking `device.poll(Wait)` or `pollster` on `wasm32`.
- **Dependency lockstep (`CONST-03`):** `Cargo.toml` keeps `sotf-3rdparties` pinned at `e2bd32ed1594103ad31a77b79ae078ff0cf8f395` with zero new external git dependencies.
- **Honest platform evidence (`CONST-07`):** Local `cargo test -p gpui-au`, `cargo test -p gpui-ios --lib`, `cargo check -p gpui-ios --tests --target aarch64-apple-ios-sim`, `cargo test -p gpui-web-foreign`, `cargo test -p gpui-foreign-parent`, `cargo check -p gpui-macos-platform-view --lib`, `just wasm-check`, and `clang -fsyntax-only` execute locally, whereas `cargo test -p gpui-macos-platform-view` (`gpui_apple` `MetalToolchain` dependency) and live browser/DAW/simulator runtime checks are recorded separately as external toolchain/host gates.

## Success criteria { #success-criteria }

- **SC-001:** Zero `extern "C"` functions or callback typedefs in `crates/gpui-au/` or `crates/gpui-ios/` contain Rust `bool` or `*mut bool` in their signatures, and `clang -fsyntax-only -x c` passes on `crates/gpui-au/include/gpui_au.h`, `crates/gpui-ios/include/gpui_ios.h`, `crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h`, and all Apple `BridgingHeader.h` files.
- **SC-002:** `cargo test -p gpui-au` passes 100 percent of tests, including concurrent audio-thread `gpui_au_parameter_set` stress tests with active observers, >256-instance `ParamTreeTable` lookup tests, and UI-thread `gpui_au_poll_parameter_observers` / `request_frame` observer drain tests.
- **SC-003:** `cargo check -p gpui-macos-platform-view --lib` exits `0` with zero warnings, and unit tests in `crates/gpui-macos-platform-view/src/lib.rs` verify multi-window `WindowId` frame/registry/snapshot-cache isolation and window-close cleanup (executed on any host with `MetalToolchain` and verified statically/via `--lib` locally).
- **SC-004:** `cargo test -p gpui-web-foreign` and `just wasm-check` exit `0`, confirming `GpuiWebForeignRenderer`, `create_editor_with`, and DOM `paste` handling compile without errors for `wasm32-unknown-unknown` with `#![forbid(unsafe_code)]`.
- **SC-005:** `python3 scripts/qa_unsafe_policy.py` and `audit_doc.py` exit `0` across all `specs/014-abi-foreign-parent-hardening/*.md` and updated documentation files.

## Assumptions and known gaps { #assumptions-and-gaps }

### Standing assumptions { #assumptions }

- Rust `1.100` (2024 edition) is used for host targets, and nightly Rust with `rust-src` and `-Z build-std` is used for `wasm32-unknown-unknown` (`just wasm-check`).
- The pinned `sotf-3rdparties` repository (`e2bd32ed1594103ad31a77b79ae078ff0cf8f395`) is external and read-only in the local Cargo cache (`$CARGO_HOME/git/checkouts/sotf-3rdparties-*`), so `gpui-web-foreign` implements `GpuiWebForeignRenderer` in-tree using `gpui_wgpu` and `gpui_web` public exports while recording the upstream `gpui_web` §16 constructor delta in `contracts/abi-and-web-provider.md`.

### Known gaps and audit backlog { #known-gaps }

- **GAP-001 (`External toolchain`, `MetalToolchain` absent locally for `gpui-macos-platform-view` tests):** `crates/gpui-macos-platform-view/Cargo.toml` pulls `gpui_macos` -> `gpui_apple` in `[dev-dependencies]`, whose build script requires `xcodebuild -downloadComponent MetalToolchain`. Running `cargo test -p gpui-macos-platform-view` requires a macOS CI or developer host with `MetalToolchain` installed.
- **GAP-002 (`External fork`, upstream `gpui_web` §16 constructor):** Upstream `gpui_web` in `sotf-3rdparties` does not yet expose `WebPlatform::new_foreign` (sharing `WebTextSystem` canvas emoji fallback and `ImeMirror`), so `GpuiWebForeignRenderer` uses `gpui_wgpu::CosmicTextSystem` and `gpui-web-foreign`'s hidden `<input>` until the documented §16 fork patch lands upstream.
- **GAP-003 (`Runtime`, live DAW/simulator/browser execution):** Automated DAW AUv3 hosting, Xcode Swift compilation of `ShowcaseApp`, and headless Chrome execution of `GpuiWebForeignRenderer` require platform host runners outside this workspace unit-test pass (`CONST-07`).

---

## Annex A: Normative ABI and provider contract summary { #annex-a-contracts }

| Surface | Path | Change | ABI / invariant |
| :--- | :--- | :--- | :--- |
| `gpui_au_{set_active,set_hovered,key_down,parameter_value,parameter_set,parameter_register,load_state}` | `crates/gpui-au/src/ffi.rs`, `include/gpui_au.h` | `bool` / `*mut bool` -> `u8` / `*mut u8` | Non-zero input is true; outputs emit `0` or `1`; zero Rust `bool` across `extern "C"` |
| `gpui_au_poll_parameter_observers` | `crates/gpui-au/src/ffi.rs`, `include/gpui_au.h` | New main-thread C ABI drain export | Drains dirty parameter observers on host UI thread; returns notified count |
| `AuParameterTree::set_value` & `ParamTreeTable` | `crates/gpui-au/src/{params,ffi}.rs` | Wait-free dirty ring + linked atomic slabs | Zero mutexes and zero allocations on audio threads for any instance count |
| `gpui_ios_{register_platform_view_factory,begin_metal_capture,handle_pencil_hover,handle_key_event}` & `gpui_ios_foreign_{set_active,set_hovered}` | `crates/gpui-ios/src/`, `include/gpui_ios.h`, `ShowcaseApp/BridgingHeader.h` | `bool` -> `u8` / `uint8_t` | Synchronized Rust FFI, callback typedef, canonical C header, and Swift bridging header |
| `MacPlatformViewFrame`, `FRAMES`, `REGISTRY`, `LAST_APPLIED_SNAPSHOT` | `crates/gpui-macos-platform-view/src/{lib,host}.rs`, `include/gpui_macos_platform_view.h` | Keyed by `gpui::WindowId` | Multi-window frame/registry/cache isolation plus automatic `on_window_closed` cleanup |
| `GpuiWebForeignRenderer`, `create_editor_with`, DOM `paste` listener | `crates/gpui-web-foreign/src/{host,renderer,input}.rs` | In-tree `ForeignRenderer` + `paste` commit | Async `WgpuContext::new_web` + `WgpuRenderer::new_from_surface`; zero `unsafe` |

## Annex B: Verification commands and gates { #annex-b-verification }

| Gate | Command | Expected outcome |
| :--- | :--- | :--- |
| Apple host ABI and header contracts | `just qa-apple-host-contracts` | `gpui-au` tests pass, C/Swift headers pass `clang -fsyntax-only -x c`, and `gpui-ios` sim check passes |
| iOS portable unit suite | `cargo test -p gpui-ios --lib` | Exit code 0; zero warnings |
| Foreign-parent core and browser shell tests | `cargo test -p gpui-foreign-parent && cargo test -p gpui-web-foreign` | Exit code 0; zero warnings |
| WASM browser closure | `just wasm-check` | Compiles `gpui-web-foreign` and all 11 WASM crates under nightly `-Z build-std` |
| macOS platform-view library and C header | `cargo check -p gpui-macos-platform-view --lib && clang -fsyntax-only -x c crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h` | Exit code 0 (`cargo test -p gpui-macos-platform-view` runs on `MetalToolchain` hosts) |
| Unsafe policy and doc audit | `python3 scripts/qa_unsafe_policy.py` and `audit_doc.py` | Exit code 0 with `0 issue(s)` |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the calling convention and binary representation contract across C, Objective-C, Swift, and Rust boundaries. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-auv3"></a>**AUv3** | Audio Unit version 3, Apple's audio plugin architecture hosted inside macOS and iOS `NSView` or `UIView` controllers. | [Scenario 1: C-ABI-safe Apple `extern "C"` signatures and synchronized Swift/ObjC headers](#scenario-1) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework derived from Zed `v1.25.2` and pinned in `sotf-3rdparties`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-ub"></a>**UB** | Undefined Behavior, such as passing a non-`0`/`1` byte from C into a Rust `bool` argument across `extern "C"`. | [Scenario 1: C-ABI-safe Apple `extern "C"` signatures and synchronized Swift/ObjC headers](#scenario-1) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting WebGPU and WebGL2 browsers via `wasm-bindgen` and `gpui_wgpu`. | [Scenario 4: Browser page-owned canvas `ForeignRenderer` provider and DOM paste](#scenario-4) |
