#![allow(unsafe_code)]

use super::metal_upload_guard::interleaved_upload_fits_retained_vertices;
use super::{
    FieldRevision, GeometryRevision, MeshGpuRenderer, MeshSceneState, replace_retained_field,
};
use crate::gpu3d::Camera3D;
use crate::mesh::MeshUpload;
use crate::mesh::gpu::shaders_metal::MESH_MSL;
use crate::mesh::gpu::shaders3d::MESH_3D_MSL;
use glam::{Mat4, Vec3, Vec3Swizzles};
use gpui::{Bounds, CustomDraw, Pixels};
use gpui_macos::{MetalCustomDraw, MetalCustomDrawAdapter};
use metal::{
    CommandBufferRef, DepthStencilDescriptor, DepthStencilState, DeviceRef, MTLCompareFunction,
    MTLIndexType, MTLLoadAction, MTLPixelFormat, MTLPrimitiveType, MTLResourceOptions,
    MTLScissorRect, MTLStorageMode, MTLStoreAction, MTLTextureUsage, MTLViewport,
    RenderPipelineState, Texture, TextureDescriptor, TextureRef,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use web_time::Instant;

#[repr(C)]
#[derive(Clone, Copy)]
struct MetalVertex {
    /// Keep the Rust layout identical to the MSL `float4`/`float4`/`float`/
    /// three-scalar-padding layout. A Metal `float3` member is 16-byte
    /// aligned, so the shader deliberately uses a scalar array for the final
    /// 12 bytes instead.
    position: [f32; 4],
    normal: [f32; 4],
    value: f32,
    _padding: [f32; 3],
}

const _: () = assert!(std::mem::size_of::<MetalVertex>() == 48);

fn metal_vertex(position: [f32; 3], normal: [f32; 3], value: f32) -> MetalVertex {
    MetalVertex {
        position: [position[0], position[1], position[2], 0.0],
        normal: [normal[0], normal[1], normal[2], 0.0],
        value,
        _padding: [0.0; 3],
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MetalUniform2d {
    view_transform: [[f32; 4]; 4],
    range: [f32; 4],
    style: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<MetalUniform2d>() <= 4096);

#[repr(C)]
#[derive(Clone, Copy)]
struct MetalUniform {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    light_dir: [f32; 4],
    params: [f32; 4],
    value_range: [f32; 4],
    isoline: [f32; 4],
    isoline_color: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<MetalUniform>() <= 4096);
const _: () = assert!(std::mem::size_of::<[MetalVertex; 6]>() <= 4096);

/// Number of rotating shared scalar-value buffers kept for 3D meshes so
/// dynamic field updates never overwrite a buffer being read by an in-flight
/// Metal frame (macOS `CAMetalLayer` queues up to 3 drawables).
const FIELD_RING_SLOTS: usize = 3;

fn metal_uniform(state: &MeshSceneState, is_3d: bool, camera: Option<&Camera3D>) -> MetalUniform {
    let origin = state
        .upload
        .as_ref()
        .map_or([0.0; 3], |upload| upload.origin);
    let (view_proj, model) = if is_3d {
        // Keep the Metal transform in the same two-matrix form as the WGPU
        // path. The camera projection and rebased upload origin remain
        // separate so the shader performs the same model/view composition on
        // both adapters.
        (
            camera
                .map_or_else(
                    || Mat4::from_cols_array_2d(&state.view_transform),
                    Camera3D::view_projection_matrix,
                )
                .to_cols_array_2d(),
            Mat4::from_translation(Vec3::new(
                origin[0] as f32,
                origin[1] as f32,
                origin[2] as f32,
            ))
            .to_cols_array_2d(),
        )
    } else {
        (
            state.view_transform,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [origin[0] as f32, origin[1] as f32, origin[2] as f32, 1.0],
            ],
        )
    };
    let field_enabled = state
        .upload
        .as_ref()
        .is_some_and(|upload| upload.values_f32.is_some() || upload.cell_values_f32.is_some());
    let colormap = if state.color.custom_lut.is_some() {
        -1.0
    } else {
        state.color.colormap as f32
    };
    MetalUniform {
        // The dedicated 3D shader consumes this complete POD layout. The 2D
        // path deliberately keeps its smaller historical ABI in
        // `metal_uniform_2d` below.
        view_proj,
        model,
        light_dir: [0.35, 0.55, 0.75, 0.0],
        params: [
            colormap,
            f32::from(u8::from(is_3d && state.color.unlit)),
            0.3,
            0.7,
        ],
        value_range: [
            state.color.range[0],
            state.color.range[1],
            if is_3d {
                u32::from(field_enabled) as f32
            } else {
                colormap
            },
            if is_3d { 0.0 } else { state.color.isoline_step },
        ],
        isoline: [
            state.color.isoline_step,
            state.color.isoline_width_px,
            1.0,
            0.0,
        ],
        isoline_color: [0.08, 0.10, 0.14, 1.0],
    }
}

fn metal_uniform_2d(state: &MeshSceneState) -> MetalUniform2d {
    let colormap = if state.color.custom_lut.is_some() {
        -1.0
    } else {
        state.color.colormap as f32
    };
    MetalUniform2d {
        view_transform: state.view_transform,
        range: [
            state.color.range[0],
            state.color.range[1],
            colormap,
            state.color.isoline_step,
        ],
        style: [
            state.color.isoline_width_px,
            u32::from(state.color.wireframe) as f32,
            0.0,
            0.0,
        ],
    }
}

fn vertex_normals(upload: &MeshUpload) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0; 3]; upload.positions_f32.len()];
    for triangle in upload.indices.as_chunks::<3>().0 {
        let (Some(a), Some(b), Some(c)) = (
            upload.positions_f32.get(triangle[0] as usize),
            upload.positions_f32.get(triangle[1] as usize),
            upload.positions_f32.get(triangle[2] as usize),
        ) else {
            continue;
        };
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let face = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        for &index in triangle {
            if let Some(normal) = normals.get_mut(index as usize) {
                for axis in 0..3 {
                    normal[axis] += face[axis];
                }
            }
        }
    }
    for normal in &mut normals {
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if length > f32::EPSILON {
            for value in normal {
                *value /= length;
            }
        } else {
            *normal = [0.0, 0.0, 1.0];
        }
    }
    normals
}

