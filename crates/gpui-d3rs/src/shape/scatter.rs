//! Scatter plot rendering

use crate::color::D3Color;
use crate::render2d::{Renderer2D, VelloBackend};
use crate::scale::Scale;
use crate::shape::SymbolType;
#[cfg(feature = "gpui")]
use gpui::prelude::*;
#[cfg(feature = "gpui")]
use gpui::*;
use std::fmt;

/// Configuration for scatter plot rendering
#[derive(Clone)]
pub struct ScatterConfig {
    /// Fill color for points
    pub fill_color: D3Color,
    /// Point radius in pixels
    pub point_radius: f32,
    /// Marker symbol drawn at each point
    pub point_symbol: SymbolType,
    /// Opacity of points (0.0 - 1.0)
    pub opacity: f32,
    /// Optional stroke color
    pub stroke_color: Option<D3Color>,
    /// Stroke width in pixels
    pub stroke_width: f32,
    /// High-level renderer selection for the scatter mark.
    pub renderer_2d: Renderer2D,
    /// Vello raster backend when `renderer_2d` is [`Renderer2D::Vello`].
    pub vello_backend: VelloBackend,
    /// Optional explicit element identity for multi-series Vello retention.
    #[cfg(feature = "gpui")]
    pub id: Option<ElementId>,
}

impl Default for ScatterConfig {
    fn default() -> Self {
        Self {
            fill_color: D3Color::from_hex(0xff6347), // Tomato
            point_radius: 4.0,
            point_symbol: SymbolType::Circle,
            opacity: 0.7,
            stroke_color: Some(D3Color::from_hex(0xffffff)),
            stroke_width: 1.0,
            renderer_2d: Renderer2D::default(),
            vello_backend: VelloBackend::default(),
            #[cfg(feature = "gpui")]
            id: None,
        }
    }
}

impl ScatterConfig {
    /// Create a new scatter configuration with defaults
    pub fn new() -> Self {
        Self::default()
    }

    /// Select the renderer through the library-owned scatter dispatch helper.
    pub fn renderer_2d(mut self, renderer: Renderer2D) -> Self {
        self.renderer_2d = renderer;
        self
    }

    /// Select the Vello raster backend.
    pub fn vello_backend(mut self, backend: VelloBackend) -> Self {
        self.vello_backend = backend;
        self
    }

    /// Create a scatter configuration from design-system spacing and interaction defaults.
    #[cfg(feature = "gpui")]
    pub fn from_design(design: &gpui_design::DesignSystem) -> Self {
        Self {
            point_radius: (design.spacing.grid_unit * 0.75).max(3.0),
            stroke_width: design.interaction.border_width.max(1.0),
            ..Self::default()
        }
    }

    /// Apply design-system spacing and interaction defaults.
    #[cfg(feature = "gpui")]
    pub fn with_design(mut self, design: &gpui_design::DesignSystem) -> Self {
        self.point_radius = (design.spacing.grid_unit * 0.75).max(3.0);
        self.stroke_width = design.interaction.border_width.max(1.0);
        self
    }

    /// Set the fill color
    pub fn fill_color(mut self, color: D3Color) -> Self {
        self.fill_color = color;
        self
    }

    /// Set the point radius
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius;
        self
    }

    /// Set the opacity
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Set the stroke color
    pub fn stroke_color(mut self, color: D3Color) -> Self {
        self.stroke_color = Some(color);
        self
    }

    /// Remove stroke
    pub fn no_stroke(mut self) -> Self {
        self.stroke_color = None;
        self
    }

    /// Set the stroke width
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width;
        self
    }

    /// Set the marker symbol drawn at each point.
    pub fn point_symbol(mut self, symbol: SymbolType) -> Self {
        self.point_symbol = symbol;
        self
    }

    /// Alias for [`Self::point_symbol`].
    pub fn symbol(self, symbol: SymbolType) -> Self {
        self.point_symbol(symbol)
    }

    /// Set an explicit GPUI element identity for multi-series Vello rendering.
    #[cfg(feature = "gpui")]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }
}

