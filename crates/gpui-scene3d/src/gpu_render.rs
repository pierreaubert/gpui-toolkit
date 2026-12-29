//! GPU-resident surface rendering through wgpu.
//!
//! A [`GpuScene`] uploads every actor's prepared chunks (positions,
//! normals, scalars, indices) and colour LUT once. Afterwards, drawing a
//! frame only rewrites the 192-byte per-actor uniform block (camera and
//! clip planes): geometry never returns to the CPU. Hosts present the
//! target texture themselves (surface or GPUI custom draw); the native
//! `read_rgba` method exists only for headless QA and movie export.
//!
//! Transparency uses sorted source-over blending, exactly like the CPU
//! rasterizer: opaque geometry is z-buffered, transparent actors draw
//! afterwards back-to-front by bounds-centre distance with depth writes
//! off. Sorted transparency remains an approximation for intersecting
//! surfaces — intersecting translucent triangles may blend in the
//! wrong order where they cross (see
//! `docs/decisions/2026-11-13-transparency-and-gpu-budget.md`).

// Rust guideline compliant 2026-02-21

#[cfg(not(target_family = "wasm"))]
use crate::Frame;
use crate::camera::Camera;
use crate::retained::SceneRevision;
use crate::scene::Scene;
use crate::shaders::{
    HarmonicUniformParams, PackedClipPlanes, SCENE_UNIFORM_SIZE, SURFACE_WGSL, packed_clip_planes,
    scene_uniform_block_with_equations, set_harmonic_params,
};
use crate::{RenderLimits, SceneError};
use std::sync::{Arc, OnceLock};
use wgpu::util::DeviceExt;

/// Failures reported by the GPU renderer.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum GpuRenderError {
    /// No GPU adapter is available on this machine.
    #[error("no wgpu adapter available")]
    NoAdapter,
    /// The device could not be created.
    #[error("wgpu device request failed: {0}")]
    Device(String),
    /// The renderer/readback requires an RGBA8 or BGRA8 color format.
    #[error("unsupported scene color format: {0:?}")]
    UnsupportedFormat(wgpu::TextureFormat),
    /// The requested scene feature has no implementation in this backend.
    #[error("unsupported GPU scene feature: {0}")]
    UnsupportedFeature(&'static str),
    /// Scene preparation failed.
    #[error(transparent)]
    Scene(#[from] SceneError),
}

struct GpuChunkBuffers {
    /// Rebased-space AABB [`min_xyz`, `max_xyz`] for frustum culling.
    bounds: [[f32; 3]; 2],
    vertices: [wgpu::Buffer; 3],
    /// Spare scalar vertex buffer for zero-allocation ping-pong updates on
    /// scalar animation frames while preserving already-encoded passes.
    scalar_spare: Option<wgpu::Buffer>,
    phasor: Option<[wgpu::Buffer; 3]>,
    pick_vertices: wgpu::Buffer,
    index: wgpu::Buffer,
    index_count: u32,
    edges: Option<(wgpu::Buffer, u32)>,
}

#[derive(Clone, Copy)]
enum PrimitiveKind {
    Line,
    Point,
}

struct GpuPrimitiveBuffer {
    vertices: wgpu::Buffer,
    count: u32,
    kind: PrimitiveKind,
}

fn primitive_capacity(limit: u64, arity: usize) -> Result<usize, SceneError> {
    let stride = arity as u64 * 16;
    let capacity = usize::try_from(limit / stride)
        .unwrap_or(usize::MAX)
        .min(crate::prepare::DEFAULT_MAX_TRIANGLES)
        .min(u32::MAX as usize / arity);
    if capacity == 0 {
        return Err(SceneError::ResourceLimit {
            resource: "GPU primitive buffer bytes",
            requested: stride,
            limit,
        });
    }
    Ok(capacity)
}

fn buffer_bytes(elements: usize, limit: u64, resource: &'static str) -> Result<u64, SceneError> {
    // Prepared attributes and indices are all 32-bit elements.
    let bytes = (elements as u64)
        .checked_mul(4)
        .ok_or(SceneError::ResourceLimit {
            resource,
            requested: u64::MAX,
            limit,
        })?;
    if bytes > limit {
        return Err(SceneError::ResourceLimit {
            resource,
            requested: bytes,
            limit,
        });
    }
    Ok(bytes)
}

fn index_count(elements: usize, resource: &'static str) -> Result<u32, SceneError> {
    u32::try_from(elements).map_err(|_| SceneError::ResourceLimit {
        resource,
        requested: elements as u64,
        limit: u64::from(u32::MAX),
    })
}

fn chunk_layout_counts(
    positions: usize,
    normals: usize,
    scalars: usize,
    phasors: usize,
    disp_re: usize,
    disp_im: usize,
    indices: usize,
    edges: usize,
    limit: u64,
) -> Result<(u32, u32, u64), SceneError> {
    let count = index_count(indices, "GPU triangle index count")?;
    let edge_count = index_count(edges, "GPU wireframe index count")?;
    let mut bytes = 0u64;
    for (elements, resource) in [
        (positions, "GPU position buffer bytes"),
        (normals, "GPU normal buffer bytes"),
        (scalars, "GPU scalar buffer bytes"),
        (phasors, "GPU phasor buffer bytes"),
        (disp_re, "GPU displacement real buffer bytes"),
        (disp_im, "GPU displacement imag buffer bytes"),
        (indices, "GPU triangle buffer bytes"),
        (edges, "GPU wireframe buffer bytes"),
    ] {
        bytes = bytes
            .checked_add(buffer_bytes(elements, limit, resource)?)
            .ok_or(SceneError::ResourceLimit {
                resource: "GPU chunk byte sum overflow",
                requested: u64::MAX,
                limit: u64::MAX,
            })?;
    }
    Ok((count, edge_count, bytes))
}

#[cfg(all(test, not(target_family = "wasm")))]
fn chunk_layout(chunk: &crate::GpuChunk, limit: u64) -> Result<(u32, u32, u64), SceneError> {
    chunk_layout_counts(
        chunk.positions.len(),
        chunk.normals.len(),
        chunk.scalars.len(),
        chunk.phasors.len(),
        chunk.disp_re.len(),
        chunk.disp_im.len(),
        chunk.indices.len(),
        chunk.edges.len(),
        limit,
    )
}

fn retained_chunk_layout(
    chunk: &crate::retained::RetainedChunk,
    limit: u64,
) -> Result<(u32, u32, u64), SceneError> {
    chunk_layout_counts(
        chunk.positions.len(),
        chunk.normals.len(),
        chunk.scalars.len(),
        chunk.phasors.len(),
        chunk.disp_re.len(),
        chunk.disp_im.len(),
        chunk.indices.len(),
        chunk.edges.len(),
        limit,
    )
}

const ACTOR_MATERIAL_BYTES: u64 = 256 * 4 + SCENE_UNIFORM_SIZE as u64;

/// Maximum retained LUT texture + bind-group slots per actor for ring-buffer
/// material updates without per-frame texture/bind-group allocations while
/// keeping up to `LUT_RING_LEN` encoded revisions immutable in one submission.
const LUT_RING_LEN: usize = 4;

struct UploadPlan {
    geometry_bytes: u64,
    resource_bytes: u64,
    actor_geometry: Vec<u64>,
}

fn checked_resource_sum(current: u64, additional: u64, limit: u64) -> Result<u64, SceneError> {
    let requested = current
        .checked_add(additional)
        .ok_or(SceneError::ResourceLimit {
            resource: "GPU upload resource bytes",
            requested: u64::MAX,
            limit,
        })?;
    if requested > limit {
        return Err(SceneError::ResourceLimit {
            resource: "GPU upload resource bytes",
            requested,
            limit,
        });
    }
    Ok(requested)
}

fn chunk_bounds(positions: &[f32]) -> [[f32; 3]; 2] {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for vertex in positions.as_chunks::<3>().0 {
        for axis in 0..3 {
            min[axis] = min[axis].min(vertex[axis]);
            max[axis] = max[axis].max(vertex[axis]);
        }
    }
    if !min[0].is_finite() {
        return [[0.0; 3], [0.0; 3]];
    }
    [min, max]
}

/// Derives rebased-space AABB in O(1) from the chunk's world-space bounds and
/// rebase origin, avoiding a linear scan over all vertex floats during upload.
fn rebased_chunk_bounds(chunk: &crate::retained::RetainedChunk) -> [[f32; 3]; 2] {
    if let Some(bounds) = chunk.bounds {
        let min = std::array::from_fn(|axis| (bounds.min[axis] - chunk.origin[axis]) as f32);
        let max = std::array::from_fn(|axis| (bounds.max[axis] - chunk.origin[axis]) as f32);
        if min.iter().chain(&max).all(|v| v.is_finite()) {
            return [min, max];
        }
    }
    chunk_bounds(&chunk.positions)
}

/// Whether an AABB is fully outside the clip frustum of a column-major
/// view-projection matrix (wgpu clip depth `0..=w`).
fn frustum_culls(view_projection: &[f32; 16], bounds: [[f32; 3]; 2]) -> bool {
    let row = |r: usize| {
        [
            view_projection[r],
            view_projection[4 + r],
            view_projection[8 + r],
            view_projection[12 + r],
        ]
    };
    let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
    let add = |a: [f32; 4], b: [f32; 4]| [a[0] + b[0], a[1] + b[1], a[2] + b[2], a[3] + b[3]];
    let sub = |a: [f32; 4], b: [f32; 4]| [a[0] - b[0], a[1] - b[1], a[2] - b[2], a[3] - b[3]];
    let planes = [
        add(r3, r0),
        sub(r3, r0),
        add(r3, r1),
        sub(r3, r1),
        r2,
        sub(r3, r2),
    ];
    planes.iter().any(|plane| {
        // Positive vertex: farthest corner along the plane normal.
        let p = [
            if plane[0] >= 0.0 {
                bounds[1][0]
            } else {
                bounds[0][0]
            },
            if plane[1] >= 0.0 {
                bounds[1][1]
            } else {
                bounds[0][1]
            },
            if plane[2] >= 0.0 {
                bounds[1][2]
            } else {
                bounds[0][2]
            },
        ];
        plane[0] * p[0] + plane[1] * p[1] + plane[2] * p[2] + plane[3] < 0.0
    })
}

fn upload_plan(
    prepared: &crate::PreparedScene,
    buffer_limit: u64,
    lut_width_limit: u32,
    limits: crate::GpuUploadLimits,
    previous_bytes: u64,
) -> Result<UploadPlan, SceneError> {
    let mut plan = UploadPlan {
        geometry_bytes: 0,
        resource_bytes: 0,
        actor_geometry: Vec::new(),
    };
    let mut live = checked_resource_sum(previous_bytes, 0, limits.max_resource_bytes)?;
    for geometry in prepared.actors.iter().flatten() {
        let previous_geometry_bytes = plan.geometry_bytes;
        if SCENE_UNIFORM_SIZE as u64 > buffer_limit {
            return Err(SceneError::ResourceLimit {
                resource: "GPU material uniform buffer bytes",
                requested: SCENE_UNIFORM_SIZE as u64,
                limit: buffer_limit,
            });
        }
        if lut_width_limit < crate::transfer::LUT_TEXEL_COUNT_HDR as u32 {
            return Err(SceneError::ResourceLimit {
                resource: "GPU material LUT width",
                requested: crate::transfer::LUT_TEXEL_COUNT_HDR as u64,
                limit: u64::from(lut_width_limit),
            });
        }
        // Upload currently creates independent buffers/materials for each actor,
        // even when CPU preparation shares a geometry allocation.
        live = checked_resource_sum(live, ACTOR_MATERIAL_BYTES, limits.max_resource_bytes)?;
        plan.resource_bytes += ACTOR_MATERIAL_BYTES;
        for chunk in &geometry.chunks {
            if chunk.indices.is_empty() {
                continue;
            }
            let (_, _, bytes) = retained_chunk_layout(chunk, buffer_limit)?;
            live = checked_resource_sum(live, bytes, limits.max_resource_bytes)?;
            plan.resource_bytes += bytes;
            plan.geometry_bytes += bytes;
        }
        for (ids, arity) in [
            (&geometry.primitives.lines, 2usize),
            (&geometry.primitives.points, 1),
        ] {
            if ids.is_empty() {
                continue;
            }
            primitive_capacity(buffer_limit.min(limits.max_primitive_staging_bytes), arity)?;
            let bytes = (ids.len() as u64).checked_mul(arity as u64 * 16).ok_or(
                SceneError::ResourceLimit {
                    resource: "GPU upload resource bytes",
                    requested: u64::MAX,
                    limit: limits.max_resource_bytes,
                },
            )?;
            live = checked_resource_sum(live, bytes, limits.max_resource_bytes)?;
            plan.resource_bytes += bytes;
            plan.geometry_bytes += bytes;
        }
        plan.actor_geometry
            .push(plan.geometry_bytes - previous_geometry_bytes);
    }
    Ok(plan)
}

struct GpuActor {
    chunks: Vec<GpuChunkBuffers>,
    primitives: Vec<GpuPrimitiveBuffer>,
    uniform: wgpu::Buffer,
    /// Ring of `(lut_texture, bind_group)` pairs grown lazily up to
    /// [`LUT_RING_LEN`] and reused via `queue.write_texture`.
    lut_ring: Vec<(wgpu::Texture, wgpu::BindGroup)>,
    lut_slot: usize,
    scalar_range: [f32; 2],
    scalar_transport: crate::scalar::ScalarTransport,
    opacity: f32,
    clip_planes: Vec<crate::scene::ClipPlane>,
    clip_coefficients: PackedClipPlanes,
    origin: [f64; 3],
    transparent: bool,
    distance: f64,
    view_projection: [f32; 16],
    transfer: Option<crate::TransferFunction>,
    color: [f32; 4],
    harmonic_params: HarmonicUniformParams,
}

impl GpuActor {
    #[inline]
    fn active_bind_group(&self) -> &wgpu::BindGroup {
        &self.lut_ring[self.lut_slot].1
    }
}

/// A scene whose geometry lives entirely in GPU buffers.
pub struct GpuScene {
    actors: Vec<GpuActor>,
    background: [f32; 4],
    /// Total bytes of uploaded geometry (positions, normals, scalars,
    /// triangle/edge indices) — proof of residency for diagnostics.
    pub geometry_bytes: u64,
    // Authoritative accounting is private: the legacy public diagnostic counter
    // can be changed by callers and must not control memory admission.
    resource_bytes: u64,
    order: Vec<usize>,
    prepared: SceneRevision,
    pending: Option<Box<PendingUpload>>,
}

/// One in-progress budgeted upload: prepared geometry waiting to be
/// paged into GPU buffers across several `sync_with_budget` calls.
struct PendingUpload {
    prepared: std::sync::Arc<crate::PreparedScene>,
    visible: Vec<(usize, u64)>,
    next: usize,
    resource_bytes: u64,
    geometry_bytes: u64,
    /// Whether the previous scene has been replaced yet. Until the
    /// first staged batch succeeds, the old uploaded scene stays
    /// intact so a rejected update changes nothing.
    committed: bool,
}

impl GpuScene {
    /// Whether a budgeted incremental upload has finished paging in
    /// every actor. While incomplete, rendering shows the actors
    /// uploaded so far.
    #[must_use]
    pub fn upload_complete(&self) -> bool {
        self.pending.is_none()
    }

    /// Requested geometry/material storage retained by this uploaded scene.
    ///
    /// Excludes targets, pipelines, driver overhead and externally retained
    /// resources. See [`crate::GpuUploadLimits`] for the accounting scope.
    #[must_use]
    pub fn resource_bytes(&self) -> u64 {
        self.resource_bytes
    }
}

/// An offscreen render target owned by the renderer.
pub struct GpuTarget {
    #[cfg(not(target_family = "wasm"))]
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    #[cfg(not(target_family = "wasm"))]
    limits: RenderLimits,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

impl GpuTarget {
    /// Sampleable premultiplied color view, for GPU-only host compositing.
    #[must_use]
    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.color_view
    }

    /// `Depth32Float` attachment view matching [`Self::color_view`].
    #[must_use]
    pub fn depth_view(&self) -> &wgpu::TextureView {
        &self.depth_view
    }
}

/// Caller-owned attachments for encoding a scene in a host command stream.
#[derive(Debug)]
pub struct GpuAttachments<'a> {
    /// Color view matching the renderer's format.
    pub color: &'a wgpu::TextureView,
    /// `Depth32Float` view with the same physical dimensions.
    pub depth: &'a wgpu::TextureView,
    /// Physical target width and height.
    pub size: [u32; 2],
    /// Whether the host preserves or clears existing color content.
    pub load: wgpu::LoadOp<wgpu::Color>,
}

/// Cumulative GPU activity counters for a renderer (Phase A contract):
/// topology uploads, scalar-only replacements, material (LUT) uploads,
/// uniform writes, readback bytes, device-wait time, draw/cull counts,
/// and in-flight submissions. Hosts use these to prove residency
/// instead of inferring it from timing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuStats {
    /// Full geometry uploads (topology revisions).
    pub uploads: u64,
    /// Scalar-buffer-only replacements (field revisions).
    pub scalar_replacements: u64,
    /// Colour LUT creations (material revisions).
    pub material_uploads: u64,
    /// Bytes created through buffer initialization.
    pub upload_bytes: u64,
    /// Bytes copied back to the CPU by `read_rgba`.
    pub readback_bytes: u64,
    /// Nanoseconds spent in `device.poll(Wait)` readback waits.
    pub wait_ns: u64,
    /// Uniform staging buffers written by `encode` (camera revisions).
    pub uniform_writes: u64,
    /// Chunks drawn across encoded frames.
    pub chunks_drawn: u64,
    /// Chunks skipped by frustum culling.
    pub chunks_culled: u64,
    /// Peak submissions in flight (submitted, not yet completed).
    pub max_in_flight: u64,
}

#[derive(Debug, Default)]
struct GpuStatsInner {
    stats: std::sync::Mutex<GpuStats>,
    in_flight: std::sync::atomic::AtomicU64,
}

impl GpuStatsInner {
    fn update(&self, f: impl FnOnce(&mut GpuStats)) {
        f(&mut self.stats.lock().expect("gpu stats lock"));
    }
    fn snapshot(&self) -> GpuStats {
        *self.stats.lock().expect("gpu stats lock")
    }
}

/// Pooled uniform staging ring buffer + CPU scratch bytes, reused across
/// frames via `queue.write_buffer` at advancing offsets so multi-pass encodes
/// within a single host submission stay isolated without per-frame buffer
/// allocation.
#[derive(Default)]
struct UniformStagingPool {
    buffer: Option<wgpu::Buffer>,
    capacity: u64,
    offset: u64,
    scratch: Vec<u8>,
}

/// wgpu surface renderer: one device, pipelines per colour format.
pub struct GpuRenderer {
    stats: std::sync::Arc<GpuStatsInner>,
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipeline_opaque: wgpu::RenderPipeline,
    pipeline_transparent: wgpu::RenderPipeline,
    pipeline_wireframe: wgpu::RenderPipeline,
    line_pipelines: OnceLock<[wgpu::RenderPipeline; 2]>,
    point_pipelines: OnceLock<[wgpu::RenderPipeline; 2]>,
    phasor_pipelines: OnceLock<[wgpu::RenderPipeline; 2]>,
    marching_tets_compute: OnceLock<(wgpu::ComputePipeline, wgpu::BindGroupLayout)>,
    marching_tets_render: OnceLock<wgpu::RenderPipeline>,
    pick_pipeline: OnceLock<(wgpu::RenderPipeline, wgpu::BindGroupLayout)>,
    glyph_pipeline: OnceLock<(wgpu::RenderPipeline, wgpu::BindGroupLayout)>,
    lic_pipeline: OnceLock<(wgpu::ComputePipeline, wgpu::BindGroupLayout)>,
    balloon_pipeline: OnceLock<(wgpu::RenderPipeline, wgpu::BindGroupLayout)>,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    uniform_staging: std::sync::Mutex<UniformStagingPool>,
    #[cfg(not(target_family = "wasm"))]
    readback_buffer: std::sync::Mutex<Option<wgpu::Buffer>>,
}