/// Expand the scalar association to the same per-triangle-vertex order used
/// by the Metal draw. 3D values live in their own buffer so a field-only
/// update never writes the retained position/normal vertex buffer.
fn metal_field_values(upload: &MeshUpload) -> Vec<f32> {
    upload
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .enumerate()
        .flat_map(|(cell, triangle)| {
            let cell_value = upload
                .cell_values_f32
                .as_ref()
                .and_then(|values| values.get(cell).copied());
            triangle.iter().map(move |&index| {
                cell_value
                    .or_else(|| {
                        upload
                            .values_f32
                            .as_ref()
                            .and_then(|values| values.get(index as usize).copied())
                    })
                    .unwrap_or(0.5)
            })
        })
        .collect()
}

/// Small camera-oriented orientation triad rendered in NDC after the mesh.
/// `normal` carries the RGB axis color for the dedicated triad fragment shader.
fn metal_triad_vertices(camera: Option<&Camera3D>) -> [MetalVertex; 6] {
    let origin = [-0.84_f32, -0.84_f32];
    let view = camera.map_or(glam::Mat4::IDENTITY, Camera3D::view_matrix);
    let axes = [
        (Vec3::X, [0.90, 0.16, 0.14]),
        (Vec3::Y, [0.18, 0.82, 0.28]),
        (Vec3::Z, [0.20, 0.42, 0.95]),
    ];
    let mut output = [metal_vertex([0.0; 3], [0.0; 3], 0.0); 6];
    for (axis, (direction, color)) in axes.into_iter().enumerate() {
        let screen = (view * direction.extend(0.0)).truncate();
        let length = screen.xy().length().max(1e-6);
        let screen = screen.xy() / length;
        let end = [
            origin[0] + screen.x * 0.12,
            // The triad vertices are already in NDC. Metal and WGPU both
            // use the same upward-positive NDC Y convention; the drawable
            // viewport mapping must not be applied a second time here.
            origin[1] + screen.y * 0.12,
            0.0,
        ];
        output[axis * 2] = metal_vertex([origin[0], origin[1], 0.0], color, 1.0);
        output[axis * 2 + 1] = metal_vertex(end, color, 1.0);
    }
    output
}

/// Compiled Metal pipeline and depth-stencil states shared across geometry
/// swaps and sibling renderers on the same `(device.registry_id(), format, is_3d)`.
struct MetalPipelines {
    pipeline: RenderPipelineState,
    line_pipeline: RenderPipelineState,
    triad_pipeline: Option<RenderPipelineState>,
    depth_state: DepthStencilState,
    triad_depth_state: Option<DepthStencilState>,
}

thread_local! {
    /// Metal custom draws execute on GPUI's render thread. A weak cache keyed
    /// by `(device_registry_id, pixel_format, is_3d)` reuses compiled MSL
    /// pipelines without extending a device's lifetime past renderer teardown.
    static METAL_MESH_PIPELINES: RefCell<HashMap<(u64, u64, bool), Weak<MetalPipelines>>> =
        RefCell::default();
}

