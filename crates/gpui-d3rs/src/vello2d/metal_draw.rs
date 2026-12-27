#![allow(unsafe_code)]

//! True zero-copy macOS Metal vello backend.
//!
//! Renders [`ChartScene`](crate::vello2d::ChartScene) via a shared headless
//! `wgpu::Device` + `vello::Renderer` into a retained per-draw `wgpu::Texture`,
//! extracts the underlying `MTLTexture` zero-copy through
//! `wgpu::Texture::as_hal::<wgpu::hal::api::Metal>()`, synchronizes across
//! Metal command queues purely on the GPU timeline with `MTLSharedEvent`
//! (zero CPU `device.poll(Wait)` stall and zero pixel readback), and alpha-
//! composites directly onto GPUI's `CAMetalLayer` drawable inside a proper
//! `MTLRenderCommandEncoder` pass (`MTLLoadAction::Load`).

use crate::vello2d::encode_into_vello_scene;
use crate::vello2d::wgpu_draw::{
    SceneStamp, SharedScene, physical_size, scene_needs_rasterization, scene_scale,
};
use gpui::{Bounds, CustomDraw, Pixels};
use gpui_macos::{MetalCustomDraw, MetalCustomDrawAdapter};
use metal::foreign_types::ForeignTypeRef;
use metal::{
    CommandBufferRef, CompileOptions, DeviceRef, Library, MTLBlendFactor, MTLBlendOperation,
    MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLSamplerAddressMode,
    MTLSamplerMinMagFilter, MTLScissorRect, MTLSize, MTLStorageMode, MTLStoreAction,
    MTLTextureUsage, MTLViewport, RenderPassDescriptor, RenderPipelineDescriptor,
    RenderPipelineState, SamplerDescriptor, SamplerState, SharedEvent, Texture, TextureDescriptor,
    TextureRef,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use vello::kurbo::Affine;
use vello::peniko::Color;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions};

/// Maximum number of offscreen textures retained per animating chart so
/// back-to-back dynamic repaints never overwrite a texture still being sampled
/// by an in-flight GPUI Metal frame. Static charts allocate only 1 slot.
const MAX_OFFSCREEN_SLOTS: usize = 3;

const COMPOSITE_MSL: &str = r"
#include <metal_stdlib>
using namespace metal;

struct VsOut {
    float4 position [[position]];
    float2 uv;
};

