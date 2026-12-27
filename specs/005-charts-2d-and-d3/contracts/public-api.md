# Public API and rendering contracts: Partition 005

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.1
* **Partition:** `005-charts-2d-and-d3`

## Core D3 primitives and renderer selection contract (`gpui-d3rs`) { #d3rs-contract }

`crates/gpui-d3rs` exports library target `d3rs` (`version = "0.12.1"`, `publish = false`, license `ISC`, `#![deny(unsafe_code)]`) with 38 always-compiled pure-Rust modules (36 algorithmic modules plus 2 helper/metadata modules, `examples` and `feature_parity`) and 6 feature-gated GPU or GPUI modules. Ordinary 2D marks default to Vello when `vello-gpui` is active, and fall back to the legacy path otherwise.

```rust
// d3rs::render2d
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer2D {
    Vello,
    Legacy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VelloBackend {
    #[default]
    Auto,
    Wgpu,
    Metal,
    Cpu,
}

// d3rs::vello2d (feature = "vello" / "vello-gpui")
pub struct ChartScene { /* backend-neutral draw command IR */ }
pub enum ChartCmd { /* fill, stroke, clip, layer, glyph/text commands */ }
pub struct CpuRasterizer { /* vello_cpu deterministic rasterizer */ }
pub struct VelloChartElement { /* GPUI Element with cache_key and ElementId */ }
pub struct RetainedVelloChart { /* retained scene wrapper */ }
pub struct VelloScenePainter { /* reusable custom-element painter */ }
pub struct SceneCacheKey { /* deterministic f64/u64 key builder */ }

// d3rs::feature_parity
pub const FEATURE_PARITY_SCHEMA_VERSION: u32 = 1;
pub const FEATURE_PARITY_REPORT_TYPE: &str = "gpui-d3rs-feature-parity";
pub const D3_OPTION_PARITY_SCHEMA_VERSION: u32 = 1;
pub const D3_OPTION_PARITY_REPORT_TYPE: &str = "gpui-d3rs-d3-option-parity";
pub const D3_BENCHMARK_COVERAGE_SCHEMA_VERSION: u32 = 1;
pub const D3_BENCHMARK_COVERAGE_REPORT_TYPE: &str = "gpui-d3rs-large-dataset-benchmarks";

pub const fn feature_parity_report() -> FeatureParityReport;
pub const fn d3_option_parity_report() -> D3OptionParityReport;
pub const fn d3_benchmark_coverage_report() -> D3BenchmarkCoverageReport;
```

## Unstructured triangle mesh and GPU compute contract (`d3rs::mesh`) { #mesh-contract }

`d3rs::mesh` owns the feature-independent `f64` triangle-mesh data model, spatial acceleration, marching-triangle contours, and upload chunking. Its GPU sub-module (`d3rs::mesh::gpu`) layers retained `GeometryRevision` and `FieldRevision` updates over WebGPU (`WgpuMeshRenderer`, `WgpuMesh3DRenderer`), macOS Metal (`MetalMeshRenderer`), software fallback (`MeshSceneElement`, `render_offscreen`), and native-only compute kernels (`d3rs::mesh::gpu::compute`, gated off `wasm32`).

```rust
// d3rs::mesh (always compiled, no GPUI/wgpu dependencies)
pub const MAX_GPU_UPLOAD_BYTES: usize = 64 * 1024 * 1024;

pub struct TriangleMesh { /* id, Arc<[[f64; 3]]> positions, Arc<[[u32; 3]]> triangles, optional vertex_ids/cell_ids */ }
pub struct ScalarField { /* id, label, unit, Arc<[f64]> values, ScalarAssociation, Option<Arc<[bool]>> valid */ }
pub struct MeshTopology { /* unique edges and adjacency */ }
pub struct MeshBvh { /* 16-bin SAH BVH; MeshBvh::try_build(&TriangleMesh) -> Result<Self, MeshValidationError> */ }
pub struct MarchingTriangles { /* stack-buffered filled bands and isolines */ }
pub struct MeshUpload {
    pub positions_f32: Vec<[f32; 3]>,
    pub origin: [f64; 3],
    pub indices: Vec<u32>,
    pub edge_indices: Vec<u32>,
    pub values_f32: Option<Vec<f32>>,
    pub cell_values_f32: Option<Vec<f32>>,
}

pub fn prepare_upload(mesh: &TriangleMesh, topology: &MeshTopology) -> MeshUpload;
pub fn upload_chunks(bytes: &[u8]) -> impl Iterator<Item = (usize, &[u8])>;

// d3rs::mesh::gpu
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct GeometryRevision(pub u64);
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct FieldRevision(pub u64);
```

