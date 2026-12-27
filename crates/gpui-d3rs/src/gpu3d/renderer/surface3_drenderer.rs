use super::super::camera::Camera3D;
use super::super::config::Surface3DConfig;
#[cfg(not(target_family = "wasm"))]
use super::super::config::SurfacePlotType;
use super::super::mesh::{GpuVertex, SurfaceMesh};
use super::super::shaders;
use super::Uniforms;
#[cfg(feature = "headless-qa")]
use super::misc::background_surface_clear_color;
use super::transparent::transparent_surface_clear_color;
#[cfg(not(target_family = "wasm"))]
use super::unpremultiply::readback_unpadded_pixels;
#[cfg(feature = "gpu-2d")]
use crate::gpu2d::Gpu2DContext;
use crate::gputext::billboard::{BillboardPass, WorldLabel, render_billboards};
use std::sync::Arc;
use wgpu::util::DeviceExt;

/// GPU-accelerated 3D surface renderer
pub struct Surface3DRenderer {
    pub(super) device: Arc<wgpu::Device>,
    pub(super) queue: Arc<wgpu::Queue>,
    pub(super) surface_pipeline: wgpu::RenderPipeline,
    pub(super) wireframe_pipeline: Option<wgpu::RenderPipeline>,
    #[allow(dead_code)] // The legacy shader grid is headless-capture-only.
    pub(super) grid_pipeline: wgpu::RenderPipeline,
    pub(super) uniform_buffer: wgpu::Buffer,
    pub(super) uniform_bind_group: wgpu::BindGroup,
    pub(super) vertex_buffer: Option<wgpu::Buffer>,
    pub(super) index_buffer: Option<wgpu::Buffer>,
    pub(super) wireframe_index_buffer: Option<wgpu::Buffer>,
    #[allow(dead_code)] // The legacy shader grid is headless-capture-only.
    pub(super) grid_vertex_buffer: Option<wgpu::Buffer>,
    #[allow(dead_code)] // The legacy shader grid is headless-capture-only.
    pub(super) grid_index_buffer: Option<wgpu::Buffer>,
    pub(super) index_count: u32,
    pub(super) wireframe_index_count: u32,
    #[allow(dead_code)] // The legacy shader grid is headless-capture-only.
    pub(super) grid_index_count: u32,
    pub(super) uploaded_mesh_revision: Option<u64>,
    pub(super) depth_texture: Option<wgpu::TextureView>,
    pub(super) render_texture: Option<wgpu::Texture>,
    pub(super) render_texture_view: Option<wgpu::TextureView>,
    pub(super) resolve_texture: Option<wgpu::Texture>,
    pub(super) resolve_texture_view: Option<wgpu::TextureView>,
    pub(super) readback_buffer: Option<wgpu::Buffer>,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) config: Surface3DConfig,
    /// Lazily created on the first labeled frame; label-free scenes (and the
    /// default opt-out) never pay for the atlas upload or pipeline.
    pub(super) billboard: Option<BillboardPass>,
}

impl Surface3DRenderer {
    fn shared_or_new_device() -> Option<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
        #[cfg(feature = "gpu-2d")]
        if let Ok(context) = Gpu2DContext::try_global() {
            return Some((context.device(), context.queue()));
        }