vertex VsOut vello_composite_vs(uint vid [[vertex_id]]) {
    // Fullscreen triangle covering NDC [-1, 1] x [-1, 1] with UV [0, 1] x [0, 1].
    float2 uv = float2((vid == 1u) ? 2.0 : 0.0, (vid == 2u) ? 2.0 : 0.0);
    float2 ndc = float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    VsOut out;
    out.position = float4(ndc, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fragment float4 vello_composite_fs(
    VsOut in [[stage_in]],
    texture2d<float, access::sample> src_tex [[texture(0)]],
    sampler src_sampler [[sampler(0)]]
) {
    // Vello writes straight alpha; pipeline blend factors apply SourceAlpha
    // to RGB and One to Alpha, matching WgpuVelloDraw's premultiplied composite.
    return src_tex.sample(src_sampler, in.uv);
}
";

/// Device-scoped state shared across all `MetalVelloDraw` instances targeting
/// the same physical Metal GPU (`registry_id`).
struct SharedMetalVelloState {
    wgpu_device: wgpu::Device,
    wgpu_queue: wgpu::Queue,
    renderer: RefCell<Renderer>,
    /// Reusable `vello::Scene` buffer shared across sequential draws on the
    /// render thread to avoid per-rerasterize allocations.
    vello_scene: RefCell<vello::Scene>,
    /// 1x1 private texture used as a tracked blit anchor on `wgpu_queue` so
    /// `encodeSignalEvent` / `encodeWaitForEvent` strictly order against
    /// Vello's compute writes to the offscreen texture.
    scratch_1x1: Texture,
    /// Signaled by `wgpu_queue` after Vello finishes writing an offscreen slot;
    /// waited on by GPUI's `command_buffer` before sampling that slot.
    vello_done_event: SharedEvent,
    next_vello_signal: Cell<u64>,
    /// Signaled by GPUI's `command_buffer` after compositing from a slot;
    /// queried/waited on before `wgpu_queue` reuses that slot for a new frame.
    composite_done_event: SharedEvent,
    next_composite_signal: Cell<u64>,
    composite_library: Library,
    composite_pipelines: RefCell<HashMap<MTLPixelFormat, RenderPipelineState>>,
    sampler: SamplerState,
}

enum SharedMetalSlot {
    Ready(Rc<SharedMetalVelloState>),
    Failed,
}

thread_local! {
    /// Device-keyed (`MTLDevice::registry_id()`) shared headless wgpu + Metal
    /// composite state. Intentionally wrapped in `ManuallyDrop`: destroying a
    /// `wgpu::Device`/`Renderer` during thread teardown can touch already-torn-
    /// down `wgpu-core` TLS and abort the process (SIGTRAP on test-thread exit).
    static SHARED_METAL_STATES: RefCell<ManuallyDrop<HashMap<u64, SharedMetalSlot>>> =
        RefCell::new(ManuallyDrop::new(HashMap::new()));
}

fn shared_metal_state(gpui_device: &DeviceRef) -> Option<Rc<SharedMetalVelloState>> {
    let registry_id = gpui_device.registry_id();
    SHARED_METAL_STATES.with(|states| {
        let mut states = states.borrow_mut();
        if let Some(slot) = states.get(&registry_id) {
            return match slot {
                SharedMetalSlot::Ready(state) => Some(Rc::clone(state)),
                SharedMetalSlot::Failed => None,
            };
        }
        if let Some(state) = init_shared_metal_state(gpui_device, registry_id) {
            let state = Rc::new(state);
            states.insert(registry_id, SharedMetalSlot::Ready(Rc::clone(&state)));
            Some(state)
        } else {
            states.insert(registry_id, SharedMetalSlot::Failed);
            None
        }
    })
}

fn init_shared_metal_state(
    gpui_device: &DeviceRef,
    gpui_registry_id: u64,
) -> Option<SharedMetalVelloState> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::METAL,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let mut adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::METAL));
    let gpui_name = gpui_device.name();
    // Try adapters whose name matches GPUI's Metal device first.
    adapters.sort_by_key(|adapter| usize::from(adapter.get_info().name != gpui_name));

    let mut matched: Option<(wgpu::Device, wgpu::Queue)> = None;
    for adapter in adapters {
        let limits = adapter.limits();
        if !adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION)
            || limits.max_storage_buffers_per_shader_stage < 8
            || limits.max_compute_workgroup_storage_size < 16_384
        {
            continue;
        }
        let Ok((wgpu_device, wgpu_queue)) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("vello2d_metal_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            }))
        else {
            continue;
        };

        // SAFETY: `wgpu_device` is a live Metal `wgpu::Device`. We inspect the
        // underlying Objective-C `MTLDevice` pointer solely for the duration of
        // the HAL guard to compare `registry_id`, without retaining or releasing.
        let same_gpu = unsafe {
            wgpu_device
                .as_hal::<wgpu::hal::api::Metal>()
                .is_some_and(|hal_dev| {
                    let raw_ptr = std::ptr::from_ref(&**hal_dev.raw_device())
                        .cast::<metal::MTLDevice>()
                        .cast_mut();
                    if raw_ptr.is_null() {
                        return false;
                    }
                    let mtl_dev = DeviceRef::from_ptr(raw_ptr);
                    mtl_dev.registry_id() == gpui_registry_id
                })
        };
        if same_gpu {
            matched = Some((wgpu_device, wgpu_queue));
            break;
        }
    }

    let Some((wgpu_device, wgpu_queue)) = matched else {
        log::warn!(
            "vello2d: no Metal wgpu adapter matched GPUI device registry_id {gpui_registry_id:#x}; falling back"
        );
        return None;
    };

    let renderer = match Renderer::new(
        &wgpu_device,
        RendererOptions {
            antialiasing_support: AaSupport::area_only(),
            ..Default::default()
        },
    ) {
        Ok(renderer) => renderer,
        Err(err) => {
            log::error!("vello2d: Metal vello renderer initialization failed: {err}");
            return None;
        }
    };

    let composite_library = match gpui_device
        .new_library_with_source(COMPOSITE_MSL, &CompileOptions::new())
    {
        Ok(lib) => lib,
        Err(err) => {
            log::error!("vello2d: Metal composite shader compilation failed: {err}");
            return None;
        }
    };

    let scratch_desc = TextureDescriptor::new();
    scratch_desc.set_pixel_format(MTLPixelFormat::RGBA8Unorm);
    scratch_desc.set_width(1);
    scratch_desc.set_height(1);
    scratch_desc.set_storage_mode(MTLStorageMode::Private);
    scratch_desc.set_usage(MTLTextureUsage::Unknown);
    let scratch_1x1 = gpui_device.new_texture(&scratch_desc);

    let sampler_desc = SamplerDescriptor::new();
    sampler_desc.set_min_filter(MTLSamplerMinMagFilter::Nearest);
    sampler_desc.set_mag_filter(MTLSamplerMinMagFilter::Nearest);
    sampler_desc.set_address_mode_s(MTLSamplerAddressMode::ClampToEdge);
    sampler_desc.set_address_mode_t(MTLSamplerAddressMode::ClampToEdge);
    let sampler = gpui_device.new_sampler(&sampler_desc);

    let vello_done_event = gpui_device.new_shared_event();
    let composite_done_event = gpui_device.new_shared_event();

    Some(SharedMetalVelloState {
        wgpu_device,
        wgpu_queue,
        renderer: RefCell::new(renderer),
        vello_scene: RefCell::new(vello::Scene::new()),
        scratch_1x1,
        vello_done_event,
        next_vello_signal: Cell::new(0),
        composite_done_event,
        next_composite_signal: Cell::new(0),
        composite_library,
        composite_pipelines: RefCell::new(HashMap::new()),
        sampler,
    })
}

