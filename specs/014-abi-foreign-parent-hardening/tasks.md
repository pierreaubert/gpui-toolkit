---
description: "Task breakdown for specs/014-abi-foreign-parent-hardening (Track 4)"
---

# Tasks: Swift/C ABI and foreign-parent plugin hardening

* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Input:** Design documents from `/specs/014-abi-foreign-parent-hardening/`
* **Prerequisites:** `plan.md`, `spec.md`, `research.md`, `data-model.md`, `contracts/abi-and-web-provider.md`, `quickstart.md`

## Format: `[ID] [P?] [Story] Description`

- **[P]:** Safe to execute in parallel across disjoint files and crates
- **[Story]:** Scenario label from `spec.md` (`US1`..`US4`)

## Phase 1: C-ABI-safe `extern "C"` signatures and Apple headers (`US1`)

- [X] T001 [P] [US1] Replace Rust `bool` and `*mut bool` with `u8` / `*mut u8` (`!= 0` true, `0`/`1` output) on `gpui_au_set_active`, `gpui_au_set_hovered`, `gpui_au_key_down`, `gpui_au_parameter_value`, `gpui_au_parameter_set`, `gpui_au_parameter_register`, and `gpui_au_load_state` in `crates/gpui-au/src/ffi.rs`, update `crates/gpui-au/include/gpui_au.h` to `uint8_t`, and update the Swift example in `crates/gpui-au/README.md`
- [X] T002 [P] [US1] Replace Rust `bool` with `u8` on `gpui_ios_register_platform_view_factory`, `gpui_ios_begin_metal_capture`, `gpui_ios_handle_pencil_hover`, `gpui_ios_handle_key_event` in `crates/gpui-ios/src/ios/ffi/gpui_mod.rs`, `gpui_ios_foreign_set_active` and `gpui_ios_foreign_set_hovered` in `crates/gpui-ios/src/ios/ffi/foreign_parent.rs`, and `SwiftPlatformViewSetBoolCallback` in `crates/gpui-ios/src/platform_view/{types.rs,swift_platform_view.rs}`, updating tests in `crates/gpui-ios/src/ios/ffi/tests.rs` and `crates/gpui-ios/src/ios/ffi/foreign_parent.rs`
- [X] T003 [P] [US1] Create canonical `crates/gpui-ios/include/gpui_ios.h` with `uint8_t` flags, update `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h` to `uint8_t`, and update `Justfile` (`qa-apple-host-contracts`) to run `clang -fsyntax-only -x c` on `crates/gpui-au/include/gpui_au.h`, `crates/gpui-ios/include/gpui_ios.h`, and `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h`

## Phase 2: Lock-free `gpui_au_parameter_set` and multi-instance `ParamTreeTable` (`US2`)

- [X] T004 [US2] Upgrade `AuParameter::value_bits` writes to `Ordering::Release` and reads to `Ordering::Acquire`, and add `observer_dirty: AtomicBool` on `AuParameter`, a bounded wait-free `ParamObserverRing`, `observer_overflow: AtomicBool`, and `AuParameterTree::poll_observers` / `has_pending_observers` in `crates/gpui-au/src/params.rs` so `set_value` performs zero locks, zero heap allocations, and zero inline observer invocations
- [X] T005 [US2] Drain `parameters.poll_observers()` on main-thread ticks in `AuWindow::request_frame` (`crates/gpui-au/src/window/au_window.rs`) whenever `has_pending_observers()` is true before `!needs_render && !params_changed` and `frame_throttle.should_forward()` early returns, export `gpui_au_poll_parameter_observers(context: *mut AuContext) -> usize` in `crates/gpui-au/src/ffi.rs` and `crates/gpui-au/include/gpui_au.h`, and replace `ParamTreeTable`'s `overflow: Mutex<HashMap<...>>` with atomic linked `ParamTreePage` slabs plus `impl Drop for ParamTreeTable` in `crates/gpui-au/src/ffi.rs`
- [X] T006 [US2] Update `crates/gpui-au/src/safety_report.rs` (`parameter-tree-realtime-safety` invariants and status `HostValidationRequired`) and `crates/gpui-au/AGENTS.md`, and add multi-threaded audio-thread `gpui_au_parameter_set` + >256-instance `ParamTreeTable` + UI-thread `gpui_au_poll_parameter_observers` tests in `crates/gpui-au/src/{params,ffi,safety_report}.rs`

## Phase 3: `WindowId` partitioning in `gpui-macos-platform-view` (`US3`)

