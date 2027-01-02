# GPUI Toolkit constitution

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-31
* **Version:** 1.2.0
* **Ratified:** 2026-12-27
* **Last amended:** 2026-12-31

<!--
Sync Impact Report
- Version change: 1.1.0 -> 1.2.0
- Modified principles: added CONST-13 UI contract, qa_design_tokens.py, and LayoutOracle conformance gate for visual component, chart, and showcase specifications (specs/011+)
- Added sections: CONST-13 in Annex A
- Removed sections: none
- Templates updated:
  - ✅ .specify/templates/ui-contract-template.md
- Deferred items: none
-->

## Core principles { #core-principles }

Six non-negotiable engineering rules govern every crate, platform backend, language binding, and specification in the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit workspace. Detailed enforcement checks appear in [Annex A](#annex-a-constitutional-gate-checklist).

### Native GPUI element composition and retained state { #principle-1 }

All visual components render through GPUI element trees (`div()`, `IntoElement`, and `Element`) or registered custom GPU draw primitives rather than HTML, DOM, or external webviews. Components preserve stable `ElementId` identities across frames, store transient widget state in window-scoped keyed state rather than unbounded thread-local maps, and release window-cached `RenderImage` textures explicitly upon eviction so retained views remain allocation-free on idle frames.

### Unidirectional crate layering and single fork revision { #principle-2 }

Every capability belongs to a single-responsibility crate under `crates/` within an acyclic dependency hierarchy from GPUI-free foundations up to design tokens, layout, UI components, 2D and 3D visualization, platform backends, and language hosts. All git dependencies from `sotf-3rdparties` share one workspace revision pin in `Cargo.toml` (except documented leaf `[patch.crates-io]` shims that cannot duplicate GPUI types), and registry releases proceed only in dependency-ordered waves verified by locked `cargo publish --dry-run` checks.

### Portable safe Rust and audited FFI boundaries { #principle-3 }

Portable first-party crates declare `#![forbid(unsafe_code)]` and delegate OS or allocator hooks to audited safe dependencies. Unsafe Rust is restricted to the native Foreign Function Interface ([FFI](#glossary-ffi)) directories and files allowlisted in `scripts/qa_unsafe_policy.py`. Every C Application Binary Interface ([ABI](#glossary-abi)), Objective-C, or Java Native Interface ([JNI](#glossary-jni)) entry point validates pointers and primitive representations, catches panics before the boundary, respects single-UI-thread affinity, and returns without blocking a host UI or real-time audio thread.

### Honest platform capability and WebGPU browser boundaries { #principle-4 }

Compile-time target checks never imply runtime, visual, accessibility, or performance support. Platform maturity is recorded separately as declared capabilities and executed evidence in `gpui_release_gates::platform_capability_matrix()` across macOS, Linux, Windows, iOS, tvOS, Android, WebAssembly ([WASM](#glossary-wasm)) browsers, and foreign-parent plugin hosts. Browser targets use asynchronous WebGPU initialization and `map_async` readback, and synchronous `device.poll(Wait)` or `pollster` paths stay gated off `wasm32`.

### Machine-readable contracts, input bounds, and allocation budgets { #principle-5 }

The unified agent-facing CLI (`gpui-toolkit-cli`) emits deterministic JSON envelopes (`{apiVersion, type, data}`) with stable `ERR_*` error codes verified against `manifest --json` and zero prose-scraping requirements, while standalone sibling binaries (`gpui-design-tools`, `gpui-scaffolder`, `gpui-component-lab`, `gpui-showcase`) document and version their own schemas independently. Every parser, expression evaluator, theme loader, and scientific file reader enforces explicit byte, depth, node, and iteration caps on untrusted inputs before allocating workspace buffers. Interactive hot paths express steady-state memory limits through `gpui_profiler::AllocationBudget` and host-matched Criterion baselines.

### Typed retained intermediate representation for language bindings { #principle-6 }

Rust owns GPUI windows, GPU resources, layout, accessibility trees, and native lifetimes, whereas Python and future language bindings own application state and callbacks across a versioned retained Intermediate Representation ([IR](#glossary-ir)) and zero-copy binary frame transport. Every public Rust capability carries an explicit disposition in `python-surface.toml`, and untyped mapping escape hatches do not count toward API parity.

## Architecture and dependency constraints { #architecture-constraints }

The workspace targets Rust edition 2024 with a declared Minimum Supported Rust Version ([MSRV](#glossary-msrv)) of `1.100` pinned in `rust-toolchain.toml` and `Cargo.toml`. Third-party dependencies must satisfy `deny.toml`, which permits crates only from `crates.io` and `https://github.com/pierreaubert/sotf-3rdparties`, denies yanked packages, restricts licenses to permissive and weak-copyleft SPDX identifiers (excluding GPL), and requires explicit advisory triage in `gpui-release-gates` for any ignored RustSec warning.

## Development workflow and quality gates { #workflow-and-gates }

The repository stores specifications in `SPECS.md` (workspace architecture and partition map) and `specs/<NNN>-<slug>/spec.md` (subsystem baselines `001` through `010`, followed by incremental feature specs `011` and above). Behavior changes require narrow crate tests first, followed by `just lint-host`, `just qa-scripts`, `just qa-api`, and the subsystem QA recipes before running the aggregate `just qa` gate. When executable metadata in `gpui-release-gates` disagrees with prose documentation, the release stops until code and documentation match. All architecture plans and specifications must also pass `audit_doc.py` with zero reported issues.

## Governance { #governance }

This constitution supersedes ad-hoc conventions across all 38 workspace members. Any pull request or specification plan must pass the constitutional gate check in [Annex A](#annex-a-constitutional-gate-checklist) or record a bounded exception in the plan's complexity tracking table with reviewer sign-off and a removal condition.

Constitutional amendments require a documented rationale, updates to synchronized templates under `.specify/templates/`, and a semantic version bump:

- **MAJOR:** Removes or weakens an existing principle, safety boundary, or release gate.
- **MINOR:** Adds a new principle, target platform tier, or mandatory specification section.
- **PATCH:** Refines wording, fixes links, or updates file paths without altering normative rules.

---

## Annex A: Constitutional gate checklist { #annex-a-constitutional-gate-checklist }

| Gate ID | Rule (`MUST` / `MUST NOT`) | Enforcement |
| :--- | :--- | :--- |
| `CONST-01` | UI components `MUST` render via GPUI elements or custom GPU primitives and `MUST` keep deterministic `ElementId` values across frames. | `just qa-gpui-obvious` and `gpui-component-lab` visual snapshots |
| `CONST-02` | Elements that upload `RenderImage` frames `MUST` call `window.drop_image` when replacing or evicting textures, and widget state `MUST NOT` grow unbounded `thread_local!` maps. | `crates/gpui-ui-kit/tests/allocation_contracts.rs` and `just qa-mesh-metal-memory` |
| `CONST-03` | All `sotf-3rdparties` GPUI dependencies `MUST` resolve to a single git revision in `Cargo.lock`, and local fork deltas `MUST` be recorded in `gpui_release_gates::vendored_patch_manifest()`. | `cargo test -p gpui-release-gates` and `cargo deny check sources` |
| `CONST-04` | Registry publication `MUST` follow the dependency order in `gpui_release_gates::publish_plan()` using locked `cargo publish --dry-run` checks from a clean worktree. | `just qa-release-contract` |
| `CONST-05` | Portable crates `MUST` forbid `unsafe` code, and first-party `unsafe` blocks `MUST NOT` appear outside the paths allowlisted in `scripts/qa_unsafe_policy.py`. | `python3 scripts/qa_unsafe_policy.py` (`just qa-scripts`) |
| `CONST-06` | Native FFI entry points `MUST` validate null/invalid handles, use C-safe primitive types, prevent panic unwinding across ABI boundaries, and `MUST NOT` block host UI or audio threads. | `just qa-apple-host-contracts` and `cargo test -p gpui-foreign-parent` |
| `CONST-07` | Platform support claims `MUST` separate declared capabilities from executed runtime, visual, accessibility, and performance evidence. | `cargo test -p gpui-release-gates` (`platform_capability_matrix`) |
| `CONST-08` | WASM-reachable code paths `MUST NOT` invoke blocking `device.poll(Wait)`, `pollster`, or native-only OS clocks without `cfg(not(target_arch = "wasm32"))` guards. | `just wasm-check` and `just wasm-test` |
| `CONST-09` | `gpui-toolkit-cli` leaf commands `MUST` support `--json` with `{apiVersion, type, data}` envelopes and stable `ERR_*` codes verified against `manifest --json`, while standalone sibling binaries `MUST` document their own versioned schemas. | `cargo test -p gpui-toolkit-cli` |
| `CONST-10` | Parsers, scene IR decoders, and mesh/theme readers `MUST` enforce explicit size, recursion-depth, and allocation caps before materializing untrusted inputs. | `just qa-fuzz` and `just qa-prop` |
| `CONST-11` | Steady-state UI and visualization hot paths `MUST` meet `gpui_profiler::AllocationBudget` limits and host-matched Criterion baselines. | `just qa-perf` |
| `CONST-12` | Consumer-facing Rust capabilities `MUST` carry an explicit disposition in `python-surface.toml` and `MUST` validate retained IR payloads before host execution. | `just qa-api` and `cargo test -p gpui-python-runtime` |
| `CONST-13` | Visual component, audio-widget, chart, and showcase specifications (`specs/011+`) `MUST` include `contracts/ui-contract.md`, pass `scripts/qa_design_tokens.py` with scoped exemptions and unique loop/chart `ElementId` values, and pass `gpui_ui_kit::layout_oracle` conformance checks. | `python3 scripts/qa_design_tokens.py --repo-root .` and `just qa-gpui-conformance` |

## Annex B: Glossary and acronyms { #annex-b-glossary-and-acronyms }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the binary calling and data-layout contract across compiled modules or languages. | [Portable safe Rust and audited FFI boundaries](#principle-3) |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the boundary where Rust code calls or exports functions to C, Objective-C, Swift, Kotlin, or JavaScript hosts. | [Portable safe Rust and audited FFI boundaries](#principle-3) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework originally created for the Zed editor and maintained for this workspace in `sotf-3rdparties`. | [Core principles](#core-principles) |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained scene and event schema connecting language wrappers such as Python to the native Rust GPUI host. | [Typed retained intermediate representation for language bindings](#principle-6) |
| <a id="glossary-jni"></a>**JNI** | Java Native Interface, the native bridge connecting Android Kotlin or Java activities to `gpui-android` and embedded mobile hosts. | [Portable safe Rust and audited FFI boundaries](#principle-3) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100` for this workspace), enforced via `Cargo.toml` and `rust-toolchain.toml`. | [Architecture and dependency constraints](#architecture-constraints) |
| <a id="glossary-sbom"></a>**SBOM** | Software Bill of Materials, emitted in SPDX 2.3 JSON format by `just release-rc`. | [Development workflow and quality gates](#workflow-and-gates) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting browser execution over WebGPU via `gpui_web` and `gpui_wgpu`. | [Honest platform capability and WebGPU browser boundaries](#principle-4) |
