//! vello-backed 2D chart rendering.
//!
//! Charts emit draw commands into the backend-neutral [`ChartScene`] IR.
//! `gpu_scene` replays it into a `vello::Scene`; `cpu` replays it through
//! `vello_cpu`. The GPUI element and wgpu custom draw live behind the
//! `vello-gpui` feature.

mod cpu;
mod gpu_scene;
mod scene;

#[cfg(all(feature = "vello", feature = "gpu-2d", not(target_family = "wasm")))]
mod gpu_snapshot;

#[cfg(feature = "vello-gpui")]
mod element;
#[cfg(all(target_os = "macos", feature = "vello-metal"))]
pub(crate) mod metal_draw;
#[cfg(feature = "vello-gpui")]
pub(crate) mod wgpu_draw;

// Re-exported so integration tests and downstream crates (gpui-px) use the
// exact kurbo/peniko versions vello is compiled against.
pub use crate::render2d::VelloBackend;
pub use kurbo;
pub use peniko;

pub use cpu::CpuRasterizer;
pub use gpu_scene::{encode_into_vello_scene, to_vello_scene};
#[cfg(all(feature = "vello", feature = "gpu-2d", not(target_family = "wasm")))]
pub use gpu_snapshot::{
    GpuSceneSnapshotter, PixelDiff, SnapshotError, compare_rgba, compare_rgba_downsampled2,
    diff_image_rgba, premultiply_and_swizzle_rgba_to_bgra_in_place, snapshot_scene_gpu,
    snapshot_scene_gpu_bgra,
};
pub use scene::{ChartCmd, ChartScene, TextRun};

#[cfg(feature = "vello-gpui")]
pub use element::{
    RasterBackend, RetainedVelloChart, RetainedVelloChartElement, SceneCacheKey, VelloChartElement,
    VelloScenePainter,
};
#[cfg(feature = "vello-gpui")]
pub use wgpu_draw::{
    clip_src_rect as wgpu_draw_clip_src_rect, physical_size as wgpu_draw_physical_size,
    scene_scale as wgpu_draw_scene_scale,
};
