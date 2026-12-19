//! GPU-accelerated 3D surface rendering module
//!
//! This module provides real-time 3D surface visualization using wgpu,
//! designed for scientific data like spinorama dispersion plots and
//! general z=f(x,y) surface rendering.
//!
//! # Features
//!
//! - **GPU Rendering**: Hardware-accelerated rendering via wgpu
//! - **Interactive Controls**: Orbit, zoom, and pan camera controls
//! - **Colormap Support**: Multiple scientific colormaps for data visualization
//! - **GPUI Integration**: Seamless integration with GPUI elements
//!
//! # Example
//!
//! ```rust,ignore
//! use d3rs::surface3d::{Surface3DElement, Surface3DConfig, SurfaceData};
//!
//! // Create surface data
//! let data = SurfaceData::from_grid(x_values, y_values, z_values);
//!
//! // Configure and create element
//! let config = Surface3DConfig::new()
//!     .colormap(Colormap::Viridis)
//!     .wireframe(false);
//!
//! // Use in GPUI view
//! Surface3DElement::new(data, config)
//! ```

mod camera;
mod config;
mod data;
mod element;
mod lines;
mod mesh;
mod renderer;
mod shaders;
mod surface_wgpu_draw;

pub use camera::{Camera3D, OrbitControls, Projection, StandardView};
pub use config::{Colormap, Surface3DConfig, SurfacePlotType};
pub use data::{SurfaceData, SurfaceVertex};
pub use element::{
    CartesianGridLineDebug, CartesianGridLineDebugKind, CartesianTickPlan, Surface3DElement,
    Surface3DState, cartesian_grid_lines_for_testing, cartesian_tick_plan_for_testing,
    clamp_render_dimensions, overlay_color_for_background,
    projected_surface_depth_visibility_for_testing, upright_rotation_angle,
};
pub use lines::{Line3D, Lines3DElement, Lines3DScene, Lines3DState, Polygon3D};
pub use mesh::SurfaceMesh;
pub use renderer::{
    Surface3DRenderer, readback_unpadded_pixels_for_testing,
    transparent_surface_clear_color_for_testing, unpremultiply_rgba_for_testing,
};
pub mod projection_tests;

/// Whether a wgpu custom draw submitted this frame can reach the screen.
///
/// False on renderers that drop `WgpuCustomDraw` (notably macOS Metal).
/// The browser wgpu backend sets this probe once its shared GPU context is ready.
/// Callers use a blocking readback fallback only on native targets.
pub(crate) fn gpu_custom_draw_available() -> bool {
    gpui::wgpu_custom_draw_available()
}
