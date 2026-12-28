# Implementation plan: Retained widget state, ARIA lifecycle, and chart or 3D parity

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-28
* **Version:** 0.1.0
* **Branch / partition:** `012-retained-state-aria-parity`
* **Specification:** `specs/012-retained-state-aria-parity/spec.md`

## Summary { #summary }

Feature `012` executes Track 2 of the `gpui-toolkit` backlog (`SPECS.md` v1.4.0) across four coordinated workstreams:

1. Migrate the remaining `ElementId`-keyed `thread_local!` widget state maps across 14 `gpui-ui-kit` modules and 3 `gpui-audio-kit` controls to `window.use_keyed_state` and `(WindowId, ElementId)` window-scoped storage inside `RenderOnce::render`, and install window-close cleanup on `UNKEYED_WINDOWS` in `crates/gpui-scene3d/src/element.rs`.
2. Wire `AccessibilityTree` frame and entity-partitioned sweep and release hooks (`AccessibilityExt`, `AccessibilityScope` at `Element::request_layout`, `observe_release` in `MiniApp::open_window` / `run_multi` and entities) across `gpui-ui-kit`, `gpui-miniapp`, `gpui-showcase`, `gpui-component-lab`, and `gpui-scaffolder` while keeping `gpui-fast` retained rendering free of spurious `global_mut` notifications on unchanged frames.
3. Add `to_svg()`, `to_svg_with_options()`, and `accessibility_summary()` to all 6 `gpui_px::acoustics` builders (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `MultiTierOverlay`, `DirectivitySonogram`).
4. Add `ColorScale::sample_lut_rgba_f32()` and `MeshColorConfig::custom_lut` (cached inside `MeshPlotState` / `VelloColorScaleKey`) so `ColorScale::Custom(_)` and every built-in `ColorScale` ramp other than `Viridis`, `Plasma`, and `Inferno` (including `ColorScale::Turbo`) render accurately across 2D/3D `wgpu`, `Metal` (non-null 3-slot `MTLBuffer` ring), and CPU offscreen mesh pipelines without altering `ColorScale::to_colormap_index()`.

## Technical context { #technical-context }

- **Language and MSRV:** Rust 2024 edition (`rust-version = "1.100"`)
- **Affected workspace crates:** `gpui-ui-kit`, `gpui-audio-kit`, `gpui-d3rs`, `gpui-px`, `gpui-scene3d`, `gpui-miniapp`, `gpui-showcase`, `gpui-component-lab`, `gpui-scaffolder`
- **External and fork dependencies:** Zero new dependencies added (`sotf-3rdparties` remains pinned at `e2bd32ed1594103ad31a77b79ae078ff0cf8f395`)
- **Target platforms:** macOS, Linux, Windows, iOS, tvOS, Android, `wasm32` WebGPU
- **Testing and QA lanes:** Local non-Metal `--lib` `cargo check` across all 5 primary crates, `python3 scripts/qa_unsafe_policy.py`, `python3 scripts/qa_wasm_clock.py`, and full `cargo test` suites on `MetalToolchain`-equipped CI/host runners
- **Performance and allocation goals:** Preserve zero `global_mut::<AccessibilityTree>()` writes on unchanged frames, preserve `AllocationBudget` limits in `gpui-ui-kit`, `gpui-audio-kit`, and `gpui-px`, and skip redundant GPU LUT uploads via `BufferUploadCache`
- **Distribution lane impact:** Preserves `source-beta` / `internal-or-app` crate stability and feature gates

## Constitution check { #constitution-check }