fn cached_metal_pipelines(
    device: &DeviceRef,
    target_format: MTLPixelFormat,
    is_3d: bool,
) -> Option<Rc<MetalPipelines>> {
    let key = (device.registry_id(), target_format as u64, is_3d);
    METAL_MESH_PIPELINES.with(|cache| {
        let mut cache = cache.borrow_mut();
        cache.retain(|_, entry| entry.upgrade().is_some());
        if let Some(pipelines) = cache.get(&key).and_then(Weak::upgrade) {
            return Some(pipelines);
        }

        let library = device
            .new_library_with_source(
                if is_3d { MESH_3D_MSL } else { MESH_MSL },
                &metal::CompileOptions::new(),
            )
            .ok()?;
        let vertex = library
            .get_function(if is_3d { "vs_main" } else { "mesh_vertex" }, None)
            .ok()?;
        let fragment = library
            .get_function(if is_3d { "fs_main" } else { "mesh_fragment" }, None)
            .ok()?;
        let line_fragment = library
            .get_function(
                if is_3d {
                    "fs_wireframe"
                } else {
                    "mesh_line_fragment"
                },
                None,
            )
            .ok()?;
        let make_pipeline =
            |label: &str, vertex: &metal::FunctionRef, fragment: &metal::FunctionRef| {
                let descriptor = metal::RenderPipelineDescriptor::new();
                descriptor.set_label(label);
                descriptor.set_vertex_function(Some(vertex));
                descriptor.set_fragment_function(Some(fragment));
                descriptor
                    .color_attachments()
                    .object_at(0)?
                    .set_pixel_format(target_format);
                descriptor.set_depth_attachment_pixel_format(MTLPixelFormat::Depth32Float);
                device.new_render_pipeline_state(&descriptor).ok()
            };
        let depth_state_descriptor = DepthStencilDescriptor::new();
        depth_state_descriptor.set_depth_compare_function(MTLCompareFunction::LessEqual);
        depth_state_descriptor.set_depth_write_enabled(true);
        let depth_state = device.new_depth_stencil_state(&depth_state_descriptor);
        let (triad_pipeline, triad_depth_state) = if is_3d {
            let triad_vertex = library.get_function("vs_triad", None).ok()?;
            let triad_fragment = library.get_function("fs_triad", None).ok()?;
            let triad_pipeline = make_pipeline(
                "mesh_metal_triad",
                triad_vertex.as_ref(),
                triad_fragment.as_ref(),
            )?;
            let descriptor = DepthStencilDescriptor::new();
            descriptor.set_depth_compare_function(MTLCompareFunction::Always);
            descriptor.set_depth_write_enabled(false);
            (
                Some(triad_pipeline),
                Some(device.new_depth_stencil_state(&descriptor)),
            )
        } else {
            (None, None)
        };
        let pipelines = Rc::new(MetalPipelines {
            pipeline: make_pipeline("mesh_metal_fill", vertex.as_ref(), fragment.as_ref())?,
            line_pipeline: make_pipeline(
                "mesh_metal_lines",
                vertex.as_ref(),
                line_fragment.as_ref(),
            )?,
            triad_pipeline,
            depth_state,
            triad_depth_state,
        });
        cache.insert(key, Rc::downgrade(&pipelines));
        Some(pipelines)
    })
}

fn new_shared_buffer<T>(
    device: &DeviceRef,
    slice: &[T],
    options: MTLResourceOptions,
) -> (metal::Buffer, u64) {
    let byte_len = std::mem::size_of_val(slice) as u64;
    if slice.is_empty() {
        (device.new_buffer(4, options), 4)
    } else {
        (
            device.new_buffer_with_data(slice.as_ptr().cast::<c_void>(), byte_len, options),
            byte_len,
        )
    }
}

struct MetalResources {
    geometry_rev: GeometryRevision,
    field_rev: FieldRevision,
    vertices: metal::Buffer,
    /// Compact `u32` triangle index buffer used for smooth/vertex-valued meshes
    /// (`is_cell == false`). `None` on the unshared per-cell flat path.
    indices: Option<metal::Buffer>,
    /// Compact `u32` wireframe edge index buffer referencing `vertices` on the
    /// smooth indexed path.
    edge_indices: Option<metal::Buffer>,
    /// Expanded wireframe vertex buffer used only on the non-indexed cell path.
    lines: Option<metal::Buffer>,
    /// Triple-buffered 3D scalar values ring so dynamic field updates never
    /// race with in-flight GPU frames. The 2D shader retains its historical
    /// interleaved value ABI and leaves this unset.
    values: Option<[metal::Buffer; FIELD_RING_SLOTS]>,
    values_slot: usize,
    /// Triple-buffered 256-entry `float4` colormap LUT ring; always non-null so
    /// Metal fragment shaders can bind `[[buffer(2)]]` / `[[buffer(3)]]` unconditionally.
    lut_ring: [metal::Buffer; FIELD_RING_SLOTS],
    lut_slot: usize,
    last_lut: Option<Arc<super::MeshColorLut>>,
    pipelines: Rc<MetalPipelines>,
    depth: Texture,
    vertex_count: usize,
    index_count: usize,
    value_count: usize,
    line_count: usize,
    triad_count: usize,
    target_width: u64,
    target_height: u64,
    target_format: MTLPixelFormat,
    is_3d: bool,
    is_cell: bool,
    geometry_bytes: u64,
    field_capacity_bytes: u64,
    resident_bytes: u64,
}

