use super::misc::clamp_log_domain;
use super::types::InteractionMode;
use super::wheel_config::WheelConfig;
use crate::{PxScale, ScaleType};
use d3rs::brush::{BrushConfig, BrushSelection, BrushState, DomainSelection};
use d3rs::scale::Scale;
use d3rs::zoom::{ZoomConfig, ZoomState};

/// Keyboard action that can be applied to chart interaction state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKeyboardAction {
    /// Zoom in around the plot center.
    ZoomIn,
    /// Zoom out around the plot center.
    ZoomOut,
    /// Pan the visible domain left.
    PanLeft,
    /// Pan the visible domain right.
    PanRight,
    /// Pan the visible domain up.
    PanUp,
    /// Pan the visible domain down.
    PanDown,
    /// Reset zoom to the original domain.
    ResetZoom,
}

/// Map GPUI/platform key names to chart navigation actions.
pub fn keyboard_action_for_key(key: &str) -> Option<ChartKeyboardAction> {
    match key.to_ascii_lowercase().as_str() {
        "+" | "=" | "add" => Some(ChartKeyboardAction::ZoomIn),
        "-" | "_" | "subtract" => Some(ChartKeyboardAction::ZoomOut),
        "left" | "arrowleft" => Some(ChartKeyboardAction::PanLeft),
        "right" | "arrowright" => Some(ChartKeyboardAction::PanRight),
        "up" | "arrowup" => Some(ChartKeyboardAction::PanUp),
        "down" | "arrowdown" => Some(ChartKeyboardAction::PanDown),
        "0" | "r" | "home" => Some(ChartKeyboardAction::ResetZoom),
        _ => None,
    }
}

/// Chart interaction state that can be shared between components.
///
/// This struct maintains the state of brush selection and zoom levels,
/// allowing multiple components to react to chart interactions.
#[derive(Clone)]
pub struct ChartInteraction {
    /// Current brush state
    pub brush: BrushState,
    /// Current zoom state
    pub zoom: ZoomState,
    /// Brush configuration
    pub brush_config: BrushConfig,
    /// Zoom configuration
    pub zoom_config: ZoomConfig,
    /// Current interaction mode
    pub mode: InteractionMode,
    /// Whether X-axis uses log scale
    pub x_is_log: bool,
    /// Whether Y-axis uses log scale
    pub y_is_log: bool,
    /// Scale type for X-axis (kept in sync with `x_is_log` for nonlinear scales)
    pub x_scale_type: ScaleType,
    /// Scale type for Y-axis (kept in sync with `y_is_log` for nonlinear scales)
    pub y_scale_type: ScaleType,
    /// Plot dimensions (width, height)
    pub plot_size: (f32, f32),
    /// Last hovered domain coordinate, if the pointer is over the plot.
    pub hover_domain: Option<(f64, f64)>,
}

impl Default for ChartInteraction {
    fn default() -> Self {
        Self {
            brush: BrushState::new(),
            zoom: ZoomState::default(),
            brush_config: BrushConfig::default(),
            zoom_config: ZoomConfig::default(),
            mode: InteractionMode::None,
            x_is_log: false,
            y_is_log: false,
            x_scale_type: ScaleType::Linear,
            y_scale_type: ScaleType::Linear,
            plot_size: (600.0, 400.0),
            hover_domain: None,
        }
    }
}

impl ChartInteraction {
    /// Create a new chart interaction state with specified domain bounds.
    pub fn new(x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> Self {
        Self {
            brush: BrushState::new(),
            zoom: ZoomState::new(x_min, x_max, y_min, y_max),
            brush_config: BrushConfig::default(),
            zoom_config: ZoomConfig::default(),
            mode: InteractionMode::Brush,
            x_is_log: false,
            y_is_log: false,
            x_scale_type: ScaleType::Linear,
            y_scale_type: ScaleType::Linear,
            plot_size: (600.0, 400.0),
            hover_domain: None,
        }
    }

    /// Effective X `ScaleType` (respecting direct `x_is_log = true` mutations).
    #[inline]
    pub fn effective_x_scale(&self) -> ScaleType {
        if self.x_is_log && !self.x_scale_type.requires_positive() {
            ScaleType::Log
        } else if !self.x_is_log && self.x_scale_type == ScaleType::Log {
            ScaleType::Linear
        } else {
            self.x_scale_type
        }
    }

    /// Effective Y `ScaleType` (respecting direct `y_is_log = true` mutations).
    #[inline]
    pub fn effective_y_scale(&self) -> ScaleType {
        if self.y_is_log && !self.y_scale_type.requires_positive() {
            ScaleType::Log
        } else if !self.y_is_log && self.y_scale_type == ScaleType::Log {
            ScaleType::Linear
        } else {
            self.y_scale_type
        }
    }

    /// Set X-axis scale type.
    pub fn with_x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale_type = scale;
        self.x_is_log = scale.requires_positive();
        self.zoom = self.zoom.with_log_x(self.x_is_log);
        self
    }