/// Data point for a scatter plot
#[derive(Debug, Clone, Copy)]
pub struct ScatterPoint {
    /// X coordinate
    pub x: f64,
    /// Y coordinate
    pub y: f64,
}

impl ScatterPoint {
    /// Create a new scatter point
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Recoverable errors for checked scatter rendering input validation.
#[derive(Debug, Clone, PartialEq)]
pub enum ScatterRenderError {
    /// Checked scatter data coordinates must be finite before scaling.
    NonFiniteDataCoordinate {
        index: usize,
        coordinate: &'static str,
        value: f64,
    },
    /// Checked scatter scales must expose finite output ranges.
    NonFiniteScaleRange {
        axis: &'static str,
        endpoint: &'static str,
        value: f64,
    },
    /// Checked scatter scales must return finite outputs for finite data.
    NonFiniteScaleOutput {
        index: usize,
        axis: &'static str,
        value: f64,
    },
    /// Checked scatter numeric configuration fields must be finite.
    NonFiniteConfigField { field: &'static str, value: f32 },
    /// Checked scatter size configuration fields cannot be negative.
    NegativeConfigField { field: &'static str, value: f32 },
    /// Checked scatter opacity must stay in the normalized alpha range.
    OpacityOutOfRange { value: f32 },
}

impl fmt::Display for ScatterRenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteDataCoordinate {
                index,
                coordinate,
                value,
            } => write!(
                f,
                "scatter data coordinate {coordinate} at index {index} is not finite: {value}"
            ),
            Self::NonFiniteScaleRange {
                axis,
                endpoint,
                value,
            } => write!(
                f,
                "scatter {axis}-scale range {endpoint} is not finite: {value}"
            ),
            Self::NonFiniteScaleOutput { index, axis, value } => write!(
                f,
                "scatter {axis}-scale output at index {index} is not finite: {value}"
            ),
            Self::NonFiniteConfigField { field, value } => {
                write!(f, "scatter config field {field} is not finite: {value}")
            }
            Self::NegativeConfigField { field, value } => {
                write!(f, "scatter config field {field} is negative: {value}")
            }
            Self::OpacityOutOfRange { value } => {
                write!(f, "scatter opacity is outside 0.0..=1.0: {value}")
            }
        }
    }
}

impl std::error::Error for ScatterRenderError {}

/// Pre-computed screen-space point for a scatter plot.
#[cfg(any(test, feature = "vello", feature = "gpui"))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ScatterDrawPoint {
    pub x_rel: f32,
    pub y_rel: f32,
}

/// Pre-compute normalized (0-1) point positions in a single pass.
#[cfg(any(test, feature = "vello", feature = "gpui"))]
pub(super) fn compute_scatter_points<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
) -> Vec<ScatterDrawPoint>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let (x_min, x_max) = x_scale.range();
    let (y_min, y_max) = y_scale.range();
    let x_range_span = x_max - x_min;
    let y_range_span = y_max - y_min;

    data.iter()
        .map(|point| {
            let x_range = x_scale.scale(point.x);
            let x_pos = if x_range_span == 0.0 {
                0.5
            } else {
                ((x_range - x_min) / x_range_span) as f32
            };

            let y_range = y_scale.scale(point.y);
            let y_pos = if y_range_span == 0.0 {
                0.5
            } else {
                1.0 - ((y_range - y_min) / y_range_span) as f32
            };

            ScatterDrawPoint {
                x_rel: x_pos,
                y_rel: y_pos,
            }
        })
        .collect()
}

