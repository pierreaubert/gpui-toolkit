//! 3D Line/Scatter (`line3d`, `scatter3d`), CPU Isometric/Perspective Surface (`surface_isometric`),
//! and Small-Multiples `FacetGrid` (`facet_grid`).

use super::common::{
    DrawPrimitive, ExpressChart, ExpressStyle, LegendEntry, PreparedExpressChart, TextAnchor,
    d3_color_to_u32, darken_u32, draw_svg_title, escape_xml, format_axis_num,
    impl_express_builder_methods, impl_express_chart, svg_header,
};
use crate::colorbar::Colorbar;
use crate::error::ChartError;
use crate::line::ChartTheme;
use crate::StaticSvgOptions;
use crate::{
    ChartAccessibilitySummary, ChartSize, ColorRange, ColorScale, DEFAULT_COLOR, DEFAULT_HEIGHT,
    DEFAULT_PADDING_FRACTION, DEFAULT_TITLE_FONT_SIZE, DEFAULT_WIDTH, TITLE_AREA_HEIGHT,
    apply_chart_size, default_design, extent_padded_iter, finite_range, finite_range_owned,
    format_range, resolved_chart_dimensions, validate_data_array, validate_data_length,
    validate_dimensions, validate_grid_dimensions, validate_monotonic,
};
use d3rs::color::D3Color;
use d3rs::surface::{
    Camera2D, IsometricProjection, OrthographicProjection, PerspectiveProjection,
    Projection as SurfaceProjection, SurfaceData, SurfacePoint3D,
};
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, IntoElement, div, hsla, px};
use gpui_design::DesignSystem;
use std::cell::RefCell;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Shared 3D Projection & Bounding-Box Wireframe Helper (CPU & Wasm-Safe)
// ---------------------------------------------------------------------------

/// 3D-to-2D camera projection mode for [`line3d`], [`scatter3d`], and [`surface_isometric`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Projection3DKind {
    /// Isometric scientific projection (default).
    #[default]
    Isometric,
    /// General rotated orthographic projection.
    Orthographic,
    /// Pinhole perspective projection with foreshortening.
    Perspective,
}

enum Projector3D {
    Isometric(IsometricProjection),
    Orthographic(OrthographicProjection),
    Perspective(PerspectiveProjection),
}

impl Projector3D {
    fn new(
        kind: Projection3DKind,
        azimuth_deg: f64,
        elevation_deg: f64,
        scale: f64,
        origin: (f64, f64),
    ) -> Self {
        match kind {
            Projection3DKind::Isometric => Self::Isometric(
                IsometricProjection::new()
                    .scale(scale)
                    .origin(origin.0, origin.1)
                    .camera(Camera2D::new().rotation(elevation_deg, azimuth_deg)),
            ),
            Projection3DKind::Orthographic => Self::Orthographic(
                OrthographicProjection::new()
                    .scale(scale)
                    .origin(origin.0, origin.1)
                    .rotation(elevation_deg, 0.0, azimuth_deg),
            ),
            Projection3DKind::Perspective => Self::Perspective(
                PerspectiveProjection::new()
                    .scale(scale)
                    .distance(3.6)
                    .origin(origin.0, origin.1)
                    .rotation(elevation_deg, 0.0, azimuth_deg),
            ),
        }
    }

    #[inline]
    fn project(&self, nx: f64, ny: f64, nz: f64) -> (f64, f64) {
        let p = match self {
            Self::Isometric(proj) => proj.project(nx, ny, nz),
            Self::Orthographic(proj) => proj.project(nx, ny, nz),
            Self::Perspective(proj) => proj.project(nx, ny, nz),
        };
        (p.x, p.y)
    }

    #[inline]
    fn depth(&self, nx: f64, ny: f64, nz: f64) -> f64 {
        match self {
            Self::Isometric(proj) => proj.depth(nx, ny, nz),
            Self::Orthographic(proj) => proj.depth(nx, ny, nz),
            Self::Perspective(proj) => proj.depth(nx, ny, nz),
        }
    }
}

/// Normalize `(x, y, z)` into `[-0.5, 0.5]^3`.
#[inline]
fn normalize_3d(
    x: f64,
    y: f64,
    z: f64,
    xr: (f64, f64),
    yr: (f64, f64),
    zr: (f64, f64),
) -> (f64, f64, f64) {
    let nx = ((x - xr.0) / (xr.1 - xr.0).max(1e-12)) - 0.5;
    let ny = ((y - yr.0) / (yr.1 - yr.0).max(1e-12)) - 0.5;
    let nz = ((z - zr.0) / (zr.1 - zr.0).max(1e-12)) - 0.5;
    (nx, ny, nz)
}