impl SharedMetalVelloState {
    fn composite_pipeline(
        &self,
        device: &DeviceRef,
        pixel_format: MTLPixelFormat,
    ) -> Option<RenderPipelineState> {
        let mut pipelines = self.composite_pipelines.borrow_mut();
        if let Some(existing) = pipelines.get(&pixel_format) {
            return Some(existing.clone());
        }
        let vs = self
            .composite_library
            .get_function("vello_composite_vs", None)
            .ok()?;
        let fs = self
            .composite_library
            .get_function("vello_composite_fs", None)
            .ok()?;
        let desc = RenderPipelineDescriptor::new();
        desc.set_label("vello2d_metal_composite");
        desc.set_vertex_function(Some(&vs));
        desc.set_fragment_function(Some(&fs));
        let attachment = desc.color_attachments().object_at(0)?;
        attachment.set_pixel_format(pixel_format);
        attachment.set_blending_enabled(true);
        // Vello outputs straight alpha; source-over onto GPUI's premultiplied
        // drawable uses SourceAlpha / OneMinusSourceAlpha for RGB and
        // One / OneMinusSourceAlpha for Alpha (identical to WgpuVelloDraw).
        attachment.set_source_rgb_blend_factor(MTLBlendFactor::SourceAlpha);
        attachment.set_destination_rgb_blend_factor(MTLBlendFactor::OneMinusSourceAlpha);
        attachment.set_rgb_blend_operation(MTLBlendOperation::Add);
        attachment.set_source_alpha_blend_factor(MTLBlendFactor::One);
        attachment.set_destination_alpha_blend_factor(MTLBlendFactor::OneMinusSourceAlpha);
        attachment.set_alpha_blend_operation(MTLBlendOperation::Add);
        let pipeline = device.new_render_pipeline_state(&desc).ok()?;
        pipelines.insert(pixel_format, pipeline.clone());
        Some(pipeline)
    }
}

struct OffscreenSlot {
    /// Kept alive so wgpu does not destroy the underlying `MTLTexture`.
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Retained zero-copy Metal texture handle extracted via `as_hal`.
    mtl_texture: Texture,
    /// `vello_done_event` value signaled after Vello wrote this slot.
    vello_signal: u64,
    /// `composite_done_event` value signaled after GPUI sampled this slot.
    composite_signal: u64,
}

impl OffscreenSlot {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Option<Self> {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vello2d_metal_offscreen"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mtl_texture = extract_mtl_texture(&texture)?;
        let view = texture.create_view(&Default::default());
        Some(Self {
            _texture: texture,
            view,
            mtl_texture,
            vello_signal: 0,
            composite_signal: 0,
        })
    }
}