- [X] T007 [P] [US3] Partition `FRAMES`, `REGISTRY`, and `LAST_APPLIED_SNAPSHOT` by `gpui::WindowId` (`FrameScopeKey`) in `crates/gpui-macos-platform-view/src/lib.rs`, add `window_id: Option<u64>` to `MacPlatformViewFrame` and `SnapshotJsonEntry` (plus `include/gpui_macos_platform_view.h`), wire `cx.on_window_closed` automatic cleanup inside `MacPlatformView::render`, and expose `register_view_for_window`, `unregister_view_for_window`, `registered_view_for_window`, `snapshot_frames_for_window`, `frame_for_window`, `forget_frame_for_window`, and `clear_window`
- [X] T008 [US3] Update `crates/gpui-macos-platform-view/src/host.rs` so `apply_snapshot(window)` snapshots and applies only frames for `window.window_handle().window_id()`, add `register_window_view` and `unregister_window_view`, preserve single-window fallback when `view` belongs to the target `NSWindow`, and add multi-window isolation and window-close cleanup unit tests in `crates/gpui-macos-platform-view/src/lib.rs`

## Phase 4: Browser foreign-canvas `ForeignRenderer` provider and DOM paste (`US4`)

- [X] T009 [P] [US4] Enable `gpui_wgpu`, `gpui_web`, `wasm-bindgen-futures`, `raw-window-handle`, `anyhow`, `futures`, and `log` under `[target.'cfg(target_family = "wasm")'.dependencies]` in `crates/gpui-web-foreign/Cargo.toml` and implement `GpuiWebForeignRenderer` (retaining `_app_cell: Rc<gpui::AppCell>`), `WebForeignPlatform`, `WebForeignWindow` (returning `Err(HandleError::Unavailable)` from `window_handle()` and `Ok(DisplayHandle::web())` from `display_handle()`, with `frame_waker()` invalidating `scheduler` and calling `host::schedule_frame(editor_id)`), `create_editor_with`, and `create_editor_with_backend` in `crates/gpui-web-foreign/src/renderer.rs` (exported from `src/host.rs`) with async `WgpuContext::new_web` + `WgpuRenderer::new_from_surface`, debounced resize handling, destroy-while-booting cancellation, and zero `unsafe` code
- [X] T010 [P] [US4] Add `ClipboardEvent` and `DataTransfer` to `web-sys` features in `crates/gpui-web-foreign/Cargo.toml`, keep `keydown` from calling `event.prevent_default()` on `Ctrl+V` / `Cmd+V` while adding a DOM `paste` event listener on the hidden `<input>` in `crates/gpui-web-foreign/src/host.rs` (`009` `GAP-006`), add pure paste-text extraction helpers and host unit tests in `crates/gpui-web-foreign/src/{input,dispatch}.rs`, and update `crates/gpui-web-foreign/src/lib.rs` and `Cargo.toml` descriptions

## Phase 5: Specification reconciliation, verification, and doc audit

- [X] T011 Update `SPECS.md`, `docs/foreign-parent-editor-embedding.md` (§16), `specs/008-mobile-and-web-backends/spec.md`, and `specs/009-foreign-parent-embedding/spec.md` (plus `contracts/` if needed) to reflect Track 4 closures alongside remaining external `MetalToolchain` / `sotf-3rdparties` / DAW host blockers
- [X] T012 Run `just qa-apple-host-contracts`, `cargo test -p gpui-ios --lib`, `cargo test -p gpui-foreign-parent`, `cargo test -p gpui-web-foreign`, `just wasm-check`, `cargo check -p gpui-macos-platform-view --lib`, `clang -fsyntax-only -x c crates/gpui-macos-platform-view/include/gpui_macos_platform_view.h`, `python3 scripts/qa_unsafe_policy.py`, and `audit_doc.py` on all Track 4 and updated docs, recording exact toolchain blockers

---

## Annex A: Glossary and acronyms { #annex-a-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the C calling convention and type layout exported across FFI boundaries. | [Phase 1: C-ABI-safe `extern "C"` signatures and Apple headers](#phase-1-c-abi-safe-extern-c-signatures-and-apple-headers-us1) |
| <a id="glossary-dom"></a>**DOM** | Document Object Model, the browser element and event tree managed by `gpui-web-foreign`. | [Phase 4: Browser foreign-canvas `ForeignRenderer` provider and DOM paste](#phase-4-browser-foreign-canvas-foreignrenderer-provider-and-dom-paste-us4) |
