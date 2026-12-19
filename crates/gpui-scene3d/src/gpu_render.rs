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
    PackedClipPlanes, SCENE_UNIFORM_SIZE, SURFACE_WGSL, packed_clip_planes,
    scene_uniform_block_with_equations,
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
        if lut_width_limit < 256 {
            return Err(SceneError::ResourceLimit {
                resource: "GPU material LUT width",
                requested: 256,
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
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    bind_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
    uniform_staging: std::sync::Mutex<UniformStagingPool>,
    #[cfg(not(target_family = "wasm"))]
    readback_buffer: std::sync::Mutex<Option<wgpu::Buffer>>,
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
                pass.set_pipeline(if actor.transparent {
                    &self.pipeline_transparent
                } else {
                    &self.pipeline_opaque
                });
                pass.set_bind_group(0, actor.active_bind_group(), &[]);
                for chunk in &actor.chunks {
                    if frustum_culls(&actor.view_projection, chunk.bounds) {
                        culled = culled.saturating_add(1);
                        continue;
                    }
                    drawn = drawn.saturating_add(1);
                    for (slot, buffer) in chunk.vertices.iter().enumerate() {
                        pass.set_vertex_buffer(slot as u32, buffer.slice(..));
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
        let plan = upload_plan(&prepared, u64::MAX, 256, limits, 0).unwrap();
        assert_eq!(plan.geometry_bytes, 192);
        assert_eq!(plan.actor_geometry, [96, 96]);
        assert_eq!(plan.resource_bytes, expected);
        limits.max_resource_bytes -= 1;
        assert!(upload_plan(&prepared, u64::MAX, 256, limits, 0).is_err());
        assert!(matches!(
            upload_plan(&prepared, 191, 256, crate::GpuUploadLimits::default(), 0),
            Err(SceneError::ResourceLimit {
                resource: "GPU material uniform buffer bytes",
                ..
            })
        ));
        assert!(matches!(
            upload_plan(
                &prepared,
                u64::MAX,
                255,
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
            256,
            crate::GpuUploadLimits::default(),
            0,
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
        assert_eq!(&frame.rgba[..4], &[255, 0, 0, 128]);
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
}