fn extract_mtl_texture(texture: &wgpu::Texture) -> Option<Texture> {
    // SAFETY: `texture` is a live Metal `wgpu::Texture` created on the same
    // physical GPU as GPUI's `MTLDevice` (verified by `registry_id`).
    // `raw_handle()` returns a non-null Objective-C `id<MTLTexture>` pointer
    // valid while the HAL guard is held; `to_owned()` retains it so the
    // returned `metal::Texture` manages its own Objective-C reference count.
    unsafe {
        let hal_tex = texture.as_hal::<wgpu::hal::api::Metal>()?;
        let raw_ptr = std::ptr::from_ref(hal_tex.raw_handle())
            .cast::<metal::MTLTexture>()
            .cast_mut();
        if raw_ptr.is_null() {
            return None;
        }
        Some(TextureRef::from_ptr(raw_ptr).to_owned())
    }
}

fn signal_vello_done(shared: &SharedMetalVelloState, src_mtl_texture: &TextureRef) -> Option<u64> {
    let signal_val = shared.next_vello_signal.get().wrapping_add(1).max(1);
    shared.next_vello_signal.set(signal_val);

    let mut sync_encoder =
        shared
            .wgpu_device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vello2d_metal_signal"),
            });
    // SAFETY: `sync_encoder` is freshly created and has never been touched by
    // the wgpu encoding API. We borrow its raw `MTLCommandBuffer` only inside
    // this closure, record a 1x1 tracked blit (establishing a Metal hazard
    // dependency on Vello's compute write to `src_mtl_texture`) followed by
    // `encodeSignalEvent`, and leave no encoder active for `finish()`.
    let encoded = unsafe {
        sync_encoder.as_hal_mut::<wgpu::hal::api::Metal, _, _>(|hal_enc| {
            let Some(hal_enc) = hal_enc else {
                return false;
            };
            let Some(raw_cb) = hal_enc.raw_command_buffer() else {
                return false;
            };
            let raw_ptr = std::ptr::from_ref(raw_cb)
                .cast::<metal::MTLCommandBuffer>()
                .cast_mut();
            if raw_ptr.is_null() {
                return false;
            }
            let cb = CommandBufferRef::from_ptr(raw_ptr);
            let blit = cb.new_blit_command_encoder();
            blit.copy_from_texture(
                src_mtl_texture,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize {
                    width: 1,
                    height: 1,
                    depth: 1,
                },
                &shared.scratch_1x1,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
            );
            blit.end_encoding();
            cb.encode_signal_event(&shared.vello_done_event, signal_val);
            true
        })
    };
    if !encoded {
        return None;
    }
    shared
        .wgpu_queue
        .submit(std::iter::once(sync_encoder.finish()));
    Some(signal_val)
}

fn wait_composite_done_on_wgpu_queue(
    shared: &SharedMetalVelloState,
    dst_mtl_texture: &TextureRef,
    composite_signal: u64,
) {
    let mut wait_encoder =
        shared
            .wgpu_device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vello2d_metal_wait_composite"),
            });
    // SAFETY: `wait_encoder` is freshly created and has not been touched by
    // the wgpu encoding API. We record `encodeWaitForEvent` plus a 1x1 blit to
    // `dst_mtl_texture` so Metal's automatic hazard tracking orders Vello's
    // subsequent compute write after GPUI's in-flight composite read, leaving
    // no active encoder before `finish()`.
    let encoded = unsafe {
        wait_encoder.as_hal_mut::<wgpu::hal::api::Metal, _, _>(|hal_enc| {
            let Some(hal_enc) = hal_enc else {
                return false;
            };
            let Some(raw_cb) = hal_enc.raw_command_buffer() else {
                return false;
            };
            let raw_ptr = std::ptr::from_ref(raw_cb)
                .cast::<metal::MTLCommandBuffer>()
                .cast_mut();
            if raw_ptr.is_null() {
                return false;
            }
            let cb = CommandBufferRef::from_ptr(raw_ptr);
            cb.encode_wait_for_event(&shared.composite_done_event, composite_signal);
            let blit = cb.new_blit_command_encoder();
            blit.copy_from_texture(
                &shared.scratch_1x1,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
                MTLSize {
                    width: 1,
                    height: 1,
                    depth: 1,
                },
                dst_mtl_texture,
                0,
                0,
                MTLOrigin { x: 0, y: 0, z: 0 },
            );
            blit.end_encoding();
            true
        })
    };
    if encoded {
        shared
            .wgpu_queue
            .submit(std::iter::once(wait_encoder.finish()));
    }
}

