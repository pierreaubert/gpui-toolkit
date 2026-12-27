#![forbid(unsafe_code)]

//! 3D scene rendering for datasets.
//!
//! This crate owns exactly one job: turning datasets into pictures. It
//! holds scenes, cameras, transfer functions, chunked GPU-ready buffers,
//! a software rasterizer, and time animation. It has no GPUI, wgpu,
//! file-I/O, threading, or wall-clock dependency by default, so the full
//! pipeline runs identically on native targets and
//! `wasm32-unknown-unknown`; hosts drive playback by supplying times.
//! GPU hosts consume [`prepare::GpuChunk`] buffers directly; the software
//! rasterizer covers headless QA, movie frames, and wasm fallback.

// Rust guideline compliant 2026-02-21

pub mod acoustic_visuals;
pub mod animate;
pub mod camera;
mod clipping;
#[cfg(feature = "gpui")]
pub mod element;
#[cfg(feature = "gpui")]
pub use element::{SceneCamera, SceneElement, ScenePick, fitted_camera};
#[cfg(feature = "gpui-gpu")]
mod gpu_element;
#[cfg(feature = "gpu")]
pub mod gpu_render;
pub mod legend;
pub mod limits;
pub mod marching_tets;
pub mod movie;
pub mod picking;
pub mod prepare;
#[cfg(any(feature = "gpui", test))]
mod presentation;
mod primitives;
pub mod raster;
pub mod retained;
mod scalar;
pub mod scene;
pub mod shaders;
pub mod transfer;
pub mod volume;

#[doc(inline)]
pub use acoustic_visuals::{
    BALLOON_WGSL, GLYPH_WGSL, LIC_WGSL, RadiationBalloon3D, compute_lic_2d,
};
pub use animate::Player;
pub use camera::{Camera, Projection};
#[cfg(feature = "gpu")]
pub use gpu_render::{
    GlyphInstanceData, GpuAttachments, GpuGlyphSet, GpuRadiationBalloon, GpuRenderError,
    GpuRenderer, GpuScene, GpuTarget, GpuVolumeSlice,
};
pub use legend::{
    Annotation, ColorBar, ColorBarHandle, ColorBarHandles, ColorBarLayout, Rect, draw_axis_triad,
    draw_colorbar, draw_colorbar_with_handles, layout_colorbar, nice_ticks,
};
#[doc(inline)]
pub use limits::{GpuUploadLimits, RenderLimits};
#[doc(inline)]
pub use marching_tets::{
    ExtractedSurface, MARCHING_TETS_WGSL, extract_capped_box_cutaway, extract_marching_tets_surface,
};
pub use movie::{MovieError, TimedFrame, frame_rate, validate_frames};
#[doc(inline)]
pub use picking::{MeshBvh, PICKING_ID_WGSL, RayHit, VirtualMicProbe};
pub use prepare::{GpuChunk, prepare_chunks, prepare_chunks_with_limits};
pub use raster::{Frame, render, render_into, render_into_with_limits, render_with_limits};
#[doc(inline)]
pub use retained::{PreparationStats, PreparedScene};
pub use scene::{Actor, ClipBox, ClipPlane, Scene};
pub use transfer::{PreparedTransfer, TransferFunction};
pub use volume::{VolumeOptions, VolumeRenderer, raycast_volume};

/// Failures reported by scene preparation and rendering.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SceneError {
    /// The actor references a field that does not exist.
    #[error("field '{0}' not found")]
    FieldNotFound(String),
    /// The dataset failed validation.
    #[error(transparent)]
    Mesh(#[from] gpui_mesh::MeshError),
    /// A render target dimension is zero.
    #[error("render size must be non-zero, got {0}x{1}")]
    InvalidSize(u32, u32),
    /// Camera parameters cannot define a finite visible frustum.
    #[error("invalid scene camera: {0}")]
    InvalidCamera(&'static str),
    /// A plane contains nonfinite or unrepresentable coefficients.
    #[error("invalid clipping plane: {0}")]
    InvalidClipPlane(&'static str),
    /// A backend cannot retain a required nonzero coefficient.
    #[error("unsupported rendering precision: {0}")]
    UnsupportedPrecision(&'static str),
    /// Material settings cannot define finite normalized colors or opacity.
    #[error("invalid scene material: {0}")]
    InvalidMaterial(&'static str),
    /// Playback controls cannot define a supported finite time update.
    #[error("invalid playback: {0}")]
    InvalidPlayback(&'static str),
    /// A requested resource exceeds the host's working-set allowance.
    #[error("{resource} requires {requested}, limit is {limit}")]
    ResourceLimit {
        /// Resource being checked.
        resource: &'static str,
        /// Requested dimension or byte count.
        requested: u64,
        /// Maximum permitted count.
        limit: u64,
    },
    /// The allocator could not reserve a checked buffer.
    #[error("could not allocate {bytes} bytes")]
    Allocation {
        /// Requested backing storage bytes.
        bytes: u64,
    },
}
