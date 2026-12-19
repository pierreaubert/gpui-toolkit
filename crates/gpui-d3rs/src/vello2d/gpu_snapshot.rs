//! Blocking offscreen GPU snapshot of a [`ChartScene`].
//!
//! Lab/QA companion to the live `WgpuVelloDraw` custom draw: renders the
//! same scene through the same vello pipeline ([`to_vello_scene`] +
//! `render_to_texture`) on a private headless device, then reads the pixels
//! back. vello stores straight alpha, so the readback is converted to
//! premultiplied RGBA8, matching
//! [`CpuRasterizer`](crate::vello2d::CpuRasterizer) — [`compare_rgba`] is an
//! apples-to-apples CPU-vs-GPU check that works on any
//! host renderer — including Metal, where the live custom-draw path never
//! dispatches and a forced-GPU element would paint nothing.

use crate::vello2d::{ChartScene, encode_into_vello_scene};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::mem::ManuallyDrop;
use std::sync::mpsc;
use std::time::Duration;
use vello::kurbo::Affine;
use vello::peniko::Color;
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions};

const MAX_POOLED_TARGETS: usize = 8;
const MAX_POOLED_BYTES: usize = 64 * 1024 * 1024;

/// Why a GPU snapshot could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    /// No wgpu adapter (headless CI without a GPU, primarily).
    NoAdapter,
    /// Adapter found, but device or vello renderer creation failed.
    Init(String),
    /// `render_to_texture` failed.
    Render(String),
    /// Texture-to-buffer copy, mapping, or callback wait failed.
    Readback(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no wgpu adapter available for GPU snapshot"),
            Self::Init(detail) => write!(f, "GPU snapshot device init failed: {detail}"),
            Self::Render(detail) => write!(f, "GPU snapshot render failed: {detail}"),
            Self::Readback(detail) => write!(f, "GPU snapshot readback failed: {detail}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

struct PooledTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: wgpu::Buffer,
    padded_row_bytes: u32,
    byte_cost: usize,
}

/// Pooled headless GPU Vello rasterizer keyed by physical `(width, height)`.
///
/// Reuses `(wgpu::Texture, wgpu::TextureView, wgpu::Buffer)` and an internal
/// `vello::Scene` across uncached frames instead of creating and destroying
/// GPU allocations per frame.
pub struct GpuSceneSnapshotter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    vello_scene: vello::Scene,
    pool: HashMap<(u32, u32), PooledTarget>,
    pool_order: VecDeque<(u32, u32)>,
    pool_bytes: usize,
}

enum SnapshotState {
    Uninit,
    /// Intentionally never dropped: destroying a wgpu `Device`/`Renderer`
    /// at thread teardown touches wgpu-core thread-locals that may already
    /// be gone, aborting the process (observed as SIGTRAP on test-thread
    /// exit). One leaked device per snapshotting thread is the documented
    /// trade-off; pooled targets stay bounded by `MAX_POOLED_BYTES`.
    Ready(ManuallyDrop<Box<GpuSceneSnapshotter>>),
    Failed,
}

thread_local! {
    /// Headless device + vello renderer + target pool, created once per thread.
    static SNAPSHOT_STATE: RefCell<SnapshotState> = const { RefCell::new(SnapshotState::Uninit) };
}