struct MetalDrawState {
    shared: Rc<SharedMetalVelloState>,
    slots: Vec<OffscreenSlot>,
    active_slot: Option<usize>,
    size: [u32; 2],
    last_stamp: Option<SceneStamp>,
}

/// Shared scene handle + lazily-initialized zero-copy Metal Vello draw state.
pub struct MetalVelloDraw {
    scene: Rc<RefCell<SharedScene>>,
    gpu: RefCell<Option<MetalDrawState>>,
    /// Set when zero-copy Metal initialization or `registry_id` verification
    /// fails so the owning element can fall back cleanly on its next paint.
    failed: Rc<Cell<bool>>,
}

impl MetalVelloDraw {
    pub fn new(scene: Rc<RefCell<SharedScene>>, failed: Rc<Cell<bool>>) -> Self {
        Self {
            scene,
            gpu: RefCell::new(None),
            failed,
        }
    }

    pub fn into_custom_draw(self) -> Rc<dyn CustomDraw> {
        Rc::new(MetalCustomDrawAdapter(Rc::new(self)))
    }
}

impl CustomDraw for MetalVelloDraw {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

/// Compute the Metal viewport covering `bounds` (in physical pixels) and the
/// scissor rectangle clamped to the drawable and intersected with `clip_bounds`.
/// Returns `None` when the element is zero-sized or completely clipped away.
pub(crate) fn compute_viewport_and_scissor(
    bounds: Bounds<Pixels>,
    clip_bounds: Option<Bounds<Pixels>>,
    scale_factor: f32,
    drawable_width: u64,
    drawable_height: u64,
) -> Option<(MTLViewport, MTLScissorRect)> {
    let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    };
    let vp_left = (f32::from(bounds.origin.x) * scale).floor();
    let vp_top = (f32::from(bounds.origin.y) * scale).floor();
    let vp_right = ((f32::from(bounds.origin.x) + f32::from(bounds.size.width)) * scale).ceil();
    let vp_bottom = ((f32::from(bounds.origin.y) + f32::from(bounds.size.height)) * scale).ceil();
    if vp_right <= vp_left || vp_bottom <= vp_top {
        return None;
    }

    let mut sc_left = vp_left;
    let mut sc_top = vp_top;
    let mut sc_right = vp_right;
    let mut sc_bottom = vp_bottom;
    if let Some(clip) = clip_bounds {
        let clip_left = (f32::from(clip.origin.x) * scale).floor();
        let clip_top = (f32::from(clip.origin.y) * scale).floor();
        let clip_right = ((f32::from(clip.origin.x) + f32::from(clip.size.width)) * scale).ceil();
        let clip_bottom = ((f32::from(clip.origin.y) + f32::from(clip.size.height)) * scale).ceil();
        sc_left = sc_left.max(clip_left);
        sc_top = sc_top.max(clip_top);
        sc_right = sc_right.min(clip_right);
        sc_bottom = sc_bottom.min(clip_bottom);
    }

    let target_w = drawable_width as f32;
    let target_h = drawable_height as f32;
    let left = sc_left.clamp(0.0, target_w);
    let top = sc_top.clamp(0.0, target_h);
    let right = sc_right.clamp(left, target_w);
    let bottom = sc_bottom.clamp(top, target_h);
    let sc_w = (right - left) as u64;
    let sc_h = (bottom - top) as u64;
    if sc_w == 0 || sc_h == 0 {
        return None;
    }

    Some((
        MTLViewport {
            originX: f64::from(vp_left),
            originY: f64::from(vp_top),
            width: f64::from(vp_right - vp_left),
            height: f64::from(vp_bottom - vp_top),
            znear: 0.0,
            zfar: 1.0,
        },
        MTLScissorRect {
            x: left as u64,
            y: top as u64,
            width: sc_w,
            height: sc_h,
        },
    ))
}