    /// Set Y-axis scale type.
    pub fn with_y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale_type = scale;
        self.y_is_log = scale.requires_positive();
        self.zoom = self.zoom.with_log_y(self.y_is_log);
        self
    }

    /// Set X-axis to logarithmic scale.
    pub fn with_log_x(mut self, is_log: bool) -> Self {
        self.x_is_log = is_log;
        self.x_scale_type = if is_log {
            ScaleType::Log
        } else {
            ScaleType::Linear
        };
        self.zoom = self.zoom.with_log_x(is_log);
        self
    }

    /// Set Y-axis to logarithmic scale.
    pub fn with_log_y(mut self, is_log: bool) -> Self {
        self.y_is_log = is_log;
        self.y_scale_type = if is_log {
            ScaleType::Log
        } else {
            ScaleType::Linear
        };
        self.zoom = self.zoom.with_log_y(is_log);
        self
    }

    /// Set the plot dimensions.
    pub fn with_size(mut self, width: f32, height: f32) -> Self {
        self.plot_size = (width, height);
        self
    }

    /// Set the interaction mode.
    pub fn with_mode(mut self, mode: InteractionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Set brush configuration.
    pub fn with_brush_config(mut self, config: BrushConfig) -> Self {
        self.brush_config = config;
        self
    }

    /// Set zoom configuration.
    pub fn with_zoom_config(mut self, config: ZoomConfig) -> Self {
        self.zoom_config = config;
        self
    }

    /// Start a brush selection at the given pixel coordinates.
    pub fn start_brush(&mut self, x: f32, y: f32) {
        self.brush.start(f64::from(x), f64::from(y));
    }

    /// Update the brush selection while dragging.
    pub fn update_brush(&mut self, x: f32, y: f32) {
        self.brush.update(f64::from(x), f64::from(y));
    }

    /// End the brush selection and optionally apply zoom.
    ///
    /// Returns the domain selection if the brush was valid.
    pub fn end_brush(&mut self, apply_zoom: bool) -> Option<DomainSelection> {
        let pixel_selection = self.brush.end()?;

        // Check if selection is too small
        if pixel_selection.is_trivial(self.brush_config.min_size) {
            return None;
        }

        // Convert to domain coordinates
        let domain = self.pixel_to_domain(&pixel_selection);

        // Apply zoom if requested
        if apply_zoom {
            self.zoom
                .zoom_to(domain.x0, domain.x1, domain.y0, domain.y1);
        }

        Some(domain)
    }

    /// Cancel the current brush selection.
    pub fn cancel_brush(&mut self) {
        self.brush.reset();
    }

    /// Get the current brush selection rectangle (if active).
    pub fn current_brush_selection(&self) -> Option<BrushSelection> {
        self.brush.current_selection()
    }

    /// Check if a brush selection is currently active.
    pub fn is_brushing(&self) -> bool {
        self.brush.is_active()
    }

    /// Zoom to a specific domain region.
    pub fn zoom_to(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        self.zoom.zoom_to(x_min, x_max, y_min, y_max);
    }

    /// Update the visible domain without recording a zoom-history entry.
    ///
    /// Retained plots use this for pointer-driven navigation so camera frames
    /// remain allocation-free after warm-up.
    pub fn set_viewport_without_history(&mut self, x_min: f64, x_max: f64, y_min: f64, y_max: f64) {
        self.zoom.set_viewport(x_min, x_max, y_min, y_max);
    }

    /// Reset zoom to original view.
    pub fn reset_zoom(&mut self) {
        self.zoom.reset();
    }

    /// Go back one zoom level.
    pub fn zoom_back(&mut self) -> bool {
        self.zoom.zoom_back()
    }

    /// Check if currently zoomed.
    pub fn is_zoomed(&self) -> bool {
        self.zoom.is_zoomed()
    }

    /// Get current X domain.
    pub fn x_domain(&self) -> (f64, f64) {
        self.zoom.x_domain()
    }

    /// Get current Y domain.
    pub fn y_domain(&self) -> (f64, f64) {
        self.zoom.y_domain()
    }

    /// Get the current zoom level (number of zoom operations).
    pub fn zoom_level(&self) -> usize {
        self.zoom.zoom_level()
    }

    /// Convert pixel coordinates to domain coordinates.
    pub fn pixel_to_domain(&self, selection: &BrushSelection) -> DomainSelection {
        let (width, height) = self.plot_size;
        let (x_min, x_max) = self.zoom.x_domain();
        let (y_min, y_max) = self.zoom.y_domain();
        let x_st = self.effective_x_scale();
        let y_st = self.effective_y_scale();
        let x_dom_min = if x_st.requires_positive() {
            x_min.max(1e-10)
        } else {
            x_min
        };
        let y_dom_min = if y_st.requires_positive() {
            y_min.max(1e-10)
        } else {
            y_min
        };
        let x_scale = PxScale::new(x_st, x_dom_min, x_max, 0.0, f64::from(width));
        let y_scale = PxScale::new(y_st, y_dom_min, y_max, f64::from(height), 0.0);
        selection.to_domain(&x_scale, &y_scale)
    }

    /// Convert a single pixel point to domain coordinates.
    pub fn point_to_domain(&self, x: f32, y: f32) -> (f64, f64) {
        let (width, height) = self.plot_size;
        let (x_min, x_max) = self.zoom.x_domain();
        let (y_min, y_max) = self.zoom.y_domain();
        let x_st = self.effective_x_scale();
        let y_st = self.effective_y_scale();
        let x_dom_min = if x_st.requires_positive() {
            x_min.max(1e-10)
        } else {
            x_min
        };
        let y_dom_min = if y_st.requires_positive() {
            y_min.max(1e-10)
        } else {
            y_min
        };
        let x_scale = PxScale::new(x_st, x_dom_min, x_max, 0.0, f64::from(width));
        let y_scale = PxScale::new(y_st, y_dom_min, y_max, f64::from(height), 0.0);
        let domain_x = x_scale.invert(f64::from(x)).unwrap_or(x_dom_min);
        let domain_y = y_scale.invert(f64::from(y)).unwrap_or(y_dom_min);
        (domain_x, domain_y)
    }

    /// Convert domain coordinates to plot-local pixel coordinates.
    pub fn domain_to_pixel(&self, domain_x: f64, domain_y: f64) -> (f32, f32) {
        let (width, height) = self.plot_size;
        let (x_min, x_max) = self.zoom.x_domain();
        let (y_min, y_max) = self.zoom.y_domain();
        let x_st = self.effective_x_scale();
        let y_st = self.effective_y_scale();
        let x_dom_min = if x_st.requires_positive() {
            x_min.max(1e-10)
        } else {
            x_min
        };
        let y_dom_min = if y_st.requires_positive() {
            y_min.max(1e-10)
        } else {
            y_min
        };
        let x_scale = PxScale::new(x_st, x_dom_min, x_max, 0.0, f64::from(width));
        let y_scale = PxScale::new(y_st, y_dom_min, y_max, f64::from(height), 0.0);
        (x_scale.scale(domain_x) as f32, y_scale.scale(domain_y) as f32)
    }

    /// Return the closest point within `max_distance` pixels using this chart's
    /// active X/Y scales (including `ScaleType::Log`) and current zoomed viewport.
    pub fn nearest_point_index(
        &self,
        points: &[(f64, f64)],
        click: (f64, f64),
        max_distance: f64,
    ) -> Option<usize> {
        nearest_point_index_scaled(
            points,
            click,
            self.x_domain(),
            self.y_domain(),
            self.effective_x_scale(),
            self.effective_y_scale(),
            (f64::from(self.plot_size.0), f64::from(self.plot_size.1)),
            max_distance,
        )
    }

    /// Update the retained hover coordinate from plot-relative pixel coordinates.
    pub fn update_hover_pixel(&mut self, x: f32, y: f32) -> Option<(f64, f64)> {
        let (width, height) = self.plot_size;
        if !x.is_finite()
            || !y.is_finite()
            || width <= 0.0
            || height <= 0.0
            || x < 0.0
            || y < 0.0
            || x > width
            || y > height
        {
            self.hover_domain = None;
            return None;
        }

        let domain = self.point_to_domain(x, y);
        self.hover_domain = Some(domain);
        self.hover_domain
    }

    /// Clear retained hover state.
    pub fn clear_hover(&mut self) {
        self.hover_domain = None;
    }

    /// Return the retained hover domain coordinate.
    pub fn hover_domain(&self) -> Option<(f64, f64)> {
        self.hover_domain
    }

    /// Apply a pan delta in plot-relative pixels.
    pub fn pan_by_pixels(&mut self, dx: f32, dy: f32) {
        let (plot_width, plot_height) = self.plot_size;
        if plot_width <= 0.0 || plot_height <= 0.0 || !dx.is_finite() || !dy.is_finite() {
            return;
        }

        let (x_min, x_max) = self.x_domain();
        let (y_min, y_max) = self.y_domain();
        let x_range = x_max - x_min;
        let y_range = y_max - y_min;

        let (mut new_x_min, mut new_x_max) = if self.x_is_log {
            let log_min = x_min.max(1e-10).log10();
            let log_max = x_max.max(1e-10).log10();
            let log_range = log_max - log_min;
            let log_delta = -(f64::from(dx) / f64::from(plot_width)) * log_range;
            (
                10_f64.powf(log_min + log_delta),
                10_f64.powf(log_max + log_delta),
            )
        } else {
            let delta = -(f64::from(dx) / f64::from(plot_width)) * x_range;
            (x_min + delta, x_max + delta)
        };

        let (mut new_y_min, mut new_y_max) = if self.y_is_log {
            let log_min = y_min.max(1e-10).log10();
            let log_max = y_max.max(1e-10).log10();
            let log_range = log_max - log_min;
            let log_delta = (f64::from(dy) / f64::from(plot_height)) * log_range;
            (
                10_f64.powf(log_min + log_delta),
                10_f64.powf(log_max + log_delta),
            )
        } else {
            let delta = (f64::from(dy) / f64::from(plot_height)) * y_range;
            (y_min + delta, y_max + delta)
        };

        if self.x_is_log {
            (new_x_min, new_x_max) = clamp_log_domain(new_x_min, new_x_max);
        }
        if self.y_is_log {
            (new_y_min, new_y_max) = clamp_log_domain(new_y_min, new_y_max);
        }

        self.zoom_to(new_x_min, new_x_max, new_y_min, new_y_max);
    }

    /// Apply a keyboard interaction using renderer-free state transitions.
    pub fn apply_keyboard_action(
        &mut self,
        action: ChartKeyboardAction,
        pan_step_px: f32,
        zoom_factor: f64,
    ) {
        let pan_step = if pan_step_px.is_finite() && pan_step_px > 0.0 {
            pan_step_px
        } else {
            40.0
        };
        let zoom_factor = if zoom_factor.is_finite() && zoom_factor > 1.0 {
            zoom_factor
        } else {
            1.1
        };

        match action {
            ChartKeyboardAction::ZoomIn => {
                let (width, height) = self.plot_size;
                self.zoom_around_pixel(width * 0.5, height * 0.5, 1.0 / zoom_factor);
            }
            ChartKeyboardAction::ZoomOut => {
                let (width, height) = self.plot_size;
                self.zoom_around_pixel(width * 0.5, height * 0.5, zoom_factor);
            }
            ChartKeyboardAction::PanLeft => self.pan_by_pixels(pan_step, 0.0),
            ChartKeyboardAction::PanRight => self.pan_by_pixels(-pan_step, 0.0),
            ChartKeyboardAction::PanUp => self.pan_by_pixels(0.0, pan_step),
            ChartKeyboardAction::PanDown => self.pan_by_pixels(0.0, -pan_step),
            ChartKeyboardAction::ResetZoom => self.reset_zoom(),
        }
    }

    /// Zoom around a plot-relative pixel coordinate by a scale factor.
    pub fn zoom_around_pixel(&mut self, mouse_x: f32, mouse_y: f32, factor: f64) {
        let (focus_x, focus_y) = self.point_to_domain(mouse_x, mouse_y);
        self.zoom_around_domain(focus_x, focus_y, factor);
    }

    /// Zoom around an explicit data-space focal point.
    ///
    /// Callers with a letterboxed or otherwise transformed viewport can use
    /// this instead of converting their coordinates through the full chart
    /// rectangle.
    pub fn zoom_around_domain(&mut self, focus_x: f64, focus_y: f64, factor: f64) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }

        let (x_min, x_max) = self.x_domain();
        let (y_min, y_max) = self.y_domain();

        let mut new_x_min = focus_x - (focus_x - x_min) * factor;
        let mut new_x_max = focus_x + (x_max - focus_x) * factor;
        let mut new_y_min = focus_y - (focus_y - y_min) * factor;
        let mut new_y_max = focus_y + (y_max - focus_y) * factor;

        if self.x_is_log {
            (new_x_min, new_x_max) = clamp_log_domain(new_x_min, new_x_max);
        }
        if self.y_is_log {
            (new_y_min, new_y_max) = clamp_log_domain(new_y_min, new_y_max);
        }

        self.zoom_to(new_x_min, new_x_max, new_y_min, new_y_max);
    }
}