impl GpuSceneSnapshotter {
    /// Initialize a headless GPU snapshotter with an empty target pool.
    pub fn new() -> Result<Self, SnapshotError> {
        // Blocking adapter/device init and readback trap on the wasm
        // main thread; callers fall back to the CPU rasterizer on Err.
        #[cfg(target_family = "wasm")]
        {
            return Err(SnapshotError::Init(
                "GPU snapshots need blocking wgpu init, unsupported on wasm".to_string(),
            ));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::all(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            // No local power policy: the system/host chooses the adapter.
            power_preference: wgpu::PowerPreference::None,
            compatible_surface: None,
            force_fallback_adapter: false,
        }))
        .map_err(|_| SnapshotError::NoAdapter)?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("vello2d_snapshot device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
            experimental_features: wgpu::ExperimentalFeatures::default(),
        }))
        .map_err(|err| SnapshotError::Init(err.to_string()))?;
        let renderer = Renderer::new(
            &device,
            RendererOptions {
                antialiasing_support: AaSupport::area_only(),
                ..Default::default()
            },
        )
        .map_err(|err| SnapshotError::Init(err.to_string()))?;
        Ok(Self {
            device,
            queue,
            renderer,
            vello_scene: vello::Scene::new(),
            pool: HashMap::new(),
            pool_order: VecDeque::new(),
            pool_bytes: 0,
        })
    }

    /// Number of pooled `(width, height)` render targets currently retained.
    #[must_use]
    pub fn pooled_target_count(&self) -> usize {
        self.pool.len()
    }

    fn create_target(device: &wgpu::Device, width: u32, height: u32) -> Result<PooledTarget, SnapshotError> {
        let row_bytes = width
            .checked_mul(4)
            .ok_or_else(|| SnapshotError::Readback("row size overflow".to_string()))?;
        let padded_row_bytes = row_bytes
            .div_ceil(256)
            .checked_mul(256)
            .ok_or_else(|| SnapshotError::Readback("row alignment overflow".to_string()))?;
        let staging_bytes = u64::from(padded_row_bytes)
            .checked_mul(u64::from(height))
            .ok_or_else(|| SnapshotError::Readback("staging size overflow".to_string()))?;
        let texture_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| SnapshotError::Readback("output size overflow".to_string()))?;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("vello2d_snapshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vello2d_snapshot_readback"),
            size: staging_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let byte_cost = texture_bytes.saturating_add(staging_bytes as usize);
        Ok(PooledTarget {
            texture,
            view,
            staging,
            padded_row_bytes,
            byte_cost,
        })
    }

    fn ensure_pooled_target(&mut self, width: u32, height: u32) -> Result<(), SnapshotError> {
        let key = (width, height);
        if self.pool.contains_key(&key) {
            self.pool_order.retain(|&k| k != key);
            self.pool_order.push_back(key);
            return Ok(());
        }
        let target = Self::create_target(&self.device, width, height)?;
        while !self.pool.is_empty()
            && (self.pool.len() >= MAX_POOLED_TARGETS
                || self.pool_bytes.saturating_add(target.byte_cost) > MAX_POOLED_BYTES)
        {
            let Some(victim_key) = self.pool_order.pop_front() else {
                break;
            };
            if let Some(victim) = self.pool.remove(&victim_key) {
                self.pool_bytes = self.pool_bytes.saturating_sub(victim.byte_cost);
            }
        }
        self.pool_bytes = self.pool_bytes.saturating_add(target.byte_cost);
        self.pool.insert(key, target);
        self.pool_order.push_back(key);
        Ok(())
    }

    fn render_and_convert(
        &mut self,
        scene: &ChartScene,
        width: u32,
        height: u32,
        scale: f32,
        swizzle_bgra: bool,
    ) -> Result<(Vec<u8>, bool), SnapshotError> {
        let width = width.max(1);
        let height = height.max(1);
        encode_into_vello_scene(
            scene,
            Affine::scale(f64::from(scale.max(0.01))),
            &mut self.vello_scene,
        );

        // Oversized single frame bypasses pool retention while still executing cleanly.
        let est_cost = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(8);
        let mut transient_target = if est_cost > MAX_POOLED_BYTES {
            Some(Self::create_target(&self.device, width, height)?)
        } else {
            self.ensure_pooled_target(width, height)?;
            None
        };

        let Self {
            device,
            queue,
            renderer,
            vello_scene,
            pool,
            ..
        } = self;
        let target = match transient_target.as_mut() {
            Some(t) => t,
            None => pool
                .get_mut(&(width, height))
                .ok_or_else(|| SnapshotError::Readback("missing pooled target".to_string()))?,
        };

        renderer
            .render_to_texture(
                device,
                queue,
                vello_scene,
                &target.view,
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width,
                    height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|err| SnapshotError::Render(err.to_string()))?;

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("vello2d_snapshot_copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &target.staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.padded_row_bytes),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(std::iter::once(encoder.finish()));

        let slice = target.staging.slice(..);
        let (sender, receiver) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: Default::default(),
            timeout: Some(Duration::from_secs(10)),
        });
        receiver
            .recv_timeout(Duration::from_secs(10))
            .map_err(|err| SnapshotError::Readback(format!("readback callback timed out: {err}")))?
            .map_err(|err| SnapshotError::Readback(format!("readback mapping failed: {err}")))?;

        let row_bytes = width as usize * 4;
        let padded_row_bytes = target.padded_row_bytes as usize;
        let out_len = row_bytes
            .checked_mul(height as usize)
            .ok_or_else(|| SnapshotError::Readback("output size overflow".to_string()))?;
        let mut out = vec![0u8; out_len];
        let data = slice.get_mapped_range();
        let mut has_coverage = false;
        for (y, dst_row) in out.chunks_exact_mut(row_bytes).enumerate() {
            let start = y * padded_row_bytes;
            let src_row = &data[start..start + row_bytes];
            if swizzle_bgra {
                has_coverage |= premultiply_rgba_to_bgra_row(src_row, dst_row);
            } else {
                has_coverage |= premultiply_rgba_row(src_row, dst_row);
            }
        }
        drop(data);
        target.staging.unmap();

        if swizzle_bgra && !has_coverage {
            return Ok((Vec::new(), false));
        }
        Ok((out, has_coverage))
    }

    /// Render `scene` on GPU and return premultiplied RGBA8 pixels.
    pub fn render_rgba(
        &mut self,
        scene: &ChartScene,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Vec<u8>, SnapshotError> {
        self.render_and_convert(scene, width, height, scale, false)
            .map(|(rgba, _)| rgba)
    }

    /// Render `scene` on GPU and return premultiplied BGRA8 pixels when any
    /// non-transparent pixel was drawn (`Ok(None)` when completely transparent).
    pub fn render_bgra_premultiplied(
        &mut self,
        scene: &ChartScene,
        width: u32,
        height: u32,
        scale: f32,
    ) -> Result<Option<Vec<u8>>, SnapshotError> {
        let (bgra, has_coverage) = self.render_and_convert(scene, width, height, scale, true)?;
        Ok(has_coverage.then_some(bgra))
    }
}