impl MetalResources {
    fn new(
        device: &DeviceRef,
        texture: &TextureRef,
        revision: GeometryRevision,
        upload: &MeshUpload,
        is_3d: bool,
        pipelines: Rc<MetalPipelines>,
    ) -> Option<Self> {
        let normals = vertex_normals(upload);
        let options = MTLResourceOptions::StorageModeShared;
        let is_cell = upload.cell_values_f32.is_some();

        let (
            vertex_buffer,
            vertex_bytes,
            index_buffer,
            index_bytes,
            edge_index_buffer,
            edge_index_bytes,
            line_buffer,
            line_bytes,
            vertex_count,
            index_count,
            line_count,
            field_values,
        ) = if is_cell {
            // Flat/cell-valued path: unshared per-triangle corners carry distinct
            // per-cell scalar values.
            let mut vertices = Vec::with_capacity(upload.indices.len());
            for (cell, triangle) in upload.indices.as_chunks::<3>().0.iter().enumerate() {
                for &index in triangle {
                    let position = *upload.positions_f32.get(index as usize)?;
                    vertices.push(metal_vertex(
                        position,
                        normals
                            .get(index as usize)
                            .copied()
                            .unwrap_or([0.0, 0.0, 1.0]),
                        // 2D keeps using this interleaved value. The 3D shader
                        // reads its value from the dedicated triple-buffered ring below.
                        if is_3d {
                            0.0
                        } else {
                            upload
                                .cell_values_f32
                                .as_ref()
                                .and_then(|values| values.get(cell).copied())
                                .or_else(|| {
                                    upload
                                        .values_f32
                                        .as_ref()
                                        .and_then(|values| values.get(index as usize).copied())
                                })
                                .unwrap_or(0.5)
                        },
                    ));
                }
            }
            let mut lines = Vec::with_capacity(upload.edge_indices.len());
            for &index in &upload.edge_indices {
                lines.push(metal_vertex(
                    *upload.positions_f32.get(index as usize)?,
                    [0.0, 0.0, 1.0],
                    0.0,
                ));
            }
            let (vertex_buffer, vertex_bytes) = new_shared_buffer(device, &vertices, options);
            let (line_buffer, line_bytes) = new_shared_buffer(device, &lines, options);
            let field_values = is_3d.then(|| metal_field_values(upload));
            (
                vertex_buffer,
                vertex_bytes,
                None,
                0u64,
                None,
                0u64,
                Some(line_buffer),
                line_bytes,
                vertices.len(),
                0usize,
                lines.len(),
                field_values,
            )
        } else {
            // Smooth/vertex-valued path: shared per-vertex buffer + compact u32
            // index buffers (~6-8x VRAM reduction vs. non-indexed triangle soup).
            let vertex_limit = upload.positions_f32.len();
            if upload
                .indices
                .iter()
                .any(|&idx| (idx as usize) >= vertex_limit)
                || upload
                    .edge_indices
                    .iter()
                    .any(|&idx| (idx as usize) >= vertex_limit)
            {
                return None;
            }
            let mut vertices = Vec::with_capacity(vertex_limit);
            for (idx, &position) in upload.positions_f32.iter().enumerate() {
                vertices.push(metal_vertex(
                    position,
                    normals.get(idx).copied().unwrap_or([0.0, 0.0, 1.0]),
                    if is_3d {
                        0.0
                    } else {
                        upload
                            .values_f32
                            .as_ref()
                            .and_then(|values| values.get(idx).copied())
                            .unwrap_or(0.5)
                    },
                ));
            }
            let (vertex_buffer, vertex_bytes) = new_shared_buffer(device, &vertices, options);
            let (index_buffer, index_bytes) = if upload.indices.is_empty() {
                (None, 0u64)
            } else {
                let (buf, bytes) = new_shared_buffer(device, &upload.indices, options);
                (Some(buf), bytes)
            };
            let (edge_index_buffer, edge_index_bytes) = if upload.edge_indices.is_empty() {
                (None, 0u64)
            } else {
                let (buf, bytes) = new_shared_buffer(device, &upload.edge_indices, options);
                (Some(buf), bytes)
            };
            let field_values = is_3d.then(|| {
                if let Some(values) = upload.values_f32.as_ref()
                    && values.len() == vertex_limit
                {
                    values.clone()
                } else {
                    (0..vertex_limit)
                        .map(|idx| {
                            upload
                                .values_f32
                                .as_ref()
                                .and_then(|values| values.get(idx).copied())
                                .unwrap_or(0.5)
                        })
                        .collect()
                }
            });
            (
                vertex_buffer,
                vertex_bytes,
                index_buffer,
                index_bytes,
                edge_index_buffer,
                edge_index_bytes,
                None,
                0u64,
                vertices.len(),
                upload.indices.len(),
                upload.edge_indices.len(),
                field_values,
            )
        };

        let value_buffers = field_values.as_ref().map(|values| {
            let byte_len = (values.len() * std::mem::size_of::<f32>()).max(4) as u64;
            let slot0 = if values.is_empty() {
                device.new_buffer(byte_len, options)
            } else {
                device.new_buffer_with_data(values.as_ptr().cast::<c_void>(), byte_len, options)
            };
            let slot1 = device.new_buffer(byte_len, options);
            let slot2 = device.new_buffer(byte_len, options);
            [slot0, slot1, slot2]
        });
        let target_format = texture.pixel_format();
        let depth = Self::create_depth_texture(device, texture.width(), texture.height());
        let triad_count = if is_3d { 6 } else { 0 };
        let value_slot_bytes = field_values.as_ref().map_or(0, |values| {
            (values.len() * std::mem::size_of::<f32>()).max(4) as u64
        });
        let value_ring_bytes = value_slot_bytes.saturating_mul(FIELD_RING_SLOTS as u64);
        let depth_bytes = texture
            .width()
            .saturating_mul(texture.height())
            .saturating_mul(4);
        let geometry_bytes = vertex_bytes
            .saturating_add(index_bytes)
            .saturating_add(edge_index_bytes)
            .saturating_add(line_bytes);
        let lut_byte_len = (256 * std::mem::size_of::<[f32; 4]>()) as u64;
        let lut_ring = [
            device.new_buffer(lut_byte_len, options),
            device.new_buffer(lut_byte_len, options),
            device.new_buffer(lut_byte_len, options),
        ];
        let lut_ring_bytes = lut_byte_len.saturating_mul(FIELD_RING_SLOTS as u64);
        Some(Self {
            geometry_rev: revision,
            field_rev: FieldRevision::default(),
            vertices: vertex_buffer,
            indices: index_buffer,
            edge_indices: edge_index_buffer,
            lines: line_buffer,
            values: value_buffers,
            values_slot: 0,
            lut_ring,
            lut_slot: 0,
            last_lut: None,
            pipelines,
            depth,
            vertex_count,
            index_count,
            value_count: field_values.as_ref().map_or(vertex_count, Vec::len),
            line_count,
            triad_count,
            target_width: texture.width(),
            target_height: texture.height(),
            target_format,
            is_3d,
            is_cell,
            geometry_bytes,
            field_capacity_bytes: if is_3d {
                value_ring_bytes
            } else {
                (vertex_count * std::mem::size_of::<f32>()) as u64
            },
            resident_bytes: geometry_bytes
                .saturating_add(value_ring_bytes)
                .saturating_add(lut_ring_bytes)
                .saturating_add(depth_bytes),
        })
    }

