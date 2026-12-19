//! 2D spatial aggregation chart builders: `hexbin`, `density_contour`, and `voronoi`.

use super::common::{
    DrawPrimitive, ExpressStyle, LegendEntry, PlotBox, PreparedExpressChart, d3_color_to_u32,
    darken_u32, emit_cartesian_axes, impl_express_builder_methods, impl_express_chart,
    palette_color,
};
use crate::colorbar::Colorbar;
use crate::error::ChartError;
use crate::{
     ColorRange, ColorScale, ChartAccessibilitySummary, DEFAULT_COLOR, DEFAULT_PADDING_FRACTION,
    ScaleType, extent_padded, format_range, validate_data_array, validate_data_length,
};
use d3rs::contour::{ContourGenerator, DensityEstimator, KernelType};
use d3rs::delaunay::Delaunay;
use d3rs::hexbin::Hexbin;
use gpui::IntoElement;
use std::f64::consts::FRAC_PI_3;
use std::sync::Arc;

/// Type alias for `d3rs::hexbin::Hexbin` matching D3 generator naming.
pub type HexbinGenerator<T> = Hexbin<T>;

// ---------------------------------------------------------------------------
// 1. Hexbin Chart
// ---------------------------------------------------------------------------

/// Aggregation mode for [`HexbinBuilder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HexbinAggregation {
    /// Count of points falling inside each hexagonal bin.
    #[default]
    Count,
    /// Sum of point weights inside each hexagonal bin.
    Sum,
    /// Arithmetic mean of point weights inside each hexagonal bin.
    Mean,
}

/// Fluent Plotly Express-style builder for 2D hexagonal binning plots.
#[derive(Clone)]
pub struct HexbinBuilder {
    x: Arc<[f64]>,
    y: Arc<[f64]>,
    weights: Option<Arc<[f64]>>,
    aggregation: Option<HexbinAggregation>,
    radius: f64,
    color_scale: ColorScale,
    show_colorbar: bool,
    style: ExpressStyle,
}

/// Built, validated hexbin chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct HexbinChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(HexbinBuilder);
impl_express_chart!(HexbinChart);

/// Create a 2D hexagonal binning chart builder from `(x, y)` point arrays.
#[track_caller]
pub fn hexbin(x: &[f64], y: &[f64]) -> HexbinBuilder {
    HexbinBuilder {
        x: Arc::from(x),
        y: Arc::from(y),
        weights: None,
        aggregation: None,
        radius: 18.0,
        color_scale: ColorScale::Viridis,
        show_colorbar: true,
        style: ExpressStyle::with_defaults(0.90, false),
    }
}

impl HexbinBuilder {
    /// Set hexagon circumradius in plot pixels (`> 0.0`, default `18.0`).
    pub fn radius(mut self, radius: f64) -> Self {
        self.radius = radius;
        self
    }

    /// Set color ramp used to shade non-empty hex cells.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggle vertical colorbar legend on the right side of the plot (default `true`).
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Supply per-point scalar weights aggregated per hex bin (defaults to `Sum` aggregation).
    pub fn weights(mut self, weights: &[f64]) -> Self {
        self.weights = Some(Arc::from(weights));
        if self.aggregation.is_none() {
            self.aggregation = Some(HexbinAggregation::Sum);
        }
        self
    }