/// Apply mouse wheel zoom to chart interaction state.
///
/// # Arguments
/// * `interaction` - The chart interaction state to modify
/// * `delta_y` - Vertical scroll delta (positive = zoom out, negative = zoom in)
/// * `mouse_x` - Mouse X position in pixels (for zoom center)
/// * `mouse_y` - Mouse Y position in pixels (for zoom center)
/// * `config` - Wheel configuration
pub fn apply_wheel_zoom(
    interaction: &mut ChartInteraction,
    delta_y: f32,
    mouse_x: f32,
    mouse_y: f32,
    config: &WheelConfig,
) {
    // Calculate zoom factor
    let delta = if config.invert { -delta_y } else { delta_y };
    let factor = if delta > 0.0 {
        config.zoom_factor
    } else {
        1.0 / config.zoom_factor
    };

    interaction.zoom_around_pixel(mouse_x, mouse_y, factor);
}

/// Return the closest point within a pixel-space hit radius (assuming linear X/Y scales).
///
/// Domain coordinates are normalized through the current viewport so the hit
/// radius remains stable under pan, zoom, and unequal axis ranges. When X is
/// monotonic non-decreasing, uses an $O(\log N)$ `partition_point` window search.
pub fn nearest_point_index(
    points: &[(f64, f64)],
    click: (f64, f64),
    x_domain: (f64, f64),
    y_domain: (f64, f64),
    plot_size: (f64, f64),
    max_distance: f64,
) -> Option<usize> {
    nearest_point_index_scaled(
        points,
        click,
        x_domain,
        y_domain,
        ScaleType::Linear,
        ScaleType::Linear,
        plot_size,
        max_distance,
    )
}

/// Return the closest point within `max_distance` pixels under arbitrary X/Y [`ScaleType`]s
/// (including [`ScaleType::Log`], [`ScaleType::Symlog`], [`ScaleType::Pow`], [`ScaleType::Sqrt`],
/// and [`ScaleType::Time`]).
///
/// When `points` has monotonic non-decreasing finite X values, uses an $O(\log N)$
/// `partition_point` window search to evaluate only points within `±max_distance` pixels in X.
pub fn nearest_point_index_scaled(
    points: &[(f64, f64)],
    click: (f64, f64),
    x_domain: (f64, f64),
    y_domain: (f64, f64),
    x_scale: ScaleType,
    y_scale: ScaleType,
    plot_size: (f64, f64),
    max_distance: f64,
) -> Option<usize> {
    let is_monotonic = points
        .windows(2)
        .all(|w| w[0].0.is_finite() && w[1].0.is_finite() && w[0].0 <= w[1].0);
    if is_monotonic {
        nearest_point_index_monotonic(
            points,
            click,
            x_domain,
            y_domain,
            x_scale,
            y_scale,
            plot_size,
            max_distance,
        )
    } else {
        nearest_point_index_scan(
            points,
            0,
            points.len(),
            click,
            x_domain,
            y_domain,
            x_scale,
            y_scale,
            plot_size,
            max_distance,
        )
    }
}

