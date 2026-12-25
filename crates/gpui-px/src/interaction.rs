//! Interactive chart support with brush, zoom, and mouse event handling.
//!
//! This module provides interactive capabilities for gpui-px charts,
//! integrating d3rs brush and zoom functionality with GPUI mouse events.
//!
//! # Features
//!
//! - **Brush Selection**: Click and drag to select rectangular regions
//! - **Zoom to Selection**: Zoom into brushed regions
//! - **Zoom History**: Navigate back through zoom levels
//! - **Double-click Reset**: Reset to original view
//! - **Hover Events**: Track mouse position for tooltips
//!
//! # Example
//!
//! ```rust,no_run
//! use gpui_px::interaction::{ChartInteraction, InteractionMode};
//!
//! // Create interaction state for a chart
//! let mut interaction = ChartInteraction::new(20.0, 20000.0, -40.0, 10.0)
//!     .with_log_x(true)
//!     .with_size(500.0, 300.0)
//!     .with_mode(InteractionMode::Brush);
//!
//! // Handle mouse events
//! interaction.start_brush(100.0, 50.0);
//! interaction.update_brush(400.0, 200.0);
//!
//! // End brush and apply zoom
//! if let Some(selection) = interaction.end_brush(true) {
//!     println!("Zoomed to: {:?}", selection);
//! }
//!
//! // Double-click to reset
//! interaction.reset_zoom();
//! ```

pub use d3rs::brush::{
    BrushConfig as BrushConfigD3, BrushSelection as BrushSelectionD3,
    DomainSelection as DomainSelectionD3,
};
pub use d3rs::interpolate::zoom::{ZoomParams, ZoomView, interpolate_zoom, zoom_duration};
pub use d3rs::zoom::{ZoomConfig as ZoomConfigD3, ZoomState as ZoomStateD3};
#[cfg(feature = "gpui")]
pub use gpui_render::{
    render_brush_overlay, render_crosshairs, render_hover_tooltip, render_reset_button,
    render_zoom_indicator,
};
#[cfg(feature = "gpui")]
pub use interactive_chart::{
    InteractiveChart, InteractiveChartConfig, InteractiveChartState, OnZoomChange, interactive,
};

mod chart_interaction;
mod misc;
mod mouse_state;
mod qa_report;
pub mod simulation_cursor;
#[cfg(test)]
mod tests;
mod types;
mod wheel_config;

pub use chart_interaction::*;
pub use mouse_state::*;
pub use qa_report::*;
pub use simulation_cursor::*;
pub use types::*;
pub use wheel_config::*;

#[cfg(feature = "gpui")]
use chart_interaction::interactive_chart;
#[cfg(feature = "gpui")]
use misc::gpui_render;