| Gate | Requirement | Status (`PASS` / `N/A` / `VIOLATION`) | Notes |
| :--- | :--- | :--- | :--- |
| `CONST-01` | Native GPUI elements and stable `ElementId` values | PASS | All widget migrations preserve deterministic `ElementId` values across renders |
| `CONST-02` | Explicit `window.drop_image` and window-scoped state | PASS | Migrates 14 UI-kit modules, 3 audio-kit controls, and `UNKEYED_WINDOWS` cleanup to window-scoped keyed state while preserving `window.drop_image` |
| `CONST-03` | Single `sotf-3rdparties` rev and vendored-patch manifest sync | PASS | No dependency pin changes |
| `CONST-04` | Ordered `publish_plan` locked dry-run compliance | N/A | No Cargo manifest dependencies or publish tiers changed |
| `CONST-05` | `#![forbid(unsafe_code)]` or `qa_unsafe_policy.py` allowlist | PASS | All portable crates remain `#![forbid(unsafe_code)]`; `metal_backend.rs` keeps its audited unsafe scope |
| `CONST-06` | Total, panic-safe, non-blocking FFI boundaries | N/A | No FFI entrypoints added or modified |
| `CONST-07` | Capabilities separated from executed platform evidence | PASS | Host `MetalToolchain` test blocker is documented explicitly in `research.md` and `quickstart.md` |
| `CONST-08` | Zero blocking GPU polls or native clocks on `wasm32` | PASS | WGSL 1D LUT textures sample uniformly before `discard` and avoid blocking GPU polls on `wasm32` |
| `CONST-09` | `gpui-toolkit-cli` `--json` envelope and `manifest --json` drift test | N/A | `gpui-toolkit-cli` is untouched |
| `CONST-10` | Input byte, depth, and allocation bounds on parsers/IO | PASS | Acoustics SVG and LUT helpers validate inputs and return `ChartError` before allocating |
| `CONST-11` | `AllocationBudget` and Criterion baseline compliance | PASS | Steady-state `AccessibilityTree` checks and `BufferUploadCache` avoid per-frame allocations |
| `CONST-12` | `python-surface.toml` disposition and IR validation | PASS | `ColorScale::to_colormap_index()` preserves its exact contract tested by `test_native.py` |

## Project structure { #project-structure }

### Specification artifacts

```text
specs/012-retained-state-aria-parity/
├── spec.md              # Track 2 feature specification
├── plan.md              # Implementation plan
├── research.md          # Phase 0 findings across caches, ARIA, acoustics, shaders, buildability
├── data-model.md        # Keyed state records, ARIA lifecycle state machine, and LUT ABI
├── quickstart.md        # Verification commands
├── checklists/
│   └── requirements.md  # Specification quality checklist
└── tasks.md             # Ordered Track 2 implementation tasks
```

### Workspace source layout

```text
crates/gpui-ui-kit/src/{accessibility,interaction,input,number_input,select,scroll_area,button,button_set,icon_button,radio_group,accordion,drag_list,split_pane,resizable,swipe_panel,visually_hidden}.rs
crates/gpui-audio-kit/src/audio/{potentiometer,vertical_slider,volume_knob}.rs
crates/gpui-scene3d/src/element.rs
crates/gpui-miniapp/src/{mini_app.rs,mini_app_shell.rs}
crates/gpui-showcase/src/{showcase.rs,visual_capture.rs}
crates/gpui-component-lab/src/lab_ui/{component_lab.rs,visual_capture.rs}
crates/gpui-scaffolder/src/lib.rs
crates/gpui-px/src/{acoustics.rs,color_scale.rs,mesh_plot/mesh_plot_chart.rs,lib/chart_capabilities.rs}
crates/gpui-d3rs/src/mesh/gpu/{retained.rs,shaders.rs,shaders3d.rs,shaders_metal.rs,wgpu_backend.rs,renderer3d.rs,metal_backend.rs,offscreen.rs}
crates/gpui-d3rs/bin/showcase/showcase_modules/meshes.rs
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
| Phase 0 | `research.md` | Source inspection and `cargo check` probes |
| Phase 1 | `data-model.md`, `quickstart.md`, `plan.md` | `python3 /Users/pierre/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/012-retained-state-aria-parity/plan.md` |
| Phase 2 | `tasks.md` and implementation | Local `--lib` checks plus `qa_unsafe_policy.py` and `qa_wasm_clock.py` (full `cargo test` on `MetalToolchain` CI) |

## Annex B: Glossary and acronyms { #annex-b-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-aria"></a>**ARIA** | Accessible Rich Internet Applications, the accessibility tree and snapshot model in `gpui-ui-kit`. | [Summary](#summary) |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, automated build and test runners with full platform SDK toolchains. | [Technical context](#technical-context) |
| <a id="glossary-cpu"></a>**CPU** | Central Processing Unit, executing the software offscreen mesh rasterizer fallback. | [Summary](#summary) |
| <a id="glossary-gpu"></a>**GPU** | Graphics Processing Unit, executing `wgpu` and Metal shader pipelines. | [Technical context](#technical-context) |
| <a id="glossary-lut"></a>**LUT** | Lookup Table, the 256-entry RGBA texture or buffer sampled by mesh shaders. | [Summary](#summary) |
| <a id="glossary-msrv"></a>**MSRV** | Minimum Supported Rust Version (`1.100`). | [Technical context](#technical-context) |
| <a id="glossary-wgsl"></a>**WGSL** | WebGPU Shading Language used by portable `wgpu` mesh shaders. | [Constitution check](#constitution-check) |