/// Validate scatter rendering inputs before constructing a GPUI scatter element.
pub fn validate_scatter_inputs<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
) -> Result<(), ScatterRenderError>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    validate_scatter_config(config)?;

    let (x_min, x_max) = x_scale.range();
    validate_scale_range("x", "min", x_min)?;
    validate_scale_range("x", "max", x_max)?;

    let (y_min, y_max) = y_scale.range();
    validate_scale_range("y", "min", y_min)?;
    validate_scale_range("y", "max", y_max)?;

    for (index, point) in data.iter().enumerate() {
        if !point.x.is_finite() {
            return Err(ScatterRenderError::NonFiniteDataCoordinate {
                index,
                coordinate: "x",
                value: point.x,
            });
        }
        if !point.y.is_finite() {
            return Err(ScatterRenderError::NonFiniteDataCoordinate {
                index,
                coordinate: "y",
                value: point.y,
            });
        }

        let x_output = x_scale.scale(point.x);
        if !x_output.is_finite() {
            return Err(ScatterRenderError::NonFiniteScaleOutput {
                index,
                axis: "x",
                value: x_output,
            });
        }

        let y_output = y_scale.scale(point.y);
        if !y_output.is_finite() {
            return Err(ScatterRenderError::NonFiniteScaleOutput {
                index,
                axis: "y",
                value: y_output,
            });
        }
    }

    Ok(())
}

fn validate_scatter_config(config: &ScatterConfig) -> Result<(), ScatterRenderError> {
    validate_finite_f32("point_radius", config.point_radius)?;
    if config.point_radius < 0.0 {
        return Err(ScatterRenderError::NegativeConfigField {
            field: "point_radius",
            value: config.point_radius,
        });
    }

    validate_finite_f32("stroke_width", config.stroke_width)?;
    if config.stroke_width < 0.0 {
        return Err(ScatterRenderError::NegativeConfigField {
            field: "stroke_width",
            value: config.stroke_width,
        });
    }

    validate_finite_f32("opacity", config.opacity)?;
    if !(0.0..=1.0).contains(&config.opacity) {
        return Err(ScatterRenderError::OpacityOutOfRange {
            value: config.opacity,
        });
    }

    Ok(())
}

fn validate_finite_f32(field: &'static str, value: f32) -> Result<(), ScatterRenderError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(ScatterRenderError::NonFiniteConfigField { field, value })
    }
}

fn validate_scale_range(
    axis: &'static str,
    endpoint: &'static str,
    value: f64,
) -> Result<(), ScatterRenderError> {
    if value.is_finite() {
        Ok(())
    } else {
        Err(ScatterRenderError::NonFiniteScaleRange {
            axis,
            endpoint,
            value,
        })
    }
}

/// Render a scatter plot after validating data, scale outputs, and config.
#[cfg(feature = "gpui")]
pub fn try_render_scatter<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
) -> Result<impl IntoElement + use<XS, YS>, ScatterRenderError>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    validate_scatter_inputs(x_scale, y_scale, data, config)?;
    Ok(render_scatter(x_scale, y_scale, data, config))
}

