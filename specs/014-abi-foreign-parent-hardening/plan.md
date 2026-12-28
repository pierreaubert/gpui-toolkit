# Implementation plan: Swift/C ABI and foreign-parent plugin hardening

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `014-abi-foreign-parent-hardening`
* **Specification:** `specs/014-abi-foreign-parent-hardening/spec.md`

## Summary { #summary }

Feature `014` executes Track 4 of the `gpui-toolkit` backlog (`SPECS.md` v1.4.0) across four coordinated workstreams:

1. Replace all Rust `bool` and `*mut bool` parameters and return values across `extern "C"` boundaries in `gpui-au` (`crates/gpui-au/src/ffi.rs`, `crates/gpui-au/include/gpui_au.h`, `crates/gpui-au/README.md`) and `gpui-ios` (`crates/gpui-ios/src/ios/ffi/gpui_mod.rs`, `crates/gpui-ios/src/ios/ffi/foreign_parent.rs`, `crates/gpui-ios/src/platform_view/{types,swift_platform_view}.rs`, `crates/gpui-ios/include/gpui_ios.h`, `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h`) with C-ABI-safe `u8` / `uint8_t`, and validate all Apple headers in `Justfile` (`qa-apple-host-contracts`).
2. Decouple `gpui_au_parameter_set` and `AuParameterTree::set_value` (`crates/gpui-au/src/params.rs`) from observer mutexes and inline callbacks using `Release`/`Acquire` `value_bits` atomics, a per-parameter atomic dirty bit, a bounded wait-free `ParamObserverRing`, an `observer_overflow` rescan flag, main-thread `poll_observers()` draining in `AuWindow::request_frame` (before early returns) and `gpui_au_poll_parameter_observers`, and linked atomic `ParamTreePage` slabs with `impl Drop` on `ParamTreeTable` (`crates/gpui-au/src/ffi.rs`), updating `crates/gpui-au/src/safety_report.rs` and `crates/gpui-au/AGENTS.md`.
3. Partition `FRAMES`, `REGISTRY`, and `LAST_APPLIED_SNAPSHOT` in `crates/gpui-macos-platform-view/src/{lib,host}.rs` by `gpui::WindowId`, add window-scoped APIs and `window_id` JSON fields (`include/gpui_macos_platform_view.h`), attach automatic `cx.on_window_closed` teardown, and keep single-window callers compatible.
4. Implement `GpuiWebForeignRenderer` (retaining `_app_cell`), `WebForeignPlatform`, `WebForeignWindow` (safe `HandleError::Unavailable` window handle, `DisplayHandle::web()`, and `frame_waker()` calling `host::schedule_frame`), `create_editor_with`, and a DOM `paste` listener in `crates/gpui-web-foreign/` against `gpui_wgpu` and `gpui_web` without adding `unsafe` code, while documenting the upstream `sotf-3rdparties` `gpui_web` §16 constructor delta and reconciling `SPECS.md`, `docs/foreign-parent-editor-embedding.md`, `specs/008-*`, and `specs/009-*`.

## Technical context { #technical-context }

- **Language and MSRV:** Rust 2024 edition (`rust-version = "1.100"`), C11 headers (`clang -fsyntax-only -x c`), nightly Rust (`-Z build-std`) for `wasm32-unknown-unknown`
- **Affected workspace crates and files:** `crates/gpui-au/`, `crates/gpui-ios/`, `crates/gpui-showcase/ios/ShowcaseApp/BridgingHeader.h`, `crates/gpui-macos-platform-view/`, `crates/gpui-web-foreign/`, `Justfile`, `docs/foreign-parent-editor-embedding.md`, `specs/008-mobile-and-web-backends/spec.md`, `specs/009-foreign-parent-embedding/spec.md`, `SPECS.md`
- **External and fork dependencies:** Zero new dependencies added (`sotf-3rdparties` remains pinned at `e2bd32ed1594103ad31a77b79ae078ff0cf8f395`, and `gpui_wgpu`, `gpui_web`, `wasm-bindgen-futures`, `raw-window-handle`, `anyhow`, `futures`, and `log` are already declared in root `[workspace.dependencies]`)
- **Target platforms:** macOS (AUv3 and AppKit platform views), iOS/tvOS (UIKit and Swift bridging headers), `wasm32-unknown-unknown` WebGPU/WebGL2 browsers
- **Testing and QA lanes:** `just qa-apple-host-contracts`, `cargo test -p gpui-au`, `cargo test -p gpui-ios --lib`, `cargo test -p gpui-foreign-parent`, `cargo test -p gpui-web-foreign`, `just wasm-check`, `cargo check -p gpui-macos-platform-view --lib`, `clang -fsyntax-only`, `python3 scripts/qa_unsafe_policy.py`
- **Performance and allocation goals:** Zero mutexes and zero heap allocations on real-time audio parameter paths (`gpui_au_parameter_value`, `gpui_au_parameter_set`), `O(1)` per-window `LAST_APPLIED_SNAPSHOT` steady-state 120 Hz skip in `gpui-macos-platform-view`, and demand-driven `requestAnimationFrame` in `gpui-web-foreign`
- **Distribution lane impact:** Preserves `publish = false` (`experimental` / `platform-delivery`) on all modified crates

## Constitution check { #constitution-check }