    /// Override bin aggregation rule (`Count`, `Sum`, `Mean`).
    pub fn aggregation(mut self, agg: HexbinAggregation) -> Self {
        self.aggregation = Some(agg);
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

    /// Return structured accessibility metadata for this hexbin chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "hexbin",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.x.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec!["Hexbins".to_string()],
            description: "Invalid or empty hexbin chart".to_string(),
        }
    }

    /// Validate `(x, y)` coordinates, run `d3rs::hexbin::Hexbin`, and build [`HexbinChart`].
    pub fn build(self) -> Result<HexbinChart, ChartError> {
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        if let Some(ref w) = self.weights {
            validate_data_array(w, "weights")?;
            validate_data_length(self.x.len(), w.len(), "x", "weights")?;
        }
        if !self.radius.is_finite() || self.radius <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "radius",
                reason: "hexbin radius must be finite and positive",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(self.show_colorbar)?;
        let x_domain = extent_padded(&self.x, DEFAULT_PADDING_FRACTION);
        let y_domain = extent_padded(&self.y, DEFAULT_PADDING_FRACTION);
        let pbox = PlotBox::from_plot_size(
            plot_w,
            plot_h,
            self.style.x_label.is_some(),
            self.style.y_label.is_some(),
            false,
        );

        let mut prims = Vec::new();
        emit_cartesian_axes(
            &mut prims,
            pbox,
            Some(x_domain),
            None,
            Some(y_domain),
            None,
            self.style.x_label.as_deref(),
            self.style.y_label.as_deref(),
            self.style.show_grid,
        );

        let pts: Vec<(f64, f64, f64)> = (0..self.x.len())
            .map(|i| {
                let px_x = pbox.map_x(self.x[i], x_domain);
                let px_y = pbox.map_y(self.y[i], y_domain);
                let w = self.weights.as_ref().map_or(1.0, |ws| ws[i]);
                (px_x, px_y, w)
            })
            .collect();

        let hex = Hexbin::with_accessors(|p: &(f64, f64, f64)| p.0, |p: &(f64, f64, f64)| p.1)
            .radius(self.radius)
            .extent(pbox.left, pbox.top, pbox.right, pbox.bottom);
        let bins = hex.try_bin(pts).map_err(|_| ChartError::InvalidData {
            field: "radius",
            reason: "hexbin configuration failed validation",
        })?;

        let agg = self.aggregation.unwrap_or({
            if self.weights.is_some() {
                HexbinAggregation::Sum
            } else {
                HexbinAggregation::Count
            }
        });

        let bin_values: Vec<f64> = bins
            .iter()
            .map(|b| match agg {
                HexbinAggregation::Count => b.len() as f64,
                HexbinAggregation::Sum => b.points.iter().map(|p| p.2).sum::<f64>(),
                HexbinAggregation::Mean => {
                    if b.is_empty() {
                        0.0
                    } else {
                        b.points.iter().map(|p| p.2).sum::<f64>() / b.len() as f64
                    }
                }
            })
            .collect();

        let v_min = bin_values
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let v_max = bin_values
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let (c_lo, c_hi) = if v_min <= v_max && v_min.is_finite() && v_max.is_finite() {
            if (v_max - v_min).abs() <= f64::EPSILON {
                (0.0_f64.min(v_min), v_max.max(1.0))
            } else {
                (v_min, v_max)
            }
        } else {
            (0.0, 1.0)
        };

        let draw_r = (self.radius - 0.5).max(1.0);
        for (bin, &val) in bins.iter().zip(bin_values.iter()) {
            let t = ((val - c_lo) / (c_hi - c_lo).max(1e-12)).clamp(0.0, 1.0);
            let color = d3_color_to_u32(self.color_scale.map(t));
            let verts: Vec<(f64, f64)> = (0..6_u32)
                .map(|k| {
                    let ang = f64::from(k) * FRAC_PI_3;
                    (bin.x + draw_r * ang.sin(), bin.y - draw_r * ang.cos())
                })
                .collect();
            prims.push(DrawPrimitive::Polyline {
                points: verts,
                closed: true,
                fill: Some((color, self.style.opacity)),
                stroke: Some((0xffffff, 0.8, 0.85)),
                title: Some(format!("Hexbin ({} pts): {val:.3}", bin.len())),
            });
        }

        let cb_label = match agg {
            HexbinAggregation::Count => "Count",
            HexbinAggregation::Sum => "Weight sum",
            HexbinAggregation::Mean => "Mean weight",
        };
        let colorbar = self.show_colorbar.then(|| {
            Colorbar::new(cb_label)
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: c_lo,
                    max: c_hi,
                })
        });

        let value_range = if bins.is_empty() {
            None
        } else {
            Some([v_min, v_max])
        };
        let name = self.style.title.as_deref().unwrap_or("Hexbin chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "hexbin",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.x.len(),
            x_range: Some([x_domain.0, x_domain.1]),
            y_range: Some([y_domain.0, y_domain.1]),
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec![format!("{} hex bins", bins.len())],
            description: format!(
                "{name}: hexbin chart aggregating {} points into {} hexagonal cells (radius {:.1}px). {}.",
                self.x.len(),
                bins.len(),
                self.radius,
                format_range(cb_label, value_range)
            ),
        };

        Ok(HexbinChart {
            prepared: PreparedExpressChart {
                chart_class: "hexbin",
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
// 2. 2D KDE Density Contour Chart
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for 2D KDE density contours and filled isobands.
#[derive(Clone)]
pub struct DensityContourBuilder {
    x: Arc<[f64]>,
    y: Arc<[f64]>,
    bandwidth: Option<f64>,
    threshold_count: usize,
    grid_width: usize,
    grid_height: usize,
    kernel: KernelType,
    filled: bool,
    show_points: bool,
    point_color: u32,
    point_radius: f32,
    color_scale: ColorScale,
    show_colorbar: bool,
    style: ExpressStyle,
}

/// Built, validated 2D KDE density contour chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct DensityContourChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(DensityContourBuilder);
impl_express_chart!(DensityContourChart);

/// Create a 2D kernel-density contour chart builder from `(x, y)` coordinates.
#[track_caller]
pub fn density_contour(x: &[f64], y: &[f64]) -> DensityContourBuilder {
    DensityContourBuilder {
        x: Arc::from(x),
        y: Arc::from(y),
        bandwidth: None,
        threshold_count: 8,
        grid_width: 64,
        grid_height: 64,
        kernel: KernelType::Gaussian,
        filled: true,
        show_points: false,
        point_color: 0x0f172a,
        point_radius: 2.5,
        color_scale: ColorScale::Viridis,
        show_colorbar: true,
        style: ExpressStyle::with_defaults(0.80, false),
    }
}

impl DensityContourBuilder {
    /// Set 2D KDE smoothing bandwidth (`> 0.0`, in data units).
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = Some(bandwidth);
        self
    }

    /// Set number of contour threshold levels (`>= 1`, default `8`).
    pub fn thresholds(mut self, count: usize) -> Self {
        self.threshold_count = count;
        self
    }

    /// Set evaluation grid dimensions `(width, height)` (`>= 2`, default `(64, 64)`).
    pub fn grid_size(mut self, width: usize, height: usize) -> Self {
        self.grid_width = width;
        self.grid_height = height;
        self
    }

    /// Select KDE kernel (`Gaussian` or `Epanechnikov`).
    pub fn kernel(mut self, kernel: KernelType) -> Self {
        self.kernel = kernel;
        self
    }

    /// Toggle filled contour bands (`true`, default) vs stroked contour isolines (`false`).
    pub fn filled(mut self, filled: bool) -> Self {
        self.filled = filled;
        self
    }

    /// Overlay raw `(x, y)` scatter points on top of the density contours.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Set overlaid scatter point color (`0xRRGGBB`).
    pub fn point_color(mut self, color: u32) -> Self {
        self.point_color = color;
        self
    }

    /// Set overlaid scatter point radius in pixels.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius.max(0.5);
        self
    }

    /// Set contour color ramp (`ColorScale`).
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

    /// Return structured accessibility metadata for this 2D density contour chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "density_contour",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.x.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec!["2D KDE".to_string()],
            description: "Invalid or empty density contour chart".to_string(),
        }
    }

    /// Validate points, run `d3rs::contour::DensityEstimator`, and build [`DensityContourChart`].
    pub fn build(self) -> Result<DensityContourChart, ChartError> {
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        if self.threshold_count == 0 {
            return Err(ChartError::InvalidData {
                field: "thresholds",
                reason: "density_contour thresholds count must be at least 1",
            });
        }
        if self.grid_width < 2 || self.grid_height < 2 {
            return Err(ChartError::InvalidData {
                field: "grid_size",
                reason: "density_contour grid dimensions must be at least 2x2",
            });
        }
        if let Some(bw) = self.bandwidth
            && (!bw.is_finite() || bw <= 0.0)
        {
            return Err(ChartError::InvalidData {
                field: "bandwidth",
                reason: "density_contour bandwidth must be finite and positive",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(self.show_colorbar)?;
        let x_domain = extent_padded(&self.x, DEFAULT_PADDING_FRACTION * 3.0);
        let y_domain = extent_padded(&self.y, DEFAULT_PADDING_FRACTION * 3.0);

        // Normalize points to [0, 1] x [0, 1] so isotropic KDE bandwidth works cleanly even on
        // wildly different X vs Y magnitudes, while preserving user-provided data-space bandwidth.
        let x_span = (x_domain.1 - x_domain.0).max(1e-9);
        let y_span = (y_domain.1 - y_domain.0).max(1e-9);
        let norm_bw = match self.bandwidth {
            Some(bw) => (bw / x_span.hypot(y_span) * std::f64::consts::SQRT_2).clamp(0.015, 2.0),
            None => (0.16 * (self.x.len().max(1) as f64).powf(-1.0 / 6.0)).clamp(0.04, 0.30),
        };

        let norm_points: Vec<(f64, f64)> = self
            .x
            .iter()
            .zip(self.y.iter())
            .map(|(&vx, &vy)| ((vx - x_domain.0) / x_span, (vy - y_domain.0) / y_span))
            .collect();

        let estimator = DensityEstimator::new()
            .size(self.grid_width, self.grid_height)
            .x(0.0, 1.0)
            .y(0.0, 1.0)
            .bandwidth(norm_bw)
            .kernel(self.kernel);

        let grid = estimator
            .try_estimate(&norm_points)
            .map_err(|_| ChartError::InvalidData {
                field: "bandwidth",
                reason: "density estimation failed configuration validation",
            })?;

        let max_density = grid.iter().copied().fold(0.0_f64, f64::max);
        let safe_max = if max_density > 0.0 { max_density } else { 1.0 };

        let pbox = PlotBox::from_plot_size(
            plot_w,
            plot_h,
            self.style.x_label.is_some(),
            self.style.y_label.is_some(),
            false,
        );

        let mut prims = Vec::new();
        emit_cartesian_axes(
            &mut prims,
            pbox,
            Some(x_domain),
            None,
            Some(y_domain),
            None,
            self.style.x_label.as_deref(),
            self.style.y_label.as_deref(),
            self.style.show_grid,
        );

        let map_norm_pt = |(nx, ny): (f64, f64)| -> (f64, f64) {
            (
                pbox.left + nx * pbox.width(),
                pbox.bottom - ny * pbox.height(),
            )
        };

        if self.filled {
            let mut levels = Vec::with_capacity(self.threshold_count + 1);
            for k in 1..=self.threshold_count {
                levels.push(safe_max * (k as f64 / (self.threshold_count + 1) as f64));
            }
            levels.push(safe_max * 1.05);

            let cgen = ContourGenerator::new(self.grid_width, self.grid_height)
                .x(0.0, 1.0)
                .y(0.0, 1.0);
            let bands = cgen.contour_bands(&grid, &levels);
            for band in &bands {
                let rings: Vec<Vec<(f64, f64)>> = band
                    .polygons
                    .iter()
                    .filter(|r| r.points.len() >= 3)
                    .map(|r| r.points.iter().map(|p| map_norm_pt((p.x, p.y))).collect())
                    .collect();
                if rings.is_empty() {
                    continue;
                }
                let t = (band.mid_value() / safe_max).clamp(0.0, 1.0);
                let fill_c = d3_color_to_u32(self.color_scale.map(t));
                let stroke_c = darken_u32(fill_c, 0.80);
                prims.push(DrawPrimitive::PolygonRings {
                    rings,
                    even_odd: true,
                    fill: Some((fill_c, self.style.opacity)),
                    stroke: Some((stroke_c, 0.75, 0.75)),
                    title: Some(format!(
                        "Density [{:.4}, {:.4}]",
                        band.lower, band.upper
                    )),
                });
            }
        } else {
            let levels: Vec<f64> = (1..=self.threshold_count)
                .map(|k| safe_max * (k as f64 / (self.threshold_count + 1) as f64))
                .collect();
            let contours = estimator.contours_from_grid(&grid, &levels);
            for c in &contours {
                let t = (c.value / safe_max).clamp(0.0, 1.0);
                let stroke_c = d3_color_to_u32(self.color_scale.map(t));
                for ring in &c.coordinates {
                    if ring.points.len() < 2 {
                        continue;
                    }
                    let pts: Vec<(f64, f64)> = ring
                        .points
                        .iter()
                        .map(|p| map_norm_pt((p.x, p.y)))
                        .collect();
                    prims.push(DrawPrimitive::Polyline {
                        points: pts,
                        closed: ring.is_closed(),
                        fill: None,
                        stroke: Some((stroke_c, 1.6, 0.95)),
                        title: Some(format!("Density level {:.4}", c.value)),
                    });
                }
            }
        }

        if self.show_points {
            for &(nx, ny) in &norm_points {
                let (sx, sy) = map_norm_pt((nx, ny));
                prims.push(DrawPrimitive::Circle {
                    cx: sx,
                    cy: sy,
                    r: f64::from(self.point_radius),
                    fill: Some((self.point_color, 0.75)),
                    stroke: Some((0xffffff, 0.6, 0.8)),
                    title: None,
                });
            }
        }

        let colorbar = self.show_colorbar.then(|| {
            Colorbar::new("Density")
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: 0.0,
                    max: safe_max,
                })
        });

        let value_range = Some([0.0, max_density]);
        let name = self
            .style
            .title
            .as_deref()
            .unwrap_or("Density contour chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "density_contour",
            title: self.style.title.clone(),
            series_count: 1 + usize::from(self.show_points),
            datum_count: self.x.len(),
            x_range: Some([x_domain.0, x_domain.1]),
            y_range: Some([y_domain.0, y_domain.1]),
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec![format!("{} contour levels", self.threshold_count)],
            description: format!(
                "{name}: 2D {} density contour chart over {} points ({} levels). {}.",
                if self.filled { "filled" } else { "line" },
                self.x.len(),
                self.threshold_count,
                format_range("Density", value_range)
            ),
        };

        Ok(DensityContourChart {
            prepared: PreparedExpressChart {
                chart_class: "density-contour",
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
// 3. Voronoi & Delaunay Chart
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for clipped 2D Voronoi tessellations & Delaunay meshes.
#[derive(Clone)]
pub struct VoronoiBuilder {
    x: Arc<[f64]>,
    y: Arc<[f64]>,
    values: Option<Arc<[f64]>>,
    color_scale: ColorScale,
    show_colorbar: bool,
    show_delaunay: bool,
    show_points: bool,
    point_color: u32,
    style: ExpressStyle,
}

/// Built, validated Voronoi tessellation chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct VoronoiChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(VoronoiBuilder);
impl_express_chart!(VoronoiChart);

/// Create a Voronoi tessellation chart builder from `(x, y)` seed points.
#[track_caller]
pub fn voronoi(x: &[f64], y: &[f64]) -> VoronoiBuilder {
    VoronoiBuilder {
        x: Arc::from(x),
        y: Arc::from(y),
        values: None,
        color_scale: ColorScale::Viridis,
        show_colorbar: false,
        show_delaunay: false,
        show_points: true,
        point_color: 0x0f172a,
        style: ExpressStyle::with_defaults(0.68, false),
    }
}

impl VoronoiBuilder {
    /// Color Voronoi cells continuously from per-seed scalar values via [`ColorScale`].
    pub fn values(mut self, values: &[f64]) -> Self {
        self.values = Some(Arc::from(values));
        self.show_colorbar = true;
        self
    }

    /// Set [`ColorScale`] for scalar cell coloring.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggle colorbar legend when scalar `.values(...)` are supplied.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Overlay dual Delaunay triangulation edges across seed points.
    pub fn show_delaunay(mut self, show: bool) -> Self {
        self.show_delaunay = show;
        self
    }

    /// Toggle seed point markers (default `true`).
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Set seed marker color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.point_color = color;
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

    /// Return structured accessibility metadata for this Voronoi chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "voronoi",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.x.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec!["Voronoi cells".to_string()],
            description: "Invalid or empty Voronoi chart".to_string(),
        }
    }

    /// Validate seed coordinates, compute `d3rs::delaunay::{Delaunay, Voronoi}`, and build [`VoronoiChart`].
    pub fn build(self) -> Result<VoronoiChart, ChartError> {
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        if let Some(ref vals) = self.values {
            validate_data_array(vals, "values")?;
            validate_data_length(self.x.len(), vals.len(), "x", "values")?;
        }

        let has_cb = self.show_colorbar && self.values.is_some();
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(has_cb)?;
        let x_domain = extent_padded(&self.x, DEFAULT_PADDING_FRACTION * 2.0);
        let y_domain = extent_padded(&self.y, DEFAULT_PADDING_FRACTION * 2.0);

        let pbox = PlotBox::from_plot_size(
            plot_w,
            plot_h,
            self.style.x_label.is_some(),
            self.style.y_label.is_some(),
            false,
        );

        let mut prims = Vec::new();
        emit_cartesian_axes(
            &mut prims,
            pbox,
            Some(x_domain),
            None,
            Some(y_domain),
            None,
            self.style.x_label.as_deref(),
            self.style.y_label.as_deref(),
            self.style.show_grid,
        );

        let screen_pts: Vec<(f64, f64)> = self
            .x
            .iter()
            .zip(self.y.iter())
            .map(|(&vx, &vy)| (pbox.map_x(vx, x_domain), pbox.map_y(vy, y_domain)))
            .collect();

        let (v_lo, v_hi) = if let Some(ref vals) = self.values {
            let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if (hi - lo).abs() <= f64::EPSILON {
                (lo - 0.5, hi + 0.5)
            } else {
                (lo, hi)
            }
        } else {
            (0.0, 1.0)
        };

        let mut cell_count = 0usize;
        if screen_pts.len() == 1 {
            cell_count = 1;
            let fill_c = if let Some(ref vals) = self.values {
                let t = ((vals[0] - v_lo) / (v_hi - v_lo).max(1e-12)).clamp(0.0, 1.0);
                d3_color_to_u32(self.color_scale.map(t))
            } else {
                DEFAULT_COLOR
            };
            prims.push(DrawPrimitive::Polyline {
                points: vec![
                    (pbox.left, pbox.top),
                    (pbox.right, pbox.top),
                    (pbox.right, pbox.bottom),
                    (pbox.left, pbox.bottom),
                ],
                closed: true,
                fill: Some((fill_c, self.style.opacity)),
                stroke: Some((0x334155, 1.2, 0.9)),
                title: Some("Cell 0".to_string()),
            });
        } else {
            let delaunay =
                Delaunay::try_new(&screen_pts).map_err(|_| ChartError::InvalidData {
                    field: "x",
                    reason: "Delaunay triangulation failed validation",
                })?;
            let vor = delaunay
                .try_voronoi(Some([pbox.left, pbox.top, pbox.right, pbox.bottom]))
                .map_err(|_| ChartError::InvalidData {
                    field: "bounds",
                    reason: "Voronoi clipping bounds failed validation",
                })?;

            for (idx, poly) in vor.indexed_cell_polygons() {
                if poly.len() < 3 {
                    continue;
                }
                cell_count += 1;
                let fill_c = if let Some(ref vals) = self.values {
                    let t = ((vals[idx] - v_lo) / (v_hi - v_lo).max(1e-12)).clamp(0.0, 1.0);
                    d3_color_to_u32(self.color_scale.map(t))
                } else {
                    palette_color(None, idx)
                };
                let title = if let Some(ref vals) = self.values {
                    format!("Cell {idx}: {:.3}", vals[idx])
                } else {
                    format!("Cell {idx} ({:.2}, {:.2})", self.x[idx], self.y[idx])
                };
                prims.push(DrawPrimitive::Polyline {
                    points: poly,
                    closed: true,
                    fill: Some((fill_c, self.style.opacity)),
                    stroke: Some((0x334155, 1.0, 0.88)),
                    title: Some(title),
                });
            }

            if self.show_delaunay {
                for (a, b) in delaunay.edges() {
                    if let (Some(&(x0, y0)), Some(&(x1, y1))) =
                        (screen_pts.get(a), screen_pts.get(b))
                    {
                        prims.push(DrawPrimitive::Line {
                            x1: x0,
                            y1: y0,
                            x2: x1,
                            y2: y1,
                            stroke: (0x0f172a, 1.0, 0.55),
                            dash: Some([4.0, 3.0]),
                        });
                    }
                }
            }
        }

        if self.show_points {
            for (idx, &(sx, sy)) in screen_pts.iter().enumerate() {
                prims.push(DrawPrimitive::Circle {
                    cx: sx,
                    cy: sy,
                    r: 3.2,
                    fill: Some((self.point_color, 0.95)),
                    stroke: Some((0xffffff, 1.0, 0.95)),
                    title: Some(format!("Seed {idx}: ({:.2}, {:.2})", self.x[idx], self.y[idx])),
                });
            }
        }

        let value_range = self
            .values
            .as_ref()
            .and_then(|vals| crate::finite_range(vals.iter()));
        let colorbar = has_cb.then(|| {
            Colorbar::new("Value")
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: v_lo,
                    max: v_hi,
                })
        });

        let mut legend = Vec::new();
        if self.show_delaunay && self.style.show_legend {
            legend.push(LegendEntry {
                label: "Delaunay".to_string(),
                color: 0x0f172a,
            });
        }

        let name = self.style.title.as_deref().unwrap_or("Voronoi diagram");
        let summary = ChartAccessibilitySummary {
            chart_type: "voronoi",
            title: self.style.title.clone(),
            series_count: 1 + usize::from(self.show_delaunay),
            datum_count: self.x.len(),
            x_range: Some([x_domain.0, x_domain.1]),
            y_range: Some([y_domain.0, y_domain.1]),
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec![format!("{cell_count} Voronoi cells")],
            description: format!(
                "{name}: Voronoi tessellation of {} seed points ({cell_count} clipped cells{}). {}.",
                self.x.len(),
                if self.show_delaunay {
                    ", with Delaunay triangulation"
                } else {
                    ""
                },
                format_range("Cell value", value_range)
            ),
        };

        Ok(VoronoiChart {
            prepared: PreparedExpressChart {
                chart_class: "voronoi",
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