/// GPU-resident volume slice / isosurface compute + indirect draw resource (`MARCHING_TETS_WGSL`).
pub struct GpuVolumeSlice {
    compute_uniforms: wgpu::Buffer,
    indirect_args: wgpu::Buffer,
    out_vertices: wgpu::Buffer,
    out_indices: wgpu::Buffer,
    compute_bind_group: wgpu::BindGroup,
    surface_uniforms: wgpu::Buffer,
    _lut: wgpu::Texture,
    surface_bind_group: wgpu::BindGroup,
    tet_count: u32,
    max_vertices: u32,
    scalar_range: [f32; 2],
    center: [f64; 3],
}

/// One instanced oscillating intensity/velocity arrow glyph (`GLYPH_WGSL`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlyphInstanceData {
    /// Arrow base position in world coordinates [m].
    pub origin: [f32; 3],
    /// Real part of complex vector field.
    pub vec_re: [f32; 3],
    /// Imaginary part of complex vector field.
    pub vec_im: [f32; 3],
    /// RGBA glyph color.
    pub color: [f32; 4],
}

/// GPU-resident instanced vector glyph buffer set (`GLYPH_WGSL`).
pub struct GpuGlyphSet {
    unit_vertices: wgpu::Buffer,
    unit_indices: wgpu::Buffer,
    unit_index_count: u32,
    instances: wgpu::Buffer,
    instance_count: u32,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// GPU-resident 3D radiation balloon backed by an `[n_angles, n_freqs]` `R32Float` storage texture.
pub struct GpuRadiationBalloon {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    _spl_table: wgpu::Texture,
    _lut: wgpu::Texture,
    uniforms: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    center: [f64; 3],
    min_radius: f32,
    max_radius: f32,
    floor_db: f32,
    dynamic_span_db: f32,
    scalar_range: [f32; 2],
    n_angles: u32,
    n_freqs: u32,
}

/// Computes `(gx, gy)` compute workgroup counts for 2D marching-tets dispatch
/// so meshes exceeding `65_535 * 64 = 4_194_240` tetrahedra fit within the
/// WebGPU/Metal per-dimension `65_535` workgroup limit.
pub(crate) fn marching_tets_dispatch_groups(tet_count: u32) -> (u32, u32) {
    const MAX_WORKGROUPS_PER_DIM: u32 = 65_535;
    if tet_count == 0 {
        return (0, 0);
    }
    let groups = tet_count.div_ceil(64);
    let gx = groups.min(MAX_WORKGROUPS_PER_DIM);
    let gy = groups.div_ceil(MAX_WORKGROUPS_PER_DIM);
    (gx, gy)
}

impl GpuRenderer {
    /// Creates a renderer for `format` (the surface or target format).
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported color formats, unavailable adapters,
    /// or device initialization failure.
    #[cfg(not(target_family = "wasm"))]
    pub fn new(format: wgpu::TextureFormat) -> Result<Self, GpuRenderError> {
        pollster::block_on(Self::new_async(format, wgpu::PowerPreference::LowPower))
    }