/// Pure $O(\log N + K)$ `partition_point` window search for monotonic-X series (`points[i].0 <= points[i+1].0`).
pub fn nearest_point_index_monotonic(
    points: &[(f64, f64)],
    click: (f64, f64),
    x_domain: (f64, f64),
    y_domain: (f64, f64),
    x_scale: ScaleType,
    y_scale: ScaleType,
    plot_size: (f64, f64),
    max_distance: f64,
) -> Option<usize> {
    if points.is_empty()
        || !click.0.is_finite()
        || !click.1.is_finite()
        || (x_scale.requires_positive() && (click.0 <= 0.0 || x_domain.0 <= 0.0 || x_domain.1 <= 0.0))
        || (y_scale.requires_positive() && (click.1 <= 0.0 || y_domain.0 <= 0.0 || y_domain.1 <= 0.0))
        || !plot_size.0.is_finite()
        || !plot_size.1.is_finite()
        || plot_size.0 <= 0.0
        || plot_size.1 <= 0.0
        || !max_distance.is_finite()
        || max_distance < 0.0
    {
        return None;
    }

    let tx0 = x_scale.transform(x_domain.0);
    let tx1 = x_scale.transform(x_domain.1);
    let tx_span = (tx1 - tx0).abs();
    if !tx_span.is_finite() || tx_span <= f64::EPSILON {
        return None;
    }

    let tx_click = x_scale.transform(click.0);
    let dt_x = max_distance * tx_span / plot_size.0;
    let x_a = x_scale.invert(tx_click - dt_x);
    let x_b = x_scale.invert(tx_click + dt_x);
    let (x_low, x_high) = (x_a.min(x_b), x_a.max(x_b));

    let lo = points.partition_point(|p| p.0 < x_low);
    let hi = points.partition_point(|p| p.0 <= x_high);
    if lo >= hi {
        return None;
    }

    nearest_point_index_scan(
        points,
        lo,
        hi,
        click,
        x_domain,
        y_domain,
        x_scale,
        y_scale,
        plot_size,
        max_distance,
    )
}

fn nearest_point_index_scan(
    points: &[(f64, f64)],
    start: usize,
    end: usize,
    click: (f64, f64),
    x_domain: (f64, f64),
    y_domain: (f64, f64),
    x_scale: ScaleType,
    y_scale: ScaleType,
    plot_size: (f64, f64),
    max_distance: f64,
) -> Option<usize> {
    if start >= end
        || !click.0.is_finite()
        || !click.1.is_finite()
        || (x_scale.requires_positive() && (click.0 <= 0.0 || x_domain.0 <= 0.0 || x_domain.1 <= 0.0))
        || (y_scale.requires_positive() && (click.1 <= 0.0 || y_domain.0 <= 0.0 || y_domain.1 <= 0.0))
        || !plot_size.0.is_finite()
        || !plot_size.1.is_finite()
        || plot_size.0 <= 0.0
        || plot_size.1 <= 0.0
        || !max_distance.is_finite()
        || max_distance < 0.0
    {
        return None;
    }

    let tx0 = x_scale.transform(x_domain.0);
    let tx1 = x_scale.transform(x_domain.1);
    let ty0 = y_scale.transform(y_domain.0);
    let ty1 = y_scale.transform(y_domain.1);
    let tx_span = (tx1 - tx0).abs();
    let ty_span = (ty1 - ty0).abs();
    if !tx_span.is_finite()
        || !ty_span.is_finite()
        || tx_span <= f64::EPSILON
        || ty_span <= f64::EPSILON
    {
        return None;
    }

    let tx_click = x_scale.transform(click.0);
    let ty_click = y_scale.transform(click.1);
    let px_per_tx = plot_size.0 / tx_span;
    let px_per_ty = plot_size.1 / ty_span;
    let max_distance_squared = max_distance * max_distance;

    points[start..end]
        .iter()
        .enumerate()
        .filter(|(_, point)| {
            point.0.is_finite()
                && point.1.is_finite()
                && (!x_scale.requires_positive() || point.0 > 0.0)
                && (!y_scale.requires_positive() || point.1 > 0.0)
        })
        .map(|(offset, point)| {
            let dx = (x_scale.transform(point.0) - tx_click) * px_per_tx;
            let dy = (y_scale.transform(point.1) - ty_click) * px_per_ty;
            (dx.mul_add(dx, dy * dy), start + offset)
        })
        .filter(|(distance_squared, _)| *distance_squared <= max_distance_squared)
        .min_by(|left, right| left.0.total_cmp(&right.0))
        .map(|(_, index)| index)
}

#[cfg(feature = "gpui")]
pub(super) mod interactive_chart {
    use super::super::*;
    use super::*;
    use gpui::prelude::*;
    use gpui::{
        AnyElement, ClickEvent, ElementId, IntoElement, KeyDownEvent, MouseButton, Pixels, Point,
        ScrollDelta, ScrollWheelEvent, div, hsla, px,
    };
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// Callback type for when zoom state changes
    pub type OnZoomChange = Rc<dyn Fn((f64, f64), (f64, f64))>;

    /// Callback emitted for a single click inside the plot area, expressed in
    /// current data-domain coordinates.
    pub type OnPlotClick = Rc<dyn Fn((f64, f64))>;
    /// Callback used by host views to request a rebuild after local interaction state changes.
    pub type OnInteractionChange = Rc<dyn Fn(&mut gpui::App)>;

    /// Configuration for interactive chart behavior
    #[derive(Clone)]
    pub struct InteractiveChartConfig {
        /// Enable pan/drag with left mouse button
        pub enable_pan: bool,
        /// Enable brush-to-zoom when a brush gesture completes
        pub enable_brush_zoom: bool,
        /// Enable scroll wheel zoom
        pub enable_wheel_zoom: bool,
        /// Enable double-click to reset zoom
        pub enable_double_click_reset: bool,
        /// Show zoom indicator when zoomed
        pub show_zoom_indicator: bool,
        /// Show hover crosshair lines inside the plot area
        pub show_crosshair: bool,
        /// Show hover coordinate / nearest-point tooltip inside the plot area
        pub show_tooltip: bool,
        /// Wheel zoom configuration
        pub wheel_config: WheelConfig,
        /// Left margin (for axis labels) - mouse coordinates are adjusted by this
        pub left_margin: f32,
        /// Top margin (for title) - mouse coordinates are adjusted by this
        pub top_margin: f32,
        /// Right margin (for secondary Y-axis / colorbar)
        pub right_margin: f32,
        /// Bottom margin (for X-axis ticks / labels)
        pub bottom_margin: f32,
        /// Dynamically compute plot size from container bounds minus margins
        pub auto_margins: bool,
    }

    impl Default for InteractiveChartConfig {
        fn default() -> Self {
            Self {
                enable_pan: true,
                enable_brush_zoom: true,
                enable_wheel_zoom: true,
                enable_double_click_reset: true,
                show_zoom_indicator: true,
                show_crosshair: true,
                show_tooltip: true,
                wheel_config: WheelConfig::default(),
                left_margin: 50.0,
                top_margin: 30.0,
                right_margin: 10.0,
                bottom_margin: 30.0,
                auto_margins: false,
            }
        }
    }

    impl InteractiveChartConfig {
        /// Create a new config with all interactions enabled
        pub fn new() -> Self {
            Self::default()
        }

        /// Compute accurate dynamic plot margins from chart layout flags instead of hardcoded offsets.
        #[allow(clippy::fn_params_excessive_bools)]
        pub fn for_chart(
            has_title: bool,
            has_x_label: bool,
            has_y_label: bool,
            has_secondary_y: bool,
        ) -> Self {
            Self {
                left_margin: if has_y_label { 66.0 } else { 50.0 },
                top_margin: if has_title {
                    crate::TITLE_AREA_HEIGHT
                } else {
                    0.0
                },
                right_margin: if has_secondary_y { 54.0 } else { 10.0 },
                bottom_margin: if has_x_label { 44.0 } else { 28.0 },
                auto_margins: true,
                ..Self::default()
            }
        }

        /// Set left margin for axis labels
        pub fn with_left_margin(mut self, margin: f32) -> Self {
            self.left_margin = margin;
            self
        }