fn with_thread_snapshotter<R>(
    f: impl FnOnce(&mut GpuSceneSnapshotter) -> Result<R, SnapshotError>,
) -> Result<R, SnapshotError> {
    if matches!(
        std::env::var("GPUI_TOOLKIT_NO_GPU_SNAPSHOT").as_deref(),
        Ok("1")
    ) {
        return Err(SnapshotError::NoAdapter);
    }
    SNAPSHOT_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if matches!(*state, SnapshotState::Uninit) {
            *state = match GpuSceneSnapshotter::new() {
                Ok(snapshotter) => SnapshotState::Ready(ManuallyDrop::new(Box::new(snapshotter))),
                Err(SnapshotError::NoAdapter) => return Err(SnapshotError::NoAdapter),
                Err(err) => {
                    log::error!("vello2d: {err}");
                    SnapshotState::Failed
                }
            };
        }
        let SnapshotState::Ready(snapshotter) = &mut *state else {
            return Err(SnapshotError::Init(
                "cached GPU snapshot device failure".to_string(),
            ));
        };
        f(snapshotter)
    })
}

/// Render `scene` (logical coordinates) on the GPU into a `width`x`height`
/// physical pixmap, applying the same uniform `scale` as
/// [`CpuRasterizer::rasterize`](crate::vello2d::CpuRasterizer::rasterize).
/// Returns premultiplied RGBA8 (vello stores straight alpha; converted on
/// readback). Reuses pooled GPU textures and staging buffers per `(width, height)`.
///
/// Setting `GPUI_TOOLKIT_NO_GPU_SNAPSHOT=1` reports [`SnapshotError::NoAdapter`]
/// without touching wgpu: headless CI drivers (notably the Windows basic
/// render driver) can abort the process inside native graphics init instead
/// of failing gracefully, and no in-process API can convert that into `Err`.
pub fn snapshot_scene_gpu(
    scene: &ChartScene,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<Vec<u8>, SnapshotError> {
    with_thread_snapshotter(|snapshotter| snapshotter.render_rgba(scene, width, height, scale))
}

/// Render `scene` on the GPU into premultiplied BGRA8 ready for GPUI's sprite
/// atlas in a single fused readback pass (`Ok(None)` when fully transparent).
pub fn snapshot_scene_gpu_bgra(
    scene: &ChartScene,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<Option<Vec<u8>>, SnapshotError> {
    with_thread_snapshotter(|snapshotter| {
        snapshotter.render_bgra_premultiplied(scene, width, height, scale)
    })
}

#[inline]
fn premultiply_rgba_row(src: &[u8], dst: &mut [u8]) -> bool {
    let mut has_coverage = false;
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        let alpha = u32::from(s[3]);
        if alpha == 0 {
            *d = [0, 0, 0, 0];
        } else if alpha == 255 {
            has_coverage = true;
            *d = *s;
        } else {
            has_coverage = true;
            d[0] = ((u32::from(s[0]) * alpha + 127) / 255) as u8;
            d[1] = ((u32::from(s[1]) * alpha + 127) / 255) as u8;
            d[2] = ((u32::from(s[2]) * alpha + 127) / 255) as u8;
            d[3] = s[3];
        }
    }
    has_coverage
}

#[inline]
fn premultiply_rgba_to_bgra_row(src: &[u8], dst: &mut [u8]) -> bool {
    let mut has_coverage = false;
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        let alpha = u32::from(s[3]);
        if alpha == 0 {
            *d = [0, 0, 0, 0];
        } else if alpha == 255 {
            has_coverage = true;
            *d = [s[2], s[1], s[0], 255];
        } else {
            has_coverage = true;
            let r = ((u32::from(s[0]) * alpha + 127) / 255) as u8;
            let g = ((u32::from(s[1]) * alpha + 127) / 255) as u8;
            let b = ((u32::from(s[2]) * alpha + 127) / 255) as u8;
            *d = [b, g, r, s[3]];
        }
    }
    has_coverage
}