#[allow(clippy::too_many_arguments)]
fn emit_wireframe_box_back_and_front(
    back_prims: &mut Vec<DrawPrimitive>,
    front_prims: &mut Vec<DrawPrimitive>,
    projector: &Projector3D,
    xr: (f64, f64),
    yr: (f64, f64),
    zr: (f64, f64),
    x_label: Option<&str>,
    y_label: Option<&str>,
    z_label: Option<&str>,
    show_grid: bool,
) {
    let corners = [
        (-0.5, -0.5, -0.5),
        (0.5, -0.5, -0.5),
        (0.5, 0.5, -0.5),
        (-0.5, 0.5, -0.5),
        (-0.5, -0.5, 0.5),
        (0.5, -0.5, 0.5),
        (0.5, 0.5, 0.5),
        (-0.5, 0.5, 0.5),
    ];
    let edges = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];

    // Floor gridlines on z = -0.5
    if show_grid {
        for step in 1..4 {
            let t = -0.5 + f64::from(step) * 0.25;
            let (ax0, ay0) = projector.project(t, -0.5, -0.5);
            let (ax1, ay1) = projector.project(t, 0.5, -0.5);
            back_prims.push(DrawPrimitive::Line {
                x1: ax0,
                y1: ay0,
                x2: ax1,
                y2: ay1,
                stroke: (0xe2e8f0, 0.85, 0.85),
                dash: None,
            });
            let (bx0, by0) = projector.project(-0.5, t, -0.5);
            let (bx1, by1) = projector.project(0.5, t, -0.5);
            back_prims.push(DrawPrimitive::Line {
                x1: bx0,
                y1: by0,
                x2: bx1,
                y2: by1,
                stroke: (0xe2e8f0, 0.85, 0.85),
                dash: None,
            });
        }
    }

    let center_depth = projector.depth(0.0, 0.0, 0.0);
    for (a, b) in edges {
        let ca = corners[a];
        let cb = corners[b];
        let mid_depth = projector.depth(
            f64::midpoint(ca.0, cb.0),
            f64::midpoint(ca.1, cb.1),
            f64::midpoint(ca.2, cb.2),
        );
        let (x1, y1) = projector.project(ca.0, ca.1, ca.2);
        let (x2, y2) = projector.project(cb.0, cb.1, cb.2);
        if mid_depth >= center_depth {
            back_prims.push(DrawPrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                stroke: (0x94a3b8, 1.0, 0.80),
                dash: None,
            });
        } else {
            front_prims.push(DrawPrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                stroke: (0x64748b, 1.0, 0.45),
                dash: Some([3.0, 3.0]),
            });
        }
    }

    // Axis endpoint labels + range extrema
    let xl = x_label.unwrap_or("X");
    let yl = y_label.unwrap_or("Y");
    let zl = z_label.unwrap_or("Z");

    let (xx, xy) = projector.project(0.62, -0.55, -0.5);
    front_prims.push(DrawPrimitive::Text {
        x: xx,
        y: xy,
        text: format!("{xl} [{}..{}]", format_axis_num(xr.0), format_axis_num(xr.1)),
        font_size: 9.5,
        color: 0x334155,
        opacity: 1.0,
        anchor: TextAnchor::Middle,
    });
    let (yx, yy) = projector.project(-0.55, 0.62, -0.5);
    front_prims.push(DrawPrimitive::Text {
        x: yx,
        y: yy,
        text: format!("{yl} [{}..{}]", format_axis_num(yr.0), format_axis_num(yr.1)),
        font_size: 9.5,
        color: 0x334155,
        opacity: 1.0,
        anchor: TextAnchor::Middle,
    });
    let (zx, zy) = projector.project(-0.58, -0.58, 0.56);
    front_prims.push(DrawPrimitive::Text {
        x: zx,
        y: zy,
        text: format!("{zl} [{}..{}]", format_axis_num(zr.0), format_axis_num(zr.1)),
        font_size: 9.5,
        color: 0x334155,
        opacity: 1.0,
        anchor: TextAnchor::Middle,
    });
}

// ---------------------------------------------------------------------------
// 1. 3D Line & Scatter Charts (`line3d`, `scatter3d` -> `Plot3DChart`)
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Series3D {
    name: Option<String>,
    x: Arc<[f64]>,
    y: Arc<[f64]>,
    z: Arc<[f64]>,
    color: u32,
}

/// Fluent Plotly Express-style builder for CPU/Wasm-safe 3D line and scatter charts.
#[derive(Clone)]
pub struct Plot3DBuilder {
    is_line: bool,
    primary: Series3D,
    extra_series: Vec<Series3D>,
    color_values: Option<Arc<[f64]>>,
    point_sizes: Option<Arc<[f64]>>,
    color_scale: ColorScale,
    show_colorbar: bool,
    show_points: bool,
    point_radius: f32,
    stroke_width: f32,
    projection: Projection3DKind,
    azimuth_deg: f64,
    elevation_deg: f64,
    z_label: Option<String>,
    style: ExpressStyle,
}

/// Built, validated 3D Line or Scatter chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct Plot3DChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(Plot3DBuilder);
impl_express_chart!(Plot3DChart);

/// Create a 3D polyline chart builder from `(x, y, z)` coordinate slices.
#[track_caller]
pub fn line3d(x: &[f64], y: &[f64], z: &[f64]) -> Plot3DBuilder {
    Plot3DBuilder {
        is_line: true,
        primary: Series3D {
            name: None,
            x: Arc::from(x),
            y: Arc::from(y),
            z: Arc::from(z),
            color: DEFAULT_COLOR,
        },
        extra_series: Vec::new(),
        color_values: None,
        point_sizes: None,
        color_scale: ColorScale::Viridis,
        show_colorbar: false,
        show_points: false,
        point_radius: 3.5,
        stroke_width: 2.0,
        projection: Projection3DKind::Isometric,
        azimuth_deg: 45.0,
        elevation_deg: 30.0,
        z_label: None,
        style: ExpressStyle::with_defaults(0.95, false),
    }
}

/// Create a 3D scatter chart builder from `(x, y, z)` coordinate slices.
#[track_caller]
pub fn scatter3d(x: &[f64], y: &[f64], z: &[f64]) -> Plot3DBuilder {
    let mut b = line3d(x, y, z);
    b.is_line = false;
    b.show_points = true;
    b.point_radius = 4.2;
    b.style.opacity = 0.88;
    b
}