        /// Set top margin for title
        pub fn with_top_margin(mut self, margin: f32) -> Self {
            self.top_margin = margin;
            self
        }

        /// Set right margin
        pub fn with_right_margin(mut self, margin: f32) -> Self {
            self.right_margin = margin;
            self
        }

        /// Set bottom margin
        pub fn with_bottom_margin(mut self, margin: f32) -> Self {
            self.bottom_margin = margin;
            self
        }

        /// Enable or disable dynamic plot-area sizing from container bounds and margins
        pub fn with_auto_margins(mut self, enable: bool) -> Self {
            self.auto_margins = enable;
            self
        }

        /// Enable or disable pan/drag
        pub fn with_pan(mut self, enable: bool) -> Self {
            self.enable_pan = enable;
            self
        }

        /// Enable or disable applying zoom automatically when a brush gesture completes
        pub fn with_brush_zoom(mut self, enable: bool) -> Self {
            self.enable_brush_zoom = enable;
            self
        }

        /// Enable or disable wheel zoom
        pub fn with_wheel_zoom(mut self, enable: bool) -> Self {
            self.enable_wheel_zoom = enable;
            self
        }

        /// Enable or disable double-click reset
        pub fn with_double_click_reset(mut self, enable: bool) -> Self {
            self.enable_double_click_reset = enable;
            self
        }

        /// Enable or disable hover crosshairs
        pub fn with_crosshair(mut self, enable: bool) -> Self {
            self.show_crosshair = enable;
            self
        }

        /// Enable or disable hover coordinate / nearest-point tooltip
        pub fn with_tooltip(mut self, enable: bool) -> Self {
            self.show_tooltip = enable;
            self
        }
    }

    /// Retained `(points, is_monotonic_x)` series for nearest-point hover lookup.
    pub type RetainedHoverPoints = (std::sync::Arc<[(f64, f64)]>, bool);

    /// Shared state for interactive chart that can be passed to chart builders
    #[derive(Clone)]
    pub struct InteractiveChartState {
        /// The chart interaction state (zoom, brush)
        pub interaction: Rc<RefCell<ChartInteraction>>,
        /// Configuration
        pub config: InteractiveChartConfig,
        /// Callback when zoom changes
        pub on_zoom_change: Option<OnZoomChange>,
        /// Callback when a brush gesture completes with mapped domain `(x0, x1, y0, y1)`
        pub on_brush_end: Option<BrushEndCallback>,
        /// Callback when hover position changes in domain coordinates
        pub on_hover: Option<HoverCallback>,
        /// Optional reference series `(points, is_monotonic_x)` for nearest-point hover tooltips
        pub hover_points: Option<RetainedHoverPoints>,
        /// Callback for single clicks inside the plot area.
        pub on_plot_click: Option<OnPlotClick>,
        /// Callback when hover, brush, pan, zoom, or reset changes retained state.
        pub on_interaction_change: Option<OnInteractionChange>,
    }

    impl InteractiveChartState {
        /// Create a new interactive chart state with specified domain bounds
        pub fn new(x_min: f64, x_max: f64, y_min: f64, y_max: f64) -> Self {
            Self {
                interaction: Rc::new(RefCell::new(ChartInteraction::new(
                    x_min, x_max, y_min, y_max,
                ))),
                config: InteractiveChartConfig::default(),
                on_zoom_change: None,
                on_brush_end: None,
                on_hover: None,
                hover_points: None,
                on_plot_click: None,
                on_interaction_change: None,
            }
        }

        /// Set X-axis scale type
        pub fn with_x_scale(self, scale: ScaleType) -> Self {
            {
                let mut interaction = self.interaction.borrow_mut();
                interaction.x_scale_type = scale;
                interaction.x_is_log = scale.requires_positive();
                interaction.zoom = interaction.zoom.clone().with_log_x(interaction.x_is_log);
            };
            self
        }

        /// Set Y-axis scale type
        pub fn with_y_scale(self, scale: ScaleType) -> Self {
            {
                let mut interaction = self.interaction.borrow_mut();
                interaction.y_scale_type = scale;
                interaction.y_is_log = scale.requires_positive();
                interaction.zoom = interaction.zoom.clone().with_log_y(interaction.y_is_log);
            };
            self
        }

        /// Set X-axis to logarithmic scale
        pub fn with_log_x(self, is_log: bool) -> Self {
            self.with_x_scale(if is_log {
                ScaleType::Log
            } else {
                ScaleType::Linear
            })
        }

        /// Set Y-axis to logarithmic scale
        pub fn with_log_y(self, is_log: bool) -> Self {
            self.with_y_scale(if is_log {
                ScaleType::Log
            } else {
                ScaleType::Linear
            })
        }

        /// Set interaction mode (`InteractionMode::Brush` automatically disables left-drag pan
        /// so plain left-drag brushes immediately).
        pub fn with_mode(mut self, mode: InteractionMode) -> Self {
            self.interaction.borrow_mut().mode = mode;
            if mode == InteractionMode::Brush {
                self.config.enable_pan = false;
            }
            self
        }

        /// Attach data points `(x, y)` for nearest-point hover crosshair snapping and tooltips.
        pub fn with_hover_points(mut self, points: &[(f64, f64)]) -> Self {
            let is_monotonic = points
                .windows(2)
                .all(|w| w[0].0.is_finite() && w[1].0.is_finite() && w[0].0 <= w[1].0);
            self.hover_points = Some((std::sync::Arc::from(points), is_monotonic));
            self
        }

        /// Set the plot dimensions
        pub fn with_size(self, width: f32, height: f32) -> Self {
            self.interaction.borrow_mut().plot_size = (width, height);
            self
        }

        /// Set the configuration
        pub fn with_config(mut self, config: InteractiveChartConfig) -> Self {
            self.config = config;
            self
        }

        /// Set callback for zoom changes
        pub fn on_zoom_change<F>(mut self, callback: F) -> Self
        where
            F: Fn((f64, f64), (f64, f64)) + 'static,
        {
            self.on_zoom_change = Some(Rc::new(callback));
            self
        }

        /// Set callback invoked when a brush selection completes, receiving mapped domain `(x0, x1, y0, y1)`.
        pub fn on_brush_end<F>(mut self, callback: F) -> Self
        where
            F: Fn(DomainSelection) + Send + Sync + 'static,
        {
            self.on_brush_end = Some(std::sync::Arc::new(callback));
            self
        }

        /// Set callback invoked when hover domain coordinates change.
        pub fn on_hover<F>(mut self, callback: F) -> Self
        where
            F: Fn(Option<(f64, f64)>) + Send + Sync + 'static,
        {
            self.on_hover = Some(std::sync::Arc::new(callback));
            self
        }

        /// Set a callback for single clicks inside the plot area.
        pub fn on_plot_click<F>(mut self, callback: F) -> Self
        where
            F: Fn((f64, f64)) + 'static,
        {
            self.on_plot_click = Some(Rc::new(callback));
            self
        }

        /// Request a host-view rebuild whenever retained interaction state changes.
        pub fn on_interaction_change<F>(mut self, callback: F) -> Self
        where
            F: Fn(&mut gpui::App) + 'static,
        {
            self.on_interaction_change = Some(Rc::new(callback));
            self
        }

        fn notify_interaction_change(&self, cx: &mut gpui::App) {
            if let Some(callback) = &self.on_interaction_change {
                callback(cx);
            }
        }