/// Fused in-place straight-RGBA8 -> premultiplied-BGRA8 conversion + coverage check.
pub fn premultiply_and_swizzle_rgba_to_bgra_in_place(pixels: &mut [u8]) -> bool {
    let mut has_coverage = false;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            *pixel = [0, 0, 0, 0];
        } else if alpha == 255 {
            has_coverage = true;
            pixel.swap(0, 2);
        } else {
            has_coverage = true;
            let r = ((u32::from(pixel[0]) * alpha + 127) / 255) as u8;
            let g = ((u32::from(pixel[1]) * alpha + 127) / 255) as u8;
            let b = ((u32::from(pixel[2]) * alpha + 127) / 255) as u8;
            *pixel = [b, g, r, pixel[3]];
        }
    }
    has_coverage
}

/// Convert straight-alpha RGBA8 to premultiplied in place. vello's fine
/// rasterizer unpremultiplies before storing (`fg.rgb / max(fg.a, eps)` in
/// `fine.wgsl`); the CPU oracle and GPUI atlases both work premultiplied.
#[cfg_attr(not(test), allow(dead_code))]
fn premultiply_rgba_in_place(rgba: &mut [u8]) {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
        } else if alpha < 255 {
            for channel in pixel.iter_mut().take(3) {
                *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
            }
        }
    }
}

/// Summary of per-channel absolute differences between two premultiplied
/// RGBA8 buffers (all four channels included: alpha divergence matters).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PixelDiff {
    /// Pixels compared.
    pub pixels: usize,
    /// Mean |a-b| over all channels.
    pub mean_abs: f64,
    /// Worst single-channel |a-b|.
    pub max_abs: u8,
    /// Fraction of pixels with any channel differing by more than `tolerance`.
    pub frac_over_tol: f64,
}

/// Compare two premultiplied RGBA8 buffers. Returns `None` on length
/// mismatch, non-RGBA length, or empty input.
pub fn compare_rgba(a: &[u8], b: &[u8], tolerance: u8) -> Option<PixelDiff> {
    if a.len() != b.len() || a.is_empty() || !a.len().is_multiple_of(4) {
        return None;
    }
    let pixels = a.len() / 4;
    let mut sum = 0u64;
    let mut max = 0u8;
    let mut over = 0usize;
    for (index, pixel) in a.as_chunks::<4>().0.iter().enumerate() {
        let other = &b[index * 4..index * 4 + 4];
        let mut pixel_over = false;
        for channel in 0..4 {
            let delta = pixel[channel].abs_diff(other[channel]);
            sum += u64::from(delta);
            max = max.max(delta);
            pixel_over |= delta > tolerance;
        }
        over += usize::from(pixel_over);
    }
    Some(PixelDiff {
        pixels,
        mean_abs: sum as f64 / a.len() as f64,
        max_abs: max,
        frac_over_tol: over as f64 / pixels as f64,
    })
}