/// Render a scatter plot
///
/// # Example
///
/// ```rust,no_run
/// use d3rs::{color::D3Color, scale::LinearScale};
/// use d3rs::shape::{render_scatter, ScatterConfig, ScatterPoint};
///
/// let x_scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 400.0);
/// let y_scale = LinearScale::new().domain(0.0, 100.0).range(300.0, 0.0);
///
/// let data = vec![
///     ScatterPoint::new(10.0, 20.0),
///     ScatterPoint::new(50.0, 80.0),
///     ScatterPoint::new(90.0, 40.0),
/// ];
///
/// let config = ScatterConfig::new()
///     .fill_color(D3Color::from_hex(0xff6347))
///     .point_radius(5.0);
/// // render_scatter(&x_scale, &y_scale, &data, &config)
/// ```
#[cfg(feature = "gpui")]
pub fn render_scatter<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
) -> impl IntoElement + use<XS, YS>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let points = compute_scatter_points(x_scale, y_scale, data);
    let fill = config.fill_color.to_rgba();
    let opacity = config.opacity;
    let radius = config.point_radius;
    let stroke = config.stroke_color;
    let stroke_width = config.stroke_width;
    let point_symbol = config.point_symbol;

    canvas(
        move |_bounds, _window, _cx| {
            // Prepaint is a no-op: positions are already computed.
            (points, fill, stroke)
        },
        move |bounds, (points, fill, stroke), window, _cx| {
            let width: f32 = bounds.size.width.into();
            let height: f32 = bounds.size.height.into();
            let origin_x: f32 = bounds.origin.x.into();
            let origin_y: f32 = bounds.origin.y.into();

            // Batch all points into a single fill path. If a stroke is configured,
            // build one stroke path that encircles every point.
            let mut fill_builder = PathBuilder::fill();
            let mut fill_count = 0usize;

            if let Some(stroke_color) = stroke {
                let mut stroke_builder = PathBuilder::stroke(px(stroke_width));
                // A stroked circle of radius `r + stroke_width/2` with stroke width
                // `stroke_width` produces a ring that matches the previous filled
                // stroke ring (outer radius `r + stroke_width`, inner radius `r`).
                let stroke_radius = radius + stroke_width / 2.0;
                for draw_point in &points {
                    let cx = origin_x + draw_point.x_rel * width;
                    let cy = origin_y + draw_point.y_rel * height;
                    add_symbol_to_path(&mut stroke_builder, point_symbol, cx, cy, stroke_radius);
                    add_symbol_to_path(&mut fill_builder, point_symbol, cx, cy, radius);
                    fill_count += 1;
                }
                if let Ok(path) = stroke_builder.build() {
                    window.paint_path(path, stroke_color.to_rgba());
                }
            } else {
                for draw_point in &points {
                    let cx = origin_x + draw_point.x_rel * width;
                    let cy = origin_y + draw_point.y_rel * height;
                    add_symbol_to_path(&mut fill_builder, point_symbol, cx, cy, radius);
                    fill_count += 1;
                }
            }

            if fill_count > 0
                && let Ok(path) = fill_builder.build()
            {
                let mut fill_color = fill;
                fill_color.a *= opacity;
                window.paint_path(path, fill_color);
            }
        },
    )
    .size_full()
    .absolute()
    .inset_0()
}

/// Build the vello scene for precomputed scatter points in element-local
/// coordinates (0..width, 0..height), mirroring `render_scatter`'s batched
/// paint: ALL circles are combined into a single fill path (one fill command,
/// so overlapping translucent points blend once per pixel exactly like the
/// legacy single `paint_path` call). When `stroke_color` is set, one batched
/// stroke path of circles with radius `r + stroke_width/2` (width
/// `stroke_width`, stroke color un-opacified) is emitted BEFORE the fill.
#[cfg(feature = "vello")]
fn scatter_points_scene(
    points: &[ScatterDrawPoint],
    config: &ScatterConfig,
    width: f32,
    height: f32,
) -> crate::vello2d::ChartScene {
    use crate::vello2d::kurbo::{BezPath, Stroke};
    use crate::vello2d::peniko::{Brush, Color};

    let radius = f64::from(config.point_radius);
    let mut scene = crate::vello2d::ChartScene::new();
    if radius <= 0.0 || points.is_empty() {
        return scene;
    }
    if let Some(stroke_color) = config.stroke_color {
        let stroke_brush = Brush::Solid(Color::new([
            stroke_color.r,
            stroke_color.g,
            stroke_color.b,
            stroke_color.a,
        ]));
        let stroke_radius = radius + f64::from(config.stroke_width) / 2.0;
        let mut stroke_path = BezPath::new();
        append_symbol_bezpath(&mut stroke_path, points, config.point_symbol, stroke_radius, width, height);
        scene.stroke_path(
            stroke_path,
            Stroke::new(f64::from(config.stroke_width)),
            stroke_brush,
        );
    }
    let fill_brush = Brush::Solid(Color::new([
        config.fill_color.r,
        config.fill_color.g,
        config.fill_color.b,
        config.fill_color.a * config.opacity,
    ]));
    let mut fill_path = BezPath::new();
    append_symbol_bezpath(&mut fill_path, points, config.point_symbol, radius, width, height);
    scene.fill_path(fill_path, fill_brush);
    scene
}