        /// Get current X domain (for use in chart builders)
        pub fn x_domain(&self) -> (f64, f64) {
            self.interaction.borrow().x_domain()
        }

        /// Get current Y domain (for use in chart builders)
        pub fn y_domain(&self) -> (f64, f64) {
            self.interaction.borrow().y_domain()
        }

        /// Check if currently zoomed
        pub fn is_zoomed(&self) -> bool {
            self.interaction.borrow().is_zoomed()
        }

        /// Get the current zoom-history depth for viewport queries.
        pub fn zoom_level(&self) -> usize {
            self.interaction.borrow().zoom_level()
        }

        /// Get current brush selection
        pub fn current_brush_selection(&self) -> Option<BrushSelection> {
            self.interaction.borrow().current_brush_selection()
        }

        /// Reset zoom to original view
        pub fn reset_zoom(&self) {
            self.interaction.borrow_mut().reset_zoom();
            if let Some(ref callback) = self.on_zoom_change {
                let interaction = self.interaction.borrow();
                callback(interaction.x_domain(), interaction.y_domain());
            }
        }

        /// Step back one zoom history level, invoking `on_zoom_change` if the viewport changed.
        pub fn zoom_back(&self) -> bool {
            let changed = self.interaction.borrow_mut().zoom_back();
            if changed && let Some(ref callback) = self.on_zoom_change {
                let interaction = self.interaction.borrow();
                callback(interaction.x_domain(), interaction.y_domain());
            }
            changed
        }

        /// Complete an active brush selection, applying zoom when `config.enable_brush_zoom` is set
        /// and invoking `on_brush_end` (plus `on_zoom_change` if zoomed) with mapped domain `(x0, x1, y0, y1)`.
        pub fn finish_brush(&self) -> Option<DomainSelection> {
            let domain = self
                .interaction
                .borrow_mut()
                .end_brush(self.config.enable_brush_zoom);
            if let Some(selection) = domain {
                if let Some(ref cb) = self.on_brush_end {
                    cb(selection);
                }
                if self.config.enable_brush_zoom
                    && let Some(ref zoom_cb) = self.on_zoom_change
                {
                    let interaction = self.interaction.borrow();
                    zoom_cb(interaction.x_domain(), interaction.y_domain());
                }
            }
            domain
        }

        /// Return the nearest attached hover point `(index, (x, y))` within `max_distance_px` pixels.
        pub fn hovered_nearest_point(&self, max_distance_px: f64) -> Option<(usize, (f64, f64))> {
            let (ref pts, is_monotonic) = *self.hover_points.as_ref()?;
            let interaction = self.interaction.borrow();
            let hover = interaction.hover_domain()?;
            let plot_size = (
                f64::from(interaction.plot_size.0),
                f64::from(interaction.plot_size.1),
            );
            let idx = if is_monotonic {
                nearest_point_index_monotonic(
                    pts,
                    hover,
                    interaction.x_domain(),
                    interaction.y_domain(),
                    interaction.effective_x_scale(),
                    interaction.effective_y_scale(),
                    plot_size,
                    max_distance_px,
                )
            } else {
                nearest_point_index_scan(
                    pts,
                    0,
                    pts.len(),
                    hover,
                    interaction.x_domain(),
                    interaction.y_domain(),
                    interaction.effective_x_scale(),
                    interaction.effective_y_scale(),
                    plot_size,
                    max_distance_px,
                )
            }?;
            Some((idx, pts[idx]))
        }

        /// Compute `(left_margin, top_margin, plot_width, plot_height)` dynamically when `auto_margins`
        /// is active and container `bounds` are known.
        pub fn effective_plot_rect(
            &self,
            bounds: Option<gpui::Bounds<Pixels>>,
        ) -> (f32, f32, f32, f32) {
            let cfg = &self.config;
            if cfg.auto_margins
                && let Some(b) = bounds
            {
                let w = f32::from(b.size.width);
                let h = f32::from(b.size.height);
                if w > cfg.left_margin + cfg.right_margin && h > cfg.top_margin + cfg.bottom_margin
                {
                    let pw = (w - cfg.left_margin - cfg.right_margin).max(1.0);
                    let ph = (h - cfg.top_margin - cfg.bottom_margin).max(1.0);
                    return (cfg.left_margin, cfg.top_margin, pw, ph);
                }
            }
            let (pw, ph) = self.interaction.borrow().plot_size;
            (cfg.left_margin, cfg.top_margin, pw, ph)
        }

        fn sync_dynamic_plot_size(&self, bounds: Option<gpui::Bounds<Pixels>>) {
            if self.config.auto_margins {
                let (_, _, pw, ph) = self.effective_plot_rect(bounds);
                self.interaction.borrow_mut().plot_size = (pw, ph);
            }
        }

        /// Convert pixel coordinates to chart-relative coordinates
        /// Uses the configured margins to offset from the element position
        pub(crate) fn to_chart_coords(
            &self,
            pos: Point<Pixels>,
            bounds: Option<gpui::Bounds<Pixels>>,
        ) -> (f32, f32) {
            self.sync_dynamic_plot_size(bounds);
            let (left_margin, top_margin, plot_width, plot_height) =
                self.effective_plot_rect(bounds);
            let origin = bounds.map_or_default(|bounds| bounds.origin);

            // Subtract margins to get chart-relative coordinates
            let chart_x = (f32::from(pos.x) - f32::from(origin.x) - left_margin)
                .max(0.0)
                .min(plot_width);
            let chart_y = (f32::from(pos.y) - f32::from(origin.y) - top_margin)
                .max(0.0)
                .min(plot_height);
            (chart_x, chart_y)
        }

        pub(crate) fn is_over_plot(
            &self,
            pos: Point<Pixels>,
            bounds: Option<gpui::Bounds<Pixels>>,
        ) -> bool {
            self.sync_dynamic_plot_size(bounds);
            let origin = bounds.map_or_default(|bounds| bounds.origin);
            let local_x = f32::from(pos.x) - f32::from(origin.x);
            let local_y = f32::from(pos.y) - f32::from(origin.y);
            let (left_margin, top_margin, plot_width, plot_height) =
                self.effective_plot_rect(bounds);
            local_x >= left_margin
                && local_x <= left_margin + plot_width
                && local_y >= top_margin
                && local_y <= top_margin + plot_height
        }

        /// Apply pan delta to the zoom state
        pub fn apply_pan(&self, dx: f32, dy: f32) {
            let mut interaction = self.interaction.borrow_mut();
            interaction.pan_by_pixels(dx, dy);
        }

        fn apply_keyboard_action(&self, action: ChartKeyboardAction) {
            self.interaction
                .borrow_mut()
                .apply_keyboard_action(action, 40.0, 1.2);
            if let Some(ref callback) = self.on_zoom_change {
                let interaction = self.interaction.borrow();
                callback(interaction.x_domain(), interaction.y_domain());
            }
        }

        fn update_hover(&self, position: Point<Pixels>, bounds: Option<gpui::Bounds<Pixels>>) {
            if !self.is_over_plot(position, bounds) {
                let had_hover = self.interaction.borrow().hover_domain().is_some();
                self.interaction.borrow_mut().clear_hover();
                if had_hover && let Some(ref cb) = self.on_hover {
                    cb(None);
                }
                return;
            }
            let (x, y) = self.to_chart_coords(position, bounds);
            let domain = self.interaction.borrow_mut().update_hover_pixel(x, y);
            if let Some(ref cb) = self.on_hover {
                cb(domain);
            }
        }
    }

