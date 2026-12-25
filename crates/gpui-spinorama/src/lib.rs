//! Reusable Spinorama, CEA-2034, directivity contour, polar, and 3D SPL globe library.
//!
//! Exposes the chart types, measurement API adapters, rendering helpers, and
//! reusable visualization widgets extracted from the Spinorama showcase app.

// Rust guideline compliant 2026-10-09

pub mod api;
pub mod app;
pub mod auth;
#[cfg(all(target_os = "macos", feature = "capture-bench"))]
pub mod capture_bench;
#[cfg(all(target_os = "macos", feature = "capture-bench"))]
pub mod headless;
pub mod render;
#[cfg(all(target_os = "macos", feature = "capture-bench"))]
pub mod render_images;
pub mod spinorama_section;
pub mod types;
pub mod utils;
pub mod views;

#[doc(inline)]
pub use app::SpinoramaApp;
#[doc(inline)]
pub use types::{
    ChartId, Colormap, ContourRenderMode, DirectivityPlane, LoadState, PlotCurve, PlotSection,
};
#[doc(inline)]
pub use views::{
    BeamwidthContour, Cea2034View, DirectivitySonogram, PolarDirectivityView, RadarSeries,
    RadarView, SplGlobeSpec, build_spl_globe_dataset, extract_beamwidth_contours,
};