#[cfg(feature = "vello")]
fn append_symbol_bezpath(
    path: &mut crate::vello2d::kurbo::BezPath,
    points: &[ScatterDrawPoint],
    symbol_type: SymbolType,
    radius: f64,
    width: f32,
    height: f32,
) {
    use crate::vello2d::kurbo::{Circle, Shape};
    if symbol_type == SymbolType::Circle {
        for p in points {
            let cx = f64::from(p.x_rel * width);
            let cy = f64::from(p.y_rel * height);
            path.extend(Circle::new((cx, cy), radius).to_path(0.1));
        }
    } else {
        let size = radius * 2.0;
        let symbol = crate::shape::Symbol::new(symbol_type, size * size);
        for p in points {
            let cx = f64::from(p.x_rel * width);
            let cy = f64::from(p.y_rel * height);
            for cmd in symbol.generate_at(cx, cy).commands() {
                match *cmd {
                    crate::shape::PathCommand::MoveTo { x, y } => path.move_to((x, y)),
                    crate::shape::PathCommand::LineTo { x, y } => path.line_to((x, y)),
                    crate::shape::PathCommand::ClosePath => path.close_path(),
                    _ => {}
                }
            }
        }
    }
}

#[cfg(feature = "vello-gpui")]
fn scatter_scene_cache_key(points: &[ScatterDrawPoint], config: &ScatterConfig) -> u64 {
    let mut key = crate::vello2d::SceneCacheKey::new();
    key.add(points.len());
    key.add_f32(config.point_radius)
        .add_f32(config.opacity)
        .add_f32(config.stroke_width)
        .add_f32(config.fill_color.r)
        .add_f32(config.fill_color.g)
        .add_f32(config.fill_color.b)
        .add_f32(config.fill_color.a)
        .add(config.point_symbol);
    match config.stroke_color {
        Some(stroke) => {
            key.add(1_u8)
                .add_f32(stroke.r)
                .add_f32(stroke.g)
                .add_f32(stroke.b)
                .add_f32(stroke.a);
        }
        None => {
            key.add(0_u8);
        }
    }
    for pt in points {
        key.add_f32(pt.x_rel).add_f32(pt.y_rel);
    }
    key.finish()
}

/// Build a backend-neutral vello scene for a scatter series, in
/// element-local coordinates (0..width, 0..height).
#[cfg(feature = "vello")]
pub fn scatter_chart_scene<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
    width: f32,
    height: f32,
) -> crate::vello2d::ChartScene
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let points = compute_scatter_points(x_scale, y_scale, data);
    scatter_points_scene(&points, config, width, height)
}

/// Render a scatter series through the vello backend (GPU zero-copy where
/// the wgpu renderer is active, `vello_cpu` otherwise). The scene is rebuilt
/// from the actual paint bounds on resize.
#[cfg(feature = "vello-gpui")]
#[track_caller]
pub fn render_scatter_vello<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
    backend: crate::vello2d::RasterBackend,
) -> impl IntoElement + use<XS, YS>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let points = compute_scatter_points(x_scale, y_scale, data);
    let cache_key = scatter_scene_cache_key(&points, config);
    let explicit_id = config.id.clone();
    let config = config.clone();
    let mut element = crate::vello2d::VelloChartElement::with_builder(move |width, height| {
        scatter_points_scene(&points, &config, width, height)
    })
    .cache_key(cache_key)
    .backend(backend)
    .absolute();
    if let Some(id) = explicit_id {
        element = element.id(id);
    }
    element
}

/// Render a scatter series through the Vello backend with an explicit element id.
///
/// Use this when multiple scatter series are built from the same call site
/// (e.g., inside a loop over series) so retained backend state does not collide.
#[cfg(feature = "vello-gpui")]
#[track_caller]
pub fn render_scatter_vello_with_id<XS, YS, ID>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
    backend: crate::vello2d::RasterBackend,
    id: ID,
) -> impl IntoElement + use<XS, YS, ID>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
    ID: Into<ElementId>,
{
    let points = compute_scatter_points(x_scale, y_scale, data);
    let cache_key = scatter_scene_cache_key(&points, config);
    let config = config.clone();
    crate::vello2d::VelloChartElement::with_builder(move |width, height| {
        scatter_points_scene(&points, &config, width, height)
    })
    .id(id)
    .cache_key(cache_key)
    .backend(backend)
    .absolute()
}