    /// Builder for creating an interactive chart wrapper
    pub struct InteractiveChart {
        /// The chart element to wrap
        child: AnyElement,
        /// Shared state
        state: InteractiveChartState,
        /// Element ID for the wrapper
        id: ElementId,
    }

    impl InteractiveChart {
        /// Create a new interactive chart wrapper
        pub fn new(
            id: impl Into<ElementId>,
            child: impl IntoElement,
            state: InteractiveChartState,
        ) -> Self {
            Self {
                child: child.into_any_element(),
                state,
                id: id.into(),
            }
        }

        /// Attach a brush-end callback directly on the `InteractiveChart` builder.
        pub fn on_brush_end<F>(mut self, callback: F) -> Self
        where
            F: Fn(DomainSelection) + Send + Sync + 'static,
        {
            self.state = self.state.on_brush_end(callback);
            self
        }

        /// Attach a zoom-change callback directly on the `InteractiveChart` builder.
        pub fn on_zoom_change<F>(mut self, callback: F) -> Self
        where
            F: Fn((f64, f64), (f64, f64)) + 'static,
        {
            self.state = self.state.on_zoom_change(callback);
            self
        }

        /// Step back one zoom history level on the underlying state.
        pub fn zoom_back(&self) -> bool {
            self.state.zoom_back()
        }

        /// Reset zoom to the initial viewport on the underlying state.
        pub fn reset_zoom(&self) {
            self.state.reset_zoom();
        }

        /// Borrow the underlying [`InteractiveChartState`].
        pub fn state(&self) -> &InteractiveChartState {
            &self.state
        }

