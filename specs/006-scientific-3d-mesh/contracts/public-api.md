# Public API and shader contracts: Partition 006

* **Author:** Pierre F. Aubert and contributors
* **Date:** 2026-12-27
* **Version:** 1.0.1
* **Partition:** `006-scientific-3d-mesh`

## Mesh data model contract (`gpui-mesh`) { #mesh-contract }

`crates/gpui-mesh` (`publish = false`, `#![forbid(unsafe_code)]`, zero GPUI/wgpu/I/O dependencies) owns immutable `Arc`-backed Visualization Toolkit ([VTK](#glossary-vtk)) datasets, budgeted grid builders, canonical surface chunking, multi-block Adaptive Mesh Refinement ([AMR](#glossary-amr)) composites, and validated time series. All public spatial coordinates and field values use `f64`.

```rust
pub enum CellType {
    Vertex, Line, Triangle, Quad, Tetra, Hexahedron, Wedge, Pyramid,
    Polygon, Tri6, Quad8, Quad9, Tet10, Pri18,
}

pub struct Cells {
    pub types: Arc<[CellType]>,
    pub offsets: Arc<[u64]>,
    pub connectivity: Arc<[u32]>,
}

pub enum Association { Point, Cell }

pub enum FieldData {
    Scalar(Arc<[f64]>),
    Vector(Arc<[[f64; 3]]>),
    Tensor(Arc<[[f64; 6]]>),
    Complex(Arc<[[f64; 2]]>),
}

pub struct Field {
    pub name: Arc<str>,
    pub label: Arc<str>,
    pub unit: Option<Arc<str>>,
    pub association: Association,
    pub data: FieldData,
    pub valid: Option<Arc<[bool]>>,
}

pub struct DataSet {
    pub id: Arc<str>,
    pub positions: Arc<[[f64; 3]]>,
    pub cells: Cells,
    pub point_data: Vec<Field>,
    pub cell_data: Vec<Field>,
}

pub struct ValidatedDataSet<'a> { /* immutable validated borrow */ }

impl DataSet {
    pub fn new(id: impl Into<Arc<str>>, positions: impl Into<Arc<[[f64; 3]]>>, cells: Cells) -> Self;
    pub fn surface(id: impl Into<Arc<str>>, positions: impl Into<Arc<[[f64; 3]]>>, triangles: &[[u32; 3]]) -> Self;
    pub fn structured_grid(id: impl Into<Arc<str>>, dims: [usize; 3], origin: [f64; 3], spacing: [f64; 3]) -> Result<Self, MeshError>;
    pub fn structured_grid_with_limits(id: impl Into<Arc<str>>, dims: [usize; 3], origin: [f64; 3], spacing: [f64; 3], limits: GridBuildLimits) -> Result<Self, MeshError>;
    pub fn rectilinear_grid(id: impl Into<Arc<str>>, xs: &[f64], ys: &[f64], zs: &[f64]) -> Result<Self, MeshError>;
    pub fn rectilinear_grid_with_limits(id: impl Into<Arc<str>>, xs: &[f64], ys: &[f64], zs: &[f64], limits: GridBuildLimits) -> Result<Self, MeshError>;
    pub fn curvilinear_grid(id: impl Into<Arc<str>>, dims: [usize; 3], positions: Vec<[f64; 3]>) -> Result<Self, MeshError>;
    pub fn curvilinear_grid_with_limits(id: impl Into<Arc<str>>, dims: [usize; 3], positions: Vec<[f64; 3]>, limits: GridBuildLimits) -> Result<Self, MeshError>;
    pub fn validate(&self) -> Result<(), MeshError>;
    pub fn validated(&self) -> Result<ValidatedDataSet<'_>, MeshError>;
    pub fn field(&self, association: Association, name: &str) -> Option<&Field>;
    pub fn bounds(&self) -> Option<Bounds>;
    pub fn byte_len(&self) -> u64;
}

pub struct GridBuildLimits { pub max_working_bytes: u64 }       // default: 256 MiB
pub struct SurfaceExtractionLimits { pub max_face_bytes: u64 }  // default: 64 MiB
pub struct SurfaceChunk { pub point_ids: Vec<u32>, pub indices: Vec<u32> }

pub fn boundary_triangles(dataset: &DataSet) -> Vec<[u32; 3]>;
pub fn surface_chunks(dataset: &DataSet, max_triangles: usize) -> Vec<SurfaceChunk>;
pub fn surface_chunks_with_limits(dataset: ValidatedDataSet<'_>, max_triangles: usize, limits: SurfaceExtractionLimits) -> Result<Vec<SurfaceChunk>, MeshError>;
pub fn try_for_each_surface_chunk<E>(dataset: ValidatedDataSet<'_>, max_triangles: usize, visit: impl FnMut(SurfaceChunk, &[usize]) -> Result<(), E>) -> Result<(), E>;
pub fn try_for_each_surface_chunk_with_limits<E: From<MeshError>>(dataset: ValidatedDataSet<'_>, max_triangles: usize, limits: SurfaceExtractionLimits, visit: impl FnMut(SurfaceChunk, &[usize]) -> Result<(), E>) -> Result<(), E>;

pub fn tetrahedra(kind: CellType, nodes: &[u32]) -> impl ExactSizeIterator<Item = [u32; 4]> + '_;
pub fn subdivide_curvilinear_surface(dataset: &DataSet, subdivisions: usize) -> Result<DataSet, MeshError>;

pub struct Block { pub name: String, pub level: u32, pub dataset: DataSet }
pub struct CompositeDataSet { pub blocks: Vec<Block> }
pub struct TimeSeries { pub steps: Vec<DataSet>, pub times: Vec<f64> }
pub struct TimeAxis<'a> { /* validated timestamp borrow */ }
pub struct TimeSeriesSampler<'a> { /* borrowed sampling plan */ }
pub struct PreparedTimeSeries { /* Arc-shared immutable sampling plan */ }
```

## Dataset transformation and I/O contract (`gpui-dataset-transformation`) { #transform-contract }

`crates/gpui-dataset-transformation` (`publish = false`, `#![forbid(unsafe_code)]`, `default = []`, optional `gpu = ["dep:wgpu", "dep:bytemuck", "dep:pollster"]`) provides pure `DataSet -> DataSet` filters, expression evaluation, host-agnostic format I/O, and optional `wgpu` flow/threshold compute.

```rust
pub enum TransformError {
    FieldNotFound(String),
    WrongFieldShape { field: String, reason: String },
    UnsupportedCell(CellType),
    Degenerate(String),
    ResourceLimit { resource: &'static str, required: usize, limit: usize },
    Mesh(gpui_mesh::MeshError),
}

// Geometry, scalar extraction, and field plumbing
pub fn slice(dataset: &DataSet, plane: &Plane) -> Result<DataSet, TransformError>;
pub fn clip_halfspace(dataset: &DataSet, plane: &Plane, keep_positive: bool) -> Result<DataSet, TransformError>;
pub fn clip_sphere(dataset: &DataSet, center: [f64; 3], radius: f64, keep_inside: bool) -> Result<DataSet, TransformError>;
pub fn threshold(dataset: &DataSet, field_name: &str, association: Association, lower: f64, upper: f64, mode: ThresholdMode) -> Result<DataSet, TransformError>;
pub fn isosurface(dataset: &DataSet, field_name: &str, value: f64) -> Result<DataSet, TransformError>;
pub fn contour_lines(dataset: &DataSet, field_name: &str, levels: &[f64]) -> Result<DataSet, TransformError>;
pub fn warp_by_vector(dataset: &DataSet, field_name: &str, scale: f64) -> Result<DataSet, TransformError>;
pub fn warp_by_scalar(dataset: &DataSet, field_name: &str, scale: f64) -> Result<DataSet, TransformError>;
pub fn point_data_to_cell_data(dataset: &DataSet, field_name: &str, out_name: &str) -> Result<DataSet, TransformError>;
pub fn cell_data_to_point_data(dataset: &DataSet, field_name: &str, out_name: &str) -> Result<DataSet, TransformError>;
pub struct CellToPointLimits { pub max_geometry_bytes: usize, pub max_output_cache_bytes: usize }
pub struct CellToPointPlan<'a> { /* reusable geometry weights tied to ValidatedDataSet<'a> */ }

// Derived fields, statistics, and probing
pub fn calculator(dataset: &DataSet, out_name: &str, expression: &str) -> Result<DataSet, TransformError>;
pub fn vector_magnitude(dataset: &DataSet, field_name: &str, out_name: &str) -> Result<DataSet, TransformError>;
pub fn complex_magnitude(dataset: &DataSet, field_name: &str, out_name: &str) -> Result<DataSet, TransformError>;
pub fn complex_phase(dataset: &DataSet, field_name: &str, out_name: &str) -> Result<DataSet, TransformError>;
pub fn probe(dataset: &DataSet, field_name: &str, points: &[[f64; 3]]) -> Result<Vec<Option<f64>>, TransformError>;
pub fn field_statistics(dataset: &DataSet, association: Association, field_name: &str) -> Result<FieldStats, TransformError>;
pub fn histogram(dataset: &DataSet, association: Association, field_name: &str, bins: usize) -> Result<Vec<(f64, f64, usize)>, TransformError>;
pub fn resample_to_grid(dataset: &DataSet, field_name: &str, dims: [usize; 3]) -> Result<DataSet, TransformError>;

// Flow diagnostics, glyphs, lines, and advection
pub const MAX_STREAMLINE_POINTS: usize = 4_000_000;
pub fn flow_diagnostics(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn vorticity(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn vorticity_magnitude(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn divergence(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn q_criterion(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn lambda2(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn swirling_strength(dataset: &DataSet, velocity_field: &str) -> Result<DataSet, TransformError>;
pub fn streamlines(dataset: &DataSet, field_name: &str, seeds: &[[f64; 3]], step: f64, max_steps: usize) -> Result<DataSet, TransformError>;
pub fn streamlines_adaptive(dataset: &DataSet, field_name: &str, seeds: &[[f64; 3]], initial_step: f64, min_step: f64, max_step: f64, tolerance: f64, max_steps: usize) -> Result<DataSet, TransformError>;
pub fn hyperstreamlines(dataset: &DataSet, field_name: &str, seeds: &[[f64; 3]], step: f64, max_steps: usize) -> Result<DataSet, TransformError>;
pub fn lic(dataset: &DataSet, field_name: &str, step: f64, half_steps: usize) -> Result<DataSet, TransformError>;
pub fn ftle(series: &TimeSeries, field_name: &str, start_time: f64, end_time: f64, substeps: usize) -> Result<DataSet, TransformError>;
pub fn particle_frames(series: &TimeSeries, field_name: &str, seeds: &[[f64; 3]], options: &ParticleOptions) -> Result<TimeSeries, TransformError>;
pub fn streak_frames(series: &TimeSeries, field_name: &str, emitters: &[[f64; 3]], options: &StreakOptions) -> Result<TimeSeries, TransformError>;
pub fn glyphs(dataset: &DataSet, field_name: &str, scale: f64, kind: GlyphKind) -> Result<DataSet, TransformError>;
pub fn solid_arrows(dataset: &DataSet, field_name: &str, scale: f64, sides: usize) -> Result<DataSet, TransformError>;
pub fn tensor_glyphs(dataset: &DataSet, field_name: &str, scale: f64) -> Result<DataSet, TransformError>;
pub fn streamtubes(lines: &DataSet, radius: f64, sides: usize) -> Result<DataSet, TransformError>;
pub fn stream_ribbons(lines: &DataSet, width: f64) -> Result<DataSet, TransformError>;
pub fn dashed_lines(lines: &DataSet, dash_length: f64, gap_length: f64, phase: f64) -> Result<DataSet, TransformError>;

// Surface & mesh utility filters + interchange I/O
pub fn surface_normals(dataset: &DataSet) -> Result<DataSet, TransformError>;
pub fn feature_edges(dataset: &DataSet, angle_degrees: f64) -> Result<DataSet, TransformError>;
pub fn decimate(dataset: &DataSet, cell_size: f64) -> Result<DataSet, TransformError>;
pub fn smooth(dataset: &DataSet, iterations: usize, lambda: f64) -> Result<DataSet, TransformError>;
pub fn transform_dataset(dataset: &DataSet, matrix: [[f64; 4]; 4]) -> Result<DataSet, TransformError>;
pub fn append_datasets(a: &DataSet, b: &DataSet) -> Result<DataSet, TransformError>;
pub fn delaunay_2d(positions: &[[f64; 3]]) -> Result<DataSet, TransformError>;
pub fn convex_hull(positions: &[[f64; 3]]) -> Result<DataSet, TransformError>;

pub struct VtuReadLimits {
    pub max_input_bytes: usize,    // 64 MiB
    pub max_array_bytes: usize,    // 32 MiB
    pub max_decoded_bytes: usize,  // 128 MiB
    pub max_arrays: usize,         // 4096
    pub max_blocks: usize,         // 65_536
}
pub fn read_vtk(text: &str) -> Result<DataSet, String>;
pub fn write_vtk(dataset: &DataSet) -> String;
pub fn read_vtu_bytes_with_limits(bytes: &[u8], limits: VtuReadLimits) -> Result<DataSet, VtuError>;
pub fn write_vtu(dataset: &DataSet) -> String;
pub fn write_vtu_appended(dataset: &DataSet) -> Vec<u8>;
pub fn write_vtu_compressed(dataset: &DataSet) -> String;
pub fn read_xdmf(xml: &str, resolve: impl Fn(&str) -> Option<Vec<u8>>) -> Result<DataSet, String>;
pub fn write_xdmf(dataset: &DataSet) -> XdmfBundle;
pub fn read_pvd(xml: &str, resolve: impl Fn(&str) -> Option<Vec<u8>>) -> Result<TimeSeries, String>;
pub fn read_stl(bytes: &[u8]) -> Result<DataSet, String>;
pub fn read_obj(text: &str) -> Result<DataSet, String>;
pub fn read_ply(text: &str) -> Result<DataSet, String>;

// Optional `gpu` feature
#[cfg(feature = "gpu")]
pub mod gpu {
    pub const GRADIENT_WGSL: &str;
    pub const POINT_DIAGNOSTICS_WGSL: &str;
    pub const TET_GEOMETRY_WGSL: &str;
    pub const TET_JACOBIAN_WGSL: &str;
    pub const POINT_REDUCE_WGSL: &str;
    pub enum GpuError { NoAdapter, Device(String), Readback(String), TooLarge(String) }
    pub struct FlowOutputs { pub vorticity: bool, pub q: bool, pub divergence: bool }
    pub struct GpuFlow { pub backend: String, /* private device/pipelines/scratch */ }
    pub struct PreparedFlow { /* geometry + CSR adjacency uploaded once */ }
    pub async fn read_f32_buffer_async(device: &wgpu::Device, buffer: &wgpu::Buffer, count: usize) -> Result<Vec<f32>, GpuError>;
}
#[cfg(feature = "gpu")]
pub fn threshold_gpu(gpu: &gpu::GpuFlow, dataset: &DataSet, field_name: &str, association: Association, lower: f64, upper: f64, mode: ThresholdMode) -> Result<DataSet, TransformError>;
```

## 3D scene, software/GPU rendering, and GPUI element contract (`gpui-scene3d`) { #scene3d-contract }

`crates/gpui-scene3d` (`publish = false`, `#![forbid(unsafe_code)]`, `default = []`, optional `png`, `mp4`, `gpu`, `gpui`, `gpui-gpu`) renders `gpui_mesh::DataSet` actors through deterministic software rasterization, tetrahedral volume raycasting, resident `wgpu` pipelines, and a retained GPU-accelerated User Interface ([GPUI](#glossary-gpui)) `SceneElement`. Feature matrices and WebGPU Shading Language ([WGSL](#glossary-wgsl)) shader contracts appear in [Annex A](#annex-a-features) and [Annex B](#annex-b-shaders).

```rust
pub struct RenderLimits { pub max_dimension: u32, pub max_frame_bytes: u64 }            // default: 16_384, 64 MiB
pub struct GpuUploadLimits { pub max_resource_bytes: u64, pub max_primitive_staging_bytes: u64 } // default: 256 MiB, 4 MiB
pub const MAX_CLIP_PLANES: usize = 6;
pub const SCENE_UNIFORM_VERSION: u32 = 5;
pub const SCENE_UNIFORM_SIZE: usize = 224;
pub const LUT_TEXEL_COUNT_HDR: usize = 1024;

pub struct Camera { pub target: [f64; 3], pub azimuth: f32, pub elevation: f32, pub distance: f32, pub projection: Projection, pub near: f32, pub far: f32 }
pub struct ClipPlane { pub origin: [f64; 3], pub normal: [f64; 3] }
pub struct ClipBox { pub min: [f64; 3], pub max: [f64; 3] }
pub struct Actor { /* dataset, field, transfer, color, visible, wireframe, opacity, clip_planes, curvilinear_subdivisions, phasor_field, harmonic_displacement_fields, harmonic_params */ }
pub struct Scene { pub actors: Vec<Actor>, pub background: [f32; 4], pub annotations: Vec<Annotation>, pub surface_limits: SurfaceExtractionLimits, pub gpu_upload_limits: GpuUploadLimits }

pub fn prepare_chunks(actor: &Actor, max_triangles: usize) -> Result<Vec<GpuChunk>, SceneError>;
pub fn prepare_chunks_with_limits(actor: &Actor, max_triangles: usize, limits: SurfaceExtractionLimits) -> Result<Vec<GpuChunk>, SceneError>;
pub fn render(scene: &Scene, camera: &Camera, width: u32, height: u32) -> Result<Frame, SceneError>;
pub fn render_with_limits(scene: &Scene, camera: &Camera, width: u32, height: u32, limits: RenderLimits) -> Result<Frame, SceneError>;
pub fn render_into(scene: &Scene, camera: &Camera, width: u32, height: u32, rgba: &mut Vec<u8>, depth: &mut Vec<f32>) -> Result<(), SceneError>;
pub fn render_into_with_limits(scene: &Scene, camera: &Camera, width: u32, height: u32, limits: RenderLimits, rgba: &mut Vec<u8>, depth: &mut Vec<f32>) -> Result<(), SceneError>;

pub struct VolumeOptions { pub step_fraction: f64, pub clip_planes: Vec<ClipPlane>, pub background: [f32; 4], pub sample_budget: Option<u64> }
pub struct VolumeRenderer { /* retained CSR TetGrid + 8x8x8 macro-grid */ }
pub fn raycast_volume(dataset: &DataSet, field_name: &str, transfer: &TransferFunction, camera: &Camera, width: u32, height: u32, options: &VolumeOptions) -> Result<Frame, SceneError>;

pub struct Player { pub time: f64, pub playing: bool, pub speed: f64, pub looping: bool }
pub const MAX_COLLECT_FRAMES: usize = 128;
pub const MAX_COLLECT_BYTES: usize = 64 * 1024 * 1024;
#[cfg(feature = "png")]
pub fn write_png_sequence(frames: impl IntoIterator<Item = TimedFrame>, sink: impl FnMut(String, Vec<u8>) -> Result<(), MovieError>) -> Result<usize, MovieError>;
#[cfg(all(feature = "mp4", not(target_family = "wasm")))]
pub fn mux_mp4_to(frames: impl IntoIterator<Item = TimedFrame>, fps: f64, out: impl std::io::Write + Send) -> Result<(), MovieError>;

#[cfg(feature = "gpu")]
pub struct GpuRenderer { /* upload, sync, sync_with_budget, create_target_with_limits, render, encode, encode_to_views, upload_marching_tets_volume, render_marching_tets, upload_glyphs, render_glyphs, upload_radiation_balloon, render_radiation_balloon; non-wasm: new, read_rgba, pick_pixel, dispatch_lic_2d */ }

#[cfg(feature = "gpui")]
pub struct SceneElement { /* new, id, on_pick, colorbar_handles, on_range_change, interactive, pick_at_normalized */ }
```

---

## Annex A: Crate feature matrix { #annex-a-features }

| Crate | Feature | Implied dependencies / features | WASM status |
| :--- | :--- | :--- | :--- |
| `gpui-mesh` | `default` | `thiserror` only | Identical native and `wasm32` |
| `gpui-dataset-transformation` | `default` | `gpui-mesh`, `flate2`, `delaunator`, `smallvec`, `thiserror` | Identical native and `wasm32` (sequential on WASM) |
| `gpui-dataset-transformation` | `gpu` | `wgpu`, `bytemuck`, `pollster` | Compiles on `wasm32`; blocking calls return `GpuError`, async `new_async` / `read_f32_buffer_async` supported |
| `gpui-scene3d` | `default` | `gpui-mesh`, `smallvec`, `thiserror` | Identical native and `wasm32` |
| `gpui-scene3d` | `png` | `image` | Identical native and `wasm32` |
| `gpui-scene3d` | `mp4` | `png` + runtime `ffmpeg` subprocess | Native-only (`cfg(not(target_family = "wasm"))`) |
| `gpui-scene3d` | `gpu` | `wgpu`, `bytemuck`, `pollster`, `web-time` | `new_async` + `from_shared_device` + `encode*` on `wasm32`; `new`, `read_rgba`, `pick_pixel`, `dispatch_lic_2d` native-only |
| `gpui-scene3d` | `gpui` | `gpui`, `image` | Works on native and `wasm32` via software `RenderImage` fallback |
| `gpui-scene3d` | `gpui-gpu` | `gpui`, `gpu`, `gpui_wgpu` | Uses host `WgpuCustomDraw` when available, else software fallback |

## Annex B: Normative WGSL shader catalog { #annex-b-shaders }

| Constant | Crate / file | Pipeline stage | Uniform / storage ABI notes |
| :--- | :--- | :--- | :--- |
| `GRADIENT_WGSL` | `gpui-dataset-transformation/src/gpu.rs` | Compute `@workgroup_size(64)` | Per-tet `f32` velocity Jacobian (`positions`, `velocities` with `.w` validity, `tets` -> `jacobians`, `volumes`) with 2D `grid_stride`. |
| `TET_GEOMETRY_WGSL`, `TET_JACOBIAN_WGSL`, `POINT_REDUCE_WGSL` | `crates/gpui-dataset-transformation/src/gpu.rs` | Compute | Three-stage resident `PreparedFlow` pipeline caching tet inverses and CSR point adjacency on GPU. |
| `CLASSIFY_WGSL`, `SCAN_WGSL`, `SCAN_TOTALS_WGSL`, `SCATTER_WGSL` | `crates/gpui-dataset-transformation/src/gpu_threshold.rs` | Compute (`64` / `256`) | Blocked exclusive Hillis-Steele scan (`4096` cells/workgroup) + compacted cell index scatter matching CPU `threshold`. |
| `SURFACE_WGSL` | `crates/gpui-scene3d/src/shaders.rs` | Render (`vs_main`, `vs_interleaved`, `vs_primitive`, `vs_point`, `vs_phasor`, `fs_main`, `fs_phasor`) | `SceneUniforms` v5 (`224` bytes): `view_proj`, `scalar_range`, `clip_equations[6]`, `clip_count`, `viewport`, `phasor_params`, `phasor_ref` + 1D LUT texture/sampler. |
| `MARCHING_TETS_WGSL` | `crates/gpui-scene3d/src/marching_tets.rs` | Compute `@workgroup_size(64)` | Plane slice / scalar isosurface extraction into `OutVertex` + `DrawIndexedIndirectArgs` with `atomicLoad`/`atomicSub` `max_vertices` clamping and non-finite scalar skip. |
| `PICKING_ID_WGSL` | `crates/gpui-scene3d/src/picking.rs` | Render (`vs_pick`, `fs_pick`) | 1x1 `R32Uint` ID buffer encoding `prim_id + 1` (`0` = background). |
| `GLYPH_WGSL`, `LIC_WGSL`, `BALLOON_WGSL` | `crates/gpui-scene3d/src/acoustic_visuals.rs` | Render / Compute `@workgroup_size(8, 8)` | Instanced complex intensity glyphs, 2D GPU LIC advection, and `[n_angles, n_freqs]` `R32Float` radiation balloon vertex displacement. |

## Annex C: Glossary and acronyms { #annex-c-glossary }

| Term | Definition | Introduced in |
| :--- | :--- | :--- |
| <a id="glossary-amr"></a>**AMR** | Adaptive Mesh Refinement, represented as multi-level patch assemblies in `gpui_mesh::CompositeDataSet`. | [Mesh data model contract (`gpui-mesh`)](#mesh-contract) |
| <a id="glossary-gpui"></a>**GPUI** | GPU-accelerated User Interface framework vendored in `sotf-3rdparties`. | [3D scene, software/GPU rendering, and GPUI element contract (`gpui-scene3d`)](#scene3d-contract) |
| <a id="glossary-vtk"></a>**VTK** | Visualization Toolkit, whose cell topology and file formats define the data model of `gpui-mesh` and `gpui-dataset-transformation`. | [Mesh data model contract (`gpui-mesh`)](#mesh-contract) |
| <a id="glossary-wgsl"></a>**WGSL** | WebGPU Shading Language used across portable `wgpu` compute and render pipelines in Partition `006`. | [3D scene, software/GPU rendering, and GPUI element contract (`gpui-scene3d`)](#scene3d-contract) |