/// Dispatch a scatter series through the renderer selected on
/// [`ScatterConfig`].
#[cfg(feature = "gpui")]
#[track_caller]
pub fn render_scatter_selected<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
) -> AnyElement
where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    #[cfg(feature = "vello-gpui")]
    if config.renderer_2d.is_vello() {
        return render_scatter_vello(x_scale, y_scale, data, config, config.vello_backend)
            .into_any_element();
    }
    render_scatter(x_scale, y_scale, data, config).into_any_element()
}

/// Dispatch a scatter series through the renderer selected on [`ScatterConfig`],
/// with an explicit element id for the Vello path.
#[cfg(feature = "gpui")]
#[track_caller]
pub fn render_scatter_selected_with_id<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &ScatterConfig,
    id: impl Into<ElementId>,
) -> AnyElement
where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    #[cfg(feature = "vello-gpui")]
    if config.renderer_2d.is_vello() {
        return render_scatter_vello_with_id(
            x_scale,
            y_scale,
            data,
            config,
            config.vello_backend,
            id,
        )
        .into_any_element();
    }
    #[cfg(not(feature = "vello-gpui"))]
    {
        let _ = id;
    }
    render_scatter(x_scale, y_scale, data, config).into_any_element()
}

/// Append a marker outline to a GPUI path builder.
#[cfg(feature = "gpui")]
fn add_symbol_to_path(
    builder: &mut PathBuilder,
    symbol_type: SymbolType,
    cx: f32,
    cy: f32,
    r: f32,
) {
    if r <= 0.0 {
        return;
    }
    if symbol_type == SymbolType::Circle {
        add_circle_to_path(builder, cx, cy, r);
        return;
    }
    let size = f64::from(r) * 2.0;
    let symbol = crate::shape::Symbol::new(symbol_type, size * size);
    for cmd in symbol.generate_at(f64::from(cx), f64::from(cy)).commands() {
        match *cmd {
            crate::shape::PathCommand::MoveTo { x, y } => {
                builder.move_to(point(px(x as f32), px(y as f32)));
            }
            crate::shape::PathCommand::LineTo { x, y } => {
                builder.line_to(point(px(x as f32), px(y as f32)));
            }
            crate::shape::PathCommand::ClosePath => builder.close(),
            _ => {}
        }
    }
}