/// Compare 2x2-downsampled block averages instead of raw pixels. Subpixel
/// coverage rounding can differ between engines while block averages of the
/// same picture agree: this metric stays quiet on that noise while
/// structural errors (wrong scale, offset, missing shapes) still read hot.
/// `width` and `height` must both be even. Returns `None` on the same shape
/// errors as [`compare_rgba`], plus odd dimensions.
pub fn compare_rgba_downsampled2(
    a: &[u8],
    b: &[u8],
    width: usize,
    height: usize,
    tolerance: f32,
) -> Option<PixelDiff> {
    if a.len() != b.len()
        || a.is_empty()
        || !a.len().is_multiple_of(4)
        || a.len() != width * height * 4
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
    {
        return None;
    }
    let blocks_wide = width / 2;
    let blocks_high = height / 2;
    let pixels = blocks_wide * blocks_high;
    let block_avg = |buf: &[u8], bx: usize, by: usize, channel: usize| {
        let mut sum = 0u32;
        for dy in 0..2 {
            for dx in 0..2 {
                sum += u32::from(buf[((by * 2 + dy) * width + bx * 2 + dx) * 4 + channel]);
            }
        }
        sum as f32 / 4.0
    };
    let mut sum = 0.0f64;
    let mut max = 0.0f32;
    let mut over = 0usize;
    for by in 0..blocks_high {
        for bx in 0..blocks_wide {
            let mut block_over = false;
            for channel in 0..4 {
                let delta = (block_avg(a, bx, by, channel) - block_avg(b, bx, by, channel)).abs();
                sum += f64::from(delta);
                max = max.max(delta);
                block_over |= delta > tolerance;
            }
            over += usize::from(block_over);
        }
    }
    Some(PixelDiff {
        pixels,
        mean_abs: sum / a.len() as f64,
        max_abs: max.round().clamp(0.0, 255.0) as u8,
        frac_over_tol: over as f64 / pixels as f64,
    })
}

/// Absolute-difference visualization: each channel is `|a-b| * amplify`
/// (clamped), alpha is opaque wherever any channel differs. Returns `None`
/// on the same shape errors as [`compare_rgba`].
pub fn diff_image_rgba(a: &[u8], b: &[u8], amplify: f32) -> Option<Vec<u8>> {
    if a.len() != b.len() || a.is_empty() || !a.len().is_multiple_of(4) {
        return None;
    }
    let mut out = Vec::with_capacity(a.len());
    for pixel in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0.iter()) {
        let (pa, pb) = pixel;
        let mut different = false;
        for channel in 0..3 {
            let delta = pa[channel].abs_diff(pb[channel]);
            different |= delta > 0;
            out.push((f32::from(delta) * amplify).clamp(0.0, 255.0) as u8);
        }
        out.push(u8::from(different) * 255);
    }
    Some(out)
}

#[cfg(test)]
mod compare_tests {
    use super::{compare_rgba, compare_rgba_downsampled2, diff_image_rgba};

    #[test]
    fn identical_buffers_compare_clean() {
        let buf = vec![10u8, 200, 30, 255, 0, 0, 0, 0];
        let diff = compare_rgba(&buf, &buf, 0).expect("same shape compares");
        assert_eq!(diff.pixels, 2);
        assert_eq!(diff.mean_abs, 0.0);
        assert_eq!(diff.max_abs, 0);
        assert_eq!(diff.frac_over_tol, 0.0);
    }

    #[test]
    fn single_channel_delta_counts_once_per_pixel() {
        let a = vec![100u8, 100, 100, 255];
        let b = vec![110u8, 100, 100, 255];
        let diff = compare_rgba(&a, &b, 4).expect("same shape compares");
        assert_eq!(diff.pixels, 1);
        assert!((diff.mean_abs - 2.5).abs() < 1e-9, "mean {}", diff.mean_abs);
        assert_eq!(diff.max_abs, 10);
        assert_eq!(diff.frac_over_tol, 1.0);
        // Within tolerance: still reported in mean/max, not in the fraction.
        let loose = compare_rgba(&a, &b, 10).expect("same shape compares");
        assert_eq!(loose.frac_over_tol, 0.0);
        assert_eq!(loose.max_abs, 10);
    }

