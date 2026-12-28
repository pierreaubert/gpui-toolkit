# GPUI Toolkit architecture and specification map

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 1.6.0
* **Workspace version:** 0.12.0 (Rust edition 2024, MSRV 1.100)
* **Constitution:** [.specify/memory/constitution.md](.specify/memory/constitution.md)

## System scope and architectural layering { #scope-and-layering }

The GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit workspace comprises 38 Cargo packages and roughly 609,000 lines of first-party Rust and Python source code targeting macOS, Linux, Windows, iOS, tvOS, Android, WebAssembly ([WASM](#glossary-wasm)) browsers, and native audio plugin hosts. Describing the entire toolkit inside a single specification file would obscure crate boundaries and overload planning context windows, so the workspace partitions its baseline specifications into 10 subsystem domains under `specs/001-*` through `specs/010-*`.

Every package belongs to exactly one subsystem partition in an acyclic six-tier architecture, mapped crate by crate in [Annex A](#annex-a-crate-to-partition-mapping). Pure Rust crates with zero GPUI dependencies form the bottom tier, followed by design tokens and layout solvers, reusable widgets and charting primitives, 3D scientific mesh pipelines, native platform and plugin host bindings, and top-level developer CLIs, showcases, and retained Intermediate Representation ([IR](#glossary-ir)) language runtimes.

```mermaid
flowchart TD
    Fork["sotf-3rdparties fork (Zed v1.25.2 GPUI + wgpu + vello)"]
    P01["001 Foundation and governance"]
    P02["002 Design and theming"]
    P03["003 Layout, text, and input"]
    P04["004 UI kit and audio controls"]
    P05["005 2D charts and D3 primitives"]
    P06["006 Scientific 3D mesh and scene3d"]
    P08["008 Mobile, web, and platform views"]
    P09["009 Foreign-parent plugin embedding"]
    P07["007 Retained IR and Python runtime"]
    P10["010 CLI, scaffolder, lab, and showcases"]

    Fork --> P02
    Fork --> P03
    Fork --> P08
    Fork --> P09
    P01 --> P03
    P01 --> P05
    P01 --> P06
    P02 --> P03
    P02 --> P04
    P02 --> P05
    P03 --> P04
    P05 --> P04
    P04 --> P05
    P06 --> P07
    P04 --> P07
    P05 --> P07
    P08 --> P07
    P04 --> P10
    P05 --> P10
    P08 --> P10
```

> **Architectural invariant:** `gpui-ui-kit` depends on `gpui-d3rs` for low-level vector and color utilities, while `gpui-px` and `gpui-audio-kit` layer above `gpui-ui-kit` and `gpui-d3rs`. No lower-tier library crate may depend on `gpui-showcase`, `gpui-component-lab`, or `gpui-python-runtime`.

## Partitioning architecture and dependency order { #partitioning-architecture }

Ten numbered partitions cover 100 percent of the workspace packages under `crates/`. Baseline specifications `001` through `010` document the reverse-engineered contracts, invariants, and open audit gaps of existing subsystems, whereas new cross-cutting or incremental capabilities allocate sequential feature directories starting at `specs/011-<short-name>/`.

| Partition | Specification path | Public contracts | Architectural scope | Cargo members | First-party LOC (approx.) | Status |
| :--- | :--- | :--- | :--- | :---: | :---: | :--- |
| `001` | [specs/001-foundation-governance/spec.md](specs/001-foundation-governance/spec.md) | [rust-public-api.md](specs/001-foundation-governance/contracts/rust-public-api.md) | Aggregate facade, release/stability/QA matrices, vendored patch ledger, unsafe policy, allocation profiler | 3 | 5.7k | Complete (baseline) |
| `002` | [specs/002-design-and-theming/spec.md](specs/002-design-and-theming/spec.md) | [public-api.md](specs/002-design-and-theming/contracts/public-api.md) | Platform-adaptive design tokens (8 presets), token CLI tools, WCAG theme engine, Figma rules | 3 | 12.4k | Complete (baseline) |
| `003` | [specs/003-layout-text-input/spec.md](specs/003-layout-text-input/spec.md) | [public-api.md](specs/003-layout-text-input/contracts/public-api.md) | Layout-expression AST/validator, constraint layout solver, multiline text measurement/breaking, keybinding presets | 4 | 33.3k | Complete (baseline) |
| `004` | [specs/004-ui-kit-and-audio/spec.md](specs/004-ui-kit-and-audio/spec.md) | [public-api.md](specs/004-ui-kit-and-audio/contracts/public-api.md) | Core UI widget library, `TextEditor`/`Markdown`/`WorkflowCanvas`, `layout!` macros, audio controls and auralization | 3 | 148.0k | Complete (baseline) |
| `005` | [specs/005-charts-2d-and-d3/spec.md](specs/005-charts-2d-and-d3/spec.md) | [public-api.md](specs/005-charts-2d-and-d3/contracts/public-api.md) | D3-inspired scales, shapes, geo, force, Voronoi, zero-copy Vello 2D, `gpu2d`/`gpu3d`, mesh BVH/compute kernels, Plotly Express `gpui-px` | 2 | 208.7k | Complete (baseline) |
| `006` | [specs/006-scientific-3d-mesh/spec.md](specs/006-scientific-3d-mesh/spec.md) | [public-api.md](specs/006-scientific-3d-mesh/contracts/public-api.md) | Visualization Toolkit ([VTK](#glossary-vtk)) mesh model, slice/clip/isosurface/flow filters, VTK/VTU/XDMF I/O, 3D scene and volume raycaster | 3 | 51.5k | Complete (baseline) |
| `007` | [specs/007-python-runtime/spec.md](specs/007-python-runtime/spec.md) | [ir-and-python-api.md](specs/007-python-runtime/contracts/ir-and-python-api.md) | Language-neutral retained UI/scene IR, Python `gpui_toolkit` package, `python-surface.toml` parity manifest, embedded CPython iOS/Android hosts | 3 | 117.9k | Complete (baseline) |
| `008` | [specs/008-mobile-and-web-backends/spec.md](specs/008-mobile-and-web-backends/spec.md) | [platform-and-ffi.md](specs/008-mobile-and-web-backends/contracts/platform-and-ffi.md) | Standalone app backends for iOS/tvOS, Android, AppKit `NSView` platform views, WebGPU WASM target, and `gpui-miniapp` shell | 5 | 32.9k | Complete (baseline) |
| `009` | [specs/009-foreign-parent-embedding/spec.md](specs/009-foreign-parent-embedding/spec.md) | [c-abi-and-core.md](specs/009-foreign-parent-embedding/contracts/c-abi-and-core.md) | Guest-in-host editor lifecycle, throttle/debounce core, macOS Audio Unit v3 ([AUv3](#glossary-auv3)), Linux X11/Wayland, Windows `WS_CHILD`, browser canvas | 5 | 15.1k | Complete (baseline) |
| `010` | [specs/010-cli-scaffolder-showcases/spec.md](specs/010-cli-scaffolder-showcases/spec.md) | [cli-and-lab-contracts.md](specs/010-cli-scaffolder-showcases/contracts/cli-and-lab-contracts.md) | Unified `gpui-toolkit` JSON CLI, `gpui-scaffolder` project templates, `gpui-component-lab` visual matrix, multi-platform showcases | 7 | 46.8k | Complete (baseline) |

All 10 baseline partitions are complete and reconciled against `3a6f15ee`, Track A/B/C/D hardening, Tracks 1 through 4 ([specs/011-release-version-docs-sync/spec.md](specs/011-release-version-docs-sync/spec.md), [specs/012-retained-state-aria-parity/spec.md](specs/012-retained-state-aria-parity/spec.md), [specs/013-python-host-ir-parity/spec.md](specs/013-python-host-ir-parity/spec.md), and [specs/014-abi-foreign-parent-hardening/spec.md](specs/014-abi-foreign-parent-hardening/spec.md)), and Track 5 (`M1` through `M8` backlog closure across `001` through `010`). Future cross-cutting changes should update the affected baseline partition specifications in topological order (`001` -> `002` and `003` -> `004`, `005`, and `006` -> `008` and `009` -> `007` and `010`) or allocate new incremental feature specifications starting at `specs/015-<short-name>/`.

## Cross-cutting trust, runtime, and distribution boundaries { #cross-cutting-boundaries }

Four workspace-wide boundaries cut across every subsystem partition and are enforced centrally by `gpui-release-gates` and `Justfile` recipes.

### Fork provenance and registry waves { #fork-and-registry-boundary }

All GPUI framework crates (`gpui`, `gpui_apple`, `gpui_macos`, `gpui_linux`, `gpui_windows`, `gpui_wgpu`, `gpui_web`, `wgpu`, `vello`, `font-kit`, and `objc`) resolve from `https://github.com/pierreaubert/sotf-3rdparties` at one synchronized revision (`e2bd32ed1594103ad31a77b79ae078ff0cf8f395`), with one documented ancestor `[patch.crates-io]` exception for the leaf `block` crate (`5a4634af0916b5f53effa5ef6340efd90af32285`). Because `crates.io` rejects git dependencies, only GPUI-free leaf packages (`gpui-layout-expr` and `gpui-profiler`) enter `crates.io` wave 1, while dependent macro, token, text, and solver crates sequence into deferred waves and GPUI-bound crates ship as reproducible source-beta bundles containing an SPDX Software Bill of Materials ([SBOM](#glossary-sbom)).

### Memory safety and native FFI isolation { #safety-and-ffi-boundary }

Portable Rust crates forbid `unsafe` code at compile time and are scanned by `scripts/qa_unsafe_policy.py`. First-party `unsafe` blocks are permitted only inside 8 native backend directories and 9 audited Foreign Function Interface ([FFI](#glossary-ffi)) or zero-copy files covering C Application Binary Interface ([ABI](#glossary-abi)) plugin exports, Objective-C/Metal bridges, Java Native Interface ([JNI](#glossary-jni)) callbacks, and read-only `mmap` dataset frames.

### Standalone windows versus foreign-parent plugin views { #window-ownership-boundary }

Partition `008` covers standalone applications where GPUI or `gpui-miniapp` owns the top-level window and event loop (including Flutter-style native child `NSView`, `UIView`, or Android `View` embedding inside a GPUI tree). Partition `009` covers the opposite direction, where a Digital Audio Workstation ([DAW](#glossary-daw)) or web page owns the parent window and run loop across AUv3, Virtual Studio Technology 3 ([VST3](#glossary-vst3)), Clever Audio Plug-in ([CLAP](#glossary-clap)), or HTML `<canvas>` hosts and drives GPUI as a non-blocking guest renderer.

### Retained scene IR and language-binding parity { #ir-parity-boundary }

Partition `007` separates declarative scene state from GPUI's single-threaded Rust ownership model through a versioned retained IR (`ui_ir.rs`, `scene2d.rs`, `scene3d.rs`, and `host_view.rs`). Commit `4eb7665a` decoupled host-view rendering from the Python showcase so additional language bindings can target the same IR, while `python-surface.toml` tracks every public Rust item across the toolkit toward 100 percent explicit disposition coverage.

## Spec-driven workflow with spec-kit { #spec-kit-workflow }

The repository uses GitHub Spec Kit (`specify` v0.8.11) configured for Antigravity via `.specify/` and `.agents/skills/speckit-*`, with SDK-tailored template overrides in `.specify/templates/overrides/`.

1. **Target selection:** Set `.specify/feature.json` (`{"feature_directory": "specs/<NNN>-<slug>"}`) or `SPECIFY_FEATURE_DIRECTORY` when refining an existing partition on `main`. For new feature development (`011+`), run `$speckit-specify` to allocate the next `specs/<NNN>-<slug>/spec.md` directory.
2. **Clarification and planning:** Run `$speckit-clarify` when up to three high-impact design choices remain open, then run `$speckit-plan` to validate all 12 constitutional gates (`CONST-01` through `CONST-12`) and generate `plan.md`, `research.md`, `data-model.md`, and `contracts/`.
3. **Task breakdown and execution:** Run `$speckit-tasks` and `$speckit-analyze` to verify cross-artifact consistency, implement changes under `$speckit-implement`, and execute both the document check (`audit_doc.py`) and the verification commands in [Annex B](#annex-b-workspace-verification-lanes).

## Cross-workspace priority backlog { #priority-backlog }

Following the 10-partition adversarial challenge at `3a6f15ee`, the Track A/B/C hardening sweep (which added `#![forbid(unsafe_code)]` across portable crates, closed `CONST-04`/`06`/`08`/`10` packaging, FFI unwind, WASM poll, and input-bound defects, and fixed high-severity solver, theme, ARIA, AU, Android/iOS, and Python IR bugs), and the Track D architectural decisions (scoping `CONST-09` JSON envelopes strictly to `gpui-toolkit-cli`, keeping `gpui-toolkit-cli` on the headless-no-app-shell boundary without data-crate splits, and keeping `gpui-scene3d::VolumeRenderer` native `std::thread::scope` parallelism enabled by default), all four planned priority tracks (`011` through `014`) are implemented in-tree:

- **Completed (`011` Track 1, governance and version synchronization across `001`, `002`, `005`, `006`, `010`):** Migrated all 38 workspace members to `version.workspace = true` (`0.12.0`), refreshed `gpui-release-gates` evidence to `0.12.0` / `2026-12-28`, reconciled all 30 library crates into `gpui-toolkit` feature re-exports, unified `EditorTheme::to_style_dictionary_json()` with `gpui-design-tools`, and synchronized `TUTORIAL.md`, `README.md`, `docs/developer/rust.md`, `AGENTS.md`, `reviews/safety.md`, `SPECS.md`, and crate docs.
- **Completed (`012` Track 2, retained widget state migration and accessibility lifecycle across `004`, `005`, `006`):** Migrated remaining capped `thread_local!` widget maps in `gpui-ui-kit` and `gpui-audio-kit` (and `UNKEYED_WINDOWS` in `gpui-scene3d`) to window-scoped keyed state, wired `AccessibilityTree` production lifecycle hooks, added `to_svg()` and `accessibility_summary()` to `gpui-px::acoustics`, and added 256-entry custom LUT support for `ColorScale::Custom(_)` on GPU shaders.
- **Completed (`013` Track 3, standalone Python host, incremental IR patching, and parity manifest across `007`, `006`, `008`, `009`):** Decoupled desktop `gpui-python-host` from `PythonIrShowcase` chrome, replaced per-event `asyncio.run()` and `os.execv` argument dropping in `App.serve()` and `App.run()`, replaced full-IR cloning and re-parsing on single patches in `apply_patch_message`, and classified the 8 missing crates plus `gpui-px` rustdoc symbols in `python-surface.toml`.
- **Completed (`014` Track 4, coordinated Swift/C ABI and browser foreign-canvas rendering across `008`, `009`):** Replaced `extern "C"` Rust `bool` signatures with `u8` / `uint8_t` across `gpui-au` and `gpui-ios` together with `gpui_au.h`, new canonical `crates/gpui-ios/include/gpui_ios.h`, and `ShowcaseApp/BridgingHeader.h`, decoupled `gpui_au_parameter_set` observer locking from audio threads via wait-free dirty queuing and linked `ParamTreePage` slabs plus UI-thread `gpui_au_poll_parameter_observers`, added `WindowId` partitioning and `on_window_closed` cleanup to `gpui-macos-platform-view`, and implemented the in-tree `GpuiWebForeignRenderer` (`gpui_wgpu` + `gpui_web`) and DOM `paste` listener in `gpui-web-foreign`. External `MetalToolchain` testing for `gpui-macos-platform-view`, upstream `sotf-3rdparties` `gpui_web` §16 constructor parity, and live DAW, simulator, and browser runtime qualification remain external host gates.
- **Completed (Track 5, `M1` through `M8` backlog closure across `001` through `010`):** Closed every actionable in-tree `GAP-*` entry across all 10 partitions. `M1` added TLS exit-sentinel cleanup and RAII `ThreadAllocGuard` to `ThreadAllocProbe` (`gpui-profiler`), iterative `Drop for LayoutNode` (`gpui-layout-expr`), O(F log F) `distribute_fractional_sorted` (`gpui-builder`), and wired `bidi::compute_segment_levels` into `PreparedTextWithSegments::layout_visual_lines` (`gpui-pretext`). `M2` added `MAX_DTCG_DEPTH` and `MAX_DTCG_TOKENS` (`gpui-design-tools`), split `gpui-themes` `ui`/`app` features with pure-Rust `theme::color::Color` plus `AllocationBudget::zero` tests (`gpui-design`, `gpui-themes`), completed `DesignSystem::conformance_report`, added atomic `ThemeEditor` saves, and aligned Figma docs. `M3` added `KeyConflict::context`, `WhenExpr` shadowing checks, and macOS `⌘` preset labels (`gpui-keybinding`), updated `gpui-ui-kit` review dates, `AGENTS.md`, `Table::with_shared_rows` allocation budget, and `EditState` non-ASCII/delta-undo performance, and documented `AuralizationDeck` (`gpui-audio-kit`). `M4` expanded `D3_OPTION_PARITY_ENTRIES`, `PUBLIC_CHART_STORY_IDS` (`41`), and `CHART_VISUAL_STORIES` (`40` stories / `360` captures), extracted public tests for `not(test)`-gated `gpui-d3rs` modules, added 2D `MARCHING_TETS_WGSL` dispatch and `field.valid` masking (`gpui-scene3d`), and added non-panicking `boundary_triangles_with_limits` (`gpui-mesh`). `M5` served all 9 bundled fonts in `BrowserFonts`, persisted live resized bounds in `MiniApp`, added `IosKeyboardMapper`/`active_window`/`gpui_ios_handle_open_urls`/`gpui_ios_request_quit` and synced Zed `v1.25.2` docs (`gpui-ios`), skipped pasteboard clearing on empty/non-text items (`gpui-au`), and added syntax-checked C ABI headers for `gpui-linux-foreign` and `gpui-win-foreign`. `M6` populated `MIGRATIONS` (`gpui-toolkit-cli`), fixed `release_artifacts.rs`, aligned `gpui-scaffolder` `[patch.crates-io] block` and Android SDK `36`, updated `gpui-component-lab` default paths and registered all `232` stories (`101` exported UI-kit tuples checked by `doctor`), and initialized mobile showcase globals/dirty-gated `CADisplayLink`. `M7` added `State.bind` auto-patching and zero-copy `memoryview`/Arrow paths in Python, upgraded `render_resizable`/`render_spinner`/`render_button`/`StackNode`/chart sampling (`gpui-python-runtime`), added `close_guard`, `credentials` `"exists"`, mobile doc sync, and `gpui-audio-kit.auralization` in `python-surface.toml`. `M8` added `just qa-foreign-headers` in `Justfile`, verified non-Metal workspace targets and the `MetalToolchain` block on `Cargo.toml` lint promotion, and synchronized `001` through `010` and `SPECS.md`. Remaining external gates (`crates.io` wave-1/2/3 uploads, `MetalToolchain`-dependent `just lint-host` and Apple tests, upstream `sotf-3rdparties` deltas, 4,684 `open` `gpui-d3rs` rustdoc symbols, and live DAW/mobile/desktop/browser/visual captures) are documented in each partition's `Known gaps and audit backlog`.

---

## Annex A: Crate-to-partition mapping { #annex-a-crate-to-partition-mapping }

All 38 `[workspace.members]` entries from the root `Cargo.toml` map one-to-one to the 10 partitions below.

| Package name | Workspace path | Partition | Stability | Distribution lane | `publish` | Internal `gpui-*` dependencies |
| :--- | :--- | :---: | :--- | :--- | :---: | :--- |
| `gpui-toolkit` | `crates/gpui-toolkit` | `001` | `internal-only` | `internal-or-app` | `false` | 30 workspace library crates across `ui`, `audio`, `charts-core`, `charts`, `themes`, `tooling`, `platform`, `release-gates` |
| `gpui-release-gates` | `crates/gpui-release-gates` | `001` | `internal-only` | `internal-or-app` | `false` | none (dependency-free) |
| `gpui-profiler` | `crates/gpui-profiler` | `001` | `release-candidate` | `public-core` (wave 1) | `true` | none (GPUI-free) |
| `gpui-design` | `crates/gpui-design` | `002` | `release-candidate` | `deferred-registry` | `false` | `gpui` (optional) |
| `gpui-design-tools` | `crates/gpui-design-tools` | `002` | `support-tooling` | `support-tooling` | `false` | `gpui-design` |
| `gpui-themes` | `crates/gpui-themes` | `002` | `beta` | `source-beta` | `false` | `gpui`, `gpui-design`, `gpui-miniapp`, `gpui-ui-kit` |
| `gpui-layout-expr` | `crates/gpui-layout-expr` | `003` | `release-candidate` | `public-core` (wave 1) | `true` | none (GPUI-free) |
| `gpui-builder` | `crates/gpui-builder` | `003` | `release-candidate` | `deferred-registry` | `false` | `gpui`, `gpui-design`, `gpui-pretext`, `gpui-ios`, `gpui_macos`, `gpui_linux`, `gpui_windows` |
| `gpui-pretext` | `crates/gpui-pretext` | `003` | `release-candidate` | `deferred-registry` | `false` | none (`gpui-profiler` in dev-deps) |
| `gpui-keybinding` | `crates/gpui-keybinding` | `003` | `beta` | `source-beta` | `false` | `gpui` (`gpui-profiler` in dev-deps) |
| `gpui-ui-kit-macros` | `crates/gpui-ui-kit-macros` | `004` | `release-candidate` | `deferred-registry` (wave 2) | `false` | `gpui-layout-expr` |
| `gpui-ui-kit` | `crates/gpui-ui-kit` | `004` | `beta` | `source-beta` | `false` | `gpui`, `gpui-builder`, `gpui-d3rs`, `gpui-design`, `gpui-pretext`, `gpui-ui-kit-macros` |
| `gpui-audio-kit` | `crates/gpui-audio-kit` | `004` | `beta` | `source-beta` | `false` | `gpui`, `gpui-d3rs`, `gpui-design`, `gpui-ui-kit` |
| `gpui-d3rs` | `crates/gpui-d3rs` | `005` | `beta` | `source-beta` | `false` | `gpui`, `gpui-design`, `gpui-profiler`, `gpui_macos`, `gpui_wgpu` |
| `gpui-px` | `crates/gpui-px` | `005` | `beta` | `source-beta` | `false` | `gpui`, `gpui-builder`, `gpui-d3rs`, `gpui-design`, `gpui-miniapp`, `gpui-ui-kit`, `gpui_macos`, `gpui_wgpu` |
| `gpui-mesh` | `crates/gpui-mesh` | `006` | `beta` | `source-beta` | `false` | none (`gpui-profiler` in dev-deps) |
| `gpui-dataset-transformation` | `crates/gpui-dataset-transformation` | `006` | `beta` | `source-beta` | `false` | `gpui-mesh` (`wgpu` optional under `gpu`) |
| `gpui-scene3d` | `crates/gpui-scene3d` | `006` | `beta` | `source-beta` | `false` | `gpui-mesh`, optional `gpui` and `gpui_wgpu` |
| `gpui-python-runtime` | `crates/gpui-python-runtime` | `007` | `support-tooling` | `support-tooling` / PyPI | `false` | `gpui`, `gpui-audio-kit`, `gpui-builder`, `gpui-d3rs`, `gpui-dataset-transformation`, `gpui-design`, `gpui-design-tools`, `gpui-mesh`, `gpui-miniapp`, `gpui-pretext`, `gpui-profiler`, `gpui-px`, `gpui-scaffolder`, `gpui-themes`, `gpui-ui-kit`, `gpui_macos`, `gpui_wgpu` |
| `gpui-python-mobile-ios` | `crates/gpui-python-runtime/mobile/ios` | `007` | `experimental` | `internal-or-app` | `false` | `gpui-python-runtime`, `gpui-ios`, and full UI/chart/mesh closure |
| `gpui-python-mobile-android` | `crates/gpui-python-runtime/mobile/android` | `007` | `experimental` | `internal-or-app` | `false` | `gpui-python-runtime`, `gpui-android`, and full UI/chart/mesh closure |
| `gpui-ios` | `crates/gpui-ios` | `008` | `experimental` | `platform-delivery` | `false` | `gpui`, `gpui-foreign-parent`, `gpui_wgpu` |
| `gpui-android` | `crates/gpui-android` | `008` | `experimental` | `platform-delivery` | `false` | `gpui`, `gpui-foreign-parent`, `gpui_wgpu` |
| `gpui-macos-platform-view` | `crates/gpui-macos-platform-view` | `008` | `experimental` | `platform-delivery` | `false` | `gpui` (`gpui_macos` in dev-deps) |
| `gpui-miniapp` | `crates/gpui-miniapp` | `008` | `support-tooling` | `internal-or-app` | `false` | `gpui`, `gpui-builder`, `gpui-design`, `gpui-ui-kit`, `gpui-ios`, `gpui-android`, `gpui_macos`, `gpui_linux`, `gpui_windows`, `gpui_web` |
| `gpui-hello-web` | `crates/gpui-hello-web` | `008` | `internal-only` | `internal-or-app` | `false` | `gpui`, `gpui-design`, `gpui-miniapp`, `gpui-ui-kit` |
| `gpui-foreign-parent` | `crates/gpui-foreign-parent` | `009` | `beta` | `source-beta` | `false` | none (GPUI-free core) |
| `gpui-au` | `crates/gpui-au` | `009` | `experimental` | `platform-delivery` | `false` | `gpui`, `gpui-foreign-parent`, `gpui_wgpu` |
| `gpui-linux-foreign` | `crates/gpui-linux-foreign` | `009` | `experimental` | `platform-delivery` | `false` | `gpui`, `gpui-foreign-parent`, `gpui_linux` |
| `gpui-win-foreign` | `crates/gpui-win-foreign` | `009` | `experimental` | `platform-delivery` | `false` | `gpui`, `gpui-foreign-parent`, `gpui_windows` |
| `gpui-web-foreign` | `crates/gpui-web-foreign` | `009` | `experimental` | `platform-delivery` | `false` | `gpui`, `gpui-foreign-parent` |
| `gpui-toolkit-cli` | `crates/gpui-toolkit-cli` | `010` | `support-tooling` | `support-tooling` | `false` | `gpui-component-lab`, `gpui-layout-expr`, `gpui-themes` |
| `gpui-scaffolder` | `crates/gpui-scaffolder` | `010` | `support-tooling` | `internal-or-app` | `false` | none (template generator) |
| `gpui-component-lab` | `crates/gpui-component-lab` | `010` | `support-tooling` | `support-tooling` | `false` | `gpui`, `gpui-audio-kit`, `gpui-d3rs`, `gpui-design`, `gpui-design-tools`, `gpui-miniapp`, `gpui-profiler`, `gpui-px`, `gpui-showcase`, `gpui-ui-kit`, `gpui_macos` |
| `gpui-showcase` | `crates/gpui-showcase` | `010` | `internal-only` | `internal-or-app` | `false` | `gpui`, `gpui-audio-kit`, `gpui-builder`, `gpui-d3rs`, `gpui-design`, `gpui-miniapp`, `gpui-profiler`, `gpui-ui-kit`, `gpui-ios`, `gpui-android`, `gpui_macos`, `gpui_wgpu` |
| `gpui-showcase-ios` | `crates/gpui-showcase/ios` | `010` | `internal-only` | `internal-or-app` | `false` | `gpui`, `gpui-ios`, `gpui-showcase`, `gpui-ui-kit` |
| `gpui-showcase-tvos` | `crates/gpui-showcase/tvos` | `010` | `internal-only` | `internal-or-app` | `false` | `gpui`, `gpui-ios`, `gpui-showcase`, `gpui-ui-kit` |
| `gpui-showcase-android` | `crates/gpui-showcase/android` | `010` | `internal-only` | `internal-or-app` | `false` | `gpui`, `gpui-android`, `gpui-showcase`, `gpui-ui-kit` |

## Annex B: Workspace verification lanes { #annex-b-workspace-verification-lanes }

| Verification lane | Command | Primary partitions exercised |
| :--- | :--- | :--- |
| Fast workspace compile check | `just check` (`cargo check --workspace --all-targets`) | `001` through `010` |
| Host Clippy and formatting gate | `just lint-host` | `001` through `010` |
| Unsafe-Rust allowlist and QA scripts | `just qa-scripts` (`python3 scripts/qa_unsafe_policy.py`) | `001`, `008`, `009` |
| Release contract and API parity | `just qa-release-contract` and `just qa-api` | `001`, `007`, `010` |
| Dependency and license hygiene | `just qa-deps` (`cargo deny` and `cargo audit`) | `001` |
| Toolkit CLI health and manifest drift | `cargo run -p gpui-toolkit-cli -- doctor --json` and `cargo test -p gpui-toolkit-cli` | `002`, `003`, `004`, `010` |
| Property and fuzz suites | `just qa-prop` and `just qa-fuzz` | `003`, `005`, `006`, `007` |
| Visual and mesh renderer regressions | `just qa-visual` and `just qa-apple` | `004`, `005`, `006`, `010` |
| Host-matched performance and allocation budgets | `just qa-perf` | `001`, `003`, `004`, `005`, `006`, `007` |
| WebAssembly WebGPU closure and smoke tests | `just wasm-check` and `just wasm-test` | `005`, `006`, `008`, `010` |
| Mobile, foreign-parent, and AUv3 host contracts | `just qa-apple-host-contracts`, `just qa-foreign-headers`, `just qa-ios-simulator`, `just qa-tvos-simulator`, `just qa-android-emulator` | `007`, `008`, `009`, `010` |
| Reproducible release-candidate bundle | `just release-rc <version>` | `001` |
| Specification writing-kit audit | `python3 ~/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py <doc.md>` | `SPECS.md`, `constitution.md`, `specs/*/spec.md` |

## Annex C: Existing design and audit corpus { #annex-c-existing-corpus }

| Existing repository document | Target partition(s) | Role during reverse-engineering |
| :--- | :--- | :--- |
| `RELEASE.md`, `CONTRIBUTING.md`, `SECURITY.md`, `reviews/safety.md` | `001` | Release lanes, SemVer policy, vendored-patch governance, and unsafe-Rust rules (superseded on exact path allowlists by `scripts/qa_unsafe_policy.py`) |
| `crates/figma/`, `docs/superpowers/plans/lessons-20261006.md` | `002`, `004`, `010` | Design token rules, Figma Code Connect mappings, and API convention lessons |
| `docs/superpowers/2026-10-07-layout-expressions.md` | `003`, `004`, `010` | Compact layout-expression grammar, AST, validator caps, and `layout!` macro expansion |
| `gpui-toolkit-python-full-surface-design.md`, `gpui-toolkit-simulation-app-requirements.md`, `python-surface.toml` | `006`, `007` | Normative 100-percent disposition contract, retained IR architecture, and Computational Fluid Dynamics ([CFD](#glossary-cfd)) / Finite Element Analysis ([FEA](#glossary-fea)) simulation requirements |
| `docs/foreign-parent-editor-embedding.md` | `009` | Lifecycle, surface, frame-throttle, resize-debounce, threading, and FFI contract across AUv3, VST3, CLAP, and DOM canvas hosts |
| `TUTORIAL.md`, `docs/developer/`, `docs/demos/` | `007`, `008`, `010` | User and agent onboarding workflows, scaffolder outputs, and WASM gallery structure |
| `reviews/carbon-20261205.md`, `reviews/release-hardening-review.md`, `audit-20261113.md`, `audit-20261018.md` | `001` through `010` | Source-verified performance, algorithmic, FFI soundness, D3/Python parity, and packaging audit baselines (reconciled against `3a6f15ee` and Track A/B/C fixes) |

## Annex D: Glossary and acronyms { #annex-d-glossary-and-acronyms }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-abi"></a>**ABI** | Application Binary Interface, the binary calling convention and type layout contract across language or plugin boundaries. | [Memory safety and native FFI isolation](#safety-and-ffi-boundary) |
| <a id="glossary-auv3"></a>**AUv3** | Audio Unit version 3, Apple's macOS and iOS audio plugin hosting architecture implemented by `gpui-au`. | [Partitioning architecture and dependency order](#partitioning-architecture) |
| <a id="glossary-cfd"></a>**CFD** | Computational Fluid Dynamics, a target 3D scientific visualization domain for `gpui-mesh`, `gpui-dataset-transformation`, and `gpui-scene3d`. | [Annex C: Existing design and audit corpus](#annex-c-existing-corpus) |
| <a id="glossary-clap"></a>**CLAP** | Clever Audio Plug-in, an open C ABI audio plugin standard supported on Linux X11/Wayland and Windows via foreign-parent bindings. | [Standalone windows versus foreign-parent plugin views](#window-ownership-boundary) |
| <a id="glossary-daw"></a>**DAW** | Digital Audio Workstation, the native host process owning the window and main loop for embedded audio plugin editors. | [Standalone windows versus foreign-parent plugin views](#window-ownership-boundary) |
| <a id="glossary-fea"></a>**FEA** | Finite Element Analysis, a structural simulation mesh domain supported by unstructured polyhedral cells and scalar/vector/tensor fields. | [Annex C: Existing design and audit corpus](#annex-c-existing-corpus) |
| <a id="glossary-ffi"></a>**FFI** | Foreign Function Interface, the boundary where Rust exports or imports C, Objective-C, Swift, or JNI symbols. | [Memory safety and native FFI isolation](#safety-and-ffi-boundary) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework derived from Zed `v1.25.2` and maintained in `sotf-3rdparties`. | [System scope and architectural layering](#scope-and-layering) |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained UI and 2D/3D scene specification rendered by `gpui-python-runtime`. | [System scope and architectural layering](#scope-and-layering) |
| <a id="glossary-jni"></a>**JNI** | Java Native Interface, connecting Android activities to `gpui-android` and `gpui-python-mobile-android`. | [Memory safety and native FFI isolation](#safety-and-ffi-boundary) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [System scope and architectural layering](#scope-and-layering) |
| <a id="glossary-sbom"></a>**SBOM** | Software Bill of Materials, generated in SPDX 2.3 JSON format during offline `release-rc` packaging. | [Fork provenance and registry waves](#fork-and-registry-boundary) |
| <a id="glossary-vst3"></a>**VST3** | Virtual Studio Technology 3, Steinberg's audio plugin interface hosted via child `HWND` or X11 windows. | [Standalone windows versus foreign-parent plugin views](#window-ownership-boundary) |
| <a id="glossary-vtk"></a>**VTK** | Visualization Toolkit, whose unstructured cell topology (tetrahedra, hexahedra, wedges, pyramids) and `.vtk`/`.vtu` formats shape Partition `006`. | [Partitioning architecture and dependency order](#partitioning-architecture) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting WebGPU browsers through `gpui_web` and Trunk. | [System scope and architectural layering](#scope-and-layering) |