    /// Initializes a standalone device without blocking a platform event loop.
    ///
    /// Interactive hosts should use `from_shared_device` to share presentation
    /// resources. The power preference is explicit for standalone/offline use.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported formats, missing adapters or device failure.
    pub async fn new_async(
        format: wgpu::TextureFormat,
        power_preference: wgpu::PowerPreference,
    ) -> Result<Self, GpuRenderError> {
        validate_format(format)?;
        #[cfg(not(target_family = "wasm"))]
        let backends = wgpu::Backends::PRIMARY;
        #[cfg(target_family = "wasm")]
        let backends = wgpu::Backends::BROWSER_WEBGPU;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference,
                compatible_surface: None,
                ..Default::default()
            })
            .await
            .map_err(|_| GpuRenderError::NoAdapter)?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("gpui-scene3d renderer"),
                ..Default::default()
            })
            .await
            .map_err(|error| GpuRenderError::Device(error.to_string()))?;
        Self::from_shared_device(Arc::new(device), Arc::new(queue), format)
    }

    /// Builds pipelines on the host's existing presentation device and queue.
    ///
    /// No adapter is requested and no second device is created.
    ///
    /// # Errors
    ///
    /// Returns an error for unsupported color formats.
    pub fn from_shared_device(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
    ) -> Result<Self, GpuRenderError> {
        validate_format(format)?;
        Ok(Self::build(device, queue, format))
    }

    fn build(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("gpui-scene3d surface"),
            source: wgpu::ShaderSource::Wgsl(SURFACE_WGSL.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gpui-scene3d uniforms"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D1,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("gpui-scene3d pipeline"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });
        let vertex_layouts = [
            wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                }],
            },
            wgpu::VertexBufferLayout {
                array_stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 1,
                }],
            },
            wgpu::VertexBufferLayout {
                array_stride: 4,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 0,
                    shader_location: 2,
                }],
            },
        ];
        let make_pipeline =
            |depth_write: bool, blend: Option<wgpu::BlendState>, wireframe: bool| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("gpui-scene3d surface pipeline"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_main"),
                        buffers: &vertex_layouts,
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(if wireframe { "fs_wire" } else { "fs_main" }),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: if wireframe {
                            wgpu::PrimitiveTopology::LineList
                        } else {
                            wgpu::PrimitiveTopology::TriangleList
                        },
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(depth_write),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gpui-scene3d lut sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        Self {
            stats: std::sync::Arc::new(GpuStatsInner::default()),
            pipeline_opaque: make_pipeline(true, None, false),
            pipeline_transparent: make_pipeline(
                false,
                Some(wgpu::BlendState::ALPHA_BLENDING),
                false,
            ),
            pipeline_wireframe: make_pipeline(false, Some(wgpu::BlendState::ALPHA_BLENDING), true),
            line_pipelines: OnceLock::new(),
            point_pipelines: OnceLock::new(),
            phasor_pipelines: OnceLock::new(),
            marching_tets_compute: OnceLock::new(),
            marching_tets_render: OnceLock::new(),
            pick_pipeline: OnceLock::new(),
            glyph_pipeline: OnceLock::new(),
            lic_pipeline: OnceLock::new(),
            balloon_pipeline: OnceLock::new(),
            shader,
            pipeline_layout,
            device,
            queue,
            bind_layout,
            sampler,
            format,
            uniform_staging: std::sync::Mutex::new(UniformStagingPool::default()),
            #[cfg(not(target_family = "wasm"))]
            readback_buffer: std::sync::Mutex::new(None),
        }
    }

    /// Cumulative activity counters (uploads, readbacks, culling, waits).
    #[must_use]
    pub fn stats(&self) -> GpuStats {
        self.stats.snapshot()
    }

    /// The underlying device, for hosts sharing the wgpu context.
    #[must_use]
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// Uploads a scene's geometry and LUTs; called once per scene change.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid render settings, missing fields,
    /// unsupported scalar/clip precision, unsupported geometry features, or
    /// device buffer/index limits exceeded by a prepared chunk, or the scene
    /// upload resource/primitive-packing allowance. Resource preflight precedes
    /// all new actor GPU buffers and LUTs; CPU preparation has separate limits.
    pub fn upload(&self, scene: &Scene) -> Result<GpuScene, GpuRenderError> {
        self.upload_replacement(scene, 0)
    }

    fn upload_replacement(
        &self,
        scene: &Scene,
        previous_bytes: u64,
    ) -> Result<GpuScene, GpuRenderError> {
        checked_resource_sum(
            previous_bytes,
            0,
            scene.gpu_upload_limits.max_resource_bytes,
        )?;
        scene.validate_render_state()?;
        for actor in scene.actors.iter().filter(|actor| actor.visible) {
            if actor.active_transfer().is_some() {
                crate::scalar::ScalarTransport::of(actor)?;
            }
            if actor.clip_planes.len() > crate::shaders::MAX_CLIP_PLANES {
                return Err(GpuRenderError::UnsupportedFeature(
                    "more than six clipping planes",
                ));
            }
        }
        let prepared = scene.prepare()?;
        let device_limits = self.device.limits();
        let plan = upload_plan(
            &prepared,
            device_limits.max_buffer_size,
            device_limits.max_texture_dimension_1d,
            scene.gpu_upload_limits,
            previous_bytes,
        )?;
        let mut actors = Vec::new();
        for (index, actor) in scene
            .actors
            .iter()
            .enumerate()
            .filter(|(_, actor)| actor.visible)
        {
            actors.push(self.upload_actor(scene, &prepared, index, actor)?);
        }
        Ok(GpuScene {
            order: (0..actors.len()).collect(),
            actors,
            background: scene.background,
            geometry_bytes: plan.geometry_bytes,
            resource_bytes: plan.resource_bytes,
            prepared: SceneRevision::from_prepared(&prepared),
            pending: None,
        })
    }

    fn upload_actor(
        &self,
        scene: &Scene,
        prepared: &crate::PreparedScene,
        index: usize,
        actor: &crate::Actor,
    ) -> Result<GpuActor, GpuRenderError> {
        let geometry = prepared.actors[index]
            .as_ref()
            .expect("visible actor prepared");
        let chunks = &geometry.chunks;
        let origin = geometry.bounds.map_or([0.0; 3], |bounds| bounds.center());
        let clip_coefficients = packed_clip_planes(&actor.clip_planes, origin)?;
        let mut gpu_chunks = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            if chunk.indices.is_empty() {
                continue;
            }
            let (index_count, edge_count, _) =
                retained_chunk_layout(chunk, self.device.limits().max_buffer_size)?;
            let make = |data: &[f32], label: &str, usage: wgpu::BufferUsages| {
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some(label),
                        contents: bytemuck::cast_slice(data),
                        usage,
                    })
            };
            let phasor = (!chunk.phasors.is_empty()).then(|| {
                [
                    make(&chunk.phasors, "phasors", wgpu::BufferUsages::VERTEX),
                    make(&chunk.disp_re, "disp_re", wgpu::BufferUsages::VERTEX),
                    make(&chunk.disp_im, "disp_im", wgpu::BufferUsages::VERTEX),
                ]
            });
            let mut pick_data = Vec::with_capacity(chunk.indices.len() * 16);
            for (tri_i, tri) in chunk.indices.as_chunks::<3>().0.iter().enumerate() {
                let packed_id = ((index as u32) << 20) | ((tri_i as u32) & 0x000f_ffff);
                for &vi in tri {
                    let base = vi as usize * 3;
                    for c in 0..3 {
                        pick_data.extend_from_slice(&chunk.positions[base + c].to_le_bytes());
                    }
                    pick_data.extend_from_slice(&packed_id.to_le_bytes());
                }
            }
            let pick_vertices =
                self.device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("pick vertices"),
                        contents: &pick_data,
                        usage: wgpu::BufferUsages::VERTEX,
                    });
            gpu_chunks.push(GpuChunkBuffers {
                bounds: rebased_chunk_bounds(chunk),
                vertices: [
                    make(&chunk.positions, "positions", wgpu::BufferUsages::VERTEX),
                    make(&chunk.normals, "normals", wgpu::BufferUsages::VERTEX),
                    make(
                        &chunk.scalars,
                        "scalars",
                        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    ),
                ],
                scalar_spare: None,
                phasor,
                pick_vertices,
                index: self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("indices"),
                        contents: bytemuck::cast_slice(&chunk.indices),
                        usage: wgpu::BufferUsages::INDEX,
                    }),
                index_count,
                edges: (!chunk.edges.is_empty()).then(|| {
                    (
                        self.device
                            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("wireframe edges"),
                                contents: bytemuck::cast_slice(&chunk.edges),
                                usage: wgpu::BufferUsages::INDEX,
                            }),
                        edge_count,
                    )
                }),
            });
        }
        let primitives = self.upload_primitives(
            actor,
            &geometry.primitives,
            geometry.scalar_transport(),
            origin,
            scene.gpu_upload_limits,
        )?;
        // Colour LUT: the actor's transfer function, or a flat ramp.
        let scalar_transport = geometry.scalar_transport();
        let (lut_bytes, scalar_range) = material_lut(actor, scalar_transport)?;
        let lut = self.create_lut_texture(&lut_bytes);
        let uniform = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gpui-scene3d uniforms"),
            size: SCENE_UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = self.actor_bind_group(&uniform, &lut);
        Ok(GpuActor {
            chunks: gpu_chunks,
            primitives,
            uniform,
            lut_ring: vec![(lut, bind_group)],
            lut_slot: 0,
            scalar_range,
            scalar_transport,
            opacity: actor.opacity,
            clip_planes: actor.clip_planes.clone(),
            clip_coefficients,
            origin,
            transparent: actor.is_transparent(),
            distance: 0.0,
            view_projection: [0.0; 16],
            transfer: actor.active_transfer().cloned(),
            color: actor.effective_color(),
            harmonic_params: actor.harmonic_params,
        })
    }

    fn primitive_pipeline(&self, kind: PrimitiveKind, transparent: bool) -> &wgpu::RenderPipeline {
        let pipelines = match kind {
            PrimitiveKind::Line => &self.line_pipelines,
            PrimitiveKind::Point => &self.point_pipelines,
        };
        &pipelines.get_or_init(|| {
            std::array::from_fn(|index| {
                self.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("scene unlit primitive"),
                        layout: Some(&self.pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &self.shader,
                            entry_point: Some(match kind {
                                PrimitiveKind::Line => "vs_primitive",
                                PrimitiveKind::Point => "vs_point",
                            }),
                            buffers: &[wgpu::VertexBufferLayout {
                                array_stride: 16,
                                step_mode: wgpu::VertexStepMode::Vertex,
                                attributes: &[
                                    wgpu::VertexAttribute {
                                        format: wgpu::VertexFormat::Float32x3,
                                        offset: 0,
                                        shader_location: 0,
                                    },
                                    wgpu::VertexAttribute {
                                        format: wgpu::VertexFormat::Float32,
                                        offset: 12,
                                        shader_location: 2,
                                    },
                                ],
                            }],
                            compilation_options: Default::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &self.shader,
                            entry_point: Some("fs_unlit"),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: self.format,
                                blend: (index == 1).then_some(wgpu::BlendState::ALPHA_BLENDING),
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                            compilation_options: Default::default(),
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: match kind {
                                PrimitiveKind::Line => wgpu::PrimitiveTopology::LineList,
                                PrimitiveKind::Point => wgpu::PrimitiveTopology::PointList,
                            },
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(index == 0),
                            depth_compare: Some(wgpu::CompareFunction::LessEqual),
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            })
        })[usize::from(transparent)]
    }

    fn upload_primitives(
        &self,
        actor: &crate::Actor,
        cells: &crate::primitives::PrimitiveCells,
        transport: crate::scalar::ScalarTransport,
        origin: [f64; 3],
        limits: crate::GpuUploadLimits,
    ) -> Result<Vec<GpuPrimitiveBuffer>, SceneError> {
        let field = crate::retained::selected_field(actor)?.map(|(_, field)| field);
        let mut buffers = Vec::new();
        for (kind, ids, arity) in [
            (PrimitiveKind::Line, &cells.lines, 2usize),
            (PrimitiveKind::Point, &cells.points, 1),
        ] {
            if ids.is_empty() {
                continue;
            }
            let capacity = primitive_capacity(
                self.device
                    .limits()
                    .max_buffer_size
                    .min(limits.max_primitive_staging_bytes),
                arity,
            )?;
            let mut source = ids.iter();
            let mut remaining = ids.len();
            while remaining != 0 {
                let count = remaining.min(capacity);
                remaining -= count;
                let vertex_count = count * arity;
                let bytes = buffer_bytes(
                    vertex_count * 4,
                    self.device.limits().max_buffer_size,
                    "GPU primitive buffer bytes",
                )?;
                let mut vertices = Vec::new();
                vertices
                    .try_reserve_exact(vertex_count)
                    .map_err(|_| SceneError::Allocation { bytes })?;
                for _ in 0..count {
                    let cell = source.next().expect("prepared cell count");
                    for &node in actor.dataset.cells.cell(cell).expect("validated primitive") {
                        vertices.push(crate::primitives::gpu_vertex(
                            &actor.dataset,
                            field,
                            cell,
                            node,
                            origin,
                            transport,
                        )?);
                    }
                }
                let vertices = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("scene primitive vertices"),
                        contents: bytemuck::cast_slice(&vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    });
                buffers.push(GpuPrimitiveBuffer {
                    vertices,
                    count: index_count(vertex_count, "GPU primitive vertex count")?,
                    kind,
                });
            }
            self.primitive_pipeline(kind, false);
        }
        Ok(buffers)
    }

    /// Synchronizes live materials and source revisions before drawing.
    ///
    /// Camera, background, opacity, clipping and LUT changes preserve geometry
    /// buffers. Geometry changes currently replace the uploaded scene.
    /// Returns `true` when geometry was uploaded.
    ///
    /// # Errors
    ///
    /// Returns the same preparation errors as [`Self::upload`]. Replacing
    /// geometry includes the old scene's requested resources in the allowance;
    /// failure preserves the old scene. Hosts can drop it and call `upload` when
    /// replacement cannot fit both. Unchanged geometry is checked against the
    /// current allowance without allocating/repacking it.
    pub fn sync(&self, uploaded: &mut GpuScene, scene: &Scene) -> Result<bool, GpuRenderError> {
        self.sync_with_budget(uploaded, scene, u64::MAX)
    }

    /// Synchronizes with a per-call geometry upload budget.
    ///
    /// Material and scalar-only updates are always applied. A geometry
    /// replacement larger than `max_upload_bytes` pages actors in over
    /// successive calls (at least one actor per call, so progress is
    /// guaranteed); rendering shows the actors uploaded so far until
    /// [`GpuScene::upload_complete`] is true.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`sync`](Self::sync).
    pub fn sync_with_budget(
        &self,
        uploaded: &mut GpuScene,
        scene: &Scene,
        max_upload_bytes: u64,
    ) -> Result<bool, GpuRenderError> {
        checked_resource_sum(
            uploaded.resource_bytes,
            0,
            scene.gpu_upload_limits.max_resource_bytes,
        )?;
        scene.validate_render_state()?;
        for actor in scene.actors.iter().filter(|actor| actor.visible) {
            if actor.active_transfer().is_some() {
                crate::scalar::ScalarTransport::of(actor)?;
            }
        }
        let mut uploaded_scalars = false;
        if !uploaded.prepared.matches_buffers(scene)? {
            // Scalar-only path: when topology, transport, and the
            // validity pattern are unchanged, replace only the scalar
            // buffers. New buffers (not queue writes) keep passes the
            // host already encoded against the old buffers immutable.
            let prepared = scene.prepare()?;
            if uploaded.prepared.scalar_only_matches(&prepared)
                && self.replace_scalar_buffers(uploaded, &prepared)
            {
                uploaded.prepared = SceneRevision::from_prepared(&prepared);
                uploaded_scalars = true;
            } else {
                self.advance_pending_upload(uploaded, scene, max_upload_bytes)?;
                return Ok(true);
            }
        }
        if scene
            .actors
            .iter()
            .filter(|actor| actor.visible)
            .any(|actor| actor.clip_planes.len() > crate::shaders::MAX_CLIP_PLANES)
        {
            return Err(GpuRenderError::UnsupportedFeature(
                "more than six clipping planes",
            ));
        }
        // Validate every changed plane before mutating any uploaded material.
        let mut clip_updates = smallvec::SmallVec::<[(usize, PackedClipPlanes); 4]>::new();
        for (index, (gpu, actor)) in uploaded
            .actors
            .iter()
            .zip(scene.actors.iter().filter(|actor| actor.visible))
            .enumerate()
        {
            if gpu.clip_planes != actor.clip_planes {
                clip_updates.push((index, packed_clip_planes(&actor.clip_planes, gpu.origin)?));
            }
        }
        let mut clip_updates = clip_updates.into_iter().peekable();
        uploaded.background = scene.background;
        for (index, (gpu, actor)) in uploaded
            .actors
            .iter_mut()
            .zip(scene.actors.iter().filter(|a| a.visible))
            .enumerate()
        {
            if gpu.transfer.as_ref() != actor.active_transfer()
                || gpu.color != actor.effective_color()
            {
                let (bytes, range) = material_lut(actor, gpu.scalar_transport)?;
                // Cycle through a small ring of LUT textures + bind groups so
                // already-encoded passes in the same submission remain immutable
                // while repeated material edits reuse textures via write_texture.
                if gpu.lut_ring.len() < LUT_RING_LEN {
                    let lut = self.create_lut_texture(&bytes);
                    let bind_group = self.actor_bind_group(&gpu.uniform, &lut);
                    gpu.lut_ring.push((lut, bind_group));
                    gpu.lut_slot = gpu.lut_ring.len() - 1;
                } else {
                    gpu.lut_slot = (gpu.lut_slot + 1) % gpu.lut_ring.len();
                    self.write_lut_texture(&gpu.lut_ring[gpu.lut_slot].0, &bytes);
                }
                gpu.scalar_range = range;
                gpu.transfer = actor.active_transfer().cloned();
                gpu.color = actor.effective_color();
            }
            gpu.opacity = actor.opacity;
            gpu.harmonic_params = actor.harmonic_params;
            if clip_updates
                .peek()
                .is_some_and(|(updated, _)| *updated == index)
            {
                gpu.clip_coefficients = clip_updates.next().expect("matching clip update").1;
                gpu.clip_planes.clone_from(&actor.clip_planes);
            }
            gpu.transparent = actor.is_transparent();
        }
        Ok(uploaded_scalars)
    }

    fn create_lut_texture(&self, bytes: &[u8; 256 * 4]) -> wgpu::Texture {
        self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("gpui-scene3d lut"),
                size: wgpu::Extent3d {
                    width: 256,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D1,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::wgt::TextureDataOrder::LayerMajor,
            bytes,
        )
    }

    fn write_lut_texture(&self, lut: &wgpu::Texture, bytes: &[u8; 256 * 4]) {
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: lut,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256 * 4),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 256,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
    }

    /// Replace only scalar vertex buffers from `prepared`, when every
    /// uploaded chunk lines up with a prepared chunk of the same shape.
    /// Returns false (changing nothing) when shapes differ.
    fn replace_scalar_buffers(
        &self,
        uploaded: &mut GpuScene,
        prepared: &crate::PreparedScene,
    ) -> bool {
        let visible: Vec<&std::sync::Arc<crate::retained::PreparedGeometry>> =
            prepared.actors.iter().flatten().collect();
        if visible.len() != uploaded.actors.len() {
            return false;
        }
        // Shape preflight first: no buffer is touched unless all match.
        for (gpu, geometry) in uploaded.actors.iter().zip(&visible) {
            let live_chunks: Vec<&crate::retained::RetainedChunk> = geometry
                .chunks
                .iter()
                .filter(|chunk| !chunk.indices.is_empty())
                .collect();
            if live_chunks.len() != gpu.chunks.len() {
                return false;
            }
            for (gpu_chunk, chunk) in gpu.chunks.iter().zip(&live_chunks) {
                if gpu_chunk.vertices[2].size() != (chunk.scalars.len() * 4) as u64
                    || gpu_chunk.vertices[0].size() != (chunk.positions.len() * 4) as u64
                    || gpu_chunk.index_count as usize != chunk.indices.len()
                {
                    return false;
                }
            }
            if !gpu.primitives.is_empty() {
                return false;
            }
        }
        let mut replaced_bytes: u64 = 0;
        for (gpu, geometry) in uploaded.actors.iter_mut().zip(&visible) {
            for (gpu_chunk, chunk) in gpu
                .chunks
                .iter_mut()
                .zip(geometry.chunks.iter().filter(|c| !c.indices.is_empty()))
            {
                let byte_len = (chunk.scalars.len() * 4) as u64;
                if let Some(spare) = gpu_chunk
                    .scalar_spare
                    .as_mut()
                    .filter(|buf| buf.size() == byte_len)
                {
                    self.queue
                        .write_buffer(spare, 0, bytemuck::cast_slice(&chunk.scalars));
                    std::mem::swap(&mut gpu_chunk.vertices[2], spare);
                } else {
                    let fresh = self
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("scalars"),
                            contents: bytemuck::cast_slice(&chunk.scalars),
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        });
                    let previous = std::mem::replace(&mut gpu_chunk.vertices[2], fresh);
                    gpu_chunk.scalar_spare = Some(previous);
                }
                replaced_bytes = replaced_bytes.saturating_add(byte_len);
            }
        }
        self.stats.update(|stats| {
            stats.scalar_replacements = stats.scalar_replacements.saturating_add(1);
            stats.upload_bytes = stats.upload_bytes.saturating_add(replaced_bytes);
        });
        true
    }

    fn actor_bind_group(&self, uniform: &wgpu::Buffer, lut: &wgpu::Texture) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gpui-scene3d actor"),
            layout: &self.bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &lut.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }

    /// Creates an offscreen colour+depth target.
    ///
    /// # Errors
    ///
    /// Returns an error for zero dimensions or exceeded host/device limits.
    pub fn create_target(&self, width: u32, height: u32) -> Result<GpuTarget, GpuRenderError> {
        self.create_target_with_limits(width, height, RenderLimits::default())
    }

    /// Creates a target within explicit frame-memory and device limits.
    ///
    /// # Errors
    ///
    /// Returns an error when dimensions or color/depth bytes exceed limits.
    pub fn create_target_with_limits(
        &self,
        width: u32,
        height: u32,
        mut limits: RenderLimits,
    ) -> Result<GpuTarget, GpuRenderError> {
        limits.max_dimension = limits
            .max_dimension
            .min(self.device.limits().max_texture_dimension_2d);
        limits.pixel_count(width, height, 8)?;
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gpui-scene3d target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("gpui-scene3d depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Ok(GpuTarget {
            color_view: color.create_view(&Default::default()),
            depth_view: depth.create_view(&Default::default()),
            #[cfg(not(target_family = "wasm"))]
            color,
            #[cfg(not(target_family = "wasm"))]
            limits,
            width,
            height,
        })
    }

    /// Draws an uploaded scene into a target. Only uniform buffers are
    /// rewritten; geometry buffers are untouched (GPU-resident).
    ///
    /// # Errors
    ///
    /// Returns an error for invalid camera parameters or staging limits.
    pub fn render(
        &self,
        scene: &mut GpuScene,
        camera: &Camera,
        target: &GpuTarget,
    ) -> Result<(), GpuRenderError> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gpui-scene3d frame"),
            });
        self.encode(&mut encoder, scene, camera, target)?;
        let in_flight = self
            .stats
            .in_flight
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        self.stats.update(|stats| {
            stats.max_in_flight = stats.max_in_flight.max(in_flight);
        });
        let stats = self.stats.clone();
        self.queue.on_submitted_work_done(move || {
            stats
                .in_flight
                .fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
        });
        self.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Encodes a scene without submitting the host's command encoder.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid camera parameters or staging limits.
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &mut GpuScene,
        camera: &Camera,
        target: &GpuTarget,
    ) -> Result<(), GpuRenderError> {
        let background = scene.background;
        self.encode_to_views(
            encoder,
            scene,
            camera,
            GpuAttachments {
                color: &target.color_view,
                depth: &target.depth_view,
                size: [target.width, target.height],
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: f64::from(background[0] * background[3]),
                    g: f64::from(background[1] * background[3]),
                    b: f64::from(background[2] * background[3]),
                    a: f64::from(background[3]),
                }),
            },
        )
    }

    /// Encodes into caller-owned views without a submit or pixel readback.
    ///
    /// The host owns attachment lifetime, format, size and submission ordering.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid dimensions, camera parameters or staging limits.
    pub fn encode_to_views(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        scene: &mut GpuScene,
        camera: &Camera,
        target: GpuAttachments<'_>,
    ) -> Result<(), GpuRenderError> {
        if target.size.contains(&0) {
            return Err(SceneError::InvalidSize(target.size[0], target.size[1]).into());
        }
        let uniform_bytes = (scene.actors.len() as u64).saturating_mul(SCENE_UNIFORM_SIZE as u64);
        if uniform_bytes > self.device.limits().max_buffer_size {
            return Err(SceneError::ResourceLimit {
                resource: "scene uniform staging bytes",
                requested: uniform_bytes,
                limit: self.device.limits().max_buffer_size,
            }
            .into());
        }
        let aspect = target.size[0] as f32 / target.size[1].max(1) as f32;
        let camera_frame = camera.gpu_frame(aspect)?;
        // Validate every actor before allocating GPU staging or adding encoder
        // commands. Scratch matrices avoid recomputing trigonometry/projection.
        for actor in &mut scene.actors {
            (actor.view_projection, actor.distance) =
                camera_frame.project_origin(actor.origin, actor.transparent)?;
        }
        // Reuse a pooled uniform staging ring buffer via `queue.write_buffer`
        // at advancing offsets, then emit encoder copies to each actor's uniform
        // buffer so multiple cameras encoded before one host submission stay
        // isolated without per-frame GPU buffer allocation.
        if !scene.actors.is_empty() {
            let max_buf = self.device.limits().max_buffer_size;
            let mut pool = self
                .uniform_staging
                .lock()
                .expect("uniform staging pool lock");
            let byte_len = uniform_bytes as usize;
            pool.scratch.resize(byte_len, 0);
            for (index, actor) in scene.actors.iter().enumerate() {
                let mut bytes = scene_uniform_block_with_equations(
                    &actor.view_projection,
                    actor.scalar_range,
                    actor.opacity,
                    &actor.clip_coefficients,
                );
                crate::shaders::set_viewport(&mut bytes, target.size)?;
                set_harmonic_params(&mut bytes, actor.harmonic_params);
                pool.scratch[index * SCENE_UNIFORM_SIZE..(index + 1) * SCENE_UNIFORM_SIZE]
                    .copy_from_slice(&bytes);
            }
            if pool.buffer.is_none() || pool.capacity < uniform_bytes {
                let desired = uniform_bytes
                    .saturating_mul(16)
                    .max(32 * 1024)
                    .min(max_buf)
                    .max(uniform_bytes);
                pool.buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("gpui-scene3d frame uniforms"),
                    size: desired,
                    usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
                pool.capacity = desired;
                pool.offset = 0;
            }
            if pool.offset.saturating_add(uniform_bytes) > pool.capacity {
                pool.offset = 0;
            }
            let base_offset = pool.offset;
            let staging = pool.buffer.as_ref().expect("uniform staging initialized");
            self.queue
                .write_buffer(staging, base_offset, &pool.scratch[..byte_len]);
            for (index, actor) in scene.actors.iter().enumerate() {
                encoder.copy_buffer_to_buffer(
                    staging,
                    base_offset + index as u64 * SCENE_UNIFORM_SIZE as u64,
                    &actor.uniform,
                    0,
                    SCENE_UNIFORM_SIZE as u64,
                );
            }
            pool.offset = base_offset + uniform_bytes;
            if pool.offset >= pool.capacity {
                pool.offset = 0;
            }
        }
        scene.order.sort_unstable_by(|&left, &right| {
            let (a, b) = (&scene.actors[left], &scene.actors[right]);
            a.transparent
                .cmp(&b.transparent)
                .then_with(|| {
                    if a.transparent {
                        b.distance.total_cmp(&a.distance)
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .then_with(|| left.cmp(&right))
        });
        let mut drawn: u64 = 0;
        let mut culled: u64 = 0;
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("gpui-scene3d pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: target.load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: target.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for &index in &scene.order {
                let actor = &scene.actors[index];
                pass.set_bind_group(0, actor.active_bind_group(), &[]);
                for chunk in &actor.chunks {
                    if frustum_culls(&actor.view_projection, chunk.bounds) {
                        culled = culled.saturating_add(1);
                        continue;
                    }
                    drawn = drawn.saturating_add(1);
                    if let Some(phasor_bufs) = &chunk.phasor {
                        pass.set_pipeline(self.phasor_pipeline(actor.transparent));
                        for (slot, buffer) in chunk.vertices[..2].iter().enumerate() {
                            pass.set_vertex_buffer(slot as u32, buffer.slice(..));
                        }
                        for (offset, buffer) in phasor_bufs.iter().enumerate() {
                            pass.set_vertex_buffer((2 + offset) as u32, buffer.slice(..));
                        }
                    } else {
                        pass.set_pipeline(if actor.transparent {
                            &self.pipeline_transparent
                        } else {
                            &self.pipeline_opaque
                        });
                        for (slot, buffer) in chunk.vertices.iter().enumerate() {
                            pass.set_vertex_buffer(slot as u32, buffer.slice(..));
                        }
                    }
                    pass.set_index_buffer(chunk.index.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..chunk.index_count, 0, 0..1);
                }
                if actor.chunks.iter().any(|chunk| chunk.edges.is_some()) {
                    pass.set_pipeline(&self.pipeline_wireframe);
                    for chunk in &actor.chunks {
                        if frustum_culls(&actor.view_projection, chunk.bounds) {
                            continue;
                        }
                        if let Some((edges, count)) = &chunk.edges {
                            for (slot, buffer) in chunk.vertices.iter().enumerate() {
                                pass.set_vertex_buffer(slot as u32, buffer.slice(..));
                            }
                            pass.set_index_buffer(edges.slice(..), wgpu::IndexFormat::Uint32);
                            pass.draw_indexed(0..*count, 0, 0..1);
                        }
                    }
                }
                for primitive in &actor.primitives {
                    pass.set_pipeline(self.primitive_pipeline(primitive.kind, actor.transparent));
                    pass.set_vertex_buffer(0, primitive.vertices.slice(..));
                    pass.draw(0..primitive.count, 0..1);
                }
            }
        }
        self.stats.update(|stats| {
            stats.chunks_drawn = stats.chunks_drawn.saturating_add(drawn);
            stats.chunks_culled = stats.chunks_culled.saturating_add(culled);
            stats.uniform_writes = stats
                .uniform_writes
                .saturating_add(scene.actors.len() as u64);
        });
        Ok(())
    }

    fn advance_pending_upload(
        &self,
        uploaded: &mut GpuScene,
        scene: &Scene,
        budget: u64,
    ) -> Result<(), GpuRenderError> {
        if uploaded
            .pending
            .as_ref()
            .is_some_and(|pending| !pending.prepared.matches(scene).unwrap_or(false))
        {
            uploaded.pending = None;
        }
        if uploaded.pending.is_none() {
            scene.validate_render_state()?;
            let prepared = scene.prepare()?;
            let device_limits = self.device.limits();
            let plan = upload_plan(
                &prepared,
                device_limits.max_buffer_size,
                device_limits.max_texture_dimension_1d,
                scene.gpu_upload_limits,
                uploaded.resource_bytes,
            )?;
            uploaded.pending = Some(Box::new(PendingUpload {
                visible: scene
                    .actors
                    .iter()
                    .enumerate()
                    .filter(|(_, actor)| actor.visible)
                    .map(|(index, _)| index)
                    .zip(plan.actor_geometry)
                    .collect(),
                prepared,
                next: 0,
                resource_bytes: plan.resource_bytes,
                geometry_bytes: plan.geometry_bytes,
                committed: false,
            }));
        }
        // Stage this call's actors first: if any upload fails before
        // the first commit, the previously uploaded scene is untouched
        // (rejected updates stay atomic, as full replacement was).
        let staged = {
            let pending = uploaded.pending.as_ref().expect("pending upload started");
            let mut staged = Vec::new();
            let mut spent: u64 = 0;
            let mut next = pending.next;
            let mut failure: Option<GpuRenderError> = None;
            while next < pending.visible.len() {
                let (index, cost) = pending.visible[next];
                if spent > 0 && spent.saturating_add(cost) > budget {
                    break;
                }
                match self.upload_actor(scene, &pending.prepared, index, &scene.actors[index]) {
                    Ok(actor) => {
                        staged.push(actor);
                        spent = spent.saturating_add(cost);
                        next += 1;
                    }
                    Err(error) => {
                        failure = Some(error);
                        break;
                    }
                }
            }
            match failure {
                Some(error) => Err((staged, next, error)),
                None => Ok((staged, next)),
            }
        };
        let (staged, next) = match staged {
            Ok(staged) => staged,
            Err((_staged, _next, error)) => {
                if !uploaded.pending.as_ref().expect("pending upload").committed {
                    uploaded.pending = None;
                }
                return Err(error);
            }
        };
        let pending = uploaded.pending.as_mut().expect("pending upload started");
        if !pending.committed {
            uploaded.actors.clear();
            uploaded.order.clear();
            uploaded.background = scene.background;
            uploaded.geometry_bytes = 0;
            uploaded.resource_bytes = 0;
            pending.committed = true;
        }
        for actor in staged {
            uploaded.actors.push(actor);
            uploaded.order.push(uploaded.actors.len() - 1);
        }
        pending.next = next;
        if pending.next >= pending.visible.len() {
            let pending = uploaded.pending.take().expect("pending upload");
            uploaded.prepared = SceneRevision::from_prepared(&pending.prepared);
            uploaded.resource_bytes = pending.resource_bytes;
            uploaded.geometry_bytes = pending.geometry_bytes;
            self.stats.update(|stats| {
                stats.uploads = stats.uploads.saturating_add(1);
                stats.upload_bytes = stats.upload_bytes.saturating_add(pending.resource_bytes);
                stats.material_uploads = stats
                    .material_uploads
                    .saturating_add(uploaded.actors.len() as u64);
            });
        }
        Ok(())
    }

    /// Resizes a target in place, reusing its textures when the size is
    /// unchanged. When the size changes the textures are recreated, so
    /// hosts must re-fetch [`GpuTarget::color_view`] afterwards.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`create_target`](Self::create_target).
    pub fn resize_target(
        &self,
        target: &mut GpuTarget,
        width: u32,
        height: u32,
    ) -> Result<(), GpuRenderError> {
        if target.width == width && target.height == height {
            return Ok(());
        }
        #[cfg(not(target_family = "wasm"))]
        let limits = target.limits;
        #[cfg(target_family = "wasm")]
        let limits = RenderLimits::default();
        *target = self.create_target_with_limits(width, height, limits)?;
        Ok(())
    }

    /// Reads a target back to a CPU frame (QA and movie export only).
    ///
    /// # Errors
    ///
    /// Returns an error when staging/CPU storage exceeds the target's budget,
    /// allocation fails, or GPU mapping/readback fails.
    #[cfg(not(target_family = "wasm"))]
    pub fn read_rgba(&self, target: &GpuTarget) -> Result<Frame, GpuRenderError> {
        let layout = readback_layout(target.width, target.height, target.limits)?;
        if layout.buffer_bytes > self.device.limits().max_buffer_size {
            return Err(SceneError::ResourceLimit {
                resource: "GPU readback buffer bytes",
                requested: layout.buffer_bytes,
                limit: self.device.limits().max_buffer_size,
            }
            .into());
        }
        let bytes_per_row = layout.bytes_per_row;
        let padded = layout.padded;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(layout.rgba_len)
            .map_err(|_| SceneError::Allocation {
                bytes: layout.rgba_len as u64,
            })?;
        rgba.resize(layout.rgba_len, 0);
        let mut pooled = self
            .readback_buffer
            .lock()
            .expect("gpu readback buffer lock");
        let needs_alloc = pooled
            .as_ref()
            .is_none_or(|buf| buf.size() < layout.buffer_bytes);
        if needs_alloc {
            *pooled = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("gpui-scene3d readback"),
                size: layout.buffer_bytes,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }));
        }
        let buffer = pooled.as_ref().expect("readback buffer initialized");
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gpui-scene3d readback"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.color,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(target.height),
                },
            },
            wgpu::Extent3d {
                width: target.width,
                height: target.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..layout.buffer_bytes);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let wait_start = web_time::Instant::now();
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .map_err(|e| GpuRenderError::Device(e.to_string()))?;
        let waited = wait_start.elapsed();
        self.stats.update(|stats| {
            stats.wait_ns = stats
                .wait_ns
                .saturating_add(u64::try_from(waited.as_nanos()).unwrap_or(u64::MAX));
            stats.readback_bytes = stats.readback_bytes.saturating_add(layout.buffer_bytes);
        });
        receiver
            .recv()
            .map_err(|e| GpuRenderError::Device(e.to_string()))?
            .map_err(|e| GpuRenderError::Device(e.to_string()))?;
        let is_bgra = matches!(
            self.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let data = slice.get_mapped_range();
        unpad_swizzle_unpremultiply(
            &data,
            &mut rgba,
            target.height as usize,
            bytes_per_row as usize,
            padded as usize,
            is_bgra,
        );
        drop(data);
        buffer.unmap();
        Ok(Frame {
            width: target.width,
            height: target.height,
            rgba,
        })
    }

    fn phasor_pipeline(&self, transparent: bool) -> &wgpu::RenderPipeline {
        &self.phasor_pipelines.get_or_init(|| {
            let layouts = [
                wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 0,
                        shader_location: 0,
                    }],
                },
                wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 0,
                        shader_location: 1,
                    }],
                },
                wgpu::VertexBufferLayout {
                    array_stride: 8,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x2,
                        offset: 0,
                        shader_location: 2,
                    }],
                },
                wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 0,
                        shader_location: 3,
                    }],
                },
                wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 0,
                        shader_location: 4,
                    }],
                },
            ];
            std::array::from_fn(|index| {
                self.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some("gpui-scene3d phasor"),
                        layout: Some(&self.pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &self.shader,
                            entry_point: Some("vs_phasor"),
                            buffers: &layouts,
                            compilation_options: Default::default(),
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: &self.shader,
                            entry_point: Some("fs_phasor"),
                            targets: &[Some(wgpu::ColorTargetState {
                                format: self.format,
                                blend: (index == 1).then_some(wgpu::BlendState::ALPHA_BLENDING),
                                write_mask: wgpu::ColorWrites::ALL,
                            })],
                            compilation_options: Default::default(),
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: wgpu::PrimitiveTopology::TriangleList,
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(index == 0),
                            depth_compare: Some(wgpu::CompareFunction::LessEqual),
                            stencil: Default::default(),
                            bias: Default::default(),
                        }),
                        multisample: Default::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            })
        })[usize::from(transparent)]
    }

    fn marching_tets_compute_pipeline(&self) -> &(wgpu::ComputePipeline, wgpu::BindGroupLayout) {
        self.marching_tets_compute.get_or_init(|| {
            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpui-scene3d marching tets"),
                source: wgpu::ShaderSource::Wgsl(crate::marching_tets::MARCHING_TETS_WGSL.into()),
            });
            let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("marching tets layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
            let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("marching tets pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("marching tets compute"),
                layout: Some(&pipeline_layout),
                module: &shader,
                entry_point: Some("cs_marching_tets"),
                compilation_options: Default::default(),
                cache: None,
            });
            (pipeline, layout)
        })
    }

    fn marching_tets_render_pipeline(&self) -> &wgpu::RenderPipeline {
        self.marching_tets_render.get_or_init(|| {
            self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("gpui-scene3d marching tets render"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_interleaved"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: 32,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32,
                                offset: 12,
                                shader_location: 1,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 16,
                                shader_location: 2,
                            },
                        ],
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// Uploads a tetrahedral/hexahedral/wedge/Pri18/Tet10 volume mesh for GPU compute slicing (`MARCHING_TETS_WGSL`).
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] if `dataset` is invalid or `field_name` is missing/non-scalar.
    pub fn upload_marching_tets_volume(
        &self,
        dataset: &gpui_mesh::DataSet,
        field_name: &str,
        max_output_triangles: usize,
        transfer: &crate::TransferFunction,
    ) -> Result<GpuVolumeSlice, GpuRenderError> {
        dataset.validate().map_err(SceneError::from)?;
        transfer.validate()?;
        let scalars = dataset
            .field(gpui_mesh::Association::Point, field_name)
            .and_then(gpui_mesh::Field::as_scalar)
            .ok_or_else(|| SceneError::FieldNotFound(field_name.to_owned()))?;
        let limits = crate::GpuUploadLimits::default();
        let device_limits = self.device.limits();
        let max_buf = device_limits.max_buffer_size;
        let max_storage = device_limits.max_storage_buffer_binding_size.min(max_buf);

        let mut total_tets: usize = 0;
        for cell in 0..dataset.cell_count() {
            let kind = dataset.cells.types[cell];
            let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
            total_tets = total_tets
                .checked_add(gpui_mesh::tetrahedra(kind, nodes).len())
                .ok_or(SceneError::ResourceLimit {
                    resource: "marching tets count",
                    requested: u64::MAX,
                    limit: u64::from(u32::MAX),
                })?;
        }
        let tet_count = u32::try_from(total_tets).map_err(|_| SceneError::ResourceLimit {
            resource: "marching tets count",
            requested: total_tets as u64,
            limit: u64::from(u32::MAX),
        })?;
        let default_tris = total_tets
            .checked_mul(2)
            .ok_or(SceneError::ResourceLimit {
                resource: "marching tets triangles",
                requested: u64::MAX,
                limit: limits.max_resource_bytes,
            })?;
        let max_tris = max_output_triangles.max(default_tris).max(2);
        let max_vertices_usize = max_tris.checked_mul(3).ok_or(SceneError::ResourceLimit {
            resource: "marching tets vertices",
            requested: u64::MAX,
            limit: u64::from(u32::MAX),
        })?;
        let max_vertices =
            u32::try_from(max_vertices_usize).map_err(|_| SceneError::ResourceLimit {
                resource: "marching tets vertices",
                requested: max_vertices_usize as u64,
                limit: u64::from(u32::MAX),
            })?;

        let pos_scalar_bytes =
            (dataset.point_count() as u64)
                .checked_mul(16)
                .ok_or(SceneError::ResourceLimit {
                    resource: "marching tets position/scalar buffer bytes",
                    requested: u64::MAX,
                    limit: max_storage,
                })?;
        let tet_indices_bytes =
            (total_tets.max(1) as u64)
                .checked_mul(16)
                .ok_or(SceneError::ResourceLimit {
                    resource: "marching tets index buffer bytes",
                    requested: u64::MAX,
                    limit: max_storage,
                })?;
        let out_vertices_bytes =
            u64::from(max_vertices)
                .checked_mul(32)
                .ok_or(SceneError::ResourceLimit {
                    resource: "marching tets output vertex buffer bytes",
                    requested: u64::MAX,
                    limit: max_storage,
                })?;
        let out_indices_bytes =
            u64::from(max_vertices)
                .checked_mul(4)
                .ok_or(SceneError::ResourceLimit {
                    resource: "marching tets output index buffer bytes",
                    requested: u64::MAX,
                    limit: max_storage,
                })?;

        for (bytes, resource) in [
            (pos_scalar_bytes, "marching tets position/scalar buffer bytes"),
            (tet_indices_bytes, "marching tets index buffer bytes"),
            (out_vertices_bytes, "marching tets output vertex buffer bytes"),
            (out_indices_bytes, "marching tets output index buffer bytes"),
        ] {
            if bytes > max_storage {
                return Err(SceneError::ResourceLimit {
                    resource,
                    requested: bytes,
                    limit: max_storage,
                }
                .into());
            }
        }
        let total_resource_bytes = pos_scalar_bytes
            .checked_add(tet_indices_bytes)
            .and_then(|v| v.checked_add(out_vertices_bytes))
            .and_then(|v| v.checked_add(out_indices_bytes))
            .and_then(|v| v.checked_add(32 + 20 + SCENE_UNIFORM_SIZE as u64))
            .ok_or(SceneError::ResourceLimit {
                resource: "marching tets GPU upload bytes",
                requested: u64::MAX,
                limit: limits.max_resource_bytes,
            })?;
        if total_resource_bytes > limits.max_resource_bytes {
            return Err(SceneError::ResourceLimit {
                resource: "marching tets GPU upload bytes",
                requested: total_resource_bytes,
                limit: limits.max_resource_bytes,
            }
            .into());
        }

        let center = dataset.bounds().map_or([0.0; 3], |b| b.center());
        let pos_scalar_len = dataset
            .point_count()
            .checked_mul(4)
            .ok_or(SceneError::ResourceLimit {
                resource: "marching tets position/scalar elements",
                requested: u64::MAX,
                limit: limits.max_resource_bytes,
            })?;
        let mut pos_scalar = Vec::with_capacity(pos_scalar_len);
        for (p, &s) in dataset.positions.iter().zip(scalars) {
            pos_scalar.extend_from_slice(&[
                (p[0] - center[0]) as f32,
                (p[1] - center[1]) as f32,
                (p[2] - center[2]) as f32,
                s as f32,
            ]);
        }
        let tet_indices_len = total_tets
            .max(1)
            .checked_mul(4)
            .ok_or(SceneError::ResourceLimit {
                resource: "marching tets index elements",
                requested: u64::MAX,
                limit: limits.max_resource_bytes,
            })?;
        let mut tet_indices = Vec::with_capacity(tet_indices_len);
        for cell in 0..dataset.cell_count() {
            let kind = dataset.cells.types[cell];
            let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
            for tet in gpui_mesh::tetrahedra(kind, nodes) {
                tet_indices.extend_from_slice(&tet);
            }
        }
        if tet_indices.is_empty() {
            tet_indices.extend_from_slice(&[0u32; 4]);
        }

        let compute_uniforms = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("marching tets uniforms"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let positions_scalar_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("marching tets pos_scalar"),
            contents: bytemuck::cast_slice(&pos_scalar),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let tet_indices_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("marching tets indices"),
            contents: bytemuck::cast_slice(&tet_indices),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let out_vertices = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("marching tets out_vertices"),
            size: out_vertices_bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let out_indices = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("marching tets out_indices"),
            size: out_indices_bytes,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let indirect_args = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("marching tets indirect args"),
            contents: bytemuck::cast_slice(&[0u32, 1u32, 0u32, 0u32, 0u32]),
            usage: wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
        });

        let (_, compute_layout) = self.marching_tets_compute_pipeline();
        let compute_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("marching tets compute bg"),
            layout: compute_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: compute_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: positions_scalar_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: tet_indices_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: out_vertices.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: out_indices.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: indirect_args.as_entire_binding(),
                },
            ],
        });

        let dummy_actor = crate::Actor::new(dataset.clone())
            .coloured_by(field_name, transfer.clone());
        let transport = crate::scalar::ScalarTransport::of(&dummy_actor)?;
        let (lut_bytes, _) = material_lut(&dummy_actor, transport)?;
        let lut = self.create_lut_texture(&lut_bytes);
        let surface_uniforms = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("marching tets surface uniforms"),
            size: SCENE_UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let surface_bind_group = self.actor_bind_group(&surface_uniforms, &lut);
        Ok(GpuVolumeSlice {
            compute_uniforms,
            indirect_args,
            out_vertices,
            out_indices,
            compute_bind_group,
            surface_uniforms,
            _lut: lut,
            surface_bind_group,
            tet_count,
            max_vertices,
            scalar_range: [transfer.range[0] as f32, transfer.range[1] as f32],
            center,
        })
    }

    /// Dispatches `MARCHING_TETS_WGSL` on the GPU and renders via `draw_indexed_indirect`.
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] if target size or camera projection is invalid.
    pub fn render_marching_tets(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        slice: &GpuVolumeSlice,
        camera: &Camera,
        target: GpuAttachments<'_>,
        plane: Option<crate::ClipPlane>,
        iso_level: f32,
    ) -> Result<(), GpuRenderError> {
        if target.size.contains(&0) {
            return Err(SceneError::InvalidSize(target.size[0], target.size[1]).into());
        }
        let aspect = target.size[0] as f32 / target.size[1].max(1) as f32;
        let frame = camera.gpu_frame(aspect)?;
        let (view_projection, _) = frame.project_origin(slice.center, false)?;

        let (plane_eq, mode) = match plane {
            Some(pl) => {
                let eq = packed_clip_planes(&[pl], slice.center)?
                    .into_iter()
                    .next()
                    .unwrap_or([0.0, 0.0, 1.0, 0.0]);
                (eq, 0u32)
            }
            None => ([0.0, 0.0, 1.0, 0.0], 1u32),
        };
        let mut cu = [0u8; 32];
        for (i, v) in plane_eq.iter().enumerate() {
            cu[i * 4..(i + 1) * 4].copy_from_slice(&v.to_le_bytes());
        }
        cu[16..20].copy_from_slice(&iso_level.to_le_bytes());
        cu[20..24].copy_from_slice(&mode.to_le_bytes());
        cu[24..28].copy_from_slice(&slice.tet_count.to_le_bytes());
        cu[28..32].copy_from_slice(&slice.max_vertices.to_le_bytes());
        self.queue.write_buffer(&slice.compute_uniforms, 0, &cu);
        self.queue.write_buffer(
            &slice.indirect_args,
            0,
            bytemuck::cast_slice(&[0u32, 1u32, 0u32, 0u32, 0u32]),
        );

        let su = scene_uniform_block_with_equations(
            &view_projection,
            slice.scalar_range,
            1.0,
            &[],
        );
        self.queue.write_buffer(&slice.surface_uniforms, 0, &su);

        let (compute_pipeline, _) = self.marching_tets_compute_pipeline();
        let render_pipeline = self.marching_tets_render_pipeline();
        if slice.tet_count > 0 {
            let (gx, gy) = marching_tets_dispatch_groups(slice.tet_count);
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("marching tets compute pass"),
                timestamp_writes: None,
            });
            cpass.set_pipeline(compute_pipeline);
            cpass.set_bind_group(0, &slice.compute_bind_group, &[]);
            cpass.dispatch_workgroups(gx, gy, 1);
        }
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("marching tets indirect render"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: target.load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rpass.set_pipeline(render_pipeline);
        rpass.set_bind_group(0, &slice.surface_bind_group, &[]);
        rpass.set_vertex_buffer(0, slice.out_vertices.slice(..));
        rpass.set_index_buffer(slice.out_indices.slice(..), wgpu::IndexFormat::Uint32);
        rpass.draw_indexed_indirect(&slice.indirect_args, 0);
        Ok(())
    }

    fn pick_render_pipeline(&self) -> &(wgpu::RenderPipeline, wgpu::BindGroupLayout) {
        self.pick_pipeline.get_or_init(|| {
            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpui-scene3d picking"),
                source: wgpu::ShaderSource::Wgsl(crate::picking::PICKING_ID_WGSL.into()),
            });
            let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("pick bind layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let pl = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("pick pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("pick R32Uint pipeline"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_pick"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Uint32,
                                offset: 12,
                                shader_location: 1,
                            },
                        ],
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_pick"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R32Uint,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            (pipeline, layout)
        })
    }

    /// Performs a 1x1 `R32Uint` GPU ID-buffer raycast pick at `(pixel[0], pixel[1])` returning `(actor_index, triangle_index)`.
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] if viewport or pixel coordinates are out of range or GPU mapping fails.
    #[cfg(not(target_family = "wasm"))]
    pub fn pick_pixel(
        &self,
        scene: &GpuScene,
        camera: &Camera,
        viewport_size: [u32; 2],
        pixel: [u32; 2],
    ) -> Result<Option<(usize, u32)>, GpuRenderError> {
        if viewport_size.contains(&0) {
            return Err(SceneError::InvalidSize(viewport_size[0], viewport_size[1]).into());
        }
        if pixel[0] >= viewport_size[0] || pixel[1] >= viewport_size[1] {
            return Ok(None);
        }
        let aspect = viewport_size[0] as f32 / viewport_size[1] as f32;
        let frame = camera.gpu_frame(aspect)?;
        let sx = viewport_size[0] as f32;
        let sy = viewport_size[1] as f32;
        let cx = ((pixel[0] as f32 + 0.5) / sx) * 2.0 - 1.0;
        let cy = 1.0 - ((pixel[1] as f32 + 0.5) / sy) * 2.0;

        let (pipeline, layout) = self.pick_render_pipeline();
        let color_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pick 1x1 color"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Uint,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pick 1x1 depth"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&Default::default());
        let depth_view = depth_tex.create_view(&Default::default());

        let mut actor_bgs = Vec::with_capacity(scene.actors.len());
        for actor in &scene.actors {
            let (vp, _) = frame.project_origin(actor.origin, actor.transparent)?;
            // Crop column-major view_projection to the 1x1 pixel centered at (cx, cy).
            let mut cropped = [0.0f32; 16];
            for col in 0..4 {
                let b = col * 4;
                let x = vp[b];
                let y = vp[b + 1];
                let z = vp[b + 2];
                let w = vp[b + 3];
                cropped[b] = sx * (x - cx * w);
                cropped[b + 1] = sy * (y - cy * w);
                cropped[b + 2] = z;
                cropped[b + 3] = w;
            }
            let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pick actor uniform"),
                contents: bytemuck::cast_slice(&cropped),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            actor_bgs.push(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("pick actor bg"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                }],
            }));
        }

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("pick 1x1 encoder"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("pick 1x1 pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            for (actor_idx, (actor, bg)) in scene.actors.iter().zip(&actor_bgs).enumerate() {
                let _ = actor_idx;
                pass.set_bind_group(0, bg, &[]);
                for chunk in &actor.chunks {
                    pass.set_vertex_buffer(0, chunk.pick_vertices.slice(..));
                    pass.draw(0..chunk.index_count, 0..1);
                }
            }
        }
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pick 1x1 readback"),
            size: 256,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &color_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(0..4);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .map_err(|e| GpuRenderError::Device(e.to_string()))?;
        rx.recv()
            .map_err(|e| GpuRenderError::Device(e.to_string()))?
            .map_err(|e| GpuRenderError::Device(e.to_string()))?;
        let raw = slice.get_mapped_range();
        let id_plus_one = u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]);
        drop(raw);
        readback.unmap();
        if id_plus_one == 0 {
            return Ok(None);
        }
        let packed = id_plus_one - 1;
        Ok(Some(((packed >> 20) as usize, packed & 0x000f_ffff)))
    }

    fn glyph_render_pipeline(&self) -> &(wgpu::RenderPipeline, wgpu::BindGroupLayout) {
        self.glyph_pipeline.get_or_init(|| {
            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpui-scene3d glyph"),
                source: wgpu::ShaderSource::Wgsl(crate::acoustic_visuals::GLYPH_WGSL.into()),
            });
            let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("glyph layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let pl = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("glyph pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("glyph instanced pipeline"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_glyph"),
                    buffers: &[
                        wgpu::VertexBufferLayout {
                            array_stride: 12,
                            step_mode: wgpu::VertexStepMode::Vertex,
                            attributes: &[wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            }],
                        },
                        wgpu::VertexBufferLayout {
                            array_stride: 52,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &[
                                wgpu::VertexAttribute {
                                    format: wgpu::VertexFormat::Float32x3,
                                    offset: 0,
                                    shader_location: 1,
                                },
                                wgpu::VertexAttribute {
                                    format: wgpu::VertexFormat::Float32x3,
                                    offset: 12,
                                    shader_location: 2,
                                },
                                wgpu::VertexAttribute {
                                    format: wgpu::VertexFormat::Float32x3,
                                    offset: 24,
                                    shader_location: 3,
                                },
                                wgpu::VertexAttribute {
                                    format: wgpu::VertexFormat::Float32x4,
                                    offset: 36,
                                    shader_location: 4,
                                },
                            ],
                        },
                    ],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_glyph"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            (pipeline, layout)
        })
    }

    /// Uploads instanced oscillating complex intensity/velocity arrows (`GLYPH_WGSL`).
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] if `instances` overflows 32-bit instance counts.
    pub fn upload_glyphs(
        &self,
        instances: &[GlyphInstanceData],
    ) -> Result<GpuGlyphSet, GpuRenderError> {
        let instance_count = index_count(instances.len(), "glyph instance count")?;
        // Unit arrow oriented along +Z in [0, 1].
        let unit_pos: [[f32; 3]; 6] = [
            [-0.08, -0.08, 0.0],
            [0.08, -0.08, 0.0],
            [0.0, 0.08, 0.0],
            [-0.18, 0.0, 0.65],
            [0.18, 0.0, 0.65],
            [0.0, 0.0, 1.0],
        ];
        let unit_idx: [u32; 12] = [0, 1, 5, 1, 2, 5, 2, 0, 5, 3, 4, 5];
        let mut flat_verts = Vec::with_capacity(18);
        for v in &unit_pos {
            flat_verts.extend_from_slice(v);
        }
        let unit_vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glyph unit verts"),
            contents: bytemuck::cast_slice(&flat_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let unit_indices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glyph unit indices"),
            contents: bytemuck::cast_slice(&unit_idx),
            usage: wgpu::BufferUsages::INDEX,
        });
        let mut inst_bytes = Vec::with_capacity(instances.len().max(1) * 52);
        if instances.is_empty() {
            inst_bytes.resize(52, 0);
        } else {
            for inst in instances {
                for f in inst
                    .origin
                    .iter()
                    .chain(&inst.vec_re)
                    .chain(&inst.vec_im)
                    .chain(&inst.color)
                {
                    inst_bytes.extend_from_slice(&f.to_le_bytes());
                }
            }
        }
        let inst_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glyph instances"),
            contents: &inst_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let uniforms = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glyph uniforms"),
            size: 80,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (_, layout) = self.glyph_render_pipeline();
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glyph bg"),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniforms.as_entire_binding(),
            }],
        });
        Ok(GpuGlyphSet {
            unit_vertices,
            unit_indices,
            unit_index_count: unit_idx.len() as u32,
            instances: inst_buf,
            instance_count,
            uniforms,
            bind_group,
        })
    }

    /// Renders instanced oscillating vector glyphs into `target` (`GLYPH_WGSL`).
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] on invalid target dimensions or camera matrices.
    pub fn render_glyphs(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        glyphs: &GpuGlyphSet,
        camera: &Camera,
        phase_rad: f32,
        scale: f32,
        target: GpuAttachments<'_>,
    ) -> Result<(), GpuRenderError> {
        if target.size.contains(&0) {
            return Err(SceneError::InvalidSize(target.size[0], target.size[1]).into());
        }
        let aspect = target.size[0] as f32 / target.size[1].max(1) as f32;
        let frame = camera.gpu_frame(aspect)?;
        let (vp, _) = frame.project_origin([0.0; 3], false)?;
        let mut u = [0u8; 80];
        for (i, v) in vp.iter().enumerate() {
            u[i * 4..(i + 1) * 4].copy_from_slice(&v.to_le_bytes());
        }
        u[64..68].copy_from_slice(&phase_rad.to_le_bytes());
        u[68..72].copy_from_slice(&scale.to_le_bytes());
        self.queue.write_buffer(&glyphs.uniforms, 0, &u);

        let (pipeline, _) = self.glyph_render_pipeline();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("glyph pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: target.load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if glyphs.instance_count > 0 {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &glyphs.bind_group, &[]);
            pass.set_vertex_buffer(0, glyphs.unit_vertices.slice(..));
            pass.set_vertex_buffer(1, glyphs.instances.slice(..));
            pass.set_index_buffer(glyphs.unit_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..glyphs.unit_index_count, 0, 0..glyphs.instance_count);
        }
        Ok(())
    }

    fn lic_compute_pipeline(&self) -> &(wgpu::ComputePipeline, wgpu::BindGroupLayout) {
        self.lic_pipeline.get_or_init(|| {
            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpui-scene3d lic"),
                source: wgpu::ShaderSource::Wgsl(crate::acoustic_visuals::LIC_WGSL.into()),
            });
            let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("lic layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: false },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
            let pl = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("lic pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = self.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("lic compute"),
                layout: Some(&pl),
                module: &shader,
                entry_point: Some("cs_lic_2d"),
                compilation_options: Default::default(),
                cache: None,
            });
            (pipeline, layout)
        })
    }

    /// Executes 2D Line Integral Convolution (`LIC_WGSL`) on the GPU and returns the `width * height` scalar field.
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] if dimensions are zero, `vel_xy` length mismatches, or readback fails.
    #[cfg(not(target_family = "wasm"))]
    pub fn dispatch_lic_2d(
        &self,
        width: u32,
        height: u32,
        vel_xy: &[[f32; 2]],
        steps: u32,
        step_size: f32,
    ) -> Result<Vec<f32>, GpuRenderError> {
        const MAX_LIC_STEPS: u32 = 4096;
        if steps > MAX_LIC_STEPS {
            return Err(SceneError::ResourceLimit {
                resource: "LIC integration steps",
                requested: u64::from(steps),
                limit: u64::from(MAX_LIC_STEPS),
            }
            .into());
        }
        if !step_size.is_finite() {
            return Err(SceneError::InvalidMaterial("LIC step_size must be finite").into());
        }
        // Live GPU storage per pixel: velocity (8B) + noise (4B) + output (4B) + readback (4B).
        let count = RenderLimits::default().pixel_count(width, height, 20)?;
        if vel_xy.len() != count {
            return Err(SceneError::InvalidSize(width, height).into());
        }
        let device_limits = self.device.limits();
        let max_buf = device_limits.max_buffer_size;
        let max_storage = device_limits.max_storage_buffer_binding_size.min(max_buf);
        let vel_bytes = (count as u64)
            .checked_mul(8)
            .ok_or(SceneError::ResourceLimit {
                resource: "LIC velocity buffer bytes",
                requested: u64::MAX,
                limit: max_storage,
            })?;
        let out_bytes = (count as u64)
            .checked_mul(4)
            .ok_or(SceneError::ResourceLimit {
                resource: "LIC output buffer bytes",
                requested: u64::MAX,
                limit: max_storage,
            })?;
        if vel_bytes > max_storage {
            return Err(SceneError::ResourceLimit {
                resource: "LIC velocity buffer bytes",
                requested: vel_bytes,
                limit: max_storage,
            }
            .into());
        }
        if out_bytes > max_storage {
            return Err(SceneError::ResourceLimit {
                resource: "LIC output buffer bytes",
                requested: out_bytes,
                limit: max_storage,
            }
            .into());
        }
        let groups_x = width.div_ceil(8);
        let groups_y = height.div_ceil(8);
        let max_groups = device_limits.max_compute_workgroups_per_dimension;
        if groups_x > max_groups || groups_y > max_groups {
            return Err(SceneError::ResourceLimit {
                resource: "LIC compute workgroups",
                requested: u64::from(groups_x.max(groups_y)),
                limit: u64::from(max_groups),
            }
            .into());
        }
        let noise: Vec<f32> = (0..count)
            .map(|idx| {
                let mut x = (idx as u32)
                    .wrapping_mul(747_796_405)
                    .wrapping_add(2_891_336_453);
                x = ((x >> ((x >> 28).wrapping_add(4))) ^ x).wrapping_mul(277_803_737);
                x ^= x >> 22;
                (x as f32) / (u32::MAX as f32)
            })
            .collect();
        let vel_flat_len = count.checked_mul(2).ok_or(SceneError::ResourceLimit {
            resource: "LIC velocity elements",
            requested: u64::MAX,
            limit: max_storage,
        })?;
        let mut vel_flat = Vec::with_capacity(vel_flat_len);
        for v in vel_xy {
            vel_flat.extend_from_slice(v);
        }
        let mut u = [0u8; 16];
        u[0..4].copy_from_slice(&width.to_le_bytes());
        u[4..8].copy_from_slice(&height.to_le_bytes());
        u[8..12].copy_from_slice(&steps.to_le_bytes());
        u[12..16].copy_from_slice(&step_size.to_le_bytes());

        let ubuf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lic params"),
            contents: &u,
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let vel_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lic vel"),
            contents: bytemuck::cast_slice(&vel_flat),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let noise_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lic noise"),
            contents: bytemuck::cast_slice(&noise),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let out_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lic out"),
            size: out_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lic readback"),
            size: out_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let (pipeline, layout) = self.lic_compute_pipeline();
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lic bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubuf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: vel_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: noise_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: out_buf.as_entire_binding(),
                },
            ],
        });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lic encoder"),
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("lic pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bg, &[]);
        pass.dispatch_workgroups(groups_x, groups_y, 1);
        drop(pass);
        encoder.copy_buffer_to_buffer(&out_buf, 0, &readback, 0, out_bytes);
        self.queue.submit([encoder.finish()]);
        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(10)),
            })
            .map_err(|e| GpuRenderError::Device(e.to_string()))?;
        rx.recv()
            .map_err(|e| GpuRenderError::Device(e.to_string()))?
            .map_err(|e| GpuRenderError::Device(e.to_string()))?;
        let data = slice.get_mapped_range();
        let floats: Vec<f32> = bytemuck::cast_slice(&data).to_vec();
        drop(data);
        readback.unmap();
        Ok(floats)
    }

    fn balloon_render_pipeline(&self) -> &(wgpu::RenderPipeline, wgpu::BindGroupLayout) {
        self.balloon_pipeline.get_or_init(|| {
            let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("gpui-scene3d balloon"),
                source: wgpu::ShaderSource::Wgsl(crate::acoustic_visuals::BALLOON_WGSL.into()),
            });
            let layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("balloon layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D1,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
            let pl = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("balloon pipeline layout"),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("balloon gpu pipeline"),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_balloon"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: 16,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x3,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Uint32,
                                offset: 12,
                                shader_location: 1,
                            },
                        ],
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_balloon"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: self.format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
            (pipeline, layout)
        })
    }

    /// Uploads a `[n_angles, n_freqs]` GPU `R32Float` storage/lookup texture for [`RadiationBalloon3D`](crate::RadiationBalloon3D).
    ///
    /// `spl_freq_angle_db` is laid out row-major `[freq_idx * (nt * np) + angle_idx]`.
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] if dimensions are invalid or exceed device limits.
    pub fn upload_radiation_balloon(
        &self,
        balloon: &crate::RadiationBalloon3D,
        freqs_hz: &[f64],
        theta_rad: &[f64],
        phi_rad: &[f64],
        spl_freq_angle_db: &[f64],
        transfer: &crate::TransferFunction,
    ) -> Result<GpuRadiationBalloon, GpuRenderError> {
        let nf = freqs_hz.len();
        let nt = theta_rad.len();
        let np = phi_rad.len();
        let n_angles = nt * np;
        if nf == 0 || nt < 2 || np < 3 || spl_freq_angle_db.len() != nf * n_angles {
            return Err(SceneError::InvalidMaterial("invalid radiation balloon grid").into());
        }
        transfer.validate()?;
        let mut vert_bytes = Vec::with_capacity(n_angles * 16);
        for (ti, &theta) in theta_rad.iter().enumerate() {
            let (st, ct) = theta.sin_cos();
            for (pi, &phi) in phi_rad.iter().enumerate() {
                let (sp, cp) = phi.sin_cos();
                let angle_idx = (ti * np + pi) as u32;
                for c in [(st * cp) as f32, (st * sp) as f32, ct as f32] {
                    vert_bytes.extend_from_slice(&c.to_le_bytes());
                }
                vert_bytes.extend_from_slice(&angle_idx.to_le_bytes());
            }
        }
        let mut indices = Vec::with_capacity((nt - 1) * np * 6);
        for ti in 0..(nt - 1) {
            for pi in 0..np {
                let pi_next = (pi + 1) % np;
                let a = (ti * np + pi) as u32;
                let b = (ti * np + pi_next) as u32;
                let c = ((ti + 1) * np + pi_next) as u32;
                let d = ((ti + 1) * np + pi) as u32;
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        let spl_f32: Vec<f32> = spl_freq_angle_db.iter().map(|&v| v as f32).collect();
        let spl_table = self.device.create_texture_with_data(
            &self.queue,
            &wgpu::TextureDescriptor {
                label: Some("balloon spl_table"),
                size: wgpu::Extent3d {
                    width: n_angles as u32,
                    height: nf as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::wgt::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&spl_f32),
        );
        let dummy = crate::Actor::new(gpui_mesh::DataSet::surface("b", Vec::new(), &[]))
            .coloured_by("SPL", transfer.clone());
        let (lut_bytes, _) = material_lut(&dummy, crate::scalar::ScalarTransport::Raw)?;
        let lut = self.create_lut_texture(&lut_bytes);
        let uniforms = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("balloon uniforms"),
            size: 112,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (_, layout) = self.balloon_render_pipeline();
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("balloon bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &spl_table.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        &lut.create_view(&Default::default()),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let vertices = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("balloon verts"),
            contents: &vert_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buf = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("balloon indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Ok(GpuRadiationBalloon {
            vertices,
            indices: index_buf,
            index_count: indices.len() as u32,
            _spl_table: spl_table,
            _lut: lut,
            uniforms,
            bind_group,
            center: balloon.center,
            min_radius: balloon.min_radius_m as f32,
            max_radius: balloon.max_radius_m as f32,
            floor_db: balloon.floor_db as f32,
            dynamic_span_db: balloon.dynamic_range_db as f32,
            scalar_range: [transfer.range[0] as f32, transfer.range[1] as f32],
            n_angles: n_angles as u32,
            n_freqs: nf as u32,
        })
    }

    /// Renders a GPU-resident [`GpuRadiationBalloon`] at frequency index `freq_pos` (`0..n_freqs-1`).
    ///
    /// # Errors
    ///
    /// Returns [`GpuRenderError`] on invalid target dimensions or camera projection.
    pub fn render_radiation_balloon(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        balloon: &GpuRadiationBalloon,
        freq_pos: f32,
        camera: &Camera,
        target: GpuAttachments<'_>,
    ) -> Result<(), GpuRenderError> {
        if target.size.contains(&0) {
            return Err(SceneError::InvalidSize(target.size[0], target.size[1]).into());
        }
        let aspect = target.size[0] as f32 / target.size[1].max(1) as f32;
        let frame = camera.gpu_frame(aspect)?;
        let (vp, _) = frame.project_origin(balloon.center, false)?;
        let mut u = [0u8; 112];
        for (i, v) in vp.iter().enumerate() {
            u[i * 4..(i + 1) * 4].copy_from_slice(&v.to_le_bytes());
        }
        // center relative to origin == [0, 0, 0]
        u[76..80].copy_from_slice(&freq_pos.to_le_bytes());
        u[80..84].copy_from_slice(&balloon.min_radius.to_le_bytes());
        u[84..88].copy_from_slice(&balloon.max_radius.to_le_bytes());
        u[88..92].copy_from_slice(&balloon.floor_db.to_le_bytes());
        u[92..96].copy_from_slice(&balloon.dynamic_span_db.to_le_bytes());
        u[96..100].copy_from_slice(&balloon.scalar_range[0].to_le_bytes());
        u[100..104].copy_from_slice(&balloon.scalar_range[1].to_le_bytes());
        u[104..108].copy_from_slice(&balloon.n_angles.to_le_bytes());
        u[108..112].copy_from_slice(&balloon.n_freqs.to_le_bytes());
        self.queue.write_buffer(&balloon.uniforms, 0, &u);

        let (pipeline, _) = self.balloon_render_pipeline();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("balloon pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: target.load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &balloon.bind_group, &[]);
        pass.set_vertex_buffer(0, balloon.vertices.slice(..));
        pass.set_index_buffer(balloon.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..balloon.index_count, 0, 0..1);
        Ok(())
    }
}

/// Fixed-point 16-bit reciprocal scale for straight-alpha un-premultiplication:
/// `((c * UNPREMUL_SCALE[a] + 0x8000) >> 16).min(255)` equals
/// `((c * 255 + a / 2) / a).min(255)` identically for all `a in 1..=254`, `c in 0..=255`.
#[cfg(not(target_family = "wasm"))]
const UNPREMUL_SCALE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut a = 1usize;
    while a < 256 {
        table[a] = (255u32 << 16).div_ceil(a as u32);
        a += 1;
    }
    table
};

/// Fuses row-unpadding, optional BGRA->RGBA channel swizzle, and premultiplied
/// to straight RGBA conversion into a single pass directly over the mapped
/// readback staging slice.
#[cfg(not(target_family = "wasm"))]
fn unpad_swizzle_unpremultiply(
    src: &[u8],
    dst: &mut [u8],
    height: usize,
    bytes_per_row: usize,
    padded: usize,
    is_bgra: bool,
) {
    if is_bgra {
        for row in 0..height {
            let src_row = &src[row * padded..row * padded + bytes_per_row];
            let dst_row = &mut dst[row * bytes_per_row..(row + 1) * bytes_per_row];
            for (s, d) in src_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0)
            {
                let a = s[3];
                *d = if a == 255 {
                    [s[2], s[1], s[0], 255]
                } else if a == 0 {
                    [0, 0, 0, 0]
                } else {
                    let scale = UNPREMUL_SCALE[usize::from(a)];
                    [
                        ((u32::from(s[2]) * scale + 0x8000) >> 16).min(255) as u8,
                        ((u32::from(s[1]) * scale + 0x8000) >> 16).min(255) as u8,
                        ((u32::from(s[0]) * scale + 0x8000) >> 16).min(255) as u8,
                        a,
                    ]
                };
            }
        }
    } else {
        for row in 0..height {
            let src_row = &src[row * padded..row * padded + bytes_per_row];
            let dst_row = &mut dst[row * bytes_per_row..(row + 1) * bytes_per_row];
            for (s, d) in src_row
                .as_chunks::<4>()
                .0
                .iter()
                .zip(dst_row.as_chunks_mut::<4>().0)
            {
                let a = s[3];
                *d = if a == 255 {
                    *s
                } else if a == 0 {
                    [0, 0, 0, 0]
                } else {
                    let scale = UNPREMUL_SCALE[usize::from(a)];
                    [
                        ((u32::from(s[0]) * scale + 0x8000) >> 16).min(255) as u8,
                        ((u32::from(s[1]) * scale + 0x8000) >> 16).min(255) as u8,
                        ((u32::from(s[2]) * scale + 0x8000) >> 16).min(255) as u8,
                        a,
                    ]
                };
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
struct ReadbackLayout {
    bytes_per_row: u32,
    padded: u32,
    buffer_bytes: u64,
    rgba_len: usize,
}

#[cfg(not(target_family = "wasm"))]
fn readback_layout(
    width: u32,
    height: u32,
    limits: RenderLimits,
) -> Result<ReadbackLayout, SceneError> {
    let pixels = limits.pixel_count(width, height, 16)?;
    let bytes_per_row = u64::from(width) * 4;
    let padded = bytes_per_row.div_ceil(256) * 256;
    let buffer_bytes = padded
        .checked_mul(u64::from(height))
        .ok_or(SceneError::ResourceLimit {
            resource: "readback bytes",
            requested: u64::MAX,
            limit: limits.max_frame_bytes,
        })?;
    // Color, depth, CPU RGBA and padded staging coexist until mapping ends.
    let working_bytes = (pixels as u64)
        .checked_mul(12)
        .and_then(|bytes| bytes.checked_add(buffer_bytes))
        .ok_or(SceneError::ResourceLimit {
            resource: "readback bytes",
            requested: u64::MAX,
            limit: limits.max_frame_bytes,
        })?;
    if working_bytes > limits.max_frame_bytes || padded > u64::from(u32::MAX) {
        return Err(SceneError::ResourceLimit {
            resource: "readback bytes",
            requested: working_bytes,
            limit: limits.max_frame_bytes,
        });
    }
    Ok(ReadbackLayout {
        bytes_per_row: bytes_per_row as u32,
        padded: padded as u32,
        buffer_bytes,
        rgba_len: pixels * 4,
    })
}

fn material_lut(
    actor: &crate::Actor,
    transport: crate::scalar::ScalarTransport,
) -> Result<([u8; 256 * 4], [f32; 2]), SceneError> {
    let range = transport.display_range(actor)?.map(|v| v as f32);
    let mut bytes = [0u8; 256 * 4];
    if let Some(transfer) = actor.active_transfer() {
        transfer.write_lut_bytes(&mut bytes);
    } else {
        let color = actor.color.map(|value| (value * 255.0) as u8);
        for dst in bytes.as_chunks_mut::<4>().0 {
            *dst = color;
        }
    }
    Ok((bytes, range))
}

fn validate_format(format: wgpu::TextureFormat) -> Result<(), GpuRenderError> {
    match format {
        wgpu::TextureFormat::Rgba8Unorm
        | wgpu::TextureFormat::Rgba8UnormSrgb
        | wgpu::TextureFormat::Bgra8Unorm
        | wgpu::TextureFormat::Bgra8UnormSrgb => Ok(()),
        _ => Err(GpuRenderError::UnsupportedFormat(format)),
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::{Actor, TransferFunction};
    use gpui_mesh::{DataSet, Field};

    fn renderer() -> Option<GpuRenderer> {
        match GpuRenderer::new(wgpu::TextureFormat::Rgba8Unorm) {
            Ok(renderer) => Some(renderer),
            Err(GpuRenderError::NoAdapter) if std::env::var_os("GPUI_REQUIRE_GPU").is_none() => {
                eprintln!("SKIP: scene3d GPU tests: no adapter");
                None
            }
            Err(error) => panic!("scene3d GPU initialization failed: {error}"),
        }
    }

    #[test]
    fn encoded_scalar_domain_updates_preserve_previously_encoded_passes() {
        let Some(renderer) = renderer() else {
            return;
        };
        for (range, rebuilt) in [
            ([1e100, 3e100], false),
            ([1.49999999e100, 1.50000001e100], true),
        ] {
            let data = DataSet::surface(
                "pending domain",
                vec![[-0.8, -0.8, 0.0], [0.8, -0.8, 0.0], [0.0, 0.8, 0.0]],
                &[[0, 1, 2]],
            )
            .with_field(Field::scalar("p", vec![1e100, 2e100, 1.5e100]));
            let mut scene = Scene::new().with_actor(
                Actor::new(data).coloured_by("p", TransferFunction::viridis([1e100, 2e100])),
            );
            let camera = Camera::fitted(scene.bounds().unwrap());
            let mut uploaded = renderer.upload(&scene).unwrap();
            let reference = renderer.create_target(32, 32).unwrap();
            renderer.render(&mut uploaded, &camera, &reference).unwrap();
            let before = renderer.read_rgba(&reference).unwrap();
            let old_target = renderer.create_target(32, 32).unwrap();
            let new_target = renderer.create_target(32, 32).unwrap();
            let mut encoder = renderer.device.create_command_encoder(&Default::default());
            renderer
                .encode(&mut encoder, &mut uploaded, &camera, &old_target)
                .unwrap();
            scene.actors[0].transfer.as_mut().unwrap().range = range;
            assert_eq!(renderer.sync(&mut uploaded, &scene).unwrap(), rebuilt);
            renderer
                .encode(&mut encoder, &mut uploaded, &camera, &new_target)
                .unwrap();
            renderer.queue.submit([encoder.finish()]);
            assert_eq!(renderer.read_rgba(&old_target).unwrap(), before);
            let after = renderer.read_rgba(&new_target).unwrap();
            renderer.render(&mut uploaded, &camera, &reference).unwrap();
            assert_eq!(renderer.read_rgba(&reference).unwrap(), after);
            assert_ne!(before.rgba, after.rgba);
        }
    }

    #[test]
    fn scalar_only_sync_replaces_only_scalar_buffers() {
        let Some(renderer) = renderer() else {
            return;
        };
        let data = DataSet::surface(
            "scalar sync",
            vec![[-0.8, -0.8, 0.0], [0.8, -0.8, 0.0], [0.0, 0.8, 0.0]],
            &[[0, 1, 2]],
        )
        .with_field(Field::scalar("p", vec![0.0, 0.5, 1.0]));
        let mut scene = Scene::new()
            .with_actor(Actor::new(data).coloured_by("p", TransferFunction::viridis([0.0, 1.0])));
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut uploaded = renderer.upload(&scene).unwrap();
        let reference = renderer.create_target(32, 32).unwrap();
        renderer.render(&mut uploaded, &camera, &reference).unwrap();
        let before = renderer.read_rgba(&reference).unwrap();
        let positions_before = uploaded.actors[0].chunks[0].vertices[0].clone();
        let normals_before = uploaded.actors[0].chunks[0].vertices[1].clone();
        let scalars_before = uploaded.actors[0].chunks[0].vertices[2].clone();

        // Encode a pass against the old buffers, then change only the
        // scalar field values (new allocation, same validity pattern).
        let old_target = renderer.create_target(32, 32).unwrap();
        let new_target = renderer.create_target(32, 32).unwrap();
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        renderer
            .encode(&mut encoder, &mut uploaded, &camera, &old_target)
            .unwrap();
        scene.actors[0].dataset.point_data[0].data =
            gpui_mesh::FieldData::Scalar(vec![1.0, 0.5, 0.0].into());
        assert!(renderer.sync(&mut uploaded, &scene).unwrap());
        assert_eq!(
            uploaded.actors[0].chunks[0].vertices[0], positions_before,
            "positions buffer must not be re-uploaded"
        );
        assert_eq!(
            uploaded.actors[0].chunks[0].vertices[1], normals_before,
            "normals buffer must not be re-uploaded"
        );
        assert_ne!(
            uploaded.actors[0].chunks[0].vertices[2], scalars_before,
            "scalar buffer is replaced, not written in place"
        );
        renderer
            .encode(&mut encoder, &mut uploaded, &camera, &new_target)
            .unwrap();
        renderer.queue.submit([encoder.finish()]);
        assert_eq!(
            renderer.read_rgba(&old_target).unwrap(),
            before,
            "previously encoded pass keeps old scalars"
        );
        let after = renderer.read_rgba(&new_target).unwrap();
        assert_ne!(before.rgba, after.rgba, "new scalars change the render");
        assert_eq!(scene.preparation_stats().scalar_updates, 1);
    }

    #[test]
    fn budgeted_sync_pages_actors_in_and_culls_offscreen_chunks() {
        let Some(renderer) = renderer() else {
            return;
        };
        let quad_at = |x: f64| {
            DataSet::surface(
                "quad",
                vec![
                    [x - 0.4, -0.4, 0.0],
                    [x + 0.4, -0.4, 0.0],
                    [x + 0.4, 0.4, 0.0],
                    [x - 0.4, 0.4, 0.0],
                ],
                &[[0, 1, 2], [0, 2, 3]],
            )
        };
        let mut hidden = Actor::new(quad_at(-50.0));
        hidden.visible = false;
        let scene = Scene::new()
            .with_actor(Actor::new(quad_at(0.0)).color([1.0, 0.0, 0.0, 1.0]))
            .with_actor(hidden)
            .with_actor(Actor::new(quad_at(50.0)).color([0.0, 1.0, 0.0, 1.0]))
            .with_actor(Actor::new(quad_at(100.0)).color([0.0, 0.0, 1.0, 1.0]));
        let mut uploaded = renderer.upload(&Scene::new()).unwrap();
        // One byte of budget still pages in exactly one actor per sync.
        assert!(renderer.sync_with_budget(&mut uploaded, &scene, 1).unwrap());
        assert!(!uploaded.upload_complete());
        assert_eq!(uploaded.actors.len(), 1);
        assert!(renderer.sync_with_budget(&mut uploaded, &scene, 1).unwrap());
        assert_eq!(uploaded.actors.len(), 2);
        assert!(
            renderer
                .sync_with_budget(&mut uploaded, &scene, u64::MAX)
                .unwrap()
        );
        assert!(uploaded.upload_complete());
        assert_eq!(uploaded.actors.len(), 3);
        let mut paged = renderer.upload(&Scene::new()).unwrap();
        let two_quad_bytes = 2 * (4 * 7 * 4 + 6 * 4);
        renderer
            .sync_with_budget(&mut paged, &scene, two_quad_bytes)
            .unwrap();
        assert!(!paged.upload_complete());
        assert_eq!(paged.actors.len(), 2);
        renderer
            .sync_with_budget(&mut paged, &scene, two_quad_bytes)
            .unwrap();
        assert!(paged.upload_complete());
        assert_eq!(paged.actors.len(), 3);
        // Camera fitted to the first quad only: the far quads' chunks
        // are frustum-culled, and resize to the same size reuses.
        let first_bounds = quad_at(0.0).bounds().unwrap();
        let camera = Camera::fitted(first_bounds);
        let mut target = renderer.create_target(32, 32).unwrap();
        let culled_before = renderer.stats().chunks_culled;
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        assert!(
            renderer.stats().chunks_culled > culled_before,
            "offscreen chunks must be culled: {:?}",
            renderer.stats()
        );
        let color_view = target.color_view().clone();
        renderer.resize_target(&mut target, 32, 32).unwrap();
        assert_eq!(
            *target.color_view(),
            color_view,
            "same-size resize reuses textures"
        );
        renderer.resize_target(&mut target, 48, 48).unwrap();
        assert_eq!((target.width, target.height), (48, 48));
    }

    #[test]
    fn frustum_culling_keeps_visible_and_rejects_behind() {
        let bounds = gpui_mesh::Bounds {
            min: [-1.0, -1.0, -1.0],
            max: [1.0, 1.0, 1.0],
        };
        let camera = Camera::fitted(bounds);
        let frame = camera.gpu_frame(1.0).unwrap();
        let (vp, _) = frame.project_origin([0.0; 3], false).unwrap();
        // The fitted volume itself must survive.
        assert!(!frustum_culls(&vp, [[-1.0; 3], [1.0; 3]]), "vp={vp:?}");
        // A box far to the side is culled.
        assert!(frustum_culls(&vp, [[100.0, -1.0, -1.0], [101.0, 1.0, 1.0]]));
        // A box behind the camera (opposite the view direction) is culled:
        // fitted cameras look from +offset toward the target, so +Z far
        // behind the eye is outside.
        assert!(frustum_culls(&vp, [[-1.0, -1.0, 100.0], [1.0, 1.0, 101.0]]));
    }

    #[test]
    fn upload_arithmetic_and_shared_actor_storage_are_preflighted() {
        checked_resource_sum(u64::MAX, 1, u64::MAX).unwrap_err();
        assert_eq!(checked_resource_sum(17, 23, 40).unwrap(), 40);
        checked_resource_sum(17, 23, 39).unwrap_err();
        let actor = Actor::new(DataSet::surface(
            "triangle",
            vec![[0.0; 3]; 3],
            &[[0, 1, 2]],
        ));
        let scene = Scene::new().with_actor(actor.clone()).with_actor(actor);
        let prepared = scene.prepare().unwrap();
        // The CPU cache shares geometry, but GPU upload currently duplicates it.
        assert!(Arc::ptr_eq(
            prepared.actors[0].as_ref().unwrap(),
            prepared.actors[1].as_ref().unwrap()
        ));
        let expected = 2 * (96 + ACTOR_MATERIAL_BYTES);
        let mut limits = crate::GpuUploadLimits {
            max_resource_bytes: expected,
            ..Default::default()
        };
        let plan = upload_plan(&prepared, u64::MAX, 1024, limits, 0).unwrap();
        assert_eq!(plan.geometry_bytes, 192);
        assert_eq!(plan.actor_geometry, [96, 96]);
        assert_eq!(plan.resource_bytes, expected);
        limits.max_resource_bytes -= 1;
        assert!(upload_plan(&prepared, u64::MAX, 1024, limits, 0).is_err());
        assert!(matches!(
            upload_plan(&prepared, 191, 1024, crate::GpuUploadLimits::default(), 0),
            Err(SceneError::ResourceLimit {
                resource: "GPU material uniform buffer bytes",
                ..
            })
        ));
        assert!(matches!(
            upload_plan(
                &prepared,
                u64::MAX,
                1023,
                crate::GpuUploadLimits::default(),
                0
            ),
            Err(SceneError::ResourceLimit {
                resource: "GPU material LUT width",
                ..
            })
        ));
        let line = Actor::new(DataSet::new(
            "lines",
            vec![[0.0; 3]; 2],
            gpui_mesh::Cells::lines(&[[0, 1]; 9]),
        ));
        let mut hidden = scene.actors[0].clone();
        hidden.visible = false;
        let mixed = Scene::new()
            .with_actor(line)
            .with_actor(hidden)
            .with_actor(scene.actors[0].clone());
        let plan = upload_plan(
            &mixed.prepare().unwrap(),
            u64::MAX,
            1024,
            crate::GpuUploadLimits::default(),
            0
        )
        .unwrap();
        assert_eq!(plan.actor_geometry, [9 * 32, 96]);
    }

    #[test]
    fn primitive_packing_and_replacement_respect_host_limits() {
        let Some(renderer) = renderer() else {
            return;
        };
        let data = DataSet::new(
            "line",
            vec![[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0]],
            gpui_mesh::Cells::lines(&[[0, 1]; 9]),
        );
        let mut scene = Scene::new()
            .with_actor(Actor::new(data))
            .with_gpu_upload_limits(crate::GpuUploadLimits {
                max_resource_bytes: 9 * 32 + ACTOR_MATERIAL_BYTES,
                max_primitive_staging_bytes: 32,
            });
        scene.gpu_upload_limits.max_resource_bytes -= 1;
        assert!(renderer.upload(&scene).is_err());
        assert!(
            renderer.line_pipelines.get().is_none(),
            "failure precedes new primitive resources"
        );
        scene.gpu_upload_limits.max_resource_bytes += 1;
        scene.gpu_upload_limits.max_primitive_staging_bytes = 31;
        assert!(renderer.upload(&scene).is_err());
        assert!(renderer.line_pipelines.get().is_none());
        scene.gpu_upload_limits.max_primitive_staging_bytes = 32;
        let mut uploaded = renderer.upload(&scene).unwrap();
        assert_eq!(uploaded.geometry_bytes, 9 * 32);
        assert_eq!(
            uploaded.resource_bytes(),
            scene.gpu_upload_limits.max_resource_bytes
        );
        assert_eq!(uploaded.actors[0].primitives.len(), 9);
        assert!(
            uploaded.actors[0]
                .primitives
                .iter()
                .all(|buffer| buffer.vertices.size() == 32)
        );
        let target = renderer.create_target(32, 32).unwrap();
        let camera = Camera::fitted(scene.bounds().unwrap());
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let expected = renderer.read_rgba(&target).unwrap();
        let old_bytes = uploaded.resource_bytes();
        uploaded.geometry_bytes = 0; // Public diagnostics must not control admission.
        scene.gpu_upload_limits.max_resource_bytes = old_bytes - 1;
        renderer.sync(&mut uploaded, &scene).unwrap_err();
        scene.gpu_upload_limits.max_resource_bytes = old_bytes;
        scene.gpu_upload_limits.max_primitive_staging_bytes = 0;
        assert!(
            !renderer.sync(&mut uploaded, &scene).unwrap(),
            "resident data needs no repacking"
        );
        scene.gpu_upload_limits.max_primitive_staging_bytes = 32;
        Arc::make_mut(&mut scene.actors[0].dataset.positions)[0][0] -= 0.1;
        scene.gpu_upload_limits.max_resource_bytes = old_bytes * 2 - 1;
        assert!(
            renderer.sync(&mut uploaded, &scene).is_err(),
            "old plus replacement must fit"
        );
        assert_eq!(uploaded.resource_bytes(), old_bytes);
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        assert_eq!(renderer.read_rgba(&target).unwrap().rgba, expected.rgba);
        scene.gpu_upload_limits.max_resource_bytes += 1;
        assert!(renderer.sync(&mut uploaded, &scene).unwrap());
        assert_eq!(uploaded.resource_bytes(), old_bytes);
        assert_eq!(scene.preparation_stats().geometry_builds, 2);
    }

    #[test]
    fn primitive_chunks_follow_device_and_draw_limits_without_allocating() {
        assert_eq!(primitive_capacity(64, 2).unwrap(), 2);
        assert_eq!(primitive_capacity(64, 1).unwrap(), 4);
        assert!(matches!(
            primitive_capacity(31, 2),
            Err(SceneError::ResourceLimit {
                requested: 32,
                limit: 31,
                ..
            })
        ));
        assert_eq!(
            primitive_capacity(u64::MAX, 1).unwrap(),
            crate::prepare::DEFAULT_MAX_TRIANGLES
        );
    }

    #[test]
    fn primitive_pipelines_and_vertex_buffers_are_lazy_and_resident() {
        let Some(renderer) = renderer() else {
            return;
        };
        assert!(renderer.line_pipelines.get().is_none());
        assert!(renderer.point_pipelines.get().is_none());
        let surface = Scene::new().with_actor(crate::Actor::new(DataSet::surface(
            "surface",
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        )));
        renderer.upload(&surface).unwrap();
        assert!(renderer.line_pipelines.get().is_none());
        assert!(renderer.point_pipelines.get().is_none());
        let data = DataSet::new(
            "primitive",
            vec![[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0]],
            gpui_mesh::Cells::from_cells(&[
                (gpui_mesh::CellType::Line, &[0, 1]),
                (gpui_mesh::CellType::Vertex, &[0]),
            ]),
        )
        .with_field(Field::scalar("p", vec![0.0, 1.0]));
        let mut scene = Scene::new()
            .with_actor(Actor::new(data).coloured_by("p", TransferFunction::viridis([0.0, 1.0])));
        let mut uploaded = renderer.upload(&scene).unwrap();
        assert!(renderer.line_pipelines.get().is_some());
        assert!(renderer.point_pipelines.get().is_some());
        assert_eq!(uploaded.geometry_bytes, 48);
        let handles = uploaded.actors[0]
            .primitives
            .iter()
            .map(|p| &raw const p.vertices)
            .collect::<Vec<_>>();
        let target = renderer.create_target(48, 48).unwrap();
        let mut camera = Camera::fitted(scene.bounds().unwrap());
        for _ in 0..12 {
            camera.orbit(0.01, 0.01);
            scene.actors[0].opacity = 0.5;
            assert!(!renderer.sync(&mut uploaded, &scene).unwrap());
            renderer.render(&mut uploaded, &camera, &target).unwrap();
            assert_eq!(
                handles,
                uploaded.actors[0]
                    .primitives
                    .iter()
                    .map(|p| &raw const p.vertices)
                    .collect::<Vec<_>>()
            );
        }
        assert_eq!(scene.preparation_stats().geometry_builds, 1);
        scene.actors[0].dataset.point_data[0].valid = Some(vec![false, true].into());
        assert!(renderer.sync(&mut uploaded, &scene).unwrap());
        assert_eq!(uploaded.geometry_bytes, 0);
        assert!(uploaded.actors[0].primitives.is_empty());
    }

    #[test]
    fn gpu_buffer_and_index_limits_are_checked_without_large_allocations() {
        assert_eq!(buffer_bytes(16, 64, "test").unwrap(), 64);
        assert!(matches!(
            buffer_bytes(17, 64, "test"),
            Err(SceneError::ResourceLimit {
                requested: 68,
                limit: 64,
                ..
            })
        ));
        assert_eq!(index_count(u32::MAX as usize, "test").unwrap(), u32::MAX);
        #[cfg(target_pointer_width = "64")]
        assert!(
            matches!(
                index_count(u32::MAX as usize + 1, "test"),
                Err(SceneError::ResourceLimit { .. })
            ) && matches!(
                buffer_bytes(usize::MAX, u64::MAX, "test"),
                Err(SceneError::ResourceLimit { .. })
            )
        );
        let mut chunk = crate::GpuChunk {
            bounds: None,
            origin: [0.0; 3],
            positions: vec![0.0; 9],
            normals: vec![0.0; 9],
            scalars: vec![0.0; 3],
            scalar_domain: None,
            indices: vec![0, 1, 2],
            edges: vec![0, 1, 1, 2, 0, 2],
            phasors: Vec::new(),
            disp_re: Vec::new(),
            disp_im: Vec::new(),
        };
        assert_eq!(chunk_layout(&chunk, 36).unwrap(), (3, 6, 120));
        chunk.edges = vec![0; 10];
        assert!(matches!(
            chunk_layout(&chunk, 36),
            Err(SceneError::ResourceLimit {
                resource: "GPU wireframe buffer bytes",
                requested: 40,
                limit: 36
            })
        ));
    }

    #[test]
    fn wireframe_buffers_stay_resident_across_camera_and_material_updates() {
        let Some(renderer) = renderer() else {
            return;
        };
        let data = DataSet::surface(
            "wire",
            vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
            &[[0, 1, 2], [0, 2, 3]],
        );
        let mut scene = Scene::new().with_actor(Actor::new(data).wireframe(true));
        let mut uploaded = renderer.upload(&scene).unwrap();
        assert_eq!(uploaded.geometry_bytes, 176);
        let buffer = &raw const uploaded.actors[0].chunks[0].edges.as_ref().unwrap().0;
        let target = renderer.create_target(32, 32).unwrap();
        let mut camera = Camera::fitted(scene.bounds().unwrap());
        for _ in 0..12 {
            scene.actors[0].opacity = 0.5;
            scene.actors[0].color = [0.0, 1.0, 0.0, 1.0];
            assert!(!renderer.sync(&mut uploaded, &scene).unwrap());
            camera.orbit(0.01, 0.005);
            renderer.render(&mut uploaded, &camera, &target).unwrap();
            assert_eq!(
                buffer,
                &raw const uploaded.actors[0].chunks[0].edges.as_ref().unwrap().0
            );
        }
        assert_eq!(scene.preparation_stats().geometry_builds, 1);
        scene.actors[0].wireframe = false;
        assert!(renderer.sync(&mut uploaded, &scene).unwrap());
        assert!(uploaded.actors[0].chunks[0].edges.is_none());
    }

    #[test]
    fn gpu_render_matches_scene_and_updates_by_uniform_only() {
        let Some(renderer) = renderer() else {
            return;
        };
        let dataset = DataSet::structured_grid("g", [6, 6, 6], [-1.0; 3], [0.4; 3])
            .unwrap()
            .with_field(Field::scalar(
                "p",
                (0..216).map(|i| f64::from(i) / 216.0).collect::<Vec<_>>(),
            ));
        let scene = Scene::new().with_actor(
            Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 1.0])),
        );
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut gpu_scene = renderer.upload(&scene).unwrap();
        assert!(gpu_scene.geometry_bytes > 0);
        let target = renderer.create_target(96, 96).unwrap();
        renderer.render(&mut gpu_scene, &camera, &target).unwrap();
        let frame = renderer.read_rgba(&target).unwrap();
        let centre = frame.rgba[((48 * 96 + 48) * 4) as usize..][..3].to_vec();
        assert_ne!(centre, vec![20, 23, 28], "centre shows the surface");
        // Semantic check against the software rasterizer: coverage and
        // per-pixel colour must agree within LUT-quantization tolerance,
        // not merely differ from the background.
        let software = crate::render(&scene, &camera, 96, 96).unwrap();
        let covered = |frame: &crate::Frame| {
            // Each backend quantizes the background slightly differently;
            // measure coverage against the frame's own corner pixel.
            let background = frame.rgba[..3].to_vec();
            frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[..3] != background[..])
                .count()
        };
        let (gpu_covered, cpu_covered) = (covered(&frame), covered(&software));
        assert!(
            gpu_covered.abs_diff(cpu_covered) * 20 <= cpu_covered.max(1),
            "coverage gpu {gpu_covered} vs cpu {cpu_covered}"
        );
        let mean_diff: f64 = frame
            .rgba
            .iter()
            .zip(software.rgba.iter())
            .map(|(a, b)| f64::from(a.abs_diff(*b)))
            .sum::<f64>()
            / frame.rgba.len() as f64;
        assert!(mean_diff < 6.0, "gpu/cpu mean channel diff {mean_diff}");

        // Orbit and re-render: same buffers, different picture.
        let mut orbited = camera;
        orbited.orbit(1.2, 0.3);
        renderer.render(&mut gpu_scene, &orbited, &target).unwrap();
        let frame2 = renderer.read_rgba(&target).unwrap();
        let changed = frame
            .rgba
            .iter()
            .zip(frame2.rgba.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed > 1_000, "orbit changes the frame ({changed})");
    }

    #[test]
    fn shared_device_encoding_preserves_cameras_in_one_host_submission() {
        let Some(owner) = renderer() else { return };
        let renderer = GpuRenderer::from_shared_device(
            Arc::clone(&owner.device),
            Arc::clone(&owner.queue),
            owner.format,
        )
        .unwrap();
        assert!(Arc::ptr_eq(&owner.device, &renderer.device));
        assert!(Arc::ptr_eq(&owner.queue, &renderer.queue));
        let dataset =
            DataSet::structured_grid("asymmetric", [3, 4, 5], [-1.0; 3], [0.5; 3]).unwrap();
        let scene = Scene::new().with_actor(Actor::new(dataset).color([1.0, 0.2, 0.1, 1.0]));
        let first_camera = Camera::fitted(scene.bounds().unwrap());
        let mut second_camera = first_camera;
        second_camera.orbit(1.4, 0.4);
        let mut uploaded = renderer.upload(&scene).unwrap();
        let first = renderer.create_target(48, 48).unwrap();
        let second = renderer.create_target(48, 48).unwrap();
        let mut encoder = owner.device.create_command_encoder(&Default::default());
        renderer
            .encode(&mut encoder, &mut uploaded, &first_camera, &first)
            .unwrap();
        renderer
            .encode(&mut encoder, &mut uploaded, &second_camera, &second)
            .unwrap();
        owner.queue.submit([encoder.finish()]);
        let actual_first = renderer.read_rgba(&first).unwrap();
        let actual_second = renderer.read_rgba(&second).unwrap();
        assert_ne!(actual_first.rgba, actual_second.rgba);
        renderer
            .render(&mut uploaded, &first_camera, &first)
            .unwrap();
        assert_eq!(actual_first.rgba, renderer.read_rgba(&first).unwrap().rgba);
        renderer
            .render(&mut uploaded, &second_camera, &second)
            .unwrap();
        assert_eq!(
            actual_second.rgba,
            renderer.read_rgba(&second).unwrap().rgba
        );

        // A host can preserve its existing color when encoding empty content.
        let mut empty = renderer.upload(&Scene::new()).unwrap();
        let mut encoder = owner.device.create_command_encoder(&Default::default());
        renderer
            .encode_to_views(
                &mut encoder,
                &mut empty,
                &first_camera,
                GpuAttachments {
                    color: first.color_view(),
                    depth: &first.depth_view,
                    size: [48, 48],
                    load: wgpu::LoadOp::Load,
                },
            )
            .unwrap();
        owner.queue.submit([encoder.finish()]);
        assert_eq!(actual_first.rgba, renderer.read_rgba(&first).unwrap().rgba);
    }

    #[test]
    fn material_updates_keep_geometry_and_encoded_material_revisions() {
        let Some(renderer) = renderer() else {
            return;
        };
        let dataset = DataSet::structured_grid("material", [2; 3], [-0.5; 3], [1.0; 3]).unwrap();
        let mut scene = Scene::new().with_actor(Actor::new(dataset).color([1.0, 0.0, 0.0, 1.0]));
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut uploaded = renderer.upload(&scene).unwrap();
        let buffer = &raw const uploaded.actors[0].chunks[0].vertices[0];
        scene.clear_preparation();
        let red = renderer.create_target(32, 32).unwrap();
        let green = renderer.create_target(32, 32).unwrap();
        let mut encoder = renderer.device.create_command_encoder(&Default::default());
        renderer
            .encode(&mut encoder, &mut uploaded, &camera, &red)
            .unwrap();
        scene.actors[0].color = [0.0, 1.0, 0.0, 1.0];
        assert!(!renderer.sync(&mut uploaded, &scene).unwrap());
        assert_eq!(buffer, &raw const uploaded.actors[0].chunks[0].vertices[0]);
        assert_eq!(scene.preparation_stats().retained_bytes, 0);
        assert_eq!(scene.preparation_stats().geometry_builds, 1);
        renderer
            .encode(&mut encoder, &mut uploaded, &camera, &green)
            .unwrap();
        renderer.queue.submit([encoder.finish()]);
        let center = ((16 * 32 + 16) * 4) as usize;
        let r = renderer.read_rgba(&red).unwrap();
        let g = renderer.read_rgba(&green).unwrap();
        assert!(r.rgba[center] > 100 && r.rgba[center + 1] == 0);
        assert!(g.rgba[center] == 0 && g.rgba[center + 1] > 100);
        scene.actors[0].clip_planes = vec![
            crate::ClipPlane {
                origin: [0.0; 3],
                normal: [1.0, 0.0, 0.0]
            };
            7
        ];
        assert!(matches!(
            renderer.sync(&mut uploaded, &scene),
            Err(GpuRenderError::UnsupportedFeature(_))
        ));
    }

    #[test]
    fn readback_exports_straight_rgba_and_uploads_wireframe() {
        let Some(renderer) = renderer() else {
            return;
        };
        let mut scene = Scene::new();
        scene.background = [1.0, 0.0, 0.0, 0.5];
        let target = renderer.create_target(4, 4).unwrap();
        let mut uploaded = renderer.upload(&scene).unwrap();
        renderer
            .render(&mut uploaded, &Camera::default(), &target)
            .unwrap();
        let frame = renderer.read_rgba(&target).unwrap();
        assert_eq!(&frame.rgba[..3], &[255, 0, 0]);
        assert!((127..=128).contains(&frame.rgba[3]), "alpha={}", frame.rgba[3]);
        let mut flat = Actor::new(DataSet::surface(
            "flat",
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        ))
        .color([0.0, 1.0, 0.0, 0.5]);
        flat.transfer = Some(TransferFunction::viridis([0.0, 1.0]));
        let mut flat_scene = Scene::new().with_actor(flat);
        flat_scene.background = [0.0; 4];
        let camera = Camera::fitted(flat_scene.bounds().unwrap());
        let target = renderer.create_target(32, 32).unwrap();
        let mut uploaded = renderer.upload(&flat_scene).unwrap();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let frame = renderer.read_rgba(&target).unwrap();
        // Flat colors pass through the byte LUT: 0.5 truncates to 127.
        let green = frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .max_by_key(|pixel| pixel[1])
            .unwrap();
        assert!(
            green[0] == 0 && green[1] > 100 && green[2] == 0 && green[3] == 127,
            "flat color with inactive transfer: {green:?}"
        );
        let cpu = crate::render(&flat_scene, &camera, 32, 32).unwrap();
        let mut compared = 0;
        for (gpu, cpu) in frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(cpu.rgba.as_chunks::<4>().0.iter())
        {
            if gpu[3] > 0 && cpu[3] > 0 {
                compared += 1;
                assert_eq!(gpu[3], cpu[3]);
                assert!(
                    gpu.iter().zip(cpu).all(|(a, b)| a.abs_diff(*b) <= 2),
                    "straight RGBA CPU/GPU quantization: {cpu:?}, {gpu:?}"
                );
            }
        }
        assert!(compared > 50);
        let actor = Actor::new(DataSet::surface(
            "triangle",
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        ))
        .wireframe(true);
        let uploaded = renderer.upload(&Scene::new().with_actor(actor)).unwrap();
        assert_eq!(uploaded.actors[0].chunks[0].edges.as_ref().unwrap().1, 6);
    }

    #[test]
    fn clipped_surface_is_translation_invariant() {
        let Some(renderer) = renderer() else { return };
        let mut expected = None;
        for center in [0.0, 1000.125, 1e9 + 0.125, 1e12 + 0.125] {
            let dataset = DataSet::structured_grid(
                "translated",
                [3; 3],
                [center - 1.0, -1.0, -1.0],
                [1.0; 3],
            )
            .unwrap();
            let scene =
                Scene::new().with_actor(Actor::new(dataset).color([1.0, 0.0, 0.0, 1.0]).clip(
                    crate::ClipPlane {
                        origin: [center, 0.0, 0.0],
                        normal: [1.0, 0.0, 0.0],
                    },
                ));
            let camera = Camera::fitted(scene.bounds().unwrap());
            let mut uploaded = renderer.upload(&scene).unwrap();
            let target = renderer.create_target(64, 64).unwrap();
            renderer.render(&mut uploaded, &camera, &target).unwrap();
            let frame = renderer.read_rgba(&target).unwrap();
            let red = frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > p[1].saturating_add(20))
                .count();
            assert!(red > 100, "surface disappeared at {center}");
            if let Some(count) = expected {
                assert_eq!(red, count, "translation {center}");
            } else {
                expected = Some(red);
            }
            {
                let cpu = crate::render(&scene, &camera, 64, 64).unwrap();
                let cpu_red = cpu
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[0] > p[1].saturating_add(20))
                    .count();
                assert_eq!(red, cpu_red);
            }
        }
    }

    #[test]
    fn oblique_multi_actor_clipping_matches_cpu_coverage_at_large_origins() {
        let Some(renderer) = renderer() else {
            return;
        };
        let target = renderer.create_target(96, 64).unwrap();
        let coverage = |frame: &Frame, channel: usize| {
            frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[channel] > pixel[1 - channel].saturating_add(20))
                .count()
        };
        let mut reference = None;
        for offset in [0.0, 1000.125, 1e9 + 0.125, 1e12 + 0.125] {
            let scene = crate::scene::translated_clipped_scene(offset);
            let camera = Camera::fitted(scene.bounds().unwrap());
            let mut uploaded = renderer.upload(&scene).unwrap();
            renderer.render(&mut uploaded, &camera, &target).unwrap();
            let gpu = renderer.read_rgba(&target).unwrap();
            let cpu = crate::render(&scene, &camera, 96, 64).unwrap();
            for channel in 0..2 {
                let (gpu_count, cpu_count) = (coverage(&gpu, channel), coverage(&cpu, channel));
                assert!(gpu_count > 20);
                assert!(
                    gpu_count.abs_diff(cpu_count) <= 4,
                    "channel {channel}, offset {offset}: GPU {gpu_count}, CPU {cpu_count}"
                );
            }
            if let Some(reference) = &reference {
                assert_eq!(&gpu.rgba, reference, "GPU translation {offset}");
            } else {
                reference = Some(gpu.rgba);
            }
        }
    }

    #[test]
    fn clipping_is_invariant_to_normal_magnitude_and_distant_tangential_points() {
        let Some(renderer) = renderer() else {
            return;
        };
        let dataset = DataSet::structured_grid("equations", [3; 3], [-1.0; 3], [1.0; 3]).unwrap();
        let mut scene =
            Scene::new().with_actor(Actor::new(dataset).color([1.0, 0.0, 0.0, 1.0]).clip(
                crate::ClipPlane {
                    origin: [0.125, 0.0, 0.0],
                    normal: [1.0, 1.0, 0.0],
                },
            ));
        let camera = Camera::fitted(scene.bounds().unwrap());
        let target = renderer.create_target(64, 64).unwrap();
        let mut uploaded = renderer.upload(&scene).unwrap();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let reference_gpu = renderer.read_rgba(&target).unwrap();
        let reference_cpu = crate::render(&scene, &camera, 64, 64).unwrap();
        for magnitude in [1e-300, 1.0, 1e300] {
            for tangent in [0.0, 1e12] {
                scene.actors[0].clip_planes[0] = crate::ClipPlane {
                    origin: [tangent + 0.125, -tangent, 1e250],
                    normal: [magnitude, magnitude, 0.0],
                };
                assert!(!renderer.sync(&mut uploaded, &scene).unwrap());
                renderer.render(&mut uploaded, &camera, &target).unwrap();
                assert_eq!(
                    reference_gpu.rgba,
                    renderer.read_rgba(&target).unwrap().rgba
                );
                assert_eq!(
                    reference_cpu.rgba,
                    crate::render(&scene, &camera, 64, 64).unwrap().rgba
                );
            }
        }
        scene.actors[0].clip_planes.clear();
        renderer.sync(&mut uploaded, &scene).unwrap();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let full_gpu = renderer.read_rgba(&target).unwrap();
        let full_cpu = crate::render(&scene, &camera, 64, 64).unwrap();
        for (origin, normal, keep) in [
            ([1e250, 0.0, 0.0], [1.0, 0.0, 0.0], false),
            ([1e250, 0.0, 0.0], [-1.0, 0.0, 0.0], true),
            ([1e250; 3], [0.0; 3], true),
        ] {
            scene.actors[0].clip_planes = vec![crate::ClipPlane { origin, normal }];
            renderer.sync(&mut uploaded, &scene).unwrap();
            renderer.render(&mut uploaded, &camera, &target).unwrap();
            let gpu = renderer.read_rgba(&target).unwrap();
            let cpu = crate::render(&scene, &camera, 64, 64).unwrap();
            if keep {
                assert_eq!(full_gpu.rgba, gpu.rgba);
                assert_eq!(full_cpu.rgba, cpu.rgba);
            } else {
                assert!(gpu.rgba.as_chunks::<4>().0.iter().all(|p| p[0] < 30));
                assert!(cpu.rgba.as_chunks::<4>().0.iter().all(|p| p[0] < 30));
            }
        }
    }

    #[test]
    fn unsupported_clip_precision_does_not_partially_update_other_materials() {
        let Some(renderer) = renderer() else {
            return;
        };
        let mut scene = crate::scene::translated_clipped_scene(0.0);
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut uploaded = renderer.upload(&scene).unwrap();
        let target = renderer.create_target(64, 64).unwrap();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let before = renderer.read_rgba(&target).unwrap();
        scene.background = [1.0; 4];
        scene.actors[0].color = [0.0, 0.0, 1.0, 1.0];
        scene.actors[1].clip_planes[0].normal = [1.0, 1e-100, 0.0];
        assert!(matches!(
            renderer.sync(&mut uploaded, &scene),
            Err(GpuRenderError::Scene(SceneError::UnsupportedPrecision(_)))
        ));
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        assert_eq!(before.rgba, renderer.read_rgba(&target).unwrap().rgba);
        let sensitive = crate::scene::coefficient_sensitive_scene();
        assert!(matches!(
            renderer.upload(&sensitive),
            Err(GpuRenderError::Scene(SceneError::UnsupportedPrecision(_)))
        ));
    }

    #[test]
    fn invalid_camera_errors_before_changing_the_render_target() {
        let Some(renderer) = renderer() else {
            return;
        };
        let mut uploaded = renderer.upload(&Scene::new()).unwrap();
        let target = renderer.create_target(4, 4).unwrap();
        let mut camera = Camera::default();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let before = renderer.read_rgba(&target).unwrap();
        camera.near = camera.far;
        assert!(matches!(
            renderer.render(&mut uploaded, &camera, &target),
            Err(GpuRenderError::Scene(SceneError::InvalidCamera(_)))
        ));
        assert_eq!(before.rgba, renderer.read_rgba(&target).unwrap().rgba);
    }

    #[test]
    fn empty_filtered_content_is_a_valid_background_in_both_backends() {
        let Some(renderer) = renderer() else { return };
        let dataset = DataSet::new(
            "empty",
            Vec::<[f64; 3]>::new(),
            gpui_mesh::Cells::from_cells(&[]),
        )
        .with_field(Field::scalar("p", Vec::<f64>::new()));
        dataset.validate().unwrap();
        let mut scene = Scene::new().with_actor(
            Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 1.0])),
        );
        scene.background = [0.2, 0.4, 0.6, 1.0];
        let cpu = crate::render(&scene, &Camera::default(), 16, 16).unwrap();
        let mut gpu = renderer.upload(&scene).unwrap();
        let target = renderer.create_target(16, 16).unwrap();
        renderer
            .render(&mut gpu, &Camera::default(), &target)
            .unwrap();
        assert_eq!(cpu.rgba, renderer.read_rgba(&target).unwrap().rgba);
        assert!(
            cpu.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [51, 102, 153, 255])
        );
    }

    #[test]
    fn rejected_transfer_updates_preserve_uploaded_materials_and_background() {
        let Some(renderer) = renderer() else { return };
        let dataset = DataSet::structured_grid("transaction", [2; 3], [-0.5; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", vec![0.5; 8]));
        let base = Scene::new()
            .with_actor(Actor::new(dataset.clone()).color([1.0, 0.0, 0.0, 1.0]))
            .with_actor(
                Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 1.0])),
            );
        let camera = Camera::fitted(base.bounds().unwrap());
        let target = renderer.create_target(32, 32).unwrap();
        let mut uploaded = renderer.upload(&base).unwrap();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let reference = renderer.read_rgba(&target).unwrap();
        for range in [[f64::NAN, 1.0], [2.0, 1.0], [0.0, f64::INFINITY]] {
            let mut changed = base.clone();
            changed.background = [1.0; 4];
            changed.actors[0].color = [0.0, 0.0, 1.0, 1.0];
            changed.actors[1].transfer.as_mut().unwrap().range = range;
            assert!(matches!(
                renderer.sync(&mut uploaded, &changed),
                Err(GpuRenderError::Scene(
                    SceneError::InvalidMaterial(_) | SceneError::UnsupportedPrecision(_)
                ))
            ));
            assert!(renderer.upload(&changed).is_err());
            assert_eq!(uploaded.actors[0].color, base.actors[0].color);
            assert_eq!(uploaded.background, base.background);
            renderer.render(&mut uploaded, &camera, &target).unwrap();
            assert_eq!(reference.rgba, renderer.read_rgba(&target).unwrap().rgba);
        }
    }

    #[test]
    fn masked_scalar_placeholders_do_not_occlude_the_background() {
        let Some(renderer) = renderer() else { return };
        let mut field = Field::scalar("p", vec![0.5; 27]);
        field.valid = Some(vec![false; 27].into());
        let dataset = DataSet::structured_grid("masked", [3; 3], [-1.0; 3], [1.0; 3])
            .unwrap()
            .with_field(field);
        let scene = Scene::new().with_actor(
            Actor::new(dataset).coloured_by("p", TransferFunction::viridis([0.0, 1.0])),
        );
        let camera = Camera::fitted(scene.bounds().unwrap());
        let target = renderer.create_target(32, 32).unwrap();
        let mut uploaded = renderer.upload(&scene).unwrap();
        renderer.render(&mut uploaded, &camera, &target).unwrap();
        let masked = renderer.read_rgba(&target).unwrap();
        let mut empty = renderer.upload(&Scene::new()).unwrap();
        renderer.render(&mut empty, &camera, &target).unwrap();
        assert_eq!(masked.rgba, renderer.read_rgba(&target).unwrap().rgba);
    }

    #[test]
    fn readback_budget_includes_padding_and_live_targets() {
        let limits = RenderLimits {
            max_dimension: 1000,
            max_frame_bytes: 268,
        };
        let layout = readback_layout(1, 1, limits).unwrap();
        assert_eq!(layout.buffer_bytes, 256);
        assert_eq!(layout.rgba_len, 4);
        assert!(
            readback_layout(
                1,
                1,
                RenderLimits {
                    max_frame_bytes: 267,
                    ..limits
                }
            )
            .is_err()
        );
        assert!(readback_layout(65_536, 65_536, RenderLimits::default()).is_err());
    }

    #[test]
    fn fused_unpremultiply_lut_matches_exact_integer_division_for_all_pairs() {
        for a in 1u32..=254 {
            let scale = UNPREMUL_SCALE[a as usize];
            for c in 0u32..=255 {
                let exact = ((c * 255 + a / 2) / a).min(255) as u8;
                let fast = ((c * scale + 0x8000) >> 16).min(255) as u8;
                assert_eq!(fast, exact, "mismatch for c={c}, a={a}");
            }
        }
        // Check fused row-unpadding + BGRA swizzle + un-premultiply on a 2x2 padded buffer.
        let padded = 256usize;
        let mut staged = vec![0u8; padded * 2];
        // Row 0: (B=0, G=64, R=128, A=128) -> straight RGBA (255, 128, 0, 128);
        //        (B=10, G=20, R=30, A=255) -> (30, 20, 10, 255)
        staged[0..8].copy_from_slice(&[0, 64, 128, 128, 10, 20, 30, 255]);
        // Row 1: (B=99, G=99, R=99, A=0) -> (0, 0, 0, 0);
        //        (B=255, G=0, R=0, A=255) -> (0, 0, 255, 255)
        staged[padded..padded + 8].copy_from_slice(&[99, 99, 99, 0, 255, 0, 0, 255]);
        let mut out = vec![0u8; 2 * 2 * 4];
        unpad_swizzle_unpremultiply(&staged, &mut out, 2, 8, padded, true);
        assert_eq!(
            out,
            vec![255, 128, 0, 128, 30, 20, 10, 255, 0, 0, 0, 0, 0, 0, 255, 255]
        );
    }

    #[test]
    fn rebased_chunk_bounds_matches_vertex_scan_in_o1() {
        let dataset =
            DataSet::structured_grid("bounds", [4, 5, 6], [1000.25, -50.5, 12.0], [0.5; 3])
                .unwrap();
        let scene = Scene::new().with_actor(Actor::new(dataset));
        let prepared = scene.prepare().unwrap();
        let chunk = &prepared.actors[0].as_ref().unwrap().chunks[0];
        assert!(chunk.bounds.is_some());
        assert_eq!(rebased_chunk_bounds(chunk), chunk_bounds(&chunk.positions));
    }

    #[test]
    fn pooled_uniform_scalar_lut_and_readback_buffers_are_reused() {
        let Some(renderer) = renderer() else { return };
        let data = DataSet::surface(
            "pool",
            vec![[-0.8, -0.8, 0.0], [0.8, -0.8, 0.0], [0.0, 0.8, 0.0]],
            &[[0, 1, 2]],
        )
        .with_field(Field::scalar("p", vec![0.0, 0.5, 1.0]));
        let mut scene = Scene::new()
            .with_actor(Actor::new(data).coloured_by("p", TransferFunction::viridis([0.0, 1.0])));
        let mut camera = Camera::fitted(scene.bounds().unwrap());
        let mut uploaded = renderer.upload(&scene).unwrap();
        let small = renderer.create_target(32, 32).unwrap();
        let large = renderer.create_target(96, 96).unwrap();

        // Uniform staging buffer is allocated once and reused across frames.
        renderer.render(&mut uploaded, &camera, &small).unwrap();
        let uniform_buf = renderer
            .uniform_staging
            .lock()
            .unwrap()
            .buffer
            .clone()
            .expect("uniform staging allocated");
        for _ in 0..8 {
            camera.orbit(0.1, 0.05);
            renderer.render(&mut uploaded, &camera, &small).unwrap();
            assert_eq!(
                renderer.uniform_staging.lock().unwrap().buffer.as_ref(),
                Some(&uniform_buf),
                "uniform staging buffer must be reused across frames"
            );
        }

        // Readback buffer is reused for same/smaller targets and grows for larger targets.
        let _ = renderer.read_rgba(&small).unwrap();
        let rb_small = renderer
            .readback_buffer
            .lock()
            .unwrap()
            .clone()
            .expect("readback buffer allocated");
        let _ = renderer.read_rgba(&small).unwrap();
        assert_eq!(
            renderer.readback_buffer.lock().unwrap().as_ref(),
            Some(&rb_small)
        );
        renderer.render(&mut uploaded, &camera, &large).unwrap();
        let _ = renderer.read_rgba(&large).unwrap();
        let rb_large = renderer
            .readback_buffer
            .lock()
            .unwrap()
            .clone()
            .expect("readback buffer grown");
        assert!(rb_large.size() > rb_small.size());
        let _ = renderer.read_rgba(&small).unwrap();
        assert_eq!(
            renderer.readback_buffer.lock().unwrap().as_ref(),
            Some(&rb_large),
            "smaller readback reuses larger pooled MAP_READ buffer"
        );

        // LUT ring grows up to LUT_RING_LEN then reuses textures in place.
        for step in 0..8 {
            let v = 1.0 + f64::from(step) * 0.1;
            scene.actors[0].transfer = Some(TransferFunction::viridis([0.0, v]));
            assert!(!renderer.sync(&mut uploaded, &scene).unwrap());
        }
        assert_eq!(uploaded.actors[0].lut_ring.len(), LUT_RING_LEN);
        let ring_snapshot: Vec<wgpu::Texture> = uploaded.actors[0]
            .lut_ring
            .iter()
            .map(|(t, _)| t.clone())
            .collect();
        scene.actors[0].transfer = Some(TransferFunction::coolwarm([0.0, 2.0]));
        assert!(!renderer.sync(&mut uploaded, &scene).unwrap());
        let ring_after: Vec<wgpu::Texture> = uploaded.actors[0]
            .lut_ring
            .iter()
            .map(|(t, _)| t.clone())
            .collect();
        assert_eq!(
            ring_snapshot, ring_after,
            "LUT ring must reuse textures without reallocation"
        );

        // Scalar ping-pong reuses the two vertex buffers across animation frames.
        let scalar_a = uploaded.actors[0].chunks[0].vertices[2].clone();
        scene.actors[0].dataset.point_data[0].data =
            gpui_mesh::FieldData::Scalar(vec![0.2, 0.4, 0.8].into());
        assert!(renderer.sync(&mut uploaded, &scene).unwrap());
        let scalar_b = uploaded.actors[0].chunks[0].vertices[2].clone();
        assert_ne!(scalar_a, scalar_b);
        scene.actors[0].dataset.point_data[0].data =
            gpui_mesh::FieldData::Scalar(vec![0.9, 0.5, 0.1].into());
        assert!(renderer.sync(&mut uploaded, &scene).unwrap());
        assert_eq!(
            uploaded.actors[0].chunks[0].vertices[2], scalar_a,
            "second scalar update must reuse original scalar buffer via ping-pong"
        );
    }

    #[test]
    fn phasor_marching_tets_picking_glyph_lic_and_balloon_execute_on_gpu() {
        let Some(renderer) = renderer() else { return };

        // 1. vs_phasor / fs_phasor + harmonic displacement warp at two phase angles.
        let ds_phasor = DataSet::surface(
            "phasor",
            vec![[-0.8, -0.8, 0.0], [0.8, -0.8, 0.0], [0.0, 0.8, 0.0]],
            &[[0, 1, 2]],
        )
        .with_field(Field::complex("p", vec![[1.0, 0.0], [0.5, 0.8], [0.0, 1.0]]))
        .with_field(Field::vector("u_re", vec![[0.0, 0.0, 0.25]; 3]))
        .with_field(Field::vector("u_im", vec![[0.0, 0.25, 0.0]; 3]));
        let mut params = HarmonicUniformParams {
            phase_rad: 0.0,
            mode: crate::shaders::ComplexDisplayMode::Instantaneous,
            warp_scale: 0.5,
            spl_floor_db: 0.0,
            p_ref_pa: 20.0e-6,
        };
        let mut phasor_scene = Scene::new().with_actor(
            Actor::new(ds_phasor)
                .phasor_by("p", TransferFunction::rdbu([-1.0, 1.0]), params)
                .harmonic_displacement("u_re", "u_im"),
        );
        let cam = Camera::fitted(phasor_scene.bounds().unwrap());
        let target = renderer.create_target(32, 32).unwrap();
        let mut gpu_phasor = renderer.upload(&phasor_scene).unwrap();
        renderer.render(&mut gpu_phasor, &cam, &target).unwrap();
        let frame0 = renderer.read_rgba(&target).unwrap();
        params.phase_rad = std::f32::consts::FRAC_PI_2;
        phasor_scene.actors[0].harmonic_params = params;
        renderer.sync(&mut gpu_phasor, &phasor_scene).unwrap();
        renderer.render(&mut gpu_phasor, &cam, &target).unwrap();
        let frame1 = renderer.read_rgba(&target).unwrap();
        assert_ne!(frame0.rgba, frame1.rgba, "phasor phase update must change frame");

        // 2. 1x1 R32Uint GPU ID-buffer picking (center hit + corner miss).
        let pick_hit = renderer.pick_pixel(&gpu_phasor, &cam, [32, 32], [16, 16]).unwrap();
        assert_eq!(pick_hit, Some((0, 0)));
        let pick_miss = renderer.pick_pixel(&gpu_phasor, &cam, [32, 32], [0, 0]).unwrap();
        assert_eq!(pick_miss, None);

        // 3. MARCHING_TETS_WGSL GPU compute + draw_indexed_indirect on a unit cube of tets.
        let vol = DataSet::structured_grid("tet_cube", [2, 2, 2], [-1.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", (0..8).map(f64::from).collect::<Vec<_>>()));
        let slice = renderer
            .upload_marching_tets_volume(&vol, "p", 64, &TransferFunction::viridis([-1.0, 8.0]))
            .unwrap();
        let mut enc = renderer.device().create_command_encoder(&Default::default());
        renderer
            .render_marching_tets(
                &mut enc,
                &slice,
                &cam,
                GpuAttachments {
                    color: target.color_view(),
                    depth: &target.depth_view,
                    size: [32, 32],
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                },
                Some(crate::ClipPlane {
                    origin: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                }),
                0.0,
            )
            .unwrap();
        renderer.queue.submit([enc.finish()]);
        let slice_img = renderer.read_rgba(&target).unwrap();
        assert!(slice_img.rgba.iter().any(|&b| b != 0));

        // 4. GLYPH_WGSL instanced arrows + LIC_WGSL 2D GPU compute parity.
        let glyphs = renderer
            .upload_glyphs(&[GlyphInstanceData {
                origin: [0.0, 0.0, 0.0],
                vec_re: [0.6, 0.0, 0.0],
                vec_im: [0.0, 0.6, 0.0],
                color: [1.0, 0.2, 0.1, 1.0],
            }])
            .unwrap();
        let mut g_enc = renderer.device().create_command_encoder(&Default::default());
        renderer
            .render_glyphs(
                &mut g_enc,
                &glyphs,
                &cam,
                0.3,
                1.0,
                GpuAttachments {
                    color: target.color_view(),
                    depth: &target.depth_view,
                    size: [32, 32],
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                },
            )
            .unwrap();
        renderer.queue.submit([g_enc.finish()]);

        let vel = vec![[1.0_f32, 0.25_f32]; 16 * 16];
        let gpu_lic = renderer.dispatch_lic_2d(16, 16, &vel, 6, 1.0).unwrap();
        let cpu_lic = crate::compute_lic_2d(16, 16, &vel, 6, 1.0);
        assert_eq!(gpu_lic.len(), cpu_lic.len());
        let max_diff = gpu_lic
            .iter()
            .zip(&cpu_lic)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_diff < 1e-4, "GPU LIC diverged from CPU parity: {max_diff}");

        // 5. RadiationBalloon3D GPU [freq, angle] R32Float storage texture.
        let thetas: Vec<f64> = (0..=6)
            .map(|i| f64::from(i) * std::f64::consts::PI / 6.0)
            .collect();
        let phis: Vec<f64> = (0..12)
            .map(|i| f64::from(i) * std::f64::consts::TAU / 12.0)
            .collect();
        let n_ang = thetas.len() * phis.len();
        let mut spl_table = Vec::with_capacity(2 * n_ang);
        for f in [50.0, 90.0] {
            for _ in 0..n_ang {
                spl_table.push(f);
            }
        }
        let balloon = renderer
            .upload_radiation_balloon(
                &crate::RadiationBalloon3D::default(),
                &[100.0, 1000.0],
                &thetas,
                &phis,
                &spl_table,
                &TransferFunction::turbo([40.0, 100.0]),
            )
            .unwrap();
        let mut b_enc = renderer.device().create_command_encoder(&Default::default());
        renderer
            .render_radiation_balloon(
                &mut b_enc,
                &balloon,
                0.0,
                &cam,
                GpuAttachments {
                    color: target.color_view(),
                    depth: &target.depth_view,
                    size: [32, 32],
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                },
            )
            .unwrap();
        renderer.queue.submit([b_enc.finish()]);
        let balloon0 = renderer.read_rgba(&target).unwrap();
        let mut b_enc1 = renderer.device().create_command_encoder(&Default::default());
        renderer
            .render_radiation_balloon(
                &mut b_enc1,
                &balloon,
                1.0,
                &cam,
                GpuAttachments {
                    color: target.color_view(),
                    depth: &target.depth_view,
                    size: [32, 32],
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                },
            )
            .unwrap();
        renderer.queue.submit([b_enc1.finish()]);
        let balloon1 = renderer.read_rgba(&target).unwrap();
        assert_ne!(balloon0.rgba, balloon1.rgba, "balloon freq index must update GPU radius/color");
    }

    #[test]
    fn marching_tets_dispatch_splits_workgroups_across_2d_grid_above_4m_tets() {
        assert_eq!(marching_tets_dispatch_groups(0), (0, 0));
        assert_eq!(marching_tets_dispatch_groups(1), (1, 1));
        assert_eq!(marching_tets_dispatch_groups(64), (1, 1));
        assert_eq!(marching_tets_dispatch_groups(65), (2, 1));

        // Exact 1D limit: 65,535 * 64 = 4,194,240 tetrahedra fits in 1 row.
        assert_eq!(marching_tets_dispatch_groups(4_194_240), (65_535, 1));

        // Exceeding 4,194,240 tets splits into (65535, gy) with gy = ceil(groups / 65535).
        let (gx, gy) = marching_tets_dispatch_groups(4_194_241);
        assert_eq!(gx, 65_535);
        assert_eq!(gy, 2);
        assert!(u64::from(gx) * u64::from(gy) * 64 >= 4_194_241);

        let (gx_large, gy_large) = marching_tets_dispatch_groups(10_000_000);
        assert_eq!(gx_large, 65_535);
        assert_eq!(gy_large, 3);
        assert!(gx_large <= 65_535 && gy_large <= 65_535);
        assert!(u64::from(gx_large) * u64::from(gy_large) * 64 >= 10_000_000);
    }
}