impl MetalCustomDraw for MetalVelloDraw {
    fn draw_metal(
        &self,
        device: &DeviceRef,
        command_buffer: &CommandBufferRef,
        drawable_texture: &TextureRef,
        bounds: Bounds<Pixels>,
        scale_factor: f32,
    ) {
        if self.failed.get() {
            return;
        }

        let (revision, logical_size, clip_bounds) = {
            let shared = self.scene.borrow();
            if shared.scene.is_empty() {
                return;
            }
            (shared.revision, shared.logical_size, shared.clip_bounds)
        };

        let Some((viewport, scissor)) = compute_viewport_and_scissor(
            bounds,
            clip_bounds,
            scale_factor,
            drawable_texture.width(),
            drawable_texture.height(),
        ) else {
            return;
        };

        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        let size = physical_size(f32::from(bounds.size.width), f32::from(bounds.size.height), scale);

        let mut gpu_slot = self.gpu.borrow_mut();
        if gpu_slot.is_none() {
            let Some(shared) = shared_metal_state(device) else {
                self.failed.set(true);
                return;
            };
            *gpu_slot = Some(MetalDrawState {
                shared,
                slots: Vec::with_capacity(1),
                active_slot: None,
                size: [0, 0],
                last_stamp: None,
            });
        }
        let Some(gpu) = gpu_slot.as_mut() else {
            return;
        };

        if gpu.size != size {
            gpu.slots.clear();
            gpu.active_slot = None;
            gpu.last_stamp = None;
            gpu.size = size;
        }

        let logical_bits = [logical_size.0.to_bits(), logical_size.1.to_bits()];
        let scene_stamp = SceneStamp {
            revision,
            size,
            logical_size: logical_bits,
        };
        let rerasterize =
            gpu.active_slot.is_none() || scene_needs_rasterization(gpu.last_stamp, scene_stamp);

        if rerasterize {
            let completed_composite = gpu.shared.composite_done_event.signaled_value();
            let slot_idx = if let Some(idx) = gpu
                .slots
                .iter()
                .position(|slot| slot.composite_signal <= completed_composite)
            {
                idx
            } else if gpu.slots.len() < MAX_OFFSCREEN_SLOTS {
                let Some(slot) = OffscreenSlot::new(&gpu.shared.wgpu_device, size) else {
                    log::error!("vello2d: failed to extract Metal texture handle; falling back");
                    self.failed.set(true);
                    return;
                };
                gpu.slots.push(slot);
                gpu.slots.len() - 1
            } else {
                // All 3 ring slots still in-flight on GPUI's queue: reuse the
                // oldest slot with a GPU-timeline wait (still zero CPU stall).
                let idx = gpu
                    .slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, slot)| slot.composite_signal)
                    .map_or(0, |(idx, _)| idx);
                let pending_composite = gpu.slots[idx].composite_signal;
                if pending_composite > completed_composite {
                    wait_composite_done_on_wgpu_queue(
                        &gpu.shared,
                        &gpu.slots[idx].mtl_texture,
                        pending_composite,
                    );
                }
                idx
            };

            let [sx, sy] = scene_scale(
                logical_size.0,
                logical_size.1,
                size[0] as f32,
                size[1] as f32,
            );
            let mut vello_scene = gpu.shared.vello_scene.borrow_mut();
            let shared_scene = self.scene.borrow();
            encode_into_vello_scene(
                &shared_scene.scene,
                Affine::scale_non_uniform(sx, sy),
                &mut vello_scene,
            );
            drop(shared_scene);