    fn update_lut(&mut self, custom_lut: Option<&Arc<super::MeshColorLut>>) {
        let Some(lut) = custom_lut else {
            return;
        };
        let unchanged = self
            .last_lut
            .as_ref()
            .is_some_and(|prev| Arc::ptr_eq(prev, lut) || prev.as_ref() == lut.as_ref());
        if unchanged {
            return;
        }
        let next_slot = (self.lut_slot + 1) % FIELD_RING_SLOTS;
        let buffer = &self.lut_ring[next_slot];
        // SAFETY: every slot in `lut_ring` is allocated with
        // `256 * size_of::<[f32; 4]>()` bytes in `StorageModeShared`, matching
        // `MeshColorLut` (`[[f32; 4]; 256]`) with no padding.
        unsafe {
            ptr::copy_nonoverlapping(
                lut.as_ptr().cast::<f32>(),
                buffer.contents().cast::<f32>(),
                256 * 4,
            );
        };
        self.lut_slot = next_slot;
        self.last_lut = Some(Arc::clone(lut));
    }

    fn create_depth_texture(device: &DeviceRef, width: u64, height: u64) -> Texture {
        let depth_descriptor = TextureDescriptor::new();
        depth_descriptor.set_pixel_format(MTLPixelFormat::Depth32Float);
        depth_descriptor.set_width(width.max(1));
        depth_descriptor.set_height(height.max(1));
        depth_descriptor.set_storage_mode(MTLStorageMode::Private);
        depth_descriptor.set_usage(MTLTextureUsage::RenderTarget);
        device.new_texture(&depth_descriptor)
    }

    /// Recreate only the `Depth32Float` attachment when drawable dimensions
    /// change, avoiding MSL shader recompilation and geometry buffer re-uploads.
    fn resize_depth(&mut self, device: &DeviceRef, width: u64, height: u64) {
        let old_depth_bytes = self
            .target_width
            .saturating_mul(self.target_height)
            .saturating_mul(4);
        let new_depth_bytes = width.saturating_mul(height).saturating_mul(4);
        self.depth = Self::create_depth_texture(device, width, height);
        self.target_width = width;
        self.target_height = height;
        self.resident_bytes = self
            .resident_bytes
            .saturating_sub(old_depth_bytes)
            .saturating_add(new_depth_bytes);
    }

