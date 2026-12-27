# Specification: 2D charts, D3 primitives, and unstructured mesh plots

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.0
* **Status:** Baseline (reverse-engineered at `4eb7665a`, workspace `0.12.0`)
* **Partition / branch:** `005-charts-2d-and-d3`
* **Owning crates:** `crates/gpui-d3rs` (library name `d3rs`), `crates/gpui-px`
* **Companion workspace files:** `scripts/qa_unsafe_policy.py`, `builds/wasm.just`, `python-surface.toml`, `scripts/qa_perf_baseline.py`

## Scope and architectural role { #scope-and-role }

Partition `005` owns the 2D data visualization, D3.js-inspired numerical and geometric primitives, vector GPU compositing, and Plotly Express-style charting layer of the GPU-accelerated User Interface ([GPUI](#glossary-gpui)) Toolkit workspace. It consists of two Cargo packages totaling roughly 208.7k lines of Rust source across library, benchmark, example, and integration-test files: `crates/gpui-d3rs` (146.9k total LOC, 109.8k in `src/`) and `crates/gpui-px` (61.8k total LOC, 52.9k in `src/`).

`gpui-d3rs` (exposed as library target `d3rs`) provides 38 GPUI-free data, scale, color, shape, contour, geographic, force, hierarchy, spatial, and triangle-mesh modules alongside 6 feature-gated rendering modules (`vello2d`, `gpu2d`, `gpu3d`, `gputext`, `sphere_gallery`, and `text`). Because `gpui-ui-kit` depends on `gpui-d3rs` for `vello2d` vector painting, `gpui-d3rs` layers below `gpui-ui-kit` in the workspace dependency graph and keeps `gpui-ui-kit`, `gpui-miniapp`, and `gpui-builder` strictly in `[dev-dependencies]`. `gpui-px` layers above both `gpui-d3rs` and `gpui-ui-kit` to deliver fluent high-level chart builders, streaming data preparation, unstructured `MeshPlot` views, deterministic Scalable Vector Graphics ([SVG](#glossary-svg)) export, chart interaction state, and structured accessibility summaries. Polyhedral 3D Visualization Toolkit ([VTK](#glossary-vtk)) mesh pipelines and volumetric raycasting belong to Partition `006`, while retained Python Intermediate Representation ([IR](#glossary-ir)) host protocols belong to Partition `007`.

## Developer and consumer scenarios { #scenarios }

### Scenario 1: Headless D3 algorithms and checked data layouts (Priority: P1) { #scenario-1 }

A Rust library author compiles `gpui-d3rs` with `--no-default-features` to run scales, color spaces, statistical array transforms, Marching Squares contours, geographic projections, quadtrees, Delaunay/Voronoi diagrams, Sankey/chord/hierarchy/force layouts, or triangle-mesh preparation without pulling GPUI or GPU dependencies.

- **Priority rationale:** Decoupled pure-Rust math enables headless server export, deterministic golden testing, and WebAssembly ([WASM](#glossary-wasm)) browser compilation without GPU coupling.
- **Independent test:** `cargo test -p gpui-d3rs --lib --no-default-features` and `cargo test -p gpui-d3rs --test finite_guard_tests --no-default-features`.
- **Acceptance criteria:**
  1. **Given** finite numeric or geometric inputs, **When** calling checked constructors (`ChordLayout::try_compute`, `QuadTree::try_from_data`, `Hexbin::try_bin`, `SankeyLayout::try_compute`, `Delaunay::try_new`, `HierarchyNode::try_sum`, `Simulation::try_new`, `AxisLayout::try_from_scale`, `TileLayout::try_tiles`), **Then** each module returns deterministic layout structures matching D3.js v7 numerical conventions (including Shewchuk `fsum`, significant-digit SI formatting, Wang front-chain `PackLayout`, and spherical `geo_area`/`geo_bounds`/`geo_centroid`).
  2. **Given** `NaN`, infinite, negative, or ragged inputs passed to checked `try_*` APIs or `DsvParser` with a `DsvBudget`, **When** validation executes, **Then** the function returns a typed error without panicking or partially mutating existing state.

### Scenario 2: High-level Plotly Express charts with Vello rendering, streaming, SVG export, and accessibility (Priority: P1) { #scenario-2 }

An application developer constructs charts through `gpui-px` builders (13 core functions covering 12 chart families, 22 `express::*` builders, and 6 `acoustics::*` multi-panel charts), renders them through `Renderer2D::Vello` by default, exports deterministic SVG, and emits native accessibility metadata.

- **Priority rationale:** `gpui-px` is the primary consumer surface for dashboards, audio analyzers, and Python-wrapped charts across desktop and browser targets.
- **Independent test:** `cargo test -p gpui-px --test core_fixes_tests`, `cargo test -p gpui-px --test express_charts_tests`, and `cargo test -p gpui-px --test allocation_contracts`.
- **Acceptance criteria:**
  1. **Given** a `LineChart` or `ScatterChart` backed by `Arc<[f64]>` buffers, **When** calling `replace_primary_data_shared` and `prepare_primary_data` across 1,000 alternating 10,000-point frames after warm-up, **Then** uniquely owned point slices update in place with zero heap allocations, while datasets exceeding `DECIMATION_THRESHOLD` (`10,000`) decimate to `DECIMATION_BUDGET` (`4,000`) using Largest-Triangle-Three-Buckets ([LTTB](#glossary-lttb)) for lines and 2D sub-pixel bin grids for scatter clouds.
  2. **Given** any public chart builder, **When** calling `to_svg()` or `accessibility_summary()`, **Then** `to_svg()` returns deterministic full-resolution SVG (ignoring render-time decimation) and `accessibility_summary().to_bridge_snapshot(id)` produces a `gpui_ui_kit::AccessibilityBridgeSnapshot` carrying `AriaRole::Img`, finite ranges, scale types, datum counts, and series labels.
  3. **Given** invalid data (empty arrays, mismatched lengths, non-positive values on `ScaleType::Log` or `ScaleType::LogBase`, non-positive dimensions, or invalid `ColorRange`), **When** `build()` or `to_svg()` runs, **Then** it returns a structured `ChartError` variant.

### Scenario 3: Unstructured triangle mesh plotting with retained GPU buffers and picking (Priority: P1) { #scenario-3 }

A scientific application renders an indexed `TriangleMesh` with optional vertex or cell `ScalarField` values in planar, axisymmetric section, revolved 3D, or 3D surface views using `gpui_px::mesh_plot`, updating scalar fields without rebuilding geometry and inspecting cells via 2D/3D picking.

- **Priority rationale:** `MeshPlot` bridges 2D charts and scientific simulation workflows, enforcing strict `f64` public coordinates, bounded GPU uploads, and CPU/GPU contour parity.
- **Independent test:** `cargo test -p gpui-px --test mesh_plot_allocation_contracts`, `cargo test -p gpui-d3rs --test mesh_compute_diff_tests --features gpu-compute`, and `just qa-mesh-metal-memory` on macOS.
- **Acceptance criteria:**
  1. **Given** a valid `TriangleMesh` with large world coordinates, **When** `d3rs::mesh::prepare_upload` prepares GPU buffers, **Then** it subtracts the `f64` bounds-center `origin` before `f32` conversion, chunks queue writes by `MAX_GPU_UPLOAD_BYTES` (64 MiB), and preserves masked `NaN` values as sentinel floats.
  2. **Given** a retained `MeshPlotState` receiving a field-only update, **When** `FieldRevision` advances while `GeometryRevision` stays unchanged, **Then** `MetalMeshRenderer` rotates a 3-slot shared scalar ring buffer (`FIELD_RING_SLOTS = 3`) and `WgpuMeshRenderer` updates scalar buffers without re-uploading positions or topology.
  3. **Given** `MarchingTriangles` filled bands or isolines computed via `d3rs::mesh::gpu::compute` versus the CPU reference path, **When** both execute on identical meshes and `ContourLevels`, **Then** tie-break behavior and shared-edge vertices match within differential test tolerances while staging readback batches remain capped at 32 MiB (`MAX_STAGING_BATCH_BYTES`).

### Scenario 4: Zero-copy Vello 2D compositing and fallback GPU texture lifecycle (Priority: P2) { #scenario-4 }

A chart renders through `VelloChartElement`, `RetainedVelloChart`, or `VelloScenePainter` across `VelloBackend::Auto`, `Wgpu`, `Metal`, and `Cpu`, or falls back to software `RenderImage` caching on headless or unsupported adapters without leaking GPU atlas memory.

- **Priority rationale:** Interactive 60 to 120 Hz chart pan, zoom, and live streaming require zero-stall compositing on macOS Metal and WGPU backends plus deterministic atlas cleanup.
- **Independent test:** `cargo test -p gpui-d3rs --test vello2d_element_tests --features vello-gpui` and `cargo test -p gpui-d3rs --test vello2d_gpu_snapshot --features "vello,gpu-2d"`.
- **Acceptance criteria:**
  1. **Given** macOS with `vello-metal` enabled and `VelloBackend::Auto` or `VelloBackend::Metal`, **When** `MetalVelloDraw::draw_metal` paints a `ChartScene`, **Then** it rasterizes into a 3-slot offscreen `wgpu::Texture` ring on a matching `MTLDevice` (`registry_id`), extracts `MTLTexture` zero-copy via `as_hal`, synchronizes queues on the GPU timeline with `MTLSharedEvent`, and alpha-composites directly onto GPUI's drawable without calling `device.poll(Wait)`.
  2. **Given** a `VelloChartElement`, `MeshSceneElement`, or `Surface3DElement` replacing or evicting a cached `RenderImage`, **When** the next paint occurs, **Then** the element calls `window.drop_image(old)` on every retired image, enforces `OFFSCREEN_CACHE_MAX_BYTES` (64 MiB) and `OFFSCREEN_CACHE_CAPACITY` (32 entries) on `MeshSceneElement`, and scales raster dimensions by `window.scale_factor()`.

### Edge cases and failure modes { #edge-cases }

- **Non-finite, empty, and extreme inputs:** Checked `d3rs` APIs reject `NaN`, infinite, negative-radius, and out-of-range inputs via typed error enums. `QuadTree` guards coordinate expansion against floating-point overflow, `MeshBvh::try_build` rejects invalid triangle indices before building, `DsvParser` enforces explicit byte and row budgets (`DsvBudget`), and `Path::from_svg_path` bounds adaptive curve flattening depth.
- **Logarithmic scale domain violations:** `ScaleType::Log` and `ScaleType::LogBase(b)` reject zero or negative values in `gpui-px` validation and compute positive log-space extent padding rather than subtracting linear spans into negative territory.
- **GPU adapter absence and Windows DX12 fallback:** `Gpu2DContext::try_global()` caches missing-adapter errors rather than poisoning a static initializer. On Windows DX12, `d3rs::mesh::gpu::compute` returns `None` to avoid FXC storage-buffer lowering panics and delegates transparently to CPU `MarchingTriangles`. On Windows GPUI, `mesh_custom_draw_supported("windows")` returns `false` so `MeshSceneElement` renders via `render_offscreen` instead of dropping custom draws.
- **WebAssembly async WebGPU constraints:** On `wasm32`, `Gpu2DContext::try_global()` initializes asynchronously through `wasm_bindgen_futures::spawn_local`, returning `Err("GPU device is initializing")` until ready, while `mesh::gpu::compute`, `vello2d::gpu_snapshot`, and `render_offscreen_wgpu` are compiled out via `cfg(not(target_family = "wasm"))`.
- **Multi-series Vello element identity:** `ScatterChart`, `LineChart`, and `Treemap` assign distinct `ElementId` values and `SceneCacheKey` hashes per chart and per series so concurrent `Wgpu` or `Metal` draws never collide in shared scene storage.

## Functional requirements { #functional-requirements }

- **FR-001:** `gpui-d3rs` `MUST` compile all 38 pure-Rust algorithmic modules under `--no-default-features` with zero GPUI, wgpu, or Vello dependencies, and `MUST` keep `gpui-ui-kit`, `gpui-miniapp`, and `gpui-builder` out of `[dependencies]` to avoid package cycles with `gpui-ui-kit`.
- **FR-002:** `gpui-d3rs` `MUST` restrict first-party `unsafe` Rust exclusively to the two files allowlisted in `scripts/qa_unsafe_policy.py` (`crates/gpui-d3rs/src/mesh/gpu/metal_backend.rs` and `crates/gpui-d3rs/src/vello2d/metal_draw.rs`), validating buffer bounds and `MTLDevice::registry_id()` equivalence before every unsafe operation.
- **FR-003:** `gpui-d3rs` `MUST` default `Renderer2D::default()` to `Renderer2D::Vello` when `feature = "vello-gpui"` is enabled and to `Renderer2D::Legacy` otherwise, with `VelloBackend::default()` equal to `VelloBackend::Auto`.
- **FR-004:** `VelloChartElement`, `MeshSceneElement`, and `Surface3DElement` `MUST` invoke `window.drop_image` whenever replacing or evicting a cached `RenderImage`, and `MUST` multiply logical element bounds by `window.scale_factor()` before software or snapshot rasterization.
- **FR-005:** `MetalVelloDraw` (`vello2d/metal_draw.rs`) `MUST` verify that its headless Metal `wgpu::Device` matches GPUI's `MTLDevice::registry_id()`, synchronize cross-queue writes and reads on the GPU timeline via `MTLSharedEvent` across up to 3 offscreen slots (`MAX_OFFSCREEN_SLOTS = 3`), and set its fallback flag on initialization failure without calling `device.poll(Wait)` on paint.
- **FR-006:** `d3rs::mesh` `MUST` keep public coordinates in `f64`, rebase `MeshUpload::positions_f32` relative to the `f64` bounds center, chunk uploads at `MAX_GPU_UPLOAD_BYTES` (64 MiB), cap synchronous compute staging batches at `MAX_STAGING_BATCH_BYTES` (32 MiB), and key `CachedComputeInputs` via `Weak::ptr_eq` to prevent pointer-reuse ABA hazards.
- **FR-007:** `d3rs::mesh::gpu::compute`, `d3rs::vello2d::gpu_snapshot`, and `d3rs::mesh::gpu::render_offscreen_wgpu*` `MUST` be gated behind `cfg(not(target_family = "wasm"))`, and `Gpu2DContext::try_global()` on `wasm32` `MUST` initialize asynchronously via `wasm_bindgen_futures::spawn_local` without `pollster`.
- **FR-008:** `d3rs::feature_parity` `MUST` expose schema-versioned `const fn` reports (`feature_parity_report()`, `d3_option_parity_report()`, `d3_benchmark_coverage_report()`) whose `all_release_ready()` predicate returns `false` while any tracked entry has `Partial` or `Missing` status.
- **FR-009:** `gpui-px` `MUST` validate every chart builder input before rendering or exporting, returning typed `ChartError` variants on empty inputs, mismatched slice lengths, non-finite values, non-positive values on log scales, non-positive dimensions, invalid grid counts, or non-finite color ranges.
- **FR-010:** `gpui-px` `LineChart` and `ScatterChart` `MUST` support shared `Arc<[f64]>` replacement via `replace_primary_data_shared` and in-place `prepare_primary_data` with zero steady-state allocations after warm-up, while decimating series exceeding `DECIMATION_THRESHOLD` (`10,000`) to at most `DECIMATION_BUDGET` (`4,000`) points during interactive rendering only.
- **FR-011:** Every public `gpui-px` chart builder `MUST` expose `accessibility_summary() -> ChartAccessibilitySummary` convertible to `gpui_ui_kit::AccessibilityTree` and `AccessibilityBridgeSnapshot` with `AriaRole::Img`, and `MUST` provide deterministic `to_svg()` export retaining full un-decimated data resolution.
- **FR-012:** `gpui-px` `MUST` support 7 `ScaleType` variants (`Linear`, `Log`, `LogBase`, `Symlog`, `Pow`, `Sqrt`, `Time`), 16 named `ColorScale` palettes plus `ColorScale::Custom`, `BarMode::{Grouped, Stacked, Percent}`, `AreaMode::{Overlay, Stacked, Percent, Streamgraph}`, `TickFormatter` accepting `d3-format` specifiers or closures, and rendered `ChartAnnotationShape` callouts.
- **FR-013:** `gpui-px` `MUST` expose versioned QA metadata through `chart_capability_report()`, `chart_visual_regression_manifest()`, and `interaction::interaction_qa_report()` without claiming `all_release_ready() == true` while partial or host-bridge blockers remain.
- **FR-014:** `gpui-d3rs` and `gpui-px` `MUST` remain `publish = false` in the `source-beta` release lane while their default features depend on the unpublished `sotf-3rdparties` GPUI fork.

## Key entities and public contracts { #entities-and-contracts }

Detailed signatures, Cargo feature matrices, and module tables appear in [Annex A](#annex-a-contracts) and [contracts/public-api.md](contracts/public-api.md).

- **`d3rs::scale::Scale` and 12 scale types (`gpui-d3rs`):** Continuous (`LinearScale`, `LogScale`, `PowScale`, `SymlogScale`, `IdentityScale`, `RadialScale`, `PiecewiseScale`), discrete (`QuantizeScale`, `QuantileScale`, `ThresholdScale`, `OrdinalScale`, `BandScale`, `PointScale`), and UTC `TimeScale` mapping data domains to visual ranges with Wilkinson and multi-step calendar tick generators.
- **`d3rs::vello2d::{ChartScene, VelloChartElement, RetainedVelloChart, VelloScenePainter}` (`gpui-d3rs`):** Backend-neutral 2D vector command IR replayed through `MetalVelloDraw` (zero-copy macOS Metal), `WgpuVelloDraw` (WGPU custom draw), or `CpuRasterizer` (`vello_cpu`), selected via `Renderer2D` and `VelloBackend`.
- **`d3rs::mesh::{TriangleMesh, ScalarField, MeshTopology, MeshBvh, MarchingTriangles, MeshUpload}` and `d3rs::mesh::gpu` (`gpui-d3rs`):** Indexed `f64` triangle-mesh model, 16-bin Surface Area Heuristic ([SAH](#glossary-sah)) Bounding Volume Hierarchy ([BVH](#glossary-bvh)), stack-buffered marching-triangle contours, chunked GPU upload preparation, retained WGPU/Metal renderers, and CPU/GPU differential compute kernels.
- **`d3rs::gpu2d` and `d3rs::gpu3d` (`gpui-d3rs`):** Shared `Gpu2DContext`, deprecated legacy readback shape renderers, `Surface3DElement`/`Surface3DState`, `Lines3DElement`, `Camera3D`, and `SphereGalleryRenderer`.
- **`gpui_px` chart builders (`gpui-px`):** 13 core constructors (`scatter`, `line`, `bar`, `area`, `boxplot`, `heatmap`, `contour`, `isoline`, `pie`, `donut`, `treemap`, `surface3d`, `mesh_plot`), 22 `express::*` builders (`histogram`, `violin`, `ridgeline`, `hexbin`, `density_contour`, `voronoi`, `sankey`, `chord`, `network`, `sunburst`, `icicle`, `pack`, `tree`, `dendrogram`, `polar`, `radar`, `choropleth`, `scatter_geo`, `line3d`, `scatter3d`, `surface_isometric`, `facet_grid`), and 6 `acoustics::*` multi-panel charts (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `DirectivitySonogram`, `MultiTierOverlay`).
- **`MeshPlot`, `MeshPlotState`, `MeshPlotView`, `MeshRenderMode`, and `MeshPlotPick` (`gpui-px`):** High-level unstructured mesh plot builder and retained interaction/camera/picking state supporting planar, axisymmetric section, revolved 3D, and 3D surface views.
- **`ChartError`, `ChartAccessibilitySummary`, `StaticSvgOptions`, `ChartInteraction`, and `InteractiveChart` (`gpui-px`):** Shared validation errors, native accessibility bridge conversion, deterministic SVG export options, and interactive brush, zoom, pan, hover, and `SimulationCursor` state.
- **Release QA reports (`gpui-d3rs` and `gpui-px`):** `FeatureParityReport`, `D3OptionParityReport`, `D3BenchmarkCoverageReport`, `ChartCapabilityReport`, `ChartVisualRegressionManifest`, and `InteractionQaReport`.

## Architectural invariants and platform constraints { #invariants-and-platforms }

- **Safety and threading:** `gpui-px` contains zero `unsafe` blocks across all 80 source files. `gpui-d3rs` contains 9 `unsafe` blocks strictly isolated to two allowlisted macOS Metal interop files (`crates/gpui-d3rs/src/mesh/gpu/metal_backend.rs` with 5 pointer-copy sites guarded by vertex/value length checks and `crates/gpui-d3rs/src/vello2d/metal_draw.rs` with 4 wgpu-Metal HAL handle sites guarded by `registry_id` matching). GPUI elements (`VelloChartElement`, `MeshSceneElement`, `Surface3DElement`) run on the UI thread, while pure `d3rs` algorithms and `ChartError`/`ScaleType`/`ColorScale` are `Send + Sync` where applicable.
- **Allocation and frame budget:** All 7 Criterion benchmarks (`force_many_body`, `d3_large_datasets`, `mesh_prep`, `path_strings`, `vello2d_bench`, `streaming_prepare`, and `mesh_plot_frames`) are tracked in `scripts/qa_perf_baseline.py` and `qa/perf/baseline.json`. Warmed 10,000-point `LineChart`/`ScatterChart` streaming preparation and `MeshPlot` field-only updates assert zero steady-state allocations via `gpui_profiler::AllocationBudget` in integration tests (`crates/gpui-px/tests/allocation_contracts.rs`, `crates/gpui-px/tests/mesh_plot_allocation_contracts.rs`, `crates/gpui-d3rs/tests/allocation_contracts.rs`, `crates/gpui-d3rs/tests/force_allocation_contract.rs`).
- **Platform and WASM matrix:** Both `gpui-d3rs` and `gpui-px` compile in `just wasm-check` (`wasm32-unknown-unknown`) and serve browser demos via `just wasm-serve-d3rs` and `just wasm-serve-px`. Native desktop macOS uses zero-copy `MetalVelloDraw` and `MetalMeshRenderer`, while Linux uses `WgpuVelloDraw` and `WgpuMeshRenderer`. Windows uses `WgpuVelloDraw`, software `render_offscreen` for `MeshPlot` custom draws, and CPU reference `MarchingTriangles` on DX12 adapters. Both crates carry `StabilityLevel::Beta` and `PublishPlanStatus::SourceReleaseReady` in `gpui-release-gates`.
- **Python / IR parity disposition:** In `python-surface.toml`, both `gpui-d3rs` and `gpui-px` are listed in `surface.rustdoc_packages`. `gpui-d3rs` has 2,235 classified rustdoc symbols (`1,611` `translated`, `555` `direct`, `69` `host-owned`) plus 1 `intentionally-excluded` rule (`d3rs::examples`) across 68 completion scopes. `gpui-px` has 43 mapped capabilities (`29` `declarative`, `7` `direct`, `6` `host-owned`, `1` `command`).

## Success criteria { #success-criteria }

- **SC-001:** `cargo test -p gpui-d3rs --lib --no-default-features` and `cargo test -p gpui-d3rs` pass 100 percent of unit, golden, finite-guard, allocation-contract, and differential compute tests with zero warnings.
- **SC-002:** `cargo test -p gpui-px` passes 100 percent of core, express, acoustics, accessibility, SVG export, and zero-allocation streaming/mesh-plot tests with zero warnings.
- **SC-003:** `python3 scripts/qa_unsafe_policy.py` exits with code `0`, confirming zero `unsafe` constructs outside `metal_backend.rs` and `metal_draw.rs`.
- **SC-004:** `just wasm-check` succeeds for `-p gpui-d3rs -p gpui-px` on `wasm32-unknown-unknown` with zero synchronous `pollster` calls in WASM-reachable paths.
- **SC-005:** `just qa-mesh-wgpu-visual`, `just qa-mesh-cvd-color-scale`, `just qa-mesh-lod`, and (on macOS) `just qa-mesh-metal-visual`, `just qa-mesh-compute`, and `just qa-mesh-metal-memory` pass without visual regressions or memory growth.
- **SC-006:** `just qa-perf` passes all 7 Partition `005` Criterion benchmarks (`force_many_body`, `d3_large_datasets`, `mesh_prep`, `path_strings`, `vello2d_bench`, `streaming_prepare`, `mesh_plot_frames`) against `qa/perf/baseline.json`.

## Assumptions and known gaps { #assumptions-and-gaps }

### Standing assumptions { #assumptions }

- Host builds use Rust `1.100` (edition 2024) and the pinned `sotf-3rdparties` GPUI, `wgpu`, and `vello` revisions in root `Cargo.toml`.
- Browser WebGPU builds use nightly Rust with `-Z build-std=std,panic_abort` injected by `builds/wasm.just`.
- Hardware-backed Metal visual, compute, and memory tests run on macOS hosts with Metal adapters. Headless Linux and Continuous Integration ([CI](#glossary-ci)) runners without GPU adapters exercise CPU reference and `vello_cpu` paths.

### Known gaps and audit backlog { #known-gaps }

- **GAP-001 (`P1`, unguarded `device.poll(Wait)` readbacks in `gpu3d` and `sphere_gallery` on `wasm32`):** While `gpu2d/device.rs`, `mesh/gpu/compute.rs`, `mesh/gpu/offscreen.rs`, `vello2d/gpu_snapshot.rs`, and `shared_or_new_device` are guarded against `wasm32`, `crates/gpui-d3rs/src/gpu3d/renderer/surface3_drenderer.rs:854` and `crates/gpui-d3rs/src/sphere_gallery/renderer/sphere_gallery_renderer.rs:654` still compile blocking `device.poll(wgpu::PollType::Wait)` readback methods on `wasm32`, risking browser runtime traps if invoked off `WgpuCustomDraw`.
- **GAP-002 (`P1`, raw `Arc::as_ptr` cache keys in `MeshPlotState` without `Weak` ABA guards):** Unlike `d3rs::mesh::gpu::compute::CachedComputeInputs` (which uses `Weak::ptr_eq`), `crates/gpui-px/src/mesh_plot/interaction.rs:644-1000` keys cached 2D/3D mesh, topology, BVH, and contour artifacts by raw `usize` buffer addresses (`as_ptr() as usize`) without retaining `Weak` handles, creating a theoretical allocator-reuse ABA false-hit hazard when a caller drops and reallocates buffers of identical size.
- **GAP-003 (`P1`, incomplete `MeshPlot` release baselines and Windows native GPU parity):** All 9 `mesh-plot*` rows plus `interaction-state`, `visual-regression`, and `native-accessibility-bridge` in `crates/gpui-px/src/lib/chart_capabilities.rs` remain `Partial` or `AppBridgeRequired` (only the parent `px.mesh_plot` story has versioned Metal baselines across the 11 stories). Windows GPUI falls back to software `render_offscreen` for `MeshPlot` (`crates/gpui-px/src/mesh_plot/mesh_plot_chart.rs:219`), and Windows DX12 adapters fall back to CPU `MarchingTriangles` (`crates/gpui-d3rs/src/mesh/gpu/compute.rs:348-352`) because FXC rejects the storage-buffer compute shader.
- **GAP-004 (`P1`, stale parity/capability reports and untracked `express` / `acoustics` charts):** `crates/gpui-d3rs/src/feature_parity.rs` (`reviewed_on: "2026-07-08"`) keeps 3 area groups `Partial`, tracks only 5 modules in `d3_option_parity_report()`, and leaves `d3-fetch` without URL/HTTP loading. `crates/gpui-px/src/lib/chart_capabilities.rs` (`reviewed_on: "2026-08-10"`) and `crates/gpui-px/src/lib/visual_regression.rs` (12 stories) omit all 22 `express::*` builders (`crates/gpui-px/src/express/mod.rs`) and 6 `acoustics::*` builders (`crates/gpui-px/src/acoustics.rs`) from `PUBLIC_CHART_STORY_IDS` and visual-regression capture manifests.
- **GAP-005 (`P2`, crate version skew, missing `#![forbid(unsafe_code)]` on `gpui-px`, and `not(test)` module exclusions):** `crates/gpui-d3rs/Cargo.toml` sets `version = "0.12.1"` while `[workspace.package]` and `crates/gpui-px/Cargo.toml` are `"0.12.0"`. `crates/gpui-px/src/lib.rs` has zero `unsafe` blocks yet omits `#![forbid(unsafe_code)]`. `crates/gpui-d3rs/src/lib.rs:64-85` excludes `gpu2d`, `gpu3d`, `sphere_gallery`, and `text` under `cfg(not(test))` due to a `gpui_macros` debug stack-overflow workaround, preventing inline unit tests in those modules.
- **GAP-006 (`P2`, stale crate README documentation):** `crates/gpui-d3rs/README.md` still advertises `gpui-d3rs = "0.8"` and marks shipped modules (`d3-force`, `d3-hierarchy`, `d3-scale-chromatic`, `d3-dispatch`) as planned or absent. `crates/gpui-px/README.md` still advertises `gpui-px = "0.8"`, counts 11 chart families, and names the showcase binary `gpui-px-showcase` instead of `px-showcase`.

---

## Annex A: Normative API and contract catalog { #annex-a-contracts }

| Symbol or artifact | Crate / path | Feature gate | Stability / lane | Contract summary |
| :--- | :--- | :--- | :--- | :--- |
| `d3rs::{array, scale, color, interpolate, format, time, ease, random}` | `crates/gpui-d3rs/src/` | always compiled | `beta` / `source-beta` | Core D3.js v7 data, scale, color-space (`D3Color`, `Hcl`, `Oklab`, `Oklch`, `Cubehelix`), significant-digit SI format, UTC time format/parse, easing, and PRNG modules. |
| `d3rs::{shape, contour, geo, tile, hierarchy, force, sankey, chord, hexbin, delaunay, quadtree, polygon}` | `crates/gpui-d3rs/src/` | always compiled | `beta` / `source-beta` | Geometric, hierarchical, spatial, and network layouts with permissive and checked `try_*` entry points. |
| `d3rs::{axis, grid, legend, text_layout, brush, drag, zoom, selection, dispatch, timer, transition, fetch, lod, surface}` | `crates/gpui-d3rs/src/` | always compiled | `beta` / `source-beta` | Renderer-independent layout geometry, interaction state machines, budgeted RFC 4180 CSV/TSV/DSV parsers, LOD pyramids, and CPU surface projection. |
| `d3rs::render2d::{Renderer2D, VelloBackend}` | `crates/gpui-d3rs/src/render2d.rs` | always compiled | `beta` / `source-beta` | 2D rendering path selector (`Vello` default when `vello-gpui` enabled; `Legacy` fallback) and Vello backend mode (`Auto`, `Wgpu`, `Metal`, `Cpu`). |
| `d3rs::vello2d::{ChartScene, CpuRasterizer, VelloChartElement, RetainedVelloChart, VelloScenePainter}` | `crates/gpui-d3rs/src/vello2d/` | `vello` / `vello-gpui` / `vello-metal` | `beta` / `source-beta` | Backend-neutral 2D vector IR with zero-copy `WgpuCustomDraw`, zero-copy `MetalCustomDraw` (`MTLSharedEvent`), and `vello_cpu` fallback. |
| `d3rs::mesh` and `d3rs::mesh::gpu` | `crates/gpui-d3rs/src/mesh/` | core always; GPU behind `gpu-2d`/`gpu-3d`/`gpu-metal`/`gpu-compute` | `beta` / `source-beta` | `f64` `TriangleMesh`/`ScalarField`, 16-bin SAH `MeshBvh`, stack `MarchingTriangles`, 64 MiB chunked `MeshUpload`, 32 MiB compute batches, and WGPU/Metal/offscreen renderers. |
| `d3rs::{gpu2d, gpu3d, gputext, sphere_gallery, text}` | `crates/gpui-d3rs/src/` | `gpu-2d`, `gpu-3d`, `vello`, `gpui` (`not(test)` for 4 modules) | `beta` / `source-beta` | Shared `Gpu2DContext` (async on `wasm32`), `Surface3DElement`/`Lines3DElement`, `SphereGalleryRenderer`, and glyph/vector text utilities. |
| `d3rs::feature_parity::{feature_parity_report, d3_option_parity_report, d3_benchmark_coverage_report}` | `crates/gpui-d3rs/src/feature_parity.rs` | always compiled | `beta` / `source-beta` | Schema v1 `const fn` QA metadata reports for D3 module parity, option parity, and large-dataset benchmarks. |
| `gpui_px::{scatter, line, bar, area, boxplot, heatmap, contour, isoline, pie, donut, treemap, surface3d, mesh_plot}` | `crates/gpui-px/src/` | `gpui` (`surface3d` also `gpu-3d`) | `beta` / `source-beta` | 13 core Plotly Express-style fluent chart builders with `ChartError` validation, `to_svg()`, and `accessibility_summary()`. |
| `gpui_px::express::*` | `crates/gpui-px/src/express/` | `gpui` | `beta` / `source-beta` | 22 extended builders (`histogram`, `violin`, `ridgeline`, `hexbin`, `density_contour`, `voronoi`, `sankey`, `chord`, `network`, `sunburst`, `icicle`, `pack`, `tree`, `dendrogram`, `polar`, `radar`, `choropleth`, `scatter_geo`, `line3d`, `scatter3d`, `surface_isometric`, `facet_grid`). |
| `gpui_px::acoustics::*` | `crates/gpui-px/src/acoustics.rs` | `gpui` | `beta` / `source-beta` | 6 multi-panel acoustic/rotating-machine charts (`BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `DirectivitySonogram`, `MultiTierOverlay`) plus phase/group-delay utilities. |
| `gpui_px::{ScaleType, ColorScale, ColorRange, Colorbar, TickFormatter, ChartAnnotation, ChartAccessibilitySummary, StaticSvgOptions}` | `crates/gpui-px/src/` | core always; accessibility/annotations/export behind `gpui` | `beta` / `source-beta` | Shared scale, colormap, colorbar, tick formatting, rendered annotation, accessibility bridge, and deterministic SVG export contracts. |
| `gpui_px::{decimate_line_points, decimate_scatter_points, lttb_indices, grid_bin_2d_indices, min_max_indices}` | `crates/gpui-px/src/lib/decimation.rs` | `gpui` | `beta` / `source-beta` | Render-time big-data downsampling (`DECIMATION_THRESHOLD = 10_000`, `DECIMATION_BUDGET = 4_000`) preserving full resolution in SVG exports. |
| `gpui_px::interaction::{ChartInteraction, InteractiveChart, SimulationCursor, interaction_qa_report}` | `crates/gpui-px/src/interaction/` | state always; UI behind `gpui` | `beta` / `source-beta` | Brush, zoom, pan, wheel, crosshair, hover tooltip, synced cursor state, and schema v1 interaction QA report. |
| `gpui_px::{chart_capability_report, chart_visual_regression_manifest}` | `crates/gpui-px/src/lib/{chart_capabilities,visual_regression}.rs` | always compiled | `beta` / `source-beta` | Schema v1 capability (18 rows) and visual-regression capture manifests (12 stories x 3 viewports x 3 color schemes = 108 captures). |

## Annex B: Verification commands and gates { #annex-b-verification }

| Gate | Command | Expected outcome |
| :--- | :--- | :--- |
| Headless `d3rs` core unit suite | `cargo test -p gpui-d3rs --lib --no-default-features` | Exit code 0; all 38 GPUI-free algorithmic modules pass |
| Full `gpui-d3rs` test suite | `RUST_TEST_THREADS=1 cargo test -p gpui-d3rs` | Exit code 0; golden, Vello, GPU, mesh, and allocation tests pass |
| Full `gpui-px` test suite | `cargo test -p gpui-px -- --test-threads=1` | Exit code 0; core, express, acoustics, SVG, accessibility, and streaming allocation tests pass |
| First-party unsafe boundary scan | `python3 scripts/qa_unsafe_policy.py` | Exit code 0; only `metal_backend.rs` and `metal_draw.rs` contain `unsafe` in Partition `005` |
| WebAssembly WebGPU check | `just wasm-check` | Exit code 0 for `gpui-d3rs` and `gpui-px` on `wasm32-unknown-unknown` |
| Mesh visual, CVD, and LOD gates | `just qa-mesh-wgpu-visual && just qa-mesh-cvd-color-scale && just qa-mesh-lod` | Exit code 0; zero CVD or LOD regressions |
| macOS Metal visual, compute, and memory gates | `just qa-mesh-metal-visual && just qa-mesh-compute && just qa-mesh-metal-memory` | Exit code 0; CPU/GPU contour parity and bounded Metal memory verified |
| Performance baseline gate | `just qa-perf` | All 7 Partition `005` Criterion benchmarks stay within `qa/perf/baseline.json` limits |
| Specification writing-kit audit | `python3 ~/.gemini/config/plugins/writing-kit/skills/write-doc/scripts/audit_doc.py specs/005-charts-2d-and-d3/spec.md` | Exit code 0 with `0 issue(s)` |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-bvh"></a>**BVH** | Bounding Volume Hierarchy, the 16-bin SAH spatial acceleration tree (`d3rs::mesh::MeshBvh`) used for 2D/3D mesh ray picking. | [Key entities and public contracts](#entities-and-contracts) |
| <a id="glossary-ci"></a>**CI** | Continuous Integration, the automated build, test, and QA runners verifying host and browser targets. | [Standing assumptions](#assumptions) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework derived from Zed `v1.25.2` and pinned in `sotf-3rdparties`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-ir"></a>**IR** | Intermediate Representation, the versioned retained scene schema used by `vello2d::ChartScene` and `gpui-python-runtime`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-lttb"></a>**LTTB** | Largest-Triangle-Three-Buckets, the shape-preserving line downsampling algorithm implemented in `gpui_px::lttb_indices`. | [Scenario 2: High-level Plotly Express charts with Vello rendering, streaming, SVG export, and accessibility](#scenario-2) |
| <a id="glossary-sah"></a>**SAH** | Surface Area Heuristic, the cost model used to choose split planes during `MeshBvh` construction. | [Key entities and public contracts](#entities-and-contracts) |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders via `to_svg()` and `to_svg_with_options()`. | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-vtk"></a>**VTK** | Visualization Toolkit, whose polyhedral unstructured mesh model belongs to Partition `006` (`gpui-mesh`, `gpui-dataset-transformation`, `gpui-scene3d`). | [Scope and architectural role](#scope-and-role) |
| <a id="glossary-wasm"></a>**WASM** | WebAssembly (`wasm32-unknown-unknown`), targeting WebGPU browsers through `gpui_web`, `gpui_wgpu`, and async `Gpu2DContext` initialization. | [Scenario 1: Headless D3 algorithms and checked data layouts](#scenario-1) |