/// Append a true circle outline (4 cubic Bézier segments, radial error < 0.027%)
/// to a GPUI path builder. Note GPUI's `cubic_bezier_to` takes `(to, ctrl_a, ctrl_b)`
/// and `curve_to` takes `(to, ctrl)`.
#[cfg(feature = "gpui")]
fn add_circle_to_path(builder: &mut PathBuilder, cx: f32, cy: f32, r: f32) {
    if r <= 0.0 {
        return;
    }

    const KAPPA: f32 = 0.552_284_8;
    let k = r * KAPPA;

    // Start at rightmost point (cx + r, cy) and sweep 4 cubic Bézier quadrants.
    builder.move_to(point(px(cx + r), px(cy)));
    // Top-right quadrant -> (cx, cy - r)
    builder.cubic_bezier_to(
        point(px(cx), px(cy - r)),
        point(px(cx + r), px(cy - k)),
        point(px(cx + k), px(cy - r)),
    );
    // Top-left quadrant -> (cx - r, cy)
    builder.cubic_bezier_to(
        point(px(cx - r), px(cy)),
        point(px(cx - k), px(cy - r)),
        point(px(cx - r), px(cy - k)),
    );
    // Bottom-left quadrant -> (cx, cy + r)
    builder.cubic_bezier_to(
        point(px(cx), px(cy + r)),
        point(px(cx - r), px(cy + k)),
        point(px(cx - k), px(cy + r)),
    );
    // Bottom-right quadrant -> (cx + r, cy)
    builder.cubic_bezier_to(
        point(px(cx + r), px(cy)),
        point(px(cx + k), px(cy + r)),
        point(px(cx + r), px(cy + k)),
    );
    builder.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::LinearScale;

    #[::core::prelude::v1::test]
    fn render_scatter_uses_single_precomputed_pass() {
        let x_scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 400.0);
        let y_scale = LinearScale::new().domain(0.0, 100.0).range(300.0, 0.0);
        let data = vec![
            ScatterPoint::new(10.0, 20.0),
            ScatterPoint::new(50.0, 80.0),
            ScatterPoint::new(90.0, 40.0),
        ];

        let points = compute_scatter_points(&x_scale, &y_scale, &data);

        assert_eq!(
            points.len(),
            data.len(),
            "all points should be precomputed in one pass"
        );
        assert_eq!(points[0].x_rel, 0.1);
        assert_eq!(points[2].x_rel, 0.9);
    }

    #[::core::prelude::v1::test]
    fn validate_scatter_inputs_accepts_valid_points() {
        let x_scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 400.0);
        let y_scale = LinearScale::new().domain(0.0, 100.0).range(300.0, 0.0);
        let data = vec![ScatterPoint::new(10.0, 20.0), ScatterPoint::new(90.0, 40.0)];
        let config = ScatterConfig::new().point_radius(5.0);

        validate_scatter_inputs(&x_scale, &y_scale, &data, &config).unwrap();
    }

    #[::core::prelude::v1::test]
    fn validate_scatter_inputs_rejects_non_finite_data_coordinates() {
        let x_scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 400.0);
        let y_scale = LinearScale::new().domain(0.0, 100.0).range(300.0, 0.0);
        let data = vec![
            ScatterPoint::new(10.0, 20.0),
            ScatterPoint::new(90.0, f64::NAN),
        ];
        let config = ScatterConfig::new();

        let error = validate_scatter_inputs(&x_scale, &y_scale, &data, &config).unwrap_err();
        match error {
            ScatterRenderError::NonFiniteDataCoordinate {
                index,
                coordinate,
                value,
            } => {
                assert_eq!(index, 1);
                assert_eq!(coordinate, "y");
                assert!(value.is_nan());
            }
            error => panic!("unexpected error: {error:?}"),
        }
    }

    #[::core::prelude::v1::test]
    fn validate_scatter_inputs_rejects_non_finite_scale_range() {
        let x_scale = LinearScale::new()
            .domain(0.0, 100.0)
            .range(f64::NEG_INFINITY, 400.0);
        let y_scale = LinearScale::new().domain(0.0, 100.0).range(300.0, 0.0);
        let data = vec![ScatterPoint::new(10.0, 20.0), ScatterPoint::new(90.0, 40.0)];
        let config = ScatterConfig::new();

        assert_eq!(
            validate_scatter_inputs(&x_scale, &y_scale, &data, &config).unwrap_err(),
            ScatterRenderError::NonFiniteScaleRange {
                axis: "x",
                endpoint: "min",
                value: f64::NEG_INFINITY,
            }
        );
    }

    #[::core::prelude::v1::test]
    fn validate_scatter_inputs_rejects_invalid_config() {
        let x_scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 400.0);
        let y_scale = LinearScale::new().domain(0.0, 100.0).range(300.0, 0.0);
        let data = vec![ScatterPoint::new(10.0, 20.0), ScatterPoint::new(90.0, 40.0)];

        let mut config = ScatterConfig::new();
        config.point_radius = -1.0;
        assert_eq!(
            validate_scatter_inputs(&x_scale, &y_scale, &data, &config).unwrap_err(),
            ScatterRenderError::NegativeConfigField {
                field: "point_radius",
                value: -1.0,
            }
        );

        let mut config = ScatterConfig::new();
        config.stroke_width = f32::INFINITY;
        assert_eq!(
            validate_scatter_inputs(&x_scale, &y_scale, &data, &config).unwrap_err(),
            ScatterRenderError::NonFiniteConfigField {
                field: "stroke_width",
                value: f32::INFINITY,
            }
        );

        let mut config = ScatterConfig::new();
        config.opacity = 1.5;
        assert_eq!(
            validate_scatter_inputs(&x_scale, &y_scale, &data, &config).unwrap_err(),
            ScatterRenderError::OpacityOutOfRange { value: 1.5 }
        );
    }
}