| Gate | Requirement | Status (`PASS` / `N/A` / `VIOLATION`) | Notes |
| :--- | :--- | :--- | :--- |
| `CONST-01` | Native GPUI elements and stable `ElementId` values | PASS | `MacPlatformView` and `GpuiWebForeignRenderer` compose GPUI element trees natively |
| `CONST-02` | Explicit `window.drop_image` and window-scoped state | PASS | `gpui-macos-platform-view` adds `WindowId` partitioning and `on_window_closed` cleanup |
| `CONST-03` | Single `sotf-3rdparties` rev and vendored-patch manifest sync | PASS | External `sotf-3rdparties` pin stays unchanged at `e2bd32ed1594103ad31a77b79ae078ff0cf8f395` |
| `CONST-04` | Ordered `publish_plan` locked dry-run compliance | N/A | All modified crates remain `publish = false` |
| `CONST-05` | `#![forbid(unsafe_code)]` or `qa_unsafe_policy.py` allowlist | PASS | `gpui-web-foreign` keeps `#![forbid(unsafe_code)]`; `gpui-au`, `gpui-ios`, and `gpui-macos-platform-view` remain inside existing `qa_unsafe_policy.py` boundaries |
| `CONST-06` | Total, panic-safe, non-blocking FFI boundaries | PASS | Replaces all `gpui-au` / `gpui-ios` `extern "C"` `bool` types with `u8` and removes audio-thread locks from `gpui_au_parameter_set` and `ParamTreeTable::get` |
| `CONST-07` | Capabilities separated from executed platform evidence | PASS | Local `MetalToolchain` blocker (`gpui-macos-platform-view` tests) and external `sotf-3rdparties` / live host gates are documented separately from local passing tests |
| `CONST-08` | Zero blocking GPU polls or native clocks on `wasm32` | PASS | `GpuiWebForeignRenderer` uses async `WgpuContext::new_web` without `device.poll(Wait)` or `pollster` |
| `CONST-09` | `gpui-toolkit-cli` `--json` envelope and `manifest --json` drift test | N/A | `gpui-toolkit-cli` is untouched |
| `CONST-10` | Input byte, depth, and allocation bounds on parsers/IO | PASS | Bounded `ParamObserverRing` (`256`), `AuFullState` caps, and bounded `SerializedProvider` (`256` / `1 MiB`) remain enforced |
| `CONST-11` | `AllocationBudget` and Criterion baseline compliance | PASS | Audio-thread parameter updates perform zero heap allocations; `gpui-macos-platform-view` keeps per-window `O(1)` revision skip |
| `CONST-12` | `python-surface.toml` disposition and IR validation | N/A | `gpui-macos-platform-view.platform` and `gpui-web-foreign.platform` dispositions are already recorded from Track 3 |

## Project structure { #project-structure }

### Specification artifacts

```text
specs/014-abi-foreign-parent-hardening/
├── spec.md                              # Track 4 feature specification
├── plan.md                              # Implementation plan
├── research.md                          # Phase 0 findings and baseline probes
├── data-model.md                        # Wait-free ring, WindowId stores, async web provider
├── quickstart.md                        # Verification commands
├── contracts/
│   └── abi-and-web-provider.md          # Updated C ABI declarations, WindowId APIs, §16 delta
├── checklists/
│   └── requirements.md                  # Specification quality checklist
└── tasks.md                             # Ordered Track 4 implementation tasks
```

### Workspace source layout

```text
crates/
├── gpui-au/
│   ├── include/gpui_au.h
│   └── src/{ffi.rs,params.rs,safety_report.rs,window/au_window.rs}
├── gpui-ios/
│   ├── include/gpui_ios.h
│   └── src/{ios/ffi/{gpui_mod.rs,foreign_parent.rs,tests.rs},platform_view/{types.rs,swift_platform_view.rs}}
├── gpui-showcase/ios/ShowcaseApp/BridgingHeader.h
├── gpui-macos-platform-view/
│   ├── include/gpui_macos_platform_view.h
│   └── src/{lib.rs,host.rs}
└── gpui-web-foreign/
    ├── Cargo.toml
    └── src/{lib.rs,host.rs,renderer.rs,input.rs,dispatch.rs}
```

## Complexity and exception tracking { #complexity-tracking }

No constitutional violations exist.

| Gate | Justification | Simpler alternative rejected because | Removal condition |
| :--- | :--- | :--- | :--- |
| `-` | `-` | `-` | `-` |

---

## Annex A: Phase deliverables and verification commands { #annex-a-deliverables }

| Phase | Artifact or check | Command |
| :--- | :--- | :--- |
| Phase 0 | `research.md` | Source inspection and local cargo/`clang`/`wasm-check` baseline probes |
| Phase 1 | `data-model.md`, `contracts/abi-and-web-provider.md`, `quickstart.md`, `plan.md` | `python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/014-abi-foreign-parent-hardening/plan.md` |
| Phase 2 | `tasks.md` and implementation | `just qa-apple-host-contracts`, `cargo test -p gpui-ios --lib`, `cargo test -p gpui-web-foreign`, `cargo test -p gpui-foreign-parent`, `just wasm-check`, `cargo check -p gpui-macos-platform-view --lib`, `python3 scripts/qa_unsafe_policy.py` |

## Annex B: Glossary and acronyms { #annex-b-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the C calling convention and type layout exported by `gpui-au`, `gpui-ios`, and `gpui-macos-platform-view`. | [Summary](#summary) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [Technical context](#technical-context) |