    fn update_values(&mut self, upload: &MeshUpload) -> u64 {
        if self.is_3d {
            let Some(values_ring) = self.values.as_ref() else {
                return 0;
            };
            let next_slot = (self.values_slot + 1) % FIELD_RING_SLOTS;
            let values_buffer = &values_ring[next_slot];
            if !self.is_cell {
                if let Some(values) = upload.values_f32.as_ref()
                    && values.len() == self.value_count
                {
                    let byte_len = std::mem::size_of_val(values.as_slice());
                    // SAFETY: every slot in the triple-buffered shared scalar ring
                    // is allocated for at least `self.value_count` f32 values, and
                    // `values.len() == self.value_count` is checked above.
                    unsafe {
                        ptr::copy_nonoverlapping(
                            values.as_ptr().cast::<u8>(),
                            values_buffer.contents().cast::<u8>(),
                            byte_len,
                        );
                    };
                    self.values_slot = next_slot;
                    return byte_len as u64;
                }
                if upload.positions_f32.len() != self.value_count {
                    return 0;
                }
                let dst = values_buffer.contents().cast::<f32>();
                for idx in 0..self.value_count {
                    let value = upload
                        .values_f32
                        .as_ref()
                        .and_then(|values| values.get(idx).copied())
                        .unwrap_or(0.5);
                    // SAFETY: `dst` points to a shared Metal buffer holding at
                    // least `self.value_count` f32 elements, and `idx < self.value_count`.
                    unsafe {
                        *dst.add(idx) = value;
                    }
                }
                self.values_slot = next_slot;
                return (self.value_count * std::mem::size_of::<f32>()) as u64;
            }
            let values = metal_field_values(upload);
            if values.len() > self.value_count {
                return 0;
            }
            // SAFETY: every slot in the triple-buffered shared scalar ring is
            // allocated for at least `value_count` f32 values, and `values` is
            // checked against `self.value_count` above.
            unsafe {
                ptr::copy_nonoverlapping(
                    values.as_ptr().cast::<u8>(),
                    values_buffer.contents().cast::<u8>(),
                    std::mem::size_of_val(values.as_slice()),
                );
            };
            self.values_slot = next_slot;
            return std::mem::size_of_val(values.as_slice()) as u64;
        }

        if !self.is_cell {
            if !interleaved_upload_fits_retained_vertices(
                upload.positions_f32.len(),
                self.vertex_count,
            ) {
                return 0;
            }
            let contents = self.vertices.contents().cast::<MetalVertex>();
            for idx in 0..self.vertex_count {
                let value = upload
                    .values_f32
                    .as_ref()
                    .and_then(|values| values.get(idx).copied())
                    .unwrap_or(0.5);
                // SAFETY: `contents` belongs to the shared Metal vertex buffer
                // allocated for `self.vertex_count` `MetalVertex` elements, and
                // `idx < self.vertex_count`.
                unsafe {
                    (*contents.add(idx)).value = value;
                }
            }
            return (self.vertex_count * std::mem::size_of::<f32>()) as u64;
        }

        // Geometry resources are retained across scalar-field writes, but a
        // caller can replace the retained upload independently. Never let an
        // interleaved update address beyond the vertex buffer that was
        // allocated for this resource generation.
        if !interleaved_upload_fits_retained_vertices(upload.indices.len(), self.vertex_count) {
            return 0;
        }

        let mut offset = 0usize;
        let contents = self.vertices.contents().cast::<MetalVertex>();
        for (cell, triangle) in upload.indices.as_chunks::<3>().0.iter().enumerate() {
            let cell_value = upload
                .cell_values_f32
                .as_ref()
                .and_then(|values| values.get(cell).copied());
            for &index in triangle {
                let value = cell_value
                    .or_else(|| {
                        upload
                            .values_f32
                            .as_ref()
                            .and_then(|values| values.get(index as usize).copied())
                    })
                    .unwrap_or(0.5);
                // The buffer was created with shared storage, so scalar-only
                // patches update values without rebuilding geometry or state.
                // SAFETY: `contents` belongs to the shared Metal buffer created
                // for this renderer, `offset` is bounded by the uploaded index
                // count, and `MetalVertex` matches the buffer's vertex layout.
                unsafe {
                    (*contents.add(offset)).value = value;
                };
                offset += 1;
            }
        }
        (offset * std::mem::size_of::<f32>()) as u64
    }
}

pub struct MetalMeshRenderer {
    state: Rc<RefCell<MeshSceneState>>,
    resources: Rc<RefCell<Option<MetalResources>>>,
    custom_id: gpui::CustomDrawId,
}

struct MetalMeshDraw {
    state: Rc<RefCell<MeshSceneState>>,
    resources: Rc<RefCell<Option<MetalResources>>>,
    cached_pipelines: RefCell<Option<(u64, u64, Rc<MetalPipelines>)>>,
    is_3d: bool,
    camera: Option<Rc<RefCell<Camera3D>>>,
}