## Plotly Express chart builders, streaming, export, and accessibility contract (`gpui-px`) { #px-contract }

`crates/gpui-px` (`version = "0.12.0"`, `publish = false`, `#![forbid(unsafe_code)]`) exposes 13 core chart constructors, 22 `express::*` builders, and 6 `acoustics::*` multi-panel charts above `d3rs` and `gpui-ui-kit`. Core and `express::*` builders validate data before GPUI element construction or deterministic Scalable Vector Graphics ([SVG](#glossary-svg)) export, and expose a structured `ChartAccessibilitySummary` (`acoustics::*` builders do not yet implement `to_svg()` or `accessibility_summary()`).

```rust
// Core chart builders (feature = "gpui"; surface3d also requires "gpu-3d")
pub fn scatter(x: &[f64], y: &[f64]) -> ScatterChart;
pub fn line(x: &[f64], y: &[f64]) -> LineChart;
pub fn bar<S: AsRef<str>>(categories: &[S], values: &[f64]) -> BarChart;
pub fn area(x: &[f64], y: &[f64]) -> AreaChart;
pub fn boxplot(x: &[f64], y: &[f64]) -> BoxPlotChart;
pub fn heatmap(z: &[f64], grid_width: usize, grid_height: usize) -> HeatmapChart;
pub fn contour(z: &[f64], grid_width: usize, grid_height: usize) -> ContourChart;
pub fn isoline(z: &[f64], grid_width: usize, grid_height: usize) -> IsolineChart;
pub fn pie(values: &[f64]) -> PieChart;
pub fn donut(values: &[f64]) -> PieChart;
pub fn treemap(root: &TreemapNode) -> Treemap;
pub fn surface3d(z: &[f64], grid_width: usize, grid_height: usize) -> Surface3DChart;
pub fn mesh_plot(mesh: d3rs::mesh::TriangleMesh) -> MeshPlot;

// Shared scales, errors, streaming, decimation, export, and accessibility
pub enum ScaleType { Linear, Log, LogBase(f64), Symlog { constant: f64 }, Pow { exponent: f64 }, Sqrt, Time }
pub enum ColorScale { Viridis, Plasma, Inferno, Magma, Heat, Coolwarm, Greys, Cividis, Turbo, Warm, Cool, YlGnBu, YlOrRd, RdBu, Spectral, Sinebow, Custom(Arc<dyn Fn(f64) -> D3Color + Send + Sync>) }
pub enum BarMode { Grouped, Stacked, Percent }
pub enum BarOrientation { Vertical, Horizontal }
pub enum AreaMode { Overlay, Stacked, Percent, Streamgraph }
pub enum BoxPlotOrientation { Vertical, Horizontal }

pub const DECIMATION_THRESHOLD: usize = 10_000;
pub const DECIMATION_BUDGET: usize = 4_000;

pub enum ChartError {
    MeshValidation(d3rs::mesh::MeshValidationError),
    DataLengthMismatch { x_field: &'static str, y_field: &'static str, x_len: usize, y_len: usize },
    EmptyData { field: &'static str },
    InvalidData { field: &'static str, reason: &'static str },
    InvalidDimension { field: &'static str, value: f32 },
    ImageExport { reason: String },
    GridDimensionMismatch { z_len: usize, width: usize, height: usize, expected: usize },
    InvalidColorRange { reason: &'static str },
    UnsupportedView { view: &'static str, reason: &'static str },
}

pub struct StaticSvgOptions {
    pub width: f32,
    pub height: f32,
    pub margin_left: f32,
    pub margin_right: f32,
    pub margin_top: f32,
    pub margin_bottom: f32,
    pub background: Option<u32>,
    pub show_axes: bool,
}

// Streaming preparation on LineChart and ScatterChart
impl LineChart {
    pub fn replace_primary_data_shared(&mut self, x: Arc<[f64]>, y: Arc<[f64]>) -> Result<(), ChartError>;
    pub fn prepare_primary_data(&mut self) -> usize;
    pub fn to_svg(&self) -> Result<String, ChartError>;
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError>;
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary;
}

// MeshPlot static PNG export (feature = "gpui")
impl MeshPlot {
    pub fn to_png(&self, scale: f32) -> Result<Vec<u8>, ChartError>;
}

// Express chart common trait and multi-panel FacetGrid (gpui_px::express)
pub trait ExpressChart: IntoElement + Clone {
    fn to_svg(&self) -> String;
    fn to_svg_sized(&self, width: f32, height: f32) -> Result<String, ChartError>;
    fn accessibility_summary(&self) -> ChartAccessibilitySummary;
}

pub struct FacetGrid { /* multi-panel small-multiples grid */ }
impl FacetGrid {
    pub fn to_svg(&self) -> String;
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary;
}

// Release QA reports
pub const CHART_CAPABILITY_SCHEMA_VERSION: u32 = 1;
pub const CHART_CAPABILITY_REPORT_TYPE: &str = "gpui-px-chart-capabilities";
pub const CHART_VISUAL_REGRESSION_SCHEMA_VERSION: u32 = 1;
pub const CHART_VISUAL_REGRESSION_REPORT_TYPE: &str = "gpui-px-visual-regression-manifest";
pub const INTERACTION_QA_SCHEMA_VERSION: u32 = 1;
pub const INTERACTION_QA_REPORT_TYPE: &str = "gpui-px-interaction-qa";

pub const fn chart_capability_report() -> ChartCapabilityReport;         // all_release_ready(), to_markdown_table()
pub fn chart_visual_regression_manifest() -> ChartVisualRegressionManifest; // capture_count(), expected_capture_count(), validate_unique_capture_ids(), chart_families(), captures_for_family(), to_markdown_table()
pub const fn interaction_qa_report() -> InteractionQaReport;             // app_bridge_entries(), state_helpers_ready(), to_markdown_table()
```

## Unsafe boundary and WebAssembly constraints { #safety-and-wasm }

First-party `unsafe` Rust in Partition `005` is restricted by `scripts/qa_unsafe_policy.py` to two macOS Metal interop files in `gpui-d3rs`, itemized in [Annex C](#annex-c-unsafe-and-wasm). Complete Cargo feature matrices and extended `express`/`acoustics` catalogs appear in [Annex A](#annex-a-features) and [Annex B](#annex-b-express-acoustics).

---

## Annex A: Cargo feature matrices (`gpui-d3rs` and `gpui-px`) { #annex-a-features }

### `gpui-d3rs` features { #d3rs-features }

| Feature | Implied features / dependencies | Purpose |
| :--- | :--- | :--- |
| `default` | `gpui`, `gpu-2d`, `gpu-3d`, `vello-gpui`, `vello-metal` | Standard GPU and Vello charting stack |
| `gpui` | `gpui`, `gpui-design/gpui`, `smol` (non-WASM), `fontdue`, `image` | Native GPUI elements and glyph rendering |
| `vello` | `vello`, `vello_cpu`, `peniko`, `kurbo`, `bytemuck`, `log`, `parley`, `fontique` | Backend-neutral `ChartScene` IR and `CpuRasterizer` |
| `vello-gpui` | `vello`, `gpui`, `wgpu`, `gpui_wgpu` | `VelloChartElement`, `VelloScenePainter`, and `WgpuVelloDraw` |
| `vello-metal` | `vello-gpui`, `gpu-2d`, `metal` (macOS), `gpui_macos` (macOS) | Zero-copy `MetalVelloDraw` via `MTLSharedEvent` (no-op off macOS) |
| `gpu-2d` | `wgpu`, `bytemuck`, `glam`, `pollster`, `gpui_wgpu`, `gpui`, `vello-gpui` | Shared `Gpu2DContext` and 2D GPU mesh/shape pipelines |
| `gpu-3d` | `wgpu`, `bytemuck`, `glam`, `pollster`, `gpui_wgpu`, `gpui` | `Surface3DElement`, `Lines3DElement`, `WgpuMesh3DRenderer`, `SphereGalleryRenderer` |
| `gpu-metal` | `gpu-2d`, `gpu-3d`, `gpui`, `metal`, `objc`, `gpui_macos` (macOS) | Native `MetalMeshRenderer` with 3-slot scalar ring buffers |
| `gpu-compute` | `gpu-2d` | Native-only WGSL mesh reduction and marching-triangle compute kernels |
| `metal-qa` | `gpu-metal`, `gpui/test-support`, `gpui_macos/test-support` | Native macOS Metal visual and memory evidence harnesses |
| `headless-qa` | `gpu-3d`, `gpui_wgpu/headless-qa` | Headless WGPU scene readback for product visual QA |
| `profiler` | `gpui-profiler/global-allocator` | Links counting allocator for allocation-contract tests |
| `spinorama` | `tokio`, `ndarray`, `reqwest`, `urlencoding`, `gpui` | Spinorama data utilities |
| `autoeq`, `reqwest`, `showcase`, `tokio`, `urlencoding` | Individual optional adapters | Auxiliary demo and data-loading flags |

### `gpui-px` features { #px-features }

| Feature | Implied features / dependencies | Purpose |
| :--- | :--- | :--- |
| `default` | `gpui`, `gpu-2d`, `gpu-3d`, `vello`, `vello-metal` | Mirrors `gpui-d3rs` default stack |
| `gpui` | `gpui`, `gpui-ui-kit`, `gpui-miniapp`, `gpui-builder`, `gpui-design/gpui`, `gpui-d3rs/gpui` | All GPUI chart builders, `express`, `acoustics`, `MeshPlot`, SVG export, and accessibility |
| `vello` | `gpui-d3rs/vello-gpui` | Default Vello 2D rendering across chart builders |
| `vello-metal` | `gpui-d3rs/vello-metal` | Zero-copy macOS Metal Vello compositing (no-op off macOS) |
| `gpu-2d` | `gpui-d3rs/gpu-2d`, `vello` | 2D GPU mesh and legacy `gpu2d` compatibility |
| `gpu-3d` | `gpui-d3rs/gpu-3d`, `gpui-d3rs/gpu-compute`, `glam`, `image` | `Surface3DChart`, 3D `MeshPlot` views, and GPU compute contours |
| `gpu-metal` | `gpu-2d`, `gpu-3d`, `gpui-d3rs/gpu-metal`, `gpui` | macOS native `MetalMeshRenderer` path for `MeshPlot` |
| `headless-qa` | `gpu-3d`, `gpui-d3rs/headless-qa`, `gpui/test-support`, `gpui_wgpu` | Headless WGPU product test harness |
| `native-qa` | `gpu-metal`, `gpui/test-support`, `gpui_macos/test-support` | macOS native Metal product test harness |
| `spinorama` | `tokio`, `reqwest`, `urlencoding`, `gpu-3d` | Acoustic spinorama helpers |
| `autoeq`, `reqwest`, `showcase`, `tokio`, `urlencoding` | Optional feature pass-throughs | Auxiliary demo and showcase flags |

## Annex B: Extended `gpui-px::express` and `gpui-px::acoustics` catalog { #annex-b-express-acoustics }

| Module | Exported constructors / chart structs | Underlying `d3rs` primitive(s) |
| :--- | :--- | :--- |
| `gpui_px::express::distributions` | `histogram`, `violin`, `ridgeline` | `d3rs::array::BinGenerator`, `d3rs::contour::density` |
| `gpui_px::express::spatial2d` | `hexbin`, `density_contour`, `voronoi` | `d3rs::hexbin`, `d3rs::contour::DensityEstimator`, `d3rs::delaunay::Voronoi` |
| `gpui_px::express::flow` | `sankey`, `chord`, `network` | `d3rs::sankey::SankeyLayout`, `d3rs::chord::ChordLayout`, `d3rs::force::Simulation` |
| `gpui_px::express::hierarchy` | `sunburst`, `icicle`, `pack`, `tree`, `dendrogram` | `d3rs::hierarchy::{PartitionLayout, PackLayout, TreeLayout, ClusterLayout}` |
| `gpui_px::express::polar_geo` | `polar`, `radar`, `choropleth`, `scatter_geo` | `d3rs::shape::radial`, `d3rs::geo` projections and `GeoPath` |
| `gpui_px::express::three_d_facets` | `line3d`, `scatter3d`, `surface_isometric`, `facet_grid` | `d3rs::surface` projection and multi-panel grid composition |
| `gpui_px::acoustics` | `BodePlot`, `CsdWaterfallChart`, `WaveletDecayChart`, `CampbellDiagram`, `DirectivitySonogram`, `MultiTierOverlay` | `gpui_px::{line, heatmap}`, `d3rs::contour::ContourGenerator`, `SimulationCursor` |

## Annex C: Unsafe-Rust allowlist and WebAssembly boundary table { #annex-c-unsafe-and-wasm }

| File path | Boundary kind | Exact constraint or invariant |
| :--- | :--- | :--- |
| `crates/gpui-d3rs/src/mesh/gpu/metal_backend.rs` | `FFI_BOUNDARY_FILES` (5 `unsafe` blocks) | Copies scalar floats into shared `MTLBuffer::contents()` after checking `values.len() == self.value_count` or `interleaved_upload_fits_retained_vertices(...)`; 3D updates rotate across `FIELD_RING_SLOTS = 3`. |
| `crates/gpui-d3rs/src/vello2d/metal_draw.rs` | `FFI_BOUNDARY_FILES` (4 `unsafe` blocks) | Extracts `MTLDevice`, `MTLTexture`, and `MTLCommandBuffer` via `wgpu::hal::api::Metal` after matching GPUI's `MTLDevice::registry_id()`, synchronizing queues exclusively with `MTLSharedEvent`. |
| `crates/gpui-d3rs/src/gpu2d/device.rs` | WASM async GPU init | Uses `wasm_bindgen_futures::spawn_local` and `thread_local!` on `wasm32`; never invokes `pollster::block_on`. |
| `crates/gpui-d3rs/src/mesh/gpu/compute.rs` | Native-only compute | Gated by `cfg(all(feature = "gpu-compute", not(target_family = "wasm")))`; Windows DX12 returns `None` for CPU reference fallback. |
| `crates/gpui-d3rs/src/vello2d/gpu_snapshot.rs` | Native-only snapshot readback | Gated by `cfg(all(feature = "vello", feature = "gpu-2d", not(target_family = "wasm")))`. |
| `crates/gpui-d3rs/src/gpu3d/renderer/surface3_drenderer.rs` and `sphere_gallery_renderer.rs` | Native-only readback (`GAP-001` resolved) | `shared_or_new_device` and blocking `device.poll(PollType::Wait)` / `rx.recv_timeout` readback bodies are gated behind `cfg(not(target_family = "wasm"))` and return `None` on `wasm32`. |

## Annex D: Glossary and acronyms { #annex-d-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-svg"></a>**SVG** | Scalable Vector Graphics, emitted deterministically by `gpui-px` chart builders through `to_svg()` and `to_svg_with_options()`. | [Plotly Express chart builders, streaming, export, and accessibility contract (`gpui-px`)](#px-contract) |