impl Plot3DBuilder {
    /// Set primary series color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.primary.color = color;
        self
    }

    /// Set primary series legend label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary.name = Some(label.into());
        self.style.show_legend = true;
        self
    }

    /// Add an additional 3D `(x, y, z)` series.
    pub fn add_series(
        mut self,
        name: impl Into<String>,
        x: &[f64],
        y: &[f64],
        z: &[f64],
        color: u32,
    ) -> Self {
        self.extra_series.push(Series3D {
            name: Some(name.into()),
            x: Arc::from(x),
            y: Arc::from(y),
            z: Arc::from(z),
            color,
        });
        self.style.show_legend = true;
        self
    }

    /// Color primary points/segments continuously from scalar values via [`ColorScale`].
    pub fn color_values(mut self, values: &[f64]) -> Self {
        self.color_values = Some(Arc::from(values));
        self.show_colorbar = true;
        self
    }

    /// Set [`ColorScale`] used when `.color_values(...)` is provided.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggle vertical colorbar legend when `.color_values(...)` is provided.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Supply per-point marker radii (`> 0.0`).
    pub fn point_sizes(mut self, sizes: &[f64]) -> Self {
        self.point_sizes = Some(Arc::from(sizes));
        self
    }

    /// Set uniform marker radius in pixels.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius.max(0.5);
        self
    }

    /// Set 3D polyline stroke width in pixels.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width.max(0.5);
        self
    }

    /// Toggle 3D point markers along `line3d` curves.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Select 3D camera projection (`Isometric`, `Orthographic`, `Perspective`).
    pub fn projection(mut self, kind: Projection3DKind) -> Self {
        self.projection = kind;
        self
    }

    /// Set horizontal camera yaw angle in degrees (default `45.0`).
    pub fn azimuth(mut self, deg: f64) -> Self {
        self.azimuth_deg = deg;
        self
    }

    /// Set vertical camera pitch angle in degrees (default `30.0`).
    pub fn elevation(mut self, deg: f64) -> Self {
        self.elevation_deg = deg;
        self
    }

    /// Set both camera `(azimuth_deg, elevation_deg)` angles at once.
    pub fn view_angles(mut self, azimuth_deg: f64, elevation_deg: f64) -> Self {
        self.azimuth_deg = azimuth_deg;
        self.elevation_deg = elevation_deg;
        self
    }

    /// Set X-axis label.
    pub fn x_label(mut self, label: impl Into<String>) -> Self {
        self.style.x_label = Some(label.into());
        self
    }

    /// Set Y-axis label.
    pub fn y_label(mut self, label: impl Into<String>) -> Self {
        self.style.y_label = Some(label.into());
        self
    }

    /// Set Z-axis label.
    pub fn z_label(mut self, label: impl Into<String>) -> Self {
        self.z_label = Some(label.into());
        self
    }

    /// Return structured accessibility metadata for this 3D chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        let kind = if self.is_line { "line3d" } else { "scatter3d" };
        ChartAccessibilitySummary {
            chart_type: kind,
            title: self.style.title.clone(),
            series_count: 1 + self.extra_series.len(),
            datum_count: self.primary.x.len(),
            x_range: finite_range(self.primary.x.iter()),
            y_range: finite_range(self.primary.y.iter()),
            value_range: finite_range(self.primary.z.iter()),
            x_scale: None,
            y_scale: None,
            series_labels: vec!["Series 1".to_string()],
            description: format!("Invalid {kind} chart"),
        }
    }

    /// Validate 3D coordinates, project & depth-sort primitives, and build [`Plot3DChart`].
    pub fn build(self) -> Result<Plot3DChart, ChartError> {
        let validate_s3d = |s: &Series3D, prefix: bool| -> Result<(), ChartError> {
            let (xf, yf, zf) = if prefix {
                ("series.x", "series.y", "series.z")
            } else {
                ("x", "y", "z")
            };
            validate_data_array(&s.x, xf)?;
            validate_data_array(&s.y, yf)?;
            validate_data_array(&s.z, zf)?;
            validate_data_length(s.x.len(), s.y.len(), xf, yf)?;
            validate_data_length(s.x.len(), s.z.len(), xf, zf)?;
            Ok(())
        };

        validate_s3d(&self.primary, false)?;
        for extra in &self.extra_series {
            validate_s3d(extra, true)?;
        }
        if let Some(ref cv) = self.color_values {
            validate_data_array(cv, "color_values")?;
            validate_data_length(self.primary.x.len(), cv.len(), "x", "color_values")?;
        }
        if let Some(ref ps) = self.point_sizes {
            validate_data_array(ps, "point_sizes")?;
            validate_data_length(self.primary.x.len(), ps.len(), "x", "point_sizes")?;
            if ps.iter().any(|&r| r <= 0.0) {
                return Err(ChartError::InvalidData {
                    field: "point_sizes",
                    reason: "3D point_sizes must be positive",
                });
            }
        }
        if !self.azimuth_deg.is_finite() || !self.elevation_deg.is_finite() {
            return Err(ChartError::InvalidData {
                field: "view_angles",
                reason: "3D camera angles must be finite",
            });
        }

        let has_cb = self.show_colorbar && self.color_values.is_some();
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(has_cb)?;

        let mut all_series = Vec::with_capacity(1 + self.extra_series.len());
        all_series.push(&self.primary);
        for s in &self.extra_series {
            all_series.push(s);
        }

        let xr = extent_padded_iter(
            all_series.iter().flat_map(|s| s.x.iter().copied()),
            DEFAULT_PADDING_FRACTION,
        );
        let yr = extent_padded_iter(
            all_series.iter().flat_map(|s| s.y.iter().copied()),
            DEFAULT_PADDING_FRACTION,
        );
        let zr = extent_padded_iter(
            all_series.iter().flat_map(|s| s.z.iter().copied()),
            DEFAULT_PADDING_FRACTION,
        );

        let scale = f64::from(plot_w.min(plot_h)) * 0.46;
        let origin = (f64::from(plot_w) * 0.5, f64::from(plot_h) * 0.52);
        let projector = Projector3D::new(
            self.projection,
            self.azimuth_deg,
            self.elevation_deg,
            scale,
            origin,
        );

        let mut back_prims = Vec::new();
        let mut front_prims = Vec::new();
        emit_wireframe_box_back_and_front(
            &mut back_prims,
            &mut front_prims,
            &projector,
            xr,
            yr,
            zr,
            self.style.x_label.as_deref(),
            self.style.y_label.as_deref(),
            self.z_label.as_deref(),
            self.style.show_grid,
        );

        let (cv_lo, cv_hi) = if let Some(ref cv) = self.color_values {
            let lo = cv.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = cv.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if (hi - lo).abs() <= f64::EPSILON {
                (lo - 0.5, hi + 0.5)
            } else {
                (lo, hi)
            }
        } else {
            (zr.0, zr.1)
        };

        enum DepthItem {
            Segment {
                depth: f64,
                x1: f64,
                y1: f64,
                x2: f64,
                y2: f64,
                color: u32,
            },
            Marker {
                depth: f64,
                cx: f64,
                cy: f64,
                r: f64,
                color: u32,
                title: String,
            },
        }

        impl DepthItem {
            fn depth(&self) -> f64 {
                match self {
                    Self::Segment { depth, .. } | Self::Marker { depth, .. } => *depth,
                }
            }
        }

        let mut depth_items = Vec::new();
        let mut legend = Vec::new();
        let mut series_labels = Vec::new();

        for (s_idx, s) in all_series.iter().enumerate() {
            let name = s
                .name
                .clone()
                .unwrap_or_else(|| format!("Series {}", s_idx + 1));
            series_labels.push(name.clone());
            if self.style.show_legend {
                legend.push(LegendEntry {
                    label: name.clone(),
                    color: s.color,
                });
            }

            let proj_pts: Vec<(f64, f64, f64)> = (0..s.x.len())
                .map(|i| {
                    let (nx, ny, nz) = normalize_3d(s.x[i], s.y[i], s.z[i], xr, yr, zr);
                    let (px_x, px_y) = projector.project(nx, ny, nz);
                    let d = projector.depth(nx, ny, nz);
                    (px_x, px_y, d)
                })
                .collect();

            if self.is_line && proj_pts.len() >= 2 {
                for i in 0..proj_pts.len() - 1 {
                    let c = if s_idx == 0
                        && let Some(ref cv) = self.color_values
                    {
                        let mv = f64::midpoint(cv[i], cv[i + 1]);
                        let t = ((mv - cv_lo) / (cv_hi - cv_lo).max(1e-12)).clamp(0.0, 1.0);
                        d3_color_to_u32(self.color_scale.map(t))
                    } else {
                        s.color
                    };
                    depth_items.push(DepthItem::Segment {
                        depth: f64::midpoint(proj_pts[i].2, proj_pts[i + 1].2),
                        x1: proj_pts[i].0,
                        y1: proj_pts[i].1,
                        x2: proj_pts[i + 1].0,
                        y2: proj_pts[i + 1].1,
                        color: c,
                    });
                }
            }

            if !self.is_line || self.show_points {
                for (i, &(px_x, px_y, d)) in proj_pts.iter().enumerate() {
                    let c = if s_idx == 0
                        && let Some(ref cv) = self.color_values
                    {
                        let t = ((cv[i] - cv_lo) / (cv_hi - cv_lo).max(1e-12)).clamp(0.0, 1.0);
                        d3_color_to_u32(self.color_scale.map(t))
                    } else {
                        s.color
                    };
                    let r = if s_idx == 0
                        && let Some(ref ps) = self.point_sizes
                    {
                        ps[i].clamp(1.5, 24.0)
                    } else {
                        f64::from(self.point_radius)
                    };
                    depth_items.push(DepthItem::Marker {
                        depth: d,
                        cx: px_x,
                        cy: px_y,
                        r,
                        color: c,
                        title: format!("{name}: ({:.2}, {:.2}, {:.2})", s.x[i], s.y[i], s.z[i]),
                    });
                }
            }
        }

        // Painter's algorithm: draw farthest (highest depth) first, nearest last.
        depth_items.sort_by(|a, b| b.depth().total_cmp(&a.depth()));

        let mut prims = back_prims;
        for item in depth_items {
            match item {
                DepthItem::Segment {
                    x1,
                    y1,
                    x2,
                    y2,
                    color,
                    ..
                } => {
                    prims.push(DrawPrimitive::Line {
                        x1,
                        y1,
                        x2,
                        y2,
                        stroke: (color, self.stroke_width, self.style.opacity),
                        dash: None,
                    });
                }
                DepthItem::Marker {
                    cx,
                    cy,
                    r,
                    color,
                    title,
                    ..
                } => {
                    prims.push(DrawPrimitive::Circle {
                        cx,
                        cy,
                        r,
                        fill: Some((color, self.style.opacity)),
                        stroke: Some((0xffffff, 0.9, 0.92)),
                        title: Some(title),
                    });
                }
            }
        }
        prims.extend(front_prims);

        let colorbar = has_cb.then(|| {
            Colorbar::new("Value")
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: cv_lo,
                    max: cv_hi,
                })
        });

        let chart_kind = if self.is_line { "line3d" } else { "scatter3d" };
        let datum_count: usize = all_series.iter().map(|s| s.x.len()).sum();
        let z_range = finite_range_owned(all_series.iter().flat_map(|s| s.z.iter().copied()));
        let title_str = self.style.title.as_deref().unwrap_or(if self.is_line {
            "3D line chart"
        } else {
            "3D scatter chart"
        });
        let summary = ChartAccessibilitySummary {
            chart_type: chart_kind,
            title: self.style.title.clone(),
            series_count: all_series.len(),
            datum_count,
            x_range: Some([xr.0, xr.1]),
            y_range: Some([yr.0, yr.1]),
            value_range: z_range,
            x_scale: None,
            y_scale: None,
            series_labels,
            description: format!(
                "{title_str}: {:?} {chart_kind} chart with {} series ({datum_count} 3D points). {}.",
                self.projection,
                all_series.len(),
                format_range("Z", z_range)
            ),
        };

        Ok(Plot3DChart {
            prepared: PreparedExpressChart {
                chart_class: chart_kind,
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: legend.into(),
                colorbar,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 2. CPU Isometric / Perspective 3D Surface (`surface_isometric`)
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for feature-free CPU/Wasm 3D surface plots.
#[derive(Clone)]
pub struct IsometricSurfaceBuilder {
    z: Arc<[f64]>,
    width: usize,
    height: usize,
    x: Option<Arc<[f64]>>,
    y: Option<Arc<[f64]>>,
    projection: Projection3DKind,
    azimuth_deg: f64,
    elevation_deg: f64,
    wireframe: bool,
    lighting: bool,
    color_scale: ColorScale,
    show_colorbar: bool,
    z_label: Option<String>,
    style: ExpressStyle,
}

/// Built, validated CPU 3D Surface chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct IsometricSurfaceChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(IsometricSurfaceBuilder);
impl_express_chart!(IsometricSurfaceChart);

/// Create a CPU/Wasm-safe 3D surface chart builder from a row-major `width × height` `z` grid.
#[track_caller]
pub fn surface_isometric(z: &[f64], width: usize, height: usize) -> IsometricSurfaceBuilder {
    IsometricSurfaceBuilder {
        z: Arc::from(z),
        width,
        height,
        x: None,
        y: None,
        projection: Projection3DKind::Isometric,
        azimuth_deg: 45.0,
        elevation_deg: 32.0,
        wireframe: true,
        lighting: true,
        color_scale: ColorScale::Viridis,
        show_colorbar: true,
        z_label: None,
        style: ExpressStyle::with_defaults(0.92, false),
    }
}

impl IsometricSurfaceBuilder {
    /// Set explicit monotonically increasing column X coordinates (`len == width`).
    pub fn x(mut self, x: &[f64]) -> Self {
        self.x = Some(Arc::from(x));
        self
    }

    /// Set explicit monotonically increasing row Y coordinates (`len == height`).
    pub fn y(mut self, y: &[f64]) -> Self {
        self.y = Some(Arc::from(y));
        self
    }

    /// Select 3D camera projection (`Isometric`, `Orthographic`, `Perspective`).
    pub fn projection(mut self, kind: Projection3DKind) -> Self {
        self.projection = kind;
        self
    }

    /// Set horizontal camera yaw angle in degrees (default `45.0`).
    pub fn azimuth(mut self, deg: f64) -> Self {
        self.azimuth_deg = deg;
        self
    }

    /// Set vertical camera pitch angle in degrees (default `32.0`).
    pub fn elevation(mut self, deg: f64) -> Self {
        self.elevation_deg = deg;
        self
    }

    /// Set both camera `(azimuth_deg, elevation_deg)` angles.
    pub fn view_angles(mut self, azimuth_deg: f64, elevation_deg: f64) -> Self {
        self.azimuth_deg = azimuth_deg;
        self.elevation_deg = elevation_deg;
        self
    }

    /// Toggle quad mesh wireframe stroke overlay (default `true`).
    pub fn wireframe(mut self, show: bool) -> Self {
        self.wireframe = show;
        self
    }

    /// Toggle Lambertian directional shading on surface quads (default `true`).
    pub fn lighting(mut self, enabled: bool) -> Self {
        self.lighting = enabled;
        self
    }

    /// Set surface [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggle vertical colorbar legend (default `true`).
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Set X-axis label.
    pub fn x_label(mut self, label: impl Into<String>) -> Self {
        self.style.x_label = Some(label.into());
        self
    }

    /// Set Y-axis label.
    pub fn y_label(mut self, label: impl Into<String>) -> Self {
        self.style.y_label = Some(label.into());
        self
    }

    /// Set Z-axis label.
    pub fn z_label(mut self, label: impl Into<String>) -> Self {
        self.z_label = Some(label.into());
        self
    }

    /// Return structured accessibility metadata for this 3D surface chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "surface_isometric",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.z.len(),
            x_range: None,
            y_range: None,
            value_range: finite_range(self.z.iter()),
            x_scale: None,
            y_scale: None,
            series_labels: vec![format!("{}x{} surface", self.width, self.height)],
            description: "Invalid isometric surface chart".to_string(),
        }
    }

    /// Validate grid, build `d3rs::surface::SurfaceData`, depth-sort quads, and build [`IsometricSurfaceChart`].
    pub fn build(self) -> Result<IsometricSurfaceChart, ChartError> {
        validate_data_array(&self.z, "z")?;
        if self.width < 2 || self.height < 2 {
            return Err(ChartError::InvalidData {
                field: "grid",
                reason: "surface_isometric width and height must each be at least 2",
            });
        }
        validate_grid_dimensions(&self.z, self.width, self.height)?;

        if let Some(ref xs) = self.x {
            validate_data_array(xs, "x")?;
            validate_data_length(self.width, xs.len(), "width", "x")?;
            validate_monotonic(xs, "x")?;
        }
        if let Some(ref ys) = self.y {
            validate_data_array(ys, "y")?;
            validate_data_length(self.height, ys.len(), "height", "y")?;
            validate_monotonic(ys, "y")?;
        }
        if !self.azimuth_deg.is_finite() || !self.elevation_deg.is_finite() {
            return Err(ChartError::InvalidData {
                field: "view_angles",
                reason: "surface camera angles must be finite",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(self.show_colorbar)?;

        // Build `d3rs::surface::SurfaceData` and normalize to `[0, 1]^3`.
        let mut grid_rows = Vec::with_capacity(self.height);
        for row in 0..self.height {
            let yv = self.y.as_ref().map_or(row as f64, |ys| ys[row]);
            let mut rvec = Vec::with_capacity(self.width);
            for col in 0..self.width {
                let xv = self.x.as_ref().map_or(col as f64, |xs| xs[col]);
                let zv = self.z[row * self.width + col];
                rvec.push(SurfacePoint3D::new(xv, yv, zv, zv));
            }
            grid_rows.push(rvec);
        }
        let surface_data = SurfaceData::from_grid(grid_rows);
        let xr = surface_data.x_range;
        let yr = surface_data.y_range;
        let zr = surface_data.z_range;
        let norm_surface = surface_data.normalize();
        let norm_pts = norm_surface.points();

        let scale = f64::from(plot_w.min(plot_h)) * 0.46;
        let origin = (f64::from(plot_w) * 0.5, f64::from(plot_h) * 0.52);
        let projector = Projector3D::new(
            self.projection,
            self.azimuth_deg,
            self.elevation_deg,
            scale,
            origin,
        );

        let mut back_prims = Vec::new();
        let mut front_prims = Vec::new();
        emit_wireframe_box_back_and_front(
            &mut back_prims,
            &mut front_prims,
            &projector,
            xr,
            yr,
            zr,
            self.style.x_label.as_deref(),
            self.style.y_label.as_deref(),
            self.z_label.as_deref(),
            self.style.show_grid,
        );

        struct SurfaceQuad {
            depth: f64,
            pts: [(f64, f64); 4],
            fill_color: u32,
            stroke_color: u32,
            avg_z: f64,
        }

        let light_dir = {
            let lx = -0.45_f64;
            let ly = -0.35_f64;
            let lz = 0.82_f64;
            let len = (lx * lx + ly * ly + lz * lz).sqrt();
            (lx / len, ly / len, lz / len)
        };

        let mut quads = Vec::with_capacity((self.width - 1) * (self.height - 1));
        for j in 0..self.height - 1 {
            for i in 0..self.width - 1 {
                let p00 = norm_pts[j][i];
                let p10 = norm_pts[j][i + 1];
                let p11 = norm_pts[j + 1][i + 1];
                let p01 = norm_pts[j + 1][i];

                let c_pts = [p00, p10, p11, p01].map(|p| (p.x - 0.5, p.y - 0.5, p.z - 0.5));
                let cx = (c_pts[0].0 + c_pts[1].0 + c_pts[2].0 + c_pts[3].0) * 0.25;
                let cy = (c_pts[0].1 + c_pts[1].1 + c_pts[2].1 + c_pts[3].1) * 0.25;
                let cz = (c_pts[0].2 + c_pts[1].2 + c_pts[2].2 + c_pts[3].2) * 0.25;
                let depth = projector.depth(cx, cy, cz);

                let avg_t = ((p00.t + p10.t + p11.t + p01.t) * 0.25).clamp(0.0, 1.0);
                let mut base = self.color_scale.map(avg_t);
                if self.lighting {
                    let e1 = (
                        c_pts[1].0 - c_pts[0].0,
                        c_pts[1].1 - c_pts[0].1,
                        c_pts[1].2 - c_pts[0].2,
                    );
                    let e2 = (
                        c_pts[3].0 - c_pts[0].0,
                        c_pts[3].1 - c_pts[0].1,
                        c_pts[3].2 - c_pts[0].2,
                    );
                    let nx = e1.1 * e2.2 - e1.2 * e2.1;
                    let ny = e1.2 * e2.0 - e1.0 * e2.2;
                    let nz = e1.0 * e2.1 - e1.1 * e2.0;
                    let n_len = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-9);
                    let diffuse = ((nx * light_dir.0 + ny * light_dir.1 + nz * light_dir.2).abs()
                        / n_len)
                        as f32;
                    let shade = (0.68 + 0.36 * diffuse).clamp(0.45, 1.08);
                    base = D3Color {
                        r: (base.r * shade).clamp(0.0, 1.0),
                        g: (base.g * shade).clamp(0.0, 1.0),
                        b: (base.b * shade).clamp(0.0, 1.0),
                        a: 1.0,
                    };
                }
                let fill_color = d3_color_to_u32(base);
                let stroke_color = darken_u32(fill_color, 0.72);
                let raw_z00 = self.z[j * self.width + i];
                let raw_z10 = self.z[j * self.width + i + 1];
                let raw_z11 = self.z[(j + 1) * self.width + i + 1];
                let raw_z01 = self.z[(j + 1) * self.width + i];

                quads.push(SurfaceQuad {
                    depth,
                    pts: c_pts.map(|(px_x, px_y, px_z)| projector.project(px_x, px_y, px_z)),
                    fill_color,
                    stroke_color,
                    avg_z: (raw_z00 + raw_z10 + raw_z11 + raw_z01) * 0.25,
                });
            }
        }

        // Painter's algorithm: farthest quad first, nearest quad last.
        quads.sort_by(|a, b| b.depth.total_cmp(&a.depth));

        let mut prims = back_prims;
        for q in &quads {
            prims.push(DrawPrimitive::Polyline {
                points: q.pts.to_vec(),
                closed: true,
                fill: Some((q.fill_color, self.style.opacity)),
                stroke: self
                    .wireframe
                    .then_some((q.stroke_color, 0.65, 0.82))
                    .or(Some((q.fill_color, 0.4, self.style.opacity))),
                title: Some(format!("z = {:.3}", q.avg_z)),
            });
        }
        prims.extend(front_prims);

        let z_min = self.z.iter().copied().fold(f64::INFINITY, f64::min);
        let z_max = self.z.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let colorbar = self.show_colorbar.then(|| {
            Colorbar::new(self.z_label.as_deref().unwrap_or("Z"))
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: z_min,
                    max: z_max.max(z_min + 1e-6),
                })
        });

        let value_range = Some([z_min, z_max]);
        let name = self
            .style
            .title
            .as_deref()
            .unwrap_or("Isometric surface chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "surface_isometric",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.z.len(),
            x_range: Some([xr.0, xr.1]),
            y_range: Some([yr.0, yr.1]),
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: vec![format!("{}x{} grid ({} quads)", self.width, self.height, quads.len())],
            description: format!(
                "{name}: {:?} 3D surface over a {}x{} grid ({} depth-sorted quads). {}.",
                self.projection,
                self.width,
                self.height,
                quads.len(),
                format_range("Z", value_range)
            ),
        };

        Ok(IsometricSurfaceChart {
            prepared: PreparedExpressChart {
                chart_class: "surface-isometric",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 3. Small-Multiples `FacetGrid`
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum FacetCellSource {
    Express {
        render_fn: Rc<dyn Fn(f32, f32) -> AnyElement>,
        svg_fn: Rc<dyn Fn(f32, f32) -> String>,
        summary: Box<ChartAccessibilitySummary>,
    },
    RawElement {
        element: Rc<RefCell<Option<AnyElement>>>,
        svg: String,
    },
}

#[derive(Clone)]
struct FacetPlacement {
    row: usize,
    col: usize,
    source: FacetCellSource,
}

/// Small-multiples layout container arranging any `gpui-px` charts in a `rows × cols` grid
/// with row/column facet strip headers, shared super-title, GPUI `IntoElement` rendering,
/// and tiled `<g transform="translate(...)">` `.to_svg()` export.
#[derive(Clone, IntoElement)]
pub struct FacetGrid {
    rows: usize,
    cols: usize,
    title: Option<String>,
    row_labels: Option<Vec<String>>,
    col_labels: Option<Vec<String>>,
    gap: f32,
    width: f32,
    height: f32,
    chart_size: ChartSize,
    theme: ChartTheme,
    design: Option<Arc<DesignSystem>>,
    placements: Vec<FacetPlacement>,
    next_cursor: usize,
}

/// Create a `rows × cols` small-multiples [`FacetGrid`] container.
pub fn facet_grid(rows: usize, cols: usize) -> FacetGrid {
    FacetGrid {
        rows,
        cols,
        title: None,
        row_labels: None,
        col_labels: None,
        gap: 12.0,
        width: DEFAULT_WIDTH.max(720.0),
        height: DEFAULT_HEIGHT.max(480.0),
        chart_size: ChartSize::fixed(DEFAULT_WIDTH.max(720.0), DEFAULT_HEIGHT.max(480.0)),
        theme: ChartTheme::default(),
        design: None,
        placements: Vec::new(),
        next_cursor: 0,
    }
}

impl FacetGrid {
    /// Set shared super-title above the facet grid.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set row facet strip headers (`len == rows`).
    pub fn row_labels<S: AsRef<str>>(mut self, labels: &[S]) -> Self {
        self.row_labels = Some(labels.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }

    /// Set column facet strip headers (`len == cols`).
    pub fn col_labels<S: AsRef<str>>(mut self, labels: &[S]) -> Self {
        self.col_labels = Some(labels.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }

    /// Set pixel gap between facet cells (`>= 0.0`, default `12.0`).
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Set overall pixel dimensions `(width, height)` of the facet grid.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self.chart_size = ChartSize::fixed(width, height);
        self
    }

    /// Enable responsive fill sizing using the current minimum dimensions.
    pub fn responsive(mut self) -> Self {
        self.chart_size = ChartSize::fill().min_size(self.width, self.height);
        self
    }

    /// Alias for [`Self::responsive`].
    pub fn fill(self) -> Self {
        self.responsive()
    }

    /// Override chart theme.
    pub fn theme(mut self, theme: ChartTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Override design system.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Place any built [`ExpressChart`] into `(row, col)` (automatically resized to cell bounds).
    pub fn set<C>(mut self, row: usize, col: usize, chart: C) -> Self
    where
        C: ExpressChart + 'static,
    {
        let summary = Box::new(chart.accessibility_summary());
        let c1 = chart.clone();
        let c2 = chart;
        let source = FacetCellSource::Express {
            render_fn: Rc::new(move |w, h| c1.render_sized(w, h)),
            svg_fn: Rc::new(move |w, h| c2.to_svg_sized(w, h).unwrap_or_else(|_| c2.to_svg())),
            summary,
        };
        self.placements.retain(|p| !(p.row == row && p.col == col));
        self.placements.push(FacetPlacement { row, col, source });
        self
    }

    /// Append the next [`ExpressChart`] in row-major order `(0, 0), (0, 1), ...`.
    pub fn push<C>(mut self, chart: C) -> Self
    where
        C: ExpressChart + 'static,
    {
        let cols = self.cols.max(1);
        let row = self.next_cursor / cols;
        let col = self.next_cursor % cols;
        self.next_cursor += 1;
        self.set(row, col, chart)
    }

    /// Place an arbitrary GPUI `IntoElement` + pre-rendered SVG string at `(row, col)`
    /// (supporting non-express `gpui-px` builders such as `scatter`, `line`, `bar`, `pie`).
    pub fn set_element(
        mut self,
        row: usize,
        col: usize,
        element: impl IntoElement,
        svg: impl Into<String>,
    ) -> Self {
        let source = FacetCellSource::RawElement {
            element: Rc::new(RefCell::new(Some(element.into_any_element()))),
            svg: svg.into(),
        };
        self.placements.retain(|p| !(p.row == row && p.col == col));
        self.placements.push(FacetPlacement { row, col, source });
        self
    }

    fn validate_grid(&self) -> Result<(), ChartError> {
        if self.rows == 0 || self.cols == 0 {
            return Err(ChartError::InvalidData {
                field: "grid",
                reason: "facet_grid rows and cols must both be at least 1",
            });
        }
        let (w, h) = resolved_chart_dimensions(self.chart_size);
        validate_dimensions(w, h)?;
        if !self.gap.is_finite() || self.gap < 0.0 {
            return Err(ChartError::InvalidData {
                field: "gap",
                reason: "facet_grid gap must be finite and non-negative",
            });
        }
        if let Some(ref rl) = self.row_labels {
            validate_data_length(self.rows, rl.len(), "rows", "row_labels")?;
        }
        if let Some(ref cl) = self.col_labels {
            validate_data_length(self.cols, cl.len(), "cols", "col_labels")?;
        }
        for p in &self.placements {
            if p.row >= self.rows || p.col >= self.cols {
                return Err(ChartError::InvalidData {
                    field: "cell",
                    reason: "facet_grid cell (row, col) index exceeds grid dimensions",
                });
            }
        }
        Ok(())
    }

    /// Validate facet dimensions, strip labels, and cell coordinates.
    pub fn build(self) -> Result<FacetGrid, ChartError> {
        self.validate_grid()?;
        Ok(self)
    }

    fn cell_metrics(&self, total_w: f32, total_h: f32) -> (f32, f32, f32, f32, f32, f32) {
        let title_h = if self.title.is_some() {
            TITLE_AREA_HEIGHT + 4.0
        } else {
            0.0
        };
        let col_strip_h = if self.col_labels.is_some() { 24.0 } else { 0.0 };
        let row_strip_w = if self.row_labels.is_some() { 72.0 } else { 0.0 };
        let pad = 8.0_f32;

        let grid_w = (total_w - row_strip_w - 2.0 * pad - self.gap * (self.cols.saturating_sub(1) as f32))
            .max(self.cols.max(1) as f32 * 24.0);
        let grid_h = (total_h
            - title_h
            - col_strip_h
            - 2.0 * pad
            - self.gap * (self.rows.saturating_sub(1) as f32))
            .max(self.rows.max(1) as f32 * 24.0);
        let cell_w = grid_w / self.cols.max(1) as f32;
        let cell_h = grid_h / self.rows.max(1) as f32;
        (title_h, col_strip_h, row_strip_w, pad, cell_w, cell_h)
    }

    /// Return structured accessibility metadata summarizing all facet cells.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let mut datum_count = 0usize;
        let mut labels = Vec::new();
        for p in &self.placements {
            match &p.source {
                FacetCellSource::Express { summary, .. } => {
                    datum_count += summary.datum_count;
                    labels.push(format!("({}, {}): {}", p.row, p.col, summary.chart_type));
                }
                FacetCellSource::RawElement { .. } => {
                    labels.push(format!("({}, {}): chart", p.row, p.col));
                }
            }
        }
        let name = self.title.as_deref().unwrap_or("Facet grid");
        ChartAccessibilitySummary {
            chart_type: "facet_grid",
            title: self.title.clone(),
            series_count: self.placements.len(),
            datum_count,
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: labels,
            description: format!(
                "{name}: {}x{} small-multiples facet grid containing {} populated panels.",
                self.rows,
                self.cols,
                self.placements.len()
            ),
        }
    }

    /// Export deterministic SVG with explicit error reporting when invalid.
    pub fn try_to_svg(&self) -> Result<String, ChartError> {
        self.validate_grid()?;
        Ok(self.to_svg())
    }

    /// Export deterministic tiled `<svg>` with `<g transform="translate(x, y)">` sub-charts.
    pub fn to_svg(&self) -> String {
        let (total_w, total_h) = resolved_chart_dimensions(self.chart_size);
        let opts = StaticSvgOptions::new(total_w.max(60.0), total_h.max(60.0));
        let (title_h, col_strip_h, row_strip_w, pad, cell_w, cell_h) =
            self.cell_metrics(opts.width, opts.height);

        let mut svg = svg_header(opts);
        draw_svg_title(&mut svg, self.title.as_deref(), opts.width);
        svg.push_str("<g class=\"gpui-px-facet-grid\">\n");

        // Column strip headers
        if let Some(ref col_lbls) = self.col_labels {
            for (c, lbl) in col_lbls.iter().enumerate().take(self.cols) {
                let x = pad + c as f32 * (cell_w + self.gap);
                let y = title_h + 2.0;
                let _ = writeln!(
                    svg,
                    "<rect class=\"gpui-px-facet-strip\" x=\"{x:.2}\" y=\"{y:.2}\" width=\"{cell_w:.2}\" height=\"{:.2}\" rx=\"3\" fill=\"#e2e8f0\"/>",
                    col_strip_h - 4.0
                );
                let _ = writeln!(
                    svg,
                    "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"middle\" dominant-baseline=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"11\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
                    x + cell_w * 0.5,
                    y + (col_strip_h - 4.0) * 0.5,
                    escape_xml(lbl)
                );
            }
        }

        // Row strip headers
        if let Some(ref row_lbls) = self.row_labels {
            for (r, lbl) in row_lbls.iter().enumerate().take(self.rows) {
                let x = opts.width - row_strip_w - pad + 4.0;
                let y = title_h + col_strip_h + pad + r as f32 * (cell_h + self.gap);
                let strip_w = (row_strip_w - 6.0).max(16.0);
                let _ = writeln!(
                    svg,
                    "<rect class=\"gpui-px-facet-strip\" x=\"{x:.2}\" y=\"{y:.2}\" width=\"{strip_w:.2}\" height=\"{cell_h:.2}\" rx=\"3\" fill=\"#e2e8f0\"/>"
                );
                let _ = writeln!(
                    svg,
                    "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"middle\" dominant-baseline=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"11\" font-weight=\"600\" fill=\"#1e293b\">{}</text>",
                    x + strip_w * 0.5,
                    y + cell_h * 0.5,
                    escape_xml(lbl)
                );
            }
        }

        // Facet cells
        for r in 0..self.rows {
            for c in 0..self.cols {
                let cx = pad + c as f32 * (cell_w + self.gap);
                let cy = title_h + col_strip_h + pad + r as f32 * (cell_h + self.gap);
                let _ = writeln!(
                    svg,
                    "<g class=\"gpui-px-facet-cell\" data-row=\"{r}\" data-col=\"{c}\" transform=\"translate({cx:.2},{cy:.2})\">"
                );
                let _ = writeln!(
                    svg,
                    "<rect width=\"{cell_w:.2}\" height=\"{cell_h:.2}\" fill=\"#f8fafc\" stroke=\"#cbd5e1\" stroke-width=\"1\" rx=\"4\"/>"
                );
                if let Some(p) = self.placements.iter().find(|p| p.row == r && p.col == c) {
                    let inner_svg = match &p.source {
                        FacetCellSource::Express { svg_fn, .. } => (svg_fn)(cell_w, cell_h),
                        FacetCellSource::RawElement { svg: s, .. } => s.clone(),
                    };
                    svg.push_str(&strip_outer_svg_tag(&inner_svg));
                }
                svg.push_str("</g>\n");
            }
        }

        svg.push_str("</g>\n</svg>\n");
        svg
    }
}

impl gpui::RenderOnce for FacetGrid {
    fn render(self, _window: &mut gpui::Window, _cx: &mut gpui::App) -> impl IntoElement {
        let design = self.design.clone().unwrap_or_else(default_design);
        let (total_w, total_h) = resolved_chart_dimensions(self.chart_size);
        let (title_h, col_strip_h, row_strip_w, pad, cell_w, cell_h) =
            self.cell_metrics(total_w, total_h);

        let mut root = apply_chart_size(div(), self.chart_size)
            .flex()
            .flex_col()
            .p(px(pad))
            .bg(hsla(0.0, 0.0, 1.0, 1.0));

        if let Some(title) = &self.title {
            let cfg = GlyphTextConfig::horizontal(
                design.typography.large_size.max(DEFAULT_TITLE_FONT_SIZE),
                self.theme.title_color,
            );
            root = root.child(
                div()
                    .w_full()
                    .h(px(title_h))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(render_glyph_text(title, &cfg)),
            );
        }

        if let Some(col_lbls) = &self.col_labels {
            let strip_cfg = GlyphTextConfig::horizontal(11.0, hsla(0.0, 0.0, 0.15, 1.0));
            let mut strip_row = div()
                .flex()
                .flex_row()
                .gap(px(self.gap))
                .h(px(col_strip_h));
            for lbl in col_lbls.iter().take(self.cols) {
                strip_row = strip_row.child(
                    div()
                        .w(px(cell_w))
                        .h(px(col_strip_h - 4.0))
                        .rounded(px(3.0))
                        .bg(hsla(214.0 / 360.0, 0.32, 0.91, 1.0))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(render_glyph_text(lbl, &strip_cfg)),
                );
            }
            root = root.child(strip_row);
        }

        let mut rows_col = div().flex().flex_col().gap(px(self.gap));
        let strip_cfg = GlyphTextConfig::horizontal(11.0, hsla(0.0, 0.0, 0.15, 1.0));

        for r in 0..self.rows {
            let mut row_el = div().flex().flex_row().items_center().gap(px(self.gap));
            for c in 0..self.cols {
                let mut cell_box = div()
                    .id(gpui::ElementId::NamedInteger(
                        gpui::SharedString::new_static("gpui-px-facet-cell"),
                        (r * self.cols + c) as u64,
                    ))
                    .w(px(cell_w))
                    .h(px(cell_h))
                    .relative()
                    .overflow_hidden()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(hsla(214.0 / 360.0, 0.25, 0.84, 1.0));
                if let Some(p) = self.placements.iter().find(|p| p.row == r && p.col == c) {
                    match &p.source {
                        FacetCellSource::Express { render_fn, .. } => {
                            cell_box = cell_box.child((render_fn)(cell_w, cell_h));
                        }
                        FacetCellSource::RawElement { element, .. } => {
                            if let Some(el) = element.borrow_mut().take() {
                                cell_box = cell_box.child(el);
                            }
                        }
                    }
                }
                row_el = row_el.child(cell_box);
            }

            if let Some(row_lbls) = &self.row_labels
                && let Some(lbl) = row_lbls.get(r)
            {
                row_el = row_el.child(
                    div()
                        .w(px((row_strip_w - 6.0).max(16.0)))
                        .h(px(cell_h))
                        .rounded(px(3.0))
                        .bg(hsla(214.0 / 360.0, 0.32, 0.91, 1.0))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(render_glyph_text(lbl, &strip_cfg)),
                );
            }
            rows_col = rows_col.child(row_el);
        }

        root.child(rows_col)
    }
}

fn strip_outer_svg_tag(svg: &str) -> String {
    let trimmed = svg.trim();
    let after_open = if let Some(start) = trimmed.find("<svg")
        && let Some(gt) = trimmed[start..].find('>')
    {
        &trimmed[start + gt + 1..]
    } else {
        trimmed
    };
    let body = if let Some(end) = after_open.rfind("</svg>") {
        &after_open[..end]
    } else {
        after_open
    };
    body.to_string()
}