impl CustomDraw for MetalMeshDraw {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

impl MetalCustomDraw for MetalMeshDraw {
    fn draw_metal(
        &self,
        device: &DeviceRef,
        command_buffer: &CommandBufferRef,
        drawable_texture: &TextureRef,
        bounds: Bounds<Pixels>,
        scale_factor: f32,
    ) {
        let frame_started = Instant::now();
        let state = self.state.borrow();
        let Some(upload) = state.upload.as_ref() else {
            return;
        };
        let camera = self.camera.as_ref().map(|camera| camera.borrow().clone());
        let mut resources = self.resources.borrow_mut();
        let mut created_geometry_resource = false;
        let mut geometry_upload_time = None;
        if resources.as_ref().is_none_or(|resources| {
            resources.geometry_rev != state.geometry_rev
                || resources.target_format != drawable_texture.pixel_format()
                || resources.is_cell != upload.cell_values_f32.is_some()
        }) {
            let geometry_started = Instant::now();
            let device_id = device.registry_id();
            let pixel_format = drawable_texture.pixel_format();
            let pipelines = {
                let mut cached = self.cached_pipelines.borrow_mut();
                if let Some((cached_dev, cached_fmt, ref pipes)) = *cached
                    && cached_dev == device_id
                    && cached_fmt == pixel_format as u64
                {
                    Some(Rc::clone(pipes))
                } else {
                    cached_metal_pipelines(device, pixel_format, self.is_3d).inspect(|pipes| {
                        *cached = Some((device_id, pixel_format as u64, Rc::clone(pipes)));
                    })
                }
            };
            *resources = pipelines.and_then(|pipelines| {
                MetalResources::new(
                    device,
                    drawable_texture,
                    state.geometry_rev,
                    upload,
                    self.is_3d,
                    pipelines,
                )
            });
            geometry_upload_time = Some(geometry_started.elapsed());
            created_geometry_resource = true;
        } else if let Some(resources) = resources.as_mut()
            && (resources.target_width != drawable_texture.width()
                || resources.target_height != drawable_texture.height())
        {
            resources.resize_depth(device, drawable_texture.width(), drawable_texture.height());
        }
        let Some(resources) = resources.as_mut() else {
            return;
        };
        let mut field_write_bytes = 0;
        let field_write_started = Instant::now();
        if resources.field_rev != state.field_rev {
            field_write_bytes = resources.update_values(upload);
            resources.field_rev = state.field_rev;
        }
        resources.update_lut(state.color.custom_lut.as_ref());
        let field_write_time = field_write_started.elapsed();
        let resident_bytes = resources.resident_bytes;
        let field_capacity_bytes = resources.field_capacity_bytes;
        let driver_allocated_bytes = device.current_allocated_size();
        drop(state);
        {
            let mut state = self.state.borrow_mut();
            if created_geometry_resource {
                state.record_gpu_geometry_upload(resources.geometry_bytes);
                if let Some(elapsed) = geometry_upload_time {
                    state.record_gpu_geometry_upload_time(elapsed);
                }
            }
            if field_write_bytes != 0 {
                state.record_gpu_field_write(field_write_bytes);
                state.record_gpu_field_write_time(field_write_time);
            }
            state.set_gpu_memory(resident_bytes, field_capacity_bytes);
            state.set_gpu_driver_memory(driver_allocated_bytes);
        };
        let state = self.state.borrow();
        let descriptor = metal::RenderPassDescriptor::new();
        let Some(attachment) = descriptor.color_attachments().object_at(0) else {
            // A malformed descriptor must not take down the render thread.
            return;
        };
        attachment.set_texture(Some(drawable_texture));
        attachment.set_load_action(MTLLoadAction::Load);
        attachment.set_store_action(MTLStoreAction::Store);
        let Some(depth_attachment) = descriptor.depth_attachment() else {
            return;
        };
        depth_attachment.set_texture(Some(&resources.depth));
        depth_attachment.set_load_action(MTLLoadAction::Clear);
        depth_attachment.set_clear_depth(1.0);
        depth_attachment.set_store_action(MTLStoreAction::DontCare);
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let target_width = drawable_texture.width() as f32;
        let target_height = drawable_texture.height() as f32;
        let viewport_left = (f32::from(bounds.origin.x) * scale).floor();
        let viewport_top = (f32::from(bounds.origin.y) * scale).floor();
        let viewport_right =
            ((f32::from(bounds.origin.x) + f32::from(bounds.size.width)) * scale).ceil();
        let viewport_bottom =
            ((f32::from(bounds.origin.y) + f32::from(bounds.size.height)) * scale).ceil();
        let left = viewport_left.clamp(0.0, target_width);
        let top = viewport_top.clamp(0.0, target_height);
        let right = viewport_right.clamp(left, target_width);
        let bottom = viewport_bottom.clamp(top, target_height);
        if right <= left || bottom <= top {
            return;
        }
        let encoder = command_buffer.new_render_command_encoder(descriptor);
        // Clip the draw without rescaling partially offscreen mesh geometry.
        encoder.set_viewport(MTLViewport {
            originX: f64::from(viewport_left),
            originY: f64::from(viewport_top),
            width: f64::from(viewport_right - viewport_left),
            height: f64::from(viewport_bottom - viewport_top),
            znear: 0.0,
            zfar: 1.0,
        });
        encoder.set_scissor_rect(MTLScissorRect {
            x: left as u64,
            y: top as u64,
            width: (right - left) as u64,
            height: (bottom - top) as u64,
        });
        encoder.set_depth_stencil_state(&resources.pipelines.depth_state);
        encoder.set_render_pipeline_state(&resources.pipelines.pipeline);
        encoder.set_vertex_buffer(0, Some(&resources.vertices), 0);
        // Pass small uniforms (<4 KiB) inline via command-buffer bytes so
        // per-frame uniform updates never race with in-flight GPU frames.
        let active_lut = &resources.lut_ring[resources.lut_slot];
        if self.is_3d {
            let uniform = metal_uniform(&state, true, camera.as_ref());
            let uniform_len = std::mem::size_of::<MetalUniform>() as u64;
            let uniform_ptr = (&raw const uniform).cast::<c_void>();
            encoder.set_vertex_bytes(1, uniform_len, uniform_ptr);
            encoder.set_fragment_bytes(0, uniform_len, uniform_ptr);
            let active_values = resources
                .values
                .as_ref()
                .map(|ring| ring[resources.values_slot].as_ref());
            encoder.set_vertex_buffer(2, active_values, 0);
            encoder.set_fragment_buffer(3, Some(active_lut), 0);
        } else {
            let uniform = metal_uniform_2d(&state);
            let uniform_len = std::mem::size_of::<MetalUniform2d>() as u64;
            let uniform_ptr = (&raw const uniform).cast::<c_void>();
            encoder.set_vertex_bytes(1, uniform_len, uniform_ptr);
            encoder.set_fragment_bytes(1, uniform_len, uniform_ptr);
            encoder.set_fragment_buffer(2, Some(active_lut), 0);
        }
        if let Some(index_buffer) = resources.indices.as_ref() {
            if resources.index_count != 0 {
                encoder.draw_indexed_primitives(
                    MTLPrimitiveType::Triangle,
                    resources.index_count as u64,
                    MTLIndexType::UInt32,
                    index_buffer,
                    0,
                );
            }
        } else if resources.vertex_count != 0 {
            encoder.draw_primitives(MTLPrimitiveType::Triangle, 0, resources.vertex_count as u64);
        }
        if state.color.wireframe && resources.line_count != 0 {
            encoder.set_render_pipeline_state(&resources.pipelines.line_pipeline);
            if let Some(edge_index_buffer) = resources.edge_indices.as_ref() {
                encoder.draw_indexed_primitives(
                    MTLPrimitiveType::Line,
                    resources.line_count as u64,
                    MTLIndexType::UInt32,
                    edge_index_buffer,
                    0,
                );
            } else if let Some(lines) = resources.lines.as_ref() {
                encoder.set_vertex_buffer(0, Some(lines), 0);
                encoder.draw_primitives(MTLPrimitiveType::Line, 0, resources.line_count as u64);
            }
        }
        if let (Some(pipeline), Some(depth_state)) = (
            resources.pipelines.triad_pipeline.as_ref(),
            resources.pipelines.triad_depth_state.as_ref(),
        ) && resources.triad_count != 0
        {
            let triad_vertices = metal_triad_vertices(camera.as_ref());
            encoder.set_depth_stencil_state(depth_state);
            encoder.set_render_pipeline_state(pipeline);
            encoder.set_vertex_bytes(
                0,
                std::mem::size_of_val(&triad_vertices) as u64,
                triad_vertices.as_ptr().cast::<c_void>(),
            );
            encoder.draw_primitives(MTLPrimitiveType::Line, 0, resources.triad_count as u64);
        }
        encoder.end_encoding();
        drop(state);
        self.state
            .borrow_mut()
            .record_gpu_frame_time(frame_started.elapsed());
    }
}

impl MetalMeshRenderer {
    pub fn new(state: Rc<RefCell<MeshSceneState>>) -> Self {
        Self::with_dimension(state, false, None)
    }