            let slot = &mut gpu.slots[slot_idx];
            if let Err(err) = gpu.shared.renderer.borrow_mut().render_to_texture(
                &gpu.shared.wgpu_device,
                &gpu.shared.wgpu_queue,
                &vello_scene,
                &slot.view,
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width: size[0],
                    height: size[1],
                    antialiasing_method: AaConfig::Area,
                },
            ) {
                log::error!("vello2d: Metal render_to_texture failed: {err}");
                return;
            }
            drop(vello_scene);

            let Some(vello_signal) = signal_vello_done(&gpu.shared, &slot.mtl_texture) else {
                log::error!("vello2d: failed to signal Metal shared event; falling back");
                self.failed.set(true);
                return;
            };
            slot.vello_signal = vello_signal;
            gpu.active_slot = Some(slot_idx);
            gpu.last_stamp = Some(scene_stamp);
        }

        let Some(active_idx) = gpu.active_slot else {
            return;
        };
        let Some(pipeline) = gpu
            .shared
            .composite_pipeline(device, drawable_texture.pixel_format())
        else {
            log::error!("vello2d: Metal composite pipeline creation failed; falling back");
            self.failed.set(true);
            return;
        };

        let slot = &mut gpu.slots[active_idx];
        // Wait on the GPU timeline until Vello's compute write into this slot
        // has finished (no-op once the event has already advanced past it).
        if slot.vello_signal > gpu.shared.vello_done_event.signaled_value() {
            command_buffer.encode_wait_for_event(&gpu.shared.vello_done_event, slot.vello_signal);
        }

        let pass = RenderPassDescriptor::new();
        let Some(attachment) = pass.color_attachments().object_at(0) else {
            return;
        };
        attachment.set_texture(Some(drawable_texture));
        attachment.set_load_action(MTLLoadAction::Load);
        attachment.set_store_action(MTLStoreAction::Store);

        let encoder = command_buffer.new_render_command_encoder(pass);
        encoder.set_viewport(viewport);
        encoder.set_scissor_rect(scissor);
        encoder.set_render_pipeline_state(&pipeline);
        encoder.set_fragment_texture(0, Some(&slot.mtl_texture));
        encoder.set_fragment_sampler_state(0, Some(&gpu.shared.sampler));
        encoder.draw_primitives(MTLPrimitiveType::Triangle, 0, 3);
        encoder.end_encoding();

        // Signal after our render pass ends so future rerasterizations know
        // when GPUI has finished reading this offscreen texture slot.
        let composite_signal = gpu
            .shared
            .next_composite_signal
            .get()
            .wrapping_add(1)
            .max(1);
        gpu.shared.next_composite_signal.set(composite_signal);
        command_buffer.encode_signal_event(&gpu.shared.composite_done_event, composite_signal);
        slot.composite_signal = composite_signal;
    }
}

#[cfg(test)]
mod tests {
    use super::compute_viewport_and_scissor;
    use gpui::{Bounds, Point, Size, px};

    #[test]
    fn viewport_and_scissor_scale_and_clamp_to_drawable() {
        let bounds = Bounds::new(
            Point::new(px(10.0), px(20.0)),
            Size::new(px(100.0), px(50.0)),
        );
        let (vp, sc) = compute_viewport_and_scissor(bounds, None, 2.0, 400, 300)
            .expect("visible bounds produce viewport and scissor");
        assert_eq!(vp.originX, 20.0);
        assert_eq!(vp.originY, 40.0);
        assert_eq!(vp.width, 200.0);
        assert_eq!(vp.height, 100.0);
        assert_eq!(sc.x, 20);
        assert_eq!(sc.y, 40);
        assert_eq!(sc.width, 200);
        assert_eq!(sc.height, 100);
    }

    #[test]
    fn scissor_intersects_with_clip_bounds_without_squashing_viewport() {
        let bounds = Bounds::new(
            Point::new(px(-10.0), px(10.0)),
            Size::new(px(100.0), px(80.0)),
        );
        let clip = Bounds::new(Point::new(px(15.0), px(20.0)), Size::new(px(50.0), px(40.0)));
        let (vp, sc) = compute_viewport_and_scissor(bounds, Some(clip), 2.0, 400, 300)
            .expect("clipped bounds remain visible");
        // Viewport stays anchored to full element bounds.
        assert_eq!(vp.originX, -20.0);
        assert_eq!(vp.width, 200.0);
        // Scissor is restricted to the clip intersection.
        assert_eq!(sc.x, 30);
        assert_eq!(sc.y, 40);
        assert_eq!(sc.width, 100);
        assert_eq!(sc.height, 80);
    }

    #[test]
    fn completely_clipped_bounds_return_none() {
        let bounds = Bounds::new(
            Point::new(px(10.0), px(10.0)),
            Size::new(px(40.0), px(40.0)),
        );
        let clip = Bounds::new(
            Point::new(px(200.0), px(200.0)),
            Size::new(px(50.0), px(50.0)),
        );
        assert!(compute_viewport_and_scissor(bounds, Some(clip), 2.0, 400, 300).is_none());
    }
}