    #[test]
    fn shape_errors_return_none() {
        assert!(compare_rgba(&[], &[], 0).is_none());
        assert!(compare_rgba(&[1, 2, 3], &[1, 2, 3], 0).is_none());
        assert!(compare_rgba(&[0u8; 4], &[0u8; 8], 0).is_none());
        assert!(diff_image_rgba(&[0u8; 4], &[0u8; 8], 4.0).is_none());
    }

    #[test]
    fn downsampled_compare_quiet_on_fringe_hot_on_shift() {
        // Opaque 4x4, one bright pixel at (0,0). Nudging it moves one block
        // average a little; relocating it to another block moves two a lot.
        let mut a = vec![0u8; 4 * 4 * 4];
        for pixel in a.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        a[0] = 255;
        a[1] = 255;
        a[2] = 255;
        let mut fringe = a.clone();
        fringe[0] = 200;
        let fringe = compare_rgba_downsampled2(&a, &fringe, 4, 4, 8.0).expect("even dims compare");
        assert!(fringe.mean_abs < 1.0, "fringe {}", fringe.mean_abs);
        assert_eq!(fringe.frac_over_tol, 0.25);
        let mut shifted = a.clone();
        shifted[0] = 0;
        shifted[1] = 0;
        shifted[2] = 0;
        shifted[(2 * 4) * 4] = 255;
        shifted[(2 * 4) * 4 + 1] = 255;
        shifted[(2 * 4) * 4 + 2] = 255;
        let moved = compare_rgba_downsampled2(&a, &shifted, 4, 4, 8.0).expect("even dims compare");
        assert!(moved.mean_abs > 3.0, "shift {}", moved.mean_abs);
        assert_eq!(moved.frac_over_tol, 0.5);
    }

    #[test]
    fn downsampled_compare_rejects_bad_shapes() {
        let buf = vec![0u8; 4 * 4 * 4];
        assert!(compare_rgba_downsampled2(&buf, &buf, 4, 3, 8.0).is_none());
        assert!(compare_rgba_downsampled2(&buf, &buf, 8, 8, 8.0).is_none());
        assert!(compare_rgba_downsampled2(&buf, &[0u8; 8], 4, 4, 8.0).is_none());
    }

    #[test]
    fn premultiply_round_trips_straight_alpha() {
        use super::{
            premultiply_and_swizzle_rgba_to_bgra_in_place, premultiply_rgba_in_place,
        };
        // Straight (240,180,40,150) premultiplies to the CPU oracle values.
        let mut band = vec![240u8, 180, 40, 150];
        premultiply_rgba_in_place(&mut band);
        assert_eq!(band, vec![141u8, 106, 24, 150]);
        // Fused premultiply + BGRA swizzle matches two-pass output in one pass.
        let mut fused = vec![240u8, 180, 40, 150, 10, 20, 30, 255, 99, 99, 99, 0];
        assert!(premultiply_and_swizzle_rgba_to_bgra_in_place(&mut fused));
        assert_eq!(fused, vec![24, 106, 141, 150, 30, 20, 10, 255, 0, 0, 0, 0]);
        let mut empty = vec![255u8, 128, 64, 0];
        assert!(!premultiply_and_swizzle_rgba_to_bgra_in_place(&mut empty));
        assert_eq!(empty, vec![0, 0, 0, 0]);
        // Opaque is identity; transparent zeroes rgb.
        let mut opaque = vec![10u8, 20, 30, 255];
        premultiply_rgba_in_place(&mut opaque);
        assert_eq!(opaque, vec![10u8, 20, 30, 255]);
        let mut clear = vec![255u8, 255, 255, 0];
        premultiply_rgba_in_place(&mut clear);
        assert_eq!(clear, vec![0u8, 0, 0, 0]);
    }

    #[test]
    fn diff_image_amplifies_and_clamps() {
        let a = vec![100u8, 100, 100, 255, 50, 50, 50, 255];
        let b = vec![110u8, 100, 100, 255, 50, 50, 50, 255];
        let out = diff_image_rgba(&a, &b, 4.0).expect("same shape diffs");
        assert_eq!(out, vec![40u8, 0, 0, 255, 0, 0, 0, 0]);
        // Clamp: 200 * 4 saturates instead of wrapping.
        let hot =
            diff_image_rgba(&[0u8, 0, 0, 255], &[200u8, 0, 0, 255], 4.0).expect("same shape diffs");
        assert_eq!(hot[0], 255);
    }
}