        // Blocking device creation traps on the wasm main thread
        // (`Atomics.wait`); on wasm only the shared gpu2d device above
        // (async init) may be used, and `new` fails until it is ready.
        #[cfg(not(target_family = "wasm"))]
        {
            let (device, queue) = pollster::block_on(Self::create_device())?;
            Some((Arc::new(device), Arc::new(queue)))
        }
        #[cfg(target_family = "wasm")]
        {
            None
        }
    }

    /// Create a new renderer with the given configuration
    pub fn new(config: Surface3DConfig) -> Option<Self> {
        let (device, queue) = Self::shared_or_new_device()?;
        Some(Self::with_device(device, queue, config))
    }

    /// Construct resources on a caller-owned device and queue.
    ///
    /// GPUI custom draws must use this constructor: their command encoder and
    /// target texture belong to GPUI's device, which cannot share resources
    /// with an independently-created WGPU device.
    pub(crate) fn with_device(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        config: Surface3DConfig,
    ) -> Self {
        let (
            surface_pipeline,
            wireframe_pipeline,
            grid_pipeline,
            uniform_buffer,
            uniform_bind_group,
        ) = Self::create_pipelines(&device, &config);

        Self {
            device,
            queue,
            surface_pipeline,
            wireframe_pipeline,
            grid_pipeline,
            uniform_buffer,
            uniform_bind_group,
            vertex_buffer: None,
            index_buffer: None,
            wireframe_index_buffer: None,
            grid_vertex_buffer: None,
            grid_index_buffer: None,
            index_count: 0,
            wireframe_index_count: 0,
            grid_index_count: 0,
            uploaded_mesh_revision: None,
            depth_texture: None,
            render_texture: None,
            render_texture_view: None,
            resolve_texture: None,
            resolve_texture_view: None,
            readback_buffer: None,
            width: 0,
            height: 0,
            config,
            billboard: None,
        }
    }

    pub(super) async fn create_device() -> Option<(wgpu::Device, wgpu::Queue)> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                // No local power policy: the system/host chooses the adapter.
                power_preference: wgpu::PowerPreference::None,
                compatible_surface: None,
                force_fallback_adapter: false,
            })
            .await
            .ok()?;

        adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Surface3D Device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::default(),
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .ok()
    }

    pub(super) fn create_pipelines(
        device: &wgpu::Device,
        config: &Surface3DConfig,
    ) -> (
        wgpu::RenderPipeline,
        Option<wgpu::RenderPipeline>,
        wgpu::RenderPipeline,
        wgpu::Buffer,
        wgpu::BindGroup,
    ) {
        // Create shader module
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Surface3D Shader"),
            source: wgpu::ShaderSource::Wgsl(shaders::combined_shader().into()),
        });

        // Create uniform buffer
        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Uniform Buffer"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // Create bind group layout
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Uniform Bind Group Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        // Create bind group
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Uniform Bind Group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        // Create pipeline layout
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Surface3D Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        // Vertex buffer layout
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 12,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32,
                    offset: 24,
                    shader_location: 2,
                },
            ],
        };

        // Create surface pipeline
        let surface_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Surface Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: std::slice::from_ref(&vertex_layout),
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None, // Show both sides
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: config.msaa_samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        // Create wireframe pipeline if enabled
        let wireframe_pipeline = config.wireframe.then(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Wireframe Pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: std::slice::from_ref(&vertex_layout),
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_wireframe"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::LineList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(), // bias not compatible with LineList topology
                }),
                multisample: wgpu::MultisampleState {
                    count: config.msaa_samples,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                multiview_mask: None,
                cache: None,
            })
        });

        // Create grid pipeline
        let grid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Grid Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_grid"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Front), // Cull front faces to see inside back faces
                // Wait, we want to see INSIDE faces.
                // If we use standard box, normals point OUT.
                // If we view from outside, we see front faces.
                // We want to see the BACK faces (inside).
                // So CullMode::Front will cull front faces and show back faces.
                // BUT, I generated indices for standard box.
                // So I should use CullMode::Front.
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true), // Write depth so surface is occluded by grid if behind?
                // No, grid is "behind" surface.
                // If we render grid first, we write depth.
                // Then surface renders. If surface is in front, it overdraws.
                // If surface is behind (impossible if inside box), it would be occluded.
                // So yes, depth write enabled.
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: config.msaa_samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        (
            surface_pipeline,
            wireframe_pipeline,
            grid_pipeline,
            uniform_buffer,
            bind_group,
        )
    }

    /// Upload mesh data to GPU
    pub fn set_mesh(&mut self, mesh: &SurfaceMesh) {
        self.uploaded_mesh_revision = None;
        self.wireframe_index_buffer = None;
        self.wireframe_index_count = 0;
        if mesh.is_empty() {
            self.vertex_buffer = None;
            self.index_buffer = None;
            self.index_count = 0;
            return;
        }

        self.vertex_buffer = Some(self.device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("Vertex Buffer"),
                contents: mesh.vertex_bytes(),
                usage: wgpu::BufferUsages::VERTEX,
            },
        ));

        self.index_buffer = Some(self.device.create_buffer_init(
            &wgpu::util::BufferInitDescriptor {
                label: Some("Index Buffer"),
                contents: mesh.index_bytes(),
                usage: wgpu::BufferUsages::INDEX,
            },
        ));

        self.index_count = mesh.index_count as u32;

        // Create wireframe indices if needed
        if self.config.wireframe && mesh.x_count >= 2 && mesh.y_count >= 2 {
            let wireframe_indices = mesh.wireframe_indices();
            if !wireframe_indices.is_empty() {
                self.wireframe_index_buffer = Some(self.device.create_buffer_init(
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("Wireframe Index Buffer"),
                        contents: bytemuck::cast_slice(&wireframe_indices),
                        usage: wgpu::BufferUsages::INDEX,
                    },
                ));
                self.wireframe_index_count = wireframe_indices.len() as u32;
            }
        }
    }

    /// Upload `mesh` to the GPU only when `revision` differs from the revision
    /// already resident on this renderer. Returns `true` when an upload occurred.
    pub(in crate::gpu3d) fn sync_mesh(&mut self, revision: u64, mesh: &SurfaceMesh) -> bool {
        if self.uploaded_mesh_revision == Some(revision) {
            return false;
        }
        self.set_mesh(mesh);
        self.uploaded_mesh_revision = Some(revision);
        true
    }

    /// Resize render target
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }

        if self.width == width && self.height == height {
            return;
        }

        self.width = width;
        self.height = height;

        // Create depth texture
        let depth_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Depth Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: self.config.msaa_samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        self.depth_texture = Some(depth_texture.create_view(&Default::default()));

        // Create render texture (for readback)
        let render_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Render Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: self.config.msaa_samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        self.render_texture_view = Some(render_texture.create_view(&Default::default()));
        self.render_texture = Some(render_texture);

        // Reuse the resolve and staging allocations across camera frames. The
        // GPUI bridge still needs an owned CPU image at its boundary, but the
        // expensive GPU-side resolve/readback resources no longer churn on
        // every render.
        self.resolve_texture = (self.config.msaa_samples > 1).then(|| {
            self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Resolve Texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        self.resolve_texture_view = self
            .resolve_texture
            .as_ref()
            .map(|texture| texture.create_view(&Default::default()));

        // Defer readback staging buffer allocation until CPU readback is
        // actually invoked so the WGPU zero-copy custom-draw path never pays
        // for unused staging VRAM.
        self.readback_buffer = None;
    }

    /// Encode a transparent or opaque surface pass into this renderer's
    /// retained, same-device texture. The caller owns the frame encoder and
    /// may composite the returned view without a GPU-to-CPU readback.
    pub(in crate::gpu3d) fn encode_render_to_texture(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &Camera3D,
        log_settings: Option<(f32, f32)>,
        clear_color: wgpu::Color,
        labels: &[WorldLabel],
    ) -> Option<&wgpu::TextureView> {
        if self.vertex_buffer.is_none() || self.width == 0 || self.height == 0 {
            return None;
        }

        let mut surface_config = self.config.clone();
        surface_config.isolines = false;
        let uniforms = Uniforms::new(camera, &surface_config, log_settings);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        {
            let color_attachment = if self.config.msaa_samples > 1 {
                wgpu::RenderPassColorAttachment {
                    view: self.render_texture_view.as_ref()?,
                    resolve_target: Some(self.resolve_texture_view.as_ref()?),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                }
            } else {
                wgpu::RenderPassColorAttachment {
                    view: self.render_texture_view.as_ref()?,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                }
            };

            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Surface custom-draw render pass"),
                color_attachments: &[Some(color_attachment)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self.depth_texture.as_ref()?,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });

            // Cartesian grids are painted as GPUI strokes by the element.
            render_pass.set_pipeline(&self.surface_pipeline);
            render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.vertex_buffer.as_ref()?.slice(..));
            render_pass.set_index_buffer(
                self.index_buffer.as_ref()?.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            render_pass.draw_indexed(0..self.index_count, 0, 0..1);

            if let (Some(pipeline), Some(index_buffer)) =
                (&self.wireframe_pipeline, &self.wireframe_index_buffer)
            {
                render_pass.set_pipeline(pipeline);
                render_pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..self.wireframe_index_count, 0, 0..1);
            }

            // World-anchored SDF labels, depth-tested against the surface.
            // Empty by default: `render_billboards` no-ops without touching
            // the pass, and the headless-QA capture path below never submits
            // labels, keeping its baselines stable.
            if !labels.is_empty() {
                let (cam_right, cam_up) = camera.billboard_axes();
                let (viewport_w, viewport_h) = (self.width as f32, self.height as f32);
                render_billboards(
                    &mut self.billboard,
                    &self.device,
                    &self.queue,
                    &mut render_pass,
                    camera.view_projection_matrix().to_cols_array_2d(),
                    cam_right.to_array(),
                    cam_up.to_array(),
                    wgpu::TextureFormat::Rgba8Unorm,
                    wgpu::TextureFormat::Depth32Float,
                    self.config.msaa_samples,
                    labels,
                    |anchor| camera.world_per_screen_px(anchor, viewport_w, viewport_h),
                );
            }
        }

        if self.config.msaa_samples > 1 {
            self.resolve_texture_view.as_ref()
        } else {
            self.render_texture_view.as_ref()
        }
    }

    pub(in crate::gpu3d) fn uses_device(&self, device: &Arc<wgpu::Device>) -> bool {
        Arc::ptr_eq(&self.device, device)
    }

    /// Render the surface and return RGBA pixel data
    #[cfg(feature = "headless-qa")]
    pub fn render(
        &mut self,
        camera: &Camera3D,
        log_settings: Option<(f32, f32)>,
    ) -> Option<Vec<u8>> {
        let clear_color = background_surface_clear_color(&self.config);
        self.render_with_clear(camera, log_settings, clear_color, false, false)
    }

    pub(in super::super) fn render_transparent_bgra(
        &mut self,
        camera: &Camera3D,
        log_settings: Option<(f32, f32)>,
    ) -> Option<Vec<u8>> {
        self.render_with_clear(
            camera,
            log_settings,
            transparent_surface_clear_color(),
            true,
            true,
        )
    }

    pub(super) fn render_with_clear(
        &mut self,
        camera: &Camera3D,
        log_settings: Option<(f32, f32)>,
        clear_color: wgpu::Color,
        unpremultiply_alpha: bool,
        swizzle_bgra: bool,
    ) -> Option<Vec<u8>> {
        // Synchronous readback (`poll(Wait)` + blocking channel recv)
        // traps on the wasm main thread; pixel readback is native-only.
        #[cfg(target_family = "wasm")]
        {
            let _ = (
                camera,
                log_settings,
                clear_color,
                unpremultiply_alpha,
                swizzle_bgra,
            );
            None
        }
        #[cfg(not(target_family = "wasm"))]
        {
            if self.vertex_buffer.is_none() || self.width == 0 || self.height == 0 {
                return None;
            }

        // Update uniforms
        let mut surface_config = self.config.clone();
        surface_config.isolines = false;
        let uniforms = Uniforms::new(camera, &surface_config, log_settings);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        // Lazily allocate the readback staging buffer on first readback at the
        // current dimensions so WGPU zero-copy custom draws never allocate it.
        let bytes_per_row = (self.width * 4 + 255) & !255; // Align to 256
        if self.readback_buffer.is_none() {
            self.readback_buffer = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Surface Readback Buffer"),
                size: u64::from(bytes_per_row) * u64::from(self.height),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }));
        }

        // Lazily allocate legacy bounding-box grid buffers only if the legacy
        // shader grid path is enabled (currently disabled; avoids unused GPU
        // buffers during normal startup).
        let draw_legacy_shader_grid = false;
        if draw_legacy_shader_grid
            && self.config.show_grid
            && self.config.show_axes
            && self.config.plot_type == SurfacePlotType::Cartesian
            && self.grid_vertex_buffer.is_none()
        {
            let grid_mesh = super::super::mesh::generate_bounding_box_mesh();
            self.grid_vertex_buffer = Some(self.device.create_buffer_init(
                &wgpu::util::BufferInitDescriptor {
                    label: Some("Grid Vertex Buffer"),
                    contents: grid_mesh.vertex_bytes(),
                    usage: wgpu::BufferUsages::VERTEX,
                },
            ));
            self.grid_index_buffer = Some(self.device.create_buffer_init(
                &wgpu::util::BufferInitDescriptor {
                    label: Some("Grid Index Buffer"),
                    contents: grid_mesh.index_bytes(),
                    usage: wgpu::BufferUsages::INDEX,
                },
            ));
            self.grid_index_count = grid_mesh.index_count as u32;
        }

        // Create command encoder
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Render Encoder"),
            });

        // Render pass
        {
            let color_attachment = if self.config.msaa_samples > 1 {
                wgpu::RenderPassColorAttachment {
                    view: self.render_texture_view.as_ref()?,
                    resolve_target: Some(self.resolve_texture_view.as_ref()?),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                }
            } else {
                wgpu::RenderPassColorAttachment {
                    view: self.render_texture_view.as_ref()?,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                }
            };

            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Surface Render Pass"),
                color_attachments: &[Some(color_attachment)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: self.depth_texture.as_ref()?,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });

            // Surface3DElement paints the Cartesian grid as projected GPUI
            // strokes. Keeping the legacy shader grid disabled avoids
            // fragment-space artifacts on grazing box faces.
            if draw_legacy_shader_grid
                && self.config.show_grid
                && self.config.show_axes
                && self.config.plot_type == SurfacePlotType::Cartesian
                && let (Some(grid_vb), Some(grid_ib)) = (
                    self.grid_vertex_buffer.as_ref(),
                    self.grid_index_buffer.as_ref(),
                )
            {
                render_pass.set_pipeline(&self.grid_pipeline);
                render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
                render_pass.set_vertex_buffer(0, grid_vb.slice(..));
                render_pass.set_index_buffer(grid_ib.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..self.grid_index_count, 0, 0..1);
            }
            // Draw surface
            render_pass.set_pipeline(&self.surface_pipeline);
            render_pass.set_bind_group(0, &self.uniform_bind_group, &[]);
            render_pass.set_vertex_buffer(0, self.vertex_buffer.as_ref()?.slice(..));
            render_pass.set_index_buffer(
                self.index_buffer.as_ref()?.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            render_pass.draw_indexed(0..self.index_count, 0, 0..1);

            // Draw wireframe if enabled
            if let (Some(pipeline), Some(index_buffer)) =
                (&self.wireframe_pipeline, &self.wireframe_index_buffer)
            {
                render_pass.set_pipeline(pipeline);
                render_pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.draw_indexed(0..self.wireframe_index_count, 0, 0..1);
            }
        }

        // Copy to the lazily allocated staging buffer for readback.
        let staging_buffer = self.readback_buffer.as_ref()?;

        let copy_source = if self.config.msaa_samples > 1 {
            self.resolve_texture.as_ref()?
        } else {
            self.render_texture.as_ref()?
        };

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: copy_source,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: staging_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );

        self.queue.submit(std::iter::once(encoder.finish()));

        // Read back pixels
        let buffer_slice = staging_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer_slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });

        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: Default::default(),
            timeout: Some(std::time::Duration::from_secs(5)),
        });

        match rx.recv_timeout(std::time::Duration::from_secs(5)) {
            Ok(Ok(())) => {
                let data = buffer_slice.get_mapped_range();
                let pixels = readback_unpadded_pixels(
                    &data,
                    self.width,
                    self.height,
                    bytes_per_row,
                    unpremultiply_alpha,
                    swizzle_bgra,
                );

                drop(data);
                staging_buffer.unmap();

                Some(pixels)
            }
            _ => None,
        }
        }
    }

    /// Get current render dimensions
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Update configuration
    pub fn set_config(&mut self, config: Surface3DConfig) {
        if self.config.msaa_samples != config.msaa_samples {
            self.width = 0;
            self.height = 0;
            self.depth_texture = None;
            self.render_texture = None;
            self.render_texture_view = None;
            self.resolve_texture = None;
            self.resolve_texture_view = None;
            self.readback_buffer = None;
        }
        if self.config.wireframe != config.wireframe {
            self.uploaded_mesh_revision = None;
        }
        self.config = config;
        // Note: Full pipeline recreation would be needed for some settings
        // For now, just update the config
    }
}