        /// Build the interactive chart element
        pub fn build(self) -> impl IntoElement {
            // Share one `Rc<InteractiveChartState>` across all event handlers so the
            // inner config/callbacks are not cloned for every handler.
            let state = Rc::new(self.state);
            let state_for_prepaint = state.clone();
            let state_for_down = state.clone();
            let state_for_move = state.clone();
            let state_for_click = state.clone();
            let state_for_wheel = state.clone();
            let state_for_key = state.clone();
            let state_for_hover = state.clone();
            let state_for_hover_change = state.clone();
            let state_for_back = state.clone();
            let chart_bounds: Rc<RefCell<Option<gpui::Bounds<Pixels>>>> =
                Rc::new(RefCell::new(None));
            let bounds_for_prepaint = chart_bounds.clone();
            let bounds_for_down = chart_bounds.clone();
            let bounds_for_move = chart_bounds.clone();
            let bounds_for_click = chart_bounds.clone();
            let bounds_for_wheel = chart_bounds.clone();

            let is_zoomed = state.is_zoomed();
            let config = state.config.clone();
            let (left_margin, top_margin, plot_width, plot_height) =
                state.effective_plot_rect(None);
            let active_brush = state.current_brush_selection();
            let brush_config = state.interaction.borrow().brush_config.clone();
            let hover_overlay_info = if active_brush.is_none() {
                let snapped = state.hovered_nearest_point(24.0);
                let interaction = state.interaction.borrow();
                interaction.hover_domain().map(|(hx, hy)| {
                    if let Some((idx, (px_dom, py_dom))) = snapped {
                        let (sx, sy) = interaction.domain_to_pixel(px_dom, py_dom);
                        let label = format!(
                            "#{idx}: ({}, {})",
                            interaction.effective_x_scale().format_tick(px_dom),
                            interaction.effective_y_scale().format_tick(py_dom),
                        );
                        (sx, sy, label, true)
                    } else {
                        let (sx, sy) = interaction.domain_to_pixel(hx, hy);
                        let label = format!(
                            "({}, {})",
                            interaction.effective_x_scale().format_tick(hx),
                            interaction.effective_y_scale().format_tick(hy),
                        );
                        (sx, sy, label, false)
                    }
                })
            } else {
                None
            };

            // Track drag state using RefCell for interior mutability
            let drag_start: Rc<RefCell<Option<(f32, f32)>>> = Rc::new(RefCell::new(None));
            let drag_start_down = drag_start.clone();
            let drag_start_move = drag_start.clone();
            let drag_start_up = drag_start.clone();
            let did_drag = Rc::new(Cell::new(false));
            let did_drag_down = did_drag.clone();
            let did_drag_move = did_drag.clone();
            let did_drag_click = did_drag.clone();

            let has_plot_overlay = active_brush.is_some()
                || (hover_overlay_info.is_some() && (config.show_crosshair || config.show_tooltip));

            div()
                .on_children_prepainted(move |children_bounds, _window, _cx| {
                    if let Some(bounds) = children_bounds.first() {
                        *bounds_for_prepaint.borrow_mut() = Some(*bounds);
                        state_for_prepaint.sync_dynamic_plot_size(Some(*bounds));
                    }
                })
                .id(self.id)
                .relative()
                .focusable()
                .cursor_grab()
                .child(self.child)
                // Active brush selection & hover crosshair / tooltip overlay over the plot area
                .when(has_plot_overlay && plot_width > 0.0 && plot_height > 0.0, |el| {
                    let mut overlay = div()
                        .absolute()
                        .left(px(left_margin))
                        .top(px(top_margin))
                        .w(px(plot_width))
                        .h(px(plot_height))
                        .overflow_hidden();

                    if let Some(ref sel) = active_brush {
                        overlay = overlay
                            .child(super::super::gpui_render::render_brush_overlay(
                                sel,
                                &brush_config,
                            ));
                    } else if let Some((hx, hy, ref label, snapped)) = hover_overlay_info {
                        if config.show_crosshair {
                            overlay = overlay.child(super::super::gpui_render::render_crosshairs(
                                hx,
                                hy,
                                plot_width,
                                plot_height,
                            ));
                            if snapped {
                                overlay = overlay.child(
                                    div()
                                        .absolute()
                                        .left(px(hx - 4.0))
                                        .top(px(hy - 4.0))
                                        .w(px(8.0))
                                        .h(px(8.0))
                                        .rounded_full()
                                        .border_2()
                                        .border_color(hsla(210.0 / 360.0, 0.85, 0.45, 0.95)),
                                );
                            }
                        }
                        if config.show_tooltip {
                            overlay = overlay.child(
                                super::super::gpui_render::render_hover_tooltip(
                                    hx,
                                    hy,
                                    plot_width,
                                    plot_height,
                                    label,
                                ),
                            );
                        }
                    }

                    el.child(overlay)
                })
                // Zoom indicator + Back control
                .when(is_zoomed && config.show_zoom_indicator, |el| {
                    el.child(
                        div()
                            .id("px-zoom-back-indicator")
                            .absolute()
                            .right(px(10.0))
                            .top(px(10.0))
                            .px_2()
                            .py_1()
                            .bg(hsla(0.0, 0.0, 0.2, 0.78))
                            .rounded_md()
                            .text_xs()
                            .text_color(hsla(0.0, 0.0, 1.0, 0.92))
                            .cursor_pointer()
                            .on_click(move |_event, window, cx| {
                                if state_for_back.zoom_back() {
                                    state_for_back.notify_interaction_change(cx);
                                    window.refresh();
                                }
                            })
                            .child("Zoomed (click: back, double-click: reset)"),
                    )
                })
                // Mouse down - double-click reset, start brush, or start pan
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    did_drag_down.set(false);
                    if state_for_down.config.enable_double_click_reset && event.click_count >= 2 {
                        state_for_down.interaction.borrow_mut().cancel_brush();
                        *drag_start_down.borrow_mut() = None;
                        state_for_down.reset_zoom();
                        state_for_down.notify_interaction_change(cx);
                        window.refresh();
                        return;
                    }
                    let bounds = *bounds_for_down.borrow();
                    if !state_for_down.is_over_plot(event.position, bounds) {
                        return;
                    }
                    let (x, y) = state_for_down.to_chart_coords(event.position, bounds);
                    let mode = state_for_down.interaction.borrow().mode;
                    if event.modifiers.shift
                        || (mode == InteractionMode::Brush && !state_for_down.config.enable_pan)
                    {
                        state_for_down.interaction.borrow_mut().start_brush(x, y);
                    } else if state_for_down.config.enable_pan {
                        *drag_start_down.borrow_mut() = Some((x, y));
                    }
                    state_for_down.notify_interaction_change(cx);
                })
                // Mouse move - update hover, brush, or pan
                .on_mouse_move(move |event, window, cx| {
                    let prev_hover = state_for_hover.interaction.borrow().hover_domain();
                    state_for_hover.update_hover(event.position, *bounds_for_move.borrow());
                    let next_hover = state_for_hover.interaction.borrow().hover_domain();
                    state_for_hover.notify_interaction_change(cx);
                    if state_for_move.interaction.borrow().is_brushing() {
                        did_drag_move.set(true);
                        let (x, y) = state_for_move
                            .to_chart_coords(event.position, *bounds_for_move.borrow());
                        state_for_move.interaction.borrow_mut().update_brush(x, y);
                        window.refresh();
                    } else if state_for_move.config.enable_pan
                        && let Some((start_x, start_y)) = *drag_start_move.borrow()
                    {
                        let (x, y) = state_for_move
                            .to_chart_coords(event.position, *bounds_for_move.borrow());
                        let dx = x - start_x;
                        let dy = y - start_y;
                        if dx.abs() > 1.0 || dy.abs() > 1.0 {
                            did_drag_move.set(true);
                            state_for_move.apply_pan(dx, dy);
                            if let Some(ref zoom_cb) = state_for_move.on_zoom_change {
                                let interaction = state_for_move.interaction.borrow();
                                zoom_cb(interaction.x_domain(), interaction.y_domain());
                            }
                            *drag_start_move.borrow_mut() = Some((x, y));
                            window.refresh();
                        }
                    } else if prev_hover != next_hover
                        && (state_for_move.config.show_crosshair
                            || state_for_move.config.show_tooltip)
                    {
                        window.refresh();
                    }
                })
                // Mouse up - finish brush (invoking BrushEndCallback + optional brush-to-zoom) or end pan
                .on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                    if state.interaction.borrow().is_brushing() {
                        let _ = state.finish_brush();
                        window.refresh();
                    }
                    *drag_start_up.borrow_mut() = None;
                    state.notify_interaction_change(cx);
                })
                .on_hover(move |hovered, window, cx| {
                    if !hovered {
                        state_for_hover_change
                            .interaction
                            .borrow_mut()
                            .clear_hover();
                        if let Some(ref cb) = state_for_hover_change.on_hover {
                            cb(None);
                        }
                        state_for_hover_change.notify_interaction_change(cx);
                        window.refresh();
                    }
                })
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key.eq_ignore_ascii_case("backspace") {
                        if state_for_key.zoom_back() {
                            state_for_key.notify_interaction_change(cx);
                            cx.stop_propagation();
                            window.refresh();
                        }
                    } else if let Some(action) = keyboard_action_for_key(&event.keystroke.key) {
                        state_for_key.apply_keyboard_action(action);
                        state_for_key.notify_interaction_change(cx);
                        cx.stop_propagation();
                        window.refresh();
                    }
                })
                // Click - handle double-click reset
                .on_click(move |event: &ClickEvent, window, cx| {
                    if state_for_click.config.enable_double_click_reset && event.click_count() >= 2
                    {
                        state_for_click.reset_zoom();
                        state_for_click.notify_interaction_change(cx);
                        window.refresh();
                    } else if event.click_count() == 1
                        && !did_drag_click.get()
                        && state_for_click
                            .is_over_plot(event.position(), *bounds_for_click.borrow())
                        && let Some(callback) = &state_for_click.on_plot_click
                    {
                        let (x, y) = state_for_click
                            .to_chart_coords(event.position(), *bounds_for_click.borrow());
                        callback(state_for_click.interaction.borrow().point_to_domain(x, y));
                    }
                })
                // Scroll wheel - zoom (only when cursor is over the plot area)
                .on_scroll_wheel(move |event: &ScrollWheelEvent, window, cx| {
                    if state_for_wheel.config.enable_wheel_zoom {
                        let bounds = *bounds_for_wheel.borrow();
                        if !state_for_wheel.is_over_plot(event.position, bounds) {
                            return; // Outside plot area — let the page scroll
                        }

                        let (x, y) = state_for_wheel.to_chart_coords(event.position, bounds);
                        let delta_y = match event.delta {
                            ScrollDelta::Lines(lines) => lines.y,
                            ScrollDelta::Pixels(pixels) => f32::from(pixels.y) * 0.01,
                        };

                        apply_wheel_zoom(
                            &mut state_for_wheel.interaction.borrow_mut(),
                            delta_y,
                            x,
                            y,
                            &state_for_wheel.config.wheel_config,
                        );

                        // Notify zoom change
                        if let Some(ref callback) = state_for_wheel.on_zoom_change {
                            let interaction = state_for_wheel.interaction.borrow();
                            callback(interaction.x_domain(), interaction.y_domain());
                        }
                        state_for_wheel.notify_interaction_change(cx);

                        // Trigger re-render
                        window.refresh();
                        // The wheel zoomed the plot: consume the gesture so
                        // an enclosing scroll container does not scroll too.
                        // Outside the plot area the event keeps bubbling and
                        // the page scrolls (see the early return above).
                        cx.stop_propagation();
                    }
                })
        }
    }

    /// Helper function to wrap a chart element with interactive behavior
    ///
    /// # Example
    ///
    /// ```rust,ignore
    /// use gpui_px::{line, ScaleType};
    /// use gpui_px::interaction::{InteractiveChartState, interactive};
    ///
    /// // Create shared state
    /// let state = InteractiveChartState::new(20.0, 20000.0, -40.0, 10.0)
    ///     .with_log_x(true)
    ///     .with_size(800.0, 400.0);
    ///
    /// // Build chart with zoom-adjusted ranges
    /// let chart = line(&freq, &spl)
    ///     .x_scale(ScaleType::Log)
    ///     .x_range(state.x_domain().0, state.x_domain().1)
    ///     .y_range(state.y_domain().0, state.y_domain().1)
    ///     .build()?;
    ///
    /// // Wrap with interactive behavior
    /// let interactive_chart = interactive("my-chart", chart, state.clone())
    ///     .build(cx, app);
    /// ```
    pub fn interactive(
        id: impl Into<ElementId>,
        child: impl IntoElement,
        state: InteractiveChartState,
    ) -> InteractiveChart {
        InteractiveChart::new(id, child, state)
    }
}