    /// Construct the dedicated normal-bearing, lit Metal renderer used for
    /// `Surface3d` and axisymmetric revolve plots. The regular constructor
    /// remains the 2D ABI-compatible scalar renderer.
    pub fn new_3d(state: Rc<RefCell<MeshSceneState>>) -> Self {
        Self::with_dimension(state, true, None)
    }

    /// Construct the 3D renderer with the retained orbit camera used to keep
    /// its orientation triad synchronized with navigation.
    pub fn new_3d_with_camera(
        state: Rc<RefCell<MeshSceneState>>,
        camera: Rc<RefCell<Camera3D>>,
    ) -> Self {
        Self::with_dimension(state, true, Some(camera))
    }

    fn with_dimension(
        state: Rc<RefCell<MeshSceneState>>,
        is_3d: bool,
        camera: Option<Rc<RefCell<Camera3D>>>,
    ) -> Self {
        let resources = Rc::new(RefCell::new(None));
        let draw: Rc<dyn CustomDraw> = Rc::new(MetalCustomDrawAdapter(Rc::new(MetalMeshDraw {
            state: state.clone(),
            resources: resources.clone(),
            cached_pipelines: RefCell::new(None),
            is_3d,
            camera,
        })));
        let custom_id = gpui::register_custom_draw(draw);
        Self {
            state,
            resources,
            custom_id,
        }
    }

    pub fn custom_id(&self) -> gpui::CustomDrawId {
        self.custom_id
    }

    pub fn state(&self) -> Rc<RefCell<MeshSceneState>> {
        self.state.clone()
    }
}

impl Drop for MetalMeshRenderer {
    fn drop(&mut self) {
        gpui::unregister_custom_draw(self.custom_id);
        self.resources.borrow_mut().take();
        self.state.borrow_mut().clear_gpu_memory();
    }
}

impl MeshGpuRenderer for MetalMeshRenderer {
    fn upload_geometry(&mut self, rev: GeometryRevision, upload: &MeshUpload) {
        let mut state = self.state.borrow_mut();
        state.record_geometry_upload(upload);
        state.geometry_rev = rev;
        state.upload = Some(upload.clone());
        self.resources.borrow_mut().take();
    }

    fn write_field(&mut self, rev: FieldRevision, values: &[f32]) {
        let mut state = self.state.borrow_mut();
        state.record_field_write(values);
        state.field_rev = rev;
        if let Some(upload) = &mut state.upload {
            if upload.cell_values_f32.is_some() {
                replace_retained_field(&mut upload.cell_values_f32, values);
            } else {
                replace_retained_field(&mut upload.values_f32, values);
            }
        }
    }

    fn geometry_revision(&self) -> Option<GeometryRevision> {
        self.state
            .borrow()
            .upload
            .as_ref()
            .map(|_| self.state.borrow().geometry_rev)
    }
}
