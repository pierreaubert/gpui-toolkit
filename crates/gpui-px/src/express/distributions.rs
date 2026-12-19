//! Statistical distribution chart builders: `histogram`, `violin`, and `ridgeline`.

use super::common::{
    DrawPrimitive, ExpressStyle, LegendEntry, PlotBox, PreparedExpressChart, TextAnchor,
    d3_color_to_u32, darken_u32, emit_cartesian_axes, impl_express_builder_methods,
    impl_express_chart, palette_color,
};
use crate::error::ChartError;
use crate::{
    ChartAccessibilitySummary, ColorScale, DEFAULT_COLOR, DEFAULT_PADDING_FRACTION, ScaleType,
    extent_padded_iter, finite_range, finite_range_owned, format_range, validate_data_array,
    validate_data_length, validate_monotonic,
};
use d3rs::array::{BinGenerator, ThresholdStrategy, median, quantile};
use d3rs::contour::gaussian_kernel;
use gpui::IntoElement;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// 1. Histogram
// ---------------------------------------------------------------------------

/// Automatic bin-count threshold method (`d3-array`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThresholdMethod {
    /// Sturges' formula `ceil(log2(n) + 1)` (default).
    #[default]
    Sturges,
    /// Scott's normal reference rule `3.5 * sigma * n^(-1/3)`.
    Scott,
    /// Freedman–Diaconis IQR rule `2 * IQR * n^(-1/3)`.
    FreedmanDiaconis,
}

impl From<ThresholdMethod> for ThresholdStrategy {
    fn from(method: ThresholdMethod) -> Self {
        match method {
            ThresholdMethod::Sturges => ThresholdStrategy::Sturges,
            ThresholdMethod::Scott => ThresholdStrategy::Scott,
            ThresholdMethod::FreedmanDiaconis => ThresholdStrategy::FreedmanDiaconis,
        }
    }
}

/// Histogram bin height normalization mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistNorm {
    /// Raw observation count per bin.
    #[default]
    Count,
    /// Relative frequency (`count / total_count`), summing to `1.0`.
    Probability,
    /// Probability density (`count / (total_count * bin_width)`), integrating to `1.0`.
    Density,
    /// Empirical cumulative distribution (`running_count / total_count`) reaching `1.0`.
    Cumulative,
}

/// Multi-series bar layout mode for histograms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistMode {
    /// Semi-transparent overlaid bars sharing bin edges.
    #[default]
    Overlay,
    /// Vertically stacked bars per bin.
    Stacked,
}

#[derive(Clone)]
enum BinSpec {
    Method(ThresholdMethod),
    Count(usize),
    Edges(Vec<f64>),
}

#[derive(Clone)]
struct HistSeries {
    name: Option<String>,
    values: Arc<[f64]>,
    color: u32,
}

/// Fluent Plotly Express-style builder for 1D and multi-series histograms.
#[derive(Clone)]
pub struct HistogramBuilder {
    primary: HistSeries,
    extra_series: Vec<HistSeries>,
    bin_spec: BinSpec,
    norm: HistNorm,
    mode: HistMode,
    style: ExpressStyle,
}

/// Built, validated histogram chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct HistogramChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(HistogramBuilder);
impl_express_chart!(HistogramChart);

/// Create a histogram chart builder from a slice of continuous values.
#[track_caller]
pub fn histogram(values: &[f64]) -> HistogramBuilder {
    HistogramBuilder {
        primary: HistSeries {
            name: None,
            values: Arc::from(values),
            color: DEFAULT_COLOR,
        },
        extra_series: Vec::new(),
        bin_spec: BinSpec::Method(ThresholdMethod::Sturges),
        norm: HistNorm::Count,
        mode: HistMode::Overlay,
        style: ExpressStyle::with_defaults(0.78, true),
    }
}

impl HistogramBuilder {
    /// Set the primary series color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.primary.color = color;
        self
    }

    /// Set the primary series legend label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary.name = Some(label.into());
        self
    }

    /// Set the automatic bin-threshold selection rule.
    pub fn threshold_method(mut self, method: ThresholdMethod) -> Self {
        self.bin_spec = BinSpec::Method(method);
        self
    }

    /// Set an explicit number of equal-width bins.
    pub fn bins(mut self, count: usize) -> Self {
        self.bin_spec = BinSpec::Count(count);
        self
    }

    /// Set explicit monotonically increasing bin boundary edges.
    pub fn bin_edges(mut self, edges: &[f64]) -> Self {
        self.bin_spec = BinSpec::Edges(edges.to_vec());
        self
    }

    /// Set the histogram Y normalization mode (`Count`, `Probability`, `Density`, `Cumulative`).
    pub fn histnorm(mut self, norm: HistNorm) -> Self {
        self.norm = norm;
        self
    }

    /// Alias for [`Self::histnorm`].
    pub fn norm(self, norm: HistNorm) -> Self {
        self.histnorm(norm)
    }

    /// Set multi-series layout mode (`Overlay` or `Stacked`).
    pub fn barmode(mut self, mode: HistMode) -> Self {
        self.mode = mode;
        self
    }

    /// Toggle stacked multi-series histogram bars.
    pub fn stacked(mut self, stacked: bool) -> Self {
        self.mode = if stacked {
            HistMode::Stacked
        } else {
            HistMode::Overlay
        };
        self
    }

    /// Add an additional overlaid or stacked histogram series.
    pub fn add_series(mut self, name: impl Into<String>, values: &[f64], color: u32) -> Self {
        self.extra_series.push(HistSeries {
            name: Some(name.into()),
            values: Arc::from(values),
            color,
        });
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

    /// Return structured accessibility metadata for this histogram configuration.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        let x_range = finite_range(self.primary.values.iter());
        ChartAccessibilitySummary {
            chart_type: "histogram",
            title: self.style.title.clone(),
            series_count: 1 + self.extra_series.len(),
            datum_count: self.primary.values.len()
                + self.extra_series.iter().map(|s| s.values.len()).sum::<usize>(),
            x_range,
            y_range: None,
            value_range: None,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec!["Series 1".to_string()],
            description: "Invalid or empty histogram".to_string(),
        }
    }

    /// Validate data, compute `d3rs::array::BinGenerator` bins, and build [`HistogramChart`].
    pub fn build(self) -> Result<HistogramChart, ChartError> {
        validate_data_array(&self.primary.values, "values")?;
        for extra in &self.extra_series {
            validate_data_array(&extra.values, "series.values")?;
        }

        match &self.bin_spec {
            BinSpec::Count(0) => {
                return Err(ChartError::InvalidData {
                    field: "bins",
                    reason: "histogram bin count must be at least 1",
                });
            }
            BinSpec::Edges(edges) => {
                if edges.len() < 2 {
                    return Err(ChartError::InvalidData {
                        field: "bin_edges",
                        reason: "histogram bin_edges must contain at least 2 values",
                    });
                }
                validate_data_array(edges, "bin_edges")?;
                validate_monotonic(edges, "bin_edges")?;
            }
            _ => {}
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;

        let mut all_series = Vec::with_capacity(1 + self.extra_series.len());
        all_series.push(&self.primary);
        for s in &self.extra_series {
            all_series.push(s);
        }

        let mut combined: Vec<f64> = all_series
            .iter()
            .flat_map(|s| s.values.iter().copied())
            .collect();
        let (mut d_min, mut d_max) = combined
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| {
                (lo.min(v), hi.max(v))
            });
        if (d_max - d_min).abs() <= f64::EPSILON {
            d_min -= 0.5;
            d_max += 0.5;
            combined.push(d_min);
            combined.push(d_max);
        }

        // Determine shared bin edges using d3rs::array::BinGenerator.
        let edges: Vec<f64> = match &self.bin_spec {
            BinSpec::Edges(explicit) => explicit.clone(),
            BinSpec::Count(count) => {
                let bins = BinGenerator::<f64>::new()
                    .domain(d_min, d_max)
                    .thresholds_count(*count)
                    .generate(&combined);
                bins_to_edges(&bins, d_min, d_max)
            }
            BinSpec::Method(method) => {
                let bin_gen = match method {
                    ThresholdMethod::Sturges => BinGenerator::<f64>::new()
                        .domain(d_min, d_max)
                        .thresholds_sturges(),
                    ThresholdMethod::Scott => BinGenerator::<f64>::new()
                        .domain(d_min, d_max)
                        .thresholds_scott(),
                    ThresholdMethod::FreedmanDiaconis => BinGenerator::<f64>::new()
                        .domain(d_min, d_max)
                        .thresholds_freedman_diaconis(),
                };
                let bins = bin_gen.generate(&combined);
                bins_to_edges(&bins, d_min, d_max)
            }
        };

        let bin_count = (edges.len() - 1).max(1);
        let x_domain = (edges[0], *edges.last().unwrap_or(&(edges[0] + 1.0)));

        // Bin each series over shared edges and apply normalization.
        let mut series_heights: Vec<Vec<f64>> = Vec::with_capacity(all_series.len());
        for s in &all_series {
            let bins = BinGenerator::<f64>::new()
                .domain(x_domain.0, x_domain.1)
                .thresholds(edges.clone())
                .generate(&s.values);
            let n = s.values.len().max(1) as f64;
            let mut running = 0.0_f64;
            let mut heights = Vec::with_capacity(bin_count);
            for i in 0..bin_count {
                let count = bins.get(i).map_or(0, d3rs::array::Bin::len) as f64;
                let width = (edges[i + 1] - edges[i]).abs().max(1e-12);
                let h = match self.norm {
                    HistNorm::Count => count,
                    HistNorm::Probability => count / n,
                    HistNorm::Density => count / (n * width),
                    HistNorm::Cumulative => {
                        running += count / n;
                        running
                    }
                };
                heights.push(h);
            }
            series_heights.push(heights);
        }

        let max_y = if self.mode == HistMode::Stacked && all_series.len() > 1 {
            (0..bin_count)
                .map(|i| series_heights.iter().map(|sh| sh[i]).sum::<f64>())
                .fold(0.0_f64, f64::max)
        } else {
            series_heights
                .iter()
                .flat_map(|sh| sh.iter().copied())
                .fold(0.0_f64, f64::max)
        };
        let y_domain = (0.0, if max_y <= 0.0 { 1.0 } else { max_y * 1.08 });

        let has_legend = self.style.show_legend
            && (all_series.len() > 1 || self.primary.name.is_some());
        let pbox = PlotBox::from_plot_size(
            plot_w,
            plot_h,
            self.style.x_label.is_some(),
            true,
            has_legend,
        );

        let default_y_label = match self.norm {
            HistNorm::Count => "Count",
            HistNorm::Probability => "Probability",
            HistNorm::Density => "Density",
            HistNorm::Cumulative => "Cumulative Probability",
        };
        let y_label = self.style.y_label.as_deref().or(Some(default_y_label));

        let mut prims = Vec::new();
        emit_cartesian_axes(
            &mut prims,
            pbox,
            Some(x_domain),
            None,
            Some(y_domain),
            None,
            self.style.x_label.as_deref(),
            y_label,
            self.style.show_grid,
        );

        let mut bases = vec![0.0_f64; bin_count];
        let mut legend = Vec::new();
        let mut series_labels = Vec::new();
        let bar_alpha = if all_series.len() > 1 && self.mode == HistMode::Overlay {
            self.style.opacity.min(0.58)
        } else {
            self.style.opacity
        };

        for (s_idx, (s, heights)) in all_series.iter().zip(series_heights.iter()).enumerate() {
            let label = s
                .name
                .clone()
                .unwrap_or_else(|| format!("Series {}", s_idx + 1));
            series_labels.push(label.clone());
            if has_legend {
                legend.push(LegendEntry {
                    label: label.clone(),
                    color: s.color,
                });
            }
            let border = darken_u32(s.color, 0.72);
            for i in 0..bin_count {
                let h_val = heights[i];
                if h_val <= 0.0 {
                    continue;
                }
                let y0_val = if self.mode == HistMode::Stacked {
                    bases[i]
                } else {
                    0.0
                };
                let y1_val = y0_val + h_val;
                if self.mode == HistMode::Stacked {
                    bases[i] = y1_val;
                }
                let px0 = pbox.map_x(edges[i], x_domain) + 0.5;
                let px1 = (pbox.map_x(edges[i + 1], x_domain) - 0.5).max(px0 + 1.0);
                let py_top = pbox.map_y(y1_val, y_domain);
                let py_bot = pbox.map_y(y0_val, y_domain);
                prims.push(DrawPrimitive::Rect {
                    x: px0,
                    y: py_top,
                    w: px1 - px0,
                    h: (py_bot - py_top).max(1.0),
                    rx: 1.0,
                    fill: Some((s.color, bar_alpha)),
                    stroke: Some((border, 1.0, 0.9)),
                    title: Some(format!(
                        "{label} [{:.3}, {:.3}): {:.3}",
                        edges[i], edges[i + 1], h_val
                    )),
                });
            }
        }

        let total_points: usize = all_series.iter().map(|s| s.values.len()).sum();
        let name = self.style.title.as_deref().unwrap_or("Histogram");
        let value_range = Some([0.0, max_y]);
        let summary = ChartAccessibilitySummary {
            chart_type: "histogram",
            title: self.style.title.clone(),
            series_count: all_series.len(),
            datum_count: total_points,
            x_range: Some([x_domain.0, x_domain.1]),
            y_range: Some([y_domain.0, y_domain.1]),
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels,
            description: format!(
                "{name}: histogram with {} bins across {} series ({total_points} observations). {}.",
                bin_count,
                all_series.len(),
                format_range("Bin height", value_range)
            ),
        };

        Ok(HistogramChart {
            prepared: PreparedExpressChart {
                chart_class: "histogram",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: legend.into(),
                colorbar: None,
                summary,
            },
        })
    }
}

fn bins_to_edges(bins: &[d3rs::array::Bin<f64>], fallback_min: f64, fallback_max: f64) -> Vec<f64> {
    if bins.is_empty() {
        return vec![fallback_min, fallback_max];
    }
    let mut edges = Vec::with_capacity(bins.len() + 1);
    edges.push(bins[0].x0);
    for b in bins {
        let next = b.x1;
        if next > *edges.last().unwrap() {
            edges.push(next);
        }
    }
    if edges.len() < 2 {
        edges.push(edges[0] + 1.0);
    }
    edges
}

// ---------------------------------------------------------------------------
// Shared 1D Gaussian KDE helper (Silverman's rule of thumb)
// ---------------------------------------------------------------------------

fn silverman_bandwidth(samples: &[f64]) -> f64 {
    let n = samples.len();
    if n < 2 {
        return 1.0;
    }
    let mean = samples.iter().sum::<f64>() / n as f64;
    let var = samples
        .iter()
        .map(|&v| (v - mean) * (v - mean))
        .sum::<f64>()
        / (n - 1) as f64;
    let std_dev = var.sqrt();
    let mut scratch = samples.to_vec();
    let q1 = quantile(&mut scratch, 0.25).unwrap_or(mean);
    let q3 = quantile(&mut scratch, 0.75).unwrap_or(mean);
    let iqr_scale = (q3 - q1) / 1.34;
    let scale = if iqr_scale > 1e-12 && std_dev > 1e-12 {
        std_dev.min(iqr_scale)
    } else if std_dev > 1e-12 {
        std_dev
    } else {
        1.0
    };
    (1.06 * scale * (n as f64).powf(-0.2)).max(1e-6)
}

fn evaluate_kde_1d(samples: &[f64], grid: &[f64], bandwidth: f64) -> Vec<f64> {
    let inv_n = 1.0 / samples.len().max(1) as f64;
    grid.iter()
        .map(|&x| {
            samples
                .iter()
                .map(|&s| gaussian_kernel(x - s, bandwidth))
                .sum::<f64>()
                * inv_n
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 2. Violin Chart
// ---------------------------------------------------------------------------

/// Violin silhouette geometry mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViolinSide {
    /// Mirrored symmetric left + right KDE silhouette (default).
    #[default]
    Both,
    /// Left half-violin only.
    Left,
    /// Right half-violin only.
    Right,
}

/// Fluent Plotly Express-style builder for categorical Violin KDE plots.
#[derive(Clone)]
pub struct ViolinBuilder {
    categories: Vec<String>,
    groups: Vec<Vec<f64>>,
    bandwidth: Option<f64>,
    side: ViolinSide,
    show_box: bool,
    show_points: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    style: ExpressStyle,
}

/// Built, validated violin chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct ViolinChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(ViolinBuilder);
impl_express_chart!(ViolinChart);

/// Create a violin plot builder from category names and sample groups.
#[track_caller]
pub fn violin<S: AsRef<str>>(categories: &[S], groups: &[Vec<f64>]) -> ViolinBuilder {
    ViolinBuilder {
        categories: categories.iter().map(|s| s.as_ref().to_string()).collect(),
        groups: groups.to_vec(),
        bandwidth: None,
        side: ViolinSide::Both,
        show_box: true,
        show_points: false,
        colors: None,
        color_scale: None,
        style: ExpressStyle::with_defaults(0.72, false),
    }
}

impl ViolinBuilder {
    /// Override the Gaussian KDE bandwidth (`> 0.0`). When unset, Silverman's rule is used.
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = Some(bandwidth);
        self
    }

    /// Choose full mirrored silhouette (`Both`) or half-violin (`Left` / `Right`).
    pub fn side(mut self, side: ViolinSide) -> Self {
        self.side = side;
        self
    }

    /// Convenience toggle for right-side half-violins (`true` = `ViolinSide::Right`).
    pub fn half(mut self, half: bool) -> Self {
        self.side = if half {
            ViolinSide::Right
        } else {
            ViolinSide::Both
        };
        self
    }

    /// Toggle inner median + IQR mini-boxplot inside each violin (default `true`).
    pub fn show_box(mut self, show: bool) -> Self {
        self.show_box = show;
        self
    }

    /// Toggle deterministic jittered sample points inside each violin (default `false`).
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Set a single uniform color for all violins.
    pub fn color(mut self, color: u32) -> Self {
        self.colors = Some(vec![color]);
        self
    }

    /// Set custom categorical colors per violin.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Color violins sequentially from a [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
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

    /// Return structured accessibility metadata for this violin plot.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "violin",
            title: self.style.title.clone(),
            series_count: self.groups.len(),
            datum_count: self.groups.iter().map(Vec::len).sum(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: Some(ScaleType::Linear),
            series_labels: self.categories.clone(),
            description: "Invalid or empty violin chart".to_string(),
        }
    }

    /// Validate groups, compute 1D Gaussian KDE silhouettes + quantiles, and build [`ViolinChart`].
    pub fn build(self) -> Result<ViolinChart, ChartError> {
        if self.categories.is_empty() {
            return Err(ChartError::EmptyData {
                field: "categories",
            });
        }
        if self.groups.is_empty() {
            return Err(ChartError::EmptyData { field: "groups" });
        }
        validate_data_length(
            self.categories.len(),
            self.groups.len(),
            "categories",
            "groups",
        )?;
        for group in &self.groups {
            validate_data_array(group, "groups")?;
        }
        if let Some(bw) = self.bandwidth
            && (!bw.is_finite() || bw <= 0.0)
        {
            return Err(ChartError::InvalidData {
                field: "bandwidth",
                reason: "violin bandwidth must be finite and positive",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;
        let y_domain = extent_padded_iter(
            self.groups.iter().flat_map(|g| g.iter().copied()),
            DEFAULT_PADDING_FRACTION * 2.0,
        );

        let pbox = PlotBox::from_plot_size(
            plot_w,
            plot_h,
            self.style.x_label.is_some(),
            true,
            self.style.show_legend,
        );

        let mut prims = Vec::new();
        emit_cartesian_axes(
            &mut prims,
            pbox,
            None,
            Some(&self.categories),
            Some(y_domain),
            None,
            self.style.x_label.as_deref(),
            self.style.y_label.as_deref(),
            self.style.show_grid,
        );

        let k = self.groups.len();
        let slot_w = pbox.width() / k as f64;
        let max_half_w = (slot_w * 0.40).max(4.0);
        let grid_steps = 48usize;
        let y_grid: Vec<f64> = (0..grid_steps)
            .map(|i| y_domain.0 + (y_domain.1 - y_domain.0) * (i as f64 / (grid_steps - 1) as f64))
            .collect();

        let mut legend = Vec::new();

        for (idx, (cat, samples)) in self.categories.iter().zip(self.groups.iter()).enumerate() {
            let color = if let Some(scale) = &self.color_scale {
                let t = if k <= 1 {
                    0.5
                } else {
                    idx as f64 / (k - 1) as f64
                };
                d3_color_to_u32(scale.map(t))
            } else {
                palette_color(self.colors.as_deref(), idx)
            };
            let stroke_color = darken_u32(color, 0.68);
            if self.style.show_legend {
                legend.push(LegendEntry {
                    label: cat.clone(),
                    color,
                });
            }

            let bw = self
                .bandwidth
                .unwrap_or_else(|| silverman_bandwidth(samples));
            let densities = evaluate_kde_1d(samples, &y_grid, bw);
            let max_d = densities.iter().copied().fold(0.0_f64, f64::max).max(1e-12);

            let cx = pbox.left + (idx as f64 + 0.5) * slot_w;
            let mut poly = Vec::with_capacity(grid_steps * 2 + 2);

            // Right contour (bottom -> top)
            for (&yv, &d) in y_grid.iter().zip(densities.iter()) {
                let w = match self.side {
                    ViolinSide::Left => 0.0,
                    ViolinSide::Both | ViolinSide::Right => (d / max_d) * max_half_w,
                };
                poly.push((cx + w, pbox.map_y(yv, y_domain)));
            }
            // Left contour (top -> bottom)
            for (&yv, &d) in y_grid.iter().zip(densities.iter()).rev() {
                let w = match self.side {
                    ViolinSide::Right => 0.0,
                    ViolinSide::Both | ViolinSide::Left => (d / max_d) * max_half_w,
                };
                poly.push((cx - w, pbox.map_y(yv, y_domain)));
            }

            let mut sorted = samples.clone();
            let med = median(&mut sorted).unwrap_or(samples[0]);
            let q1 = quantile(&mut sorted, 0.25).unwrap_or(med);
            let q3 = quantile(&mut sorted, 0.75).unwrap_or(med);
            let iqr = q3 - q1;
            let lo_whisker = samples
                .iter()
                .copied()
                .filter(|&v| v >= q1 - 1.5 * iqr)
                .fold(q1, f64::min);
            let hi_whisker = samples
                .iter()
                .copied()
                .filter(|&v| v <= q3 + 1.5 * iqr)
                .fold(q3, f64::max);

            prims.push(DrawPrimitive::Polyline {
                points: poly,
                closed: true,
                fill: Some((color, self.style.opacity)),
                stroke: Some((stroke_color, 1.5, 0.95)),
                title: Some(format!("{cat}: median {med:.3}, IQR [{q1:.3}, {q3:.3}]")),
            });

            if self.show_box {
                let py_lo = pbox.map_y(lo_whisker, y_domain);
                let py_hi = pbox.map_y(hi_whisker, y_domain);
                let py_q1 = pbox.map_y(q1, y_domain);
                let py_q3 = pbox.map_y(q3, y_domain);
                let py_med = pbox.map_y(med, y_domain);
                let box_half = (max_half_w * 0.16).clamp(2.5, 6.0);
                let box_cx = match self.side {
                    ViolinSide::Both => cx,
                    ViolinSide::Left => cx - box_half * 0.6,
                    ViolinSide::Right => cx + box_half * 0.6,
                };
                prims.push(DrawPrimitive::Line {
                    x1: box_cx,
                    y1: py_hi,
                    x2: box_cx,
                    y2: py_lo,
                    stroke: (0x1e293b, 1.4, 0.9),
                    dash: None,
                });
                prims.push(DrawPrimitive::Rect {
                    x: box_cx - box_half,
                    y: py_q3.min(py_q1),
                    w: box_half * 2.0,
                    h: (py_q1 - py_q3).abs().max(2.0),
                    rx: 1.5,
                    fill: Some((0x1e293b, 0.88)),
                    stroke: None,
                    title: None,
                });
                prims.push(DrawPrimitive::Circle {
                    cx: box_cx,
                    cy: py_med,
                    r: (box_half * 0.65).max(2.2),
                    fill: Some((0xffffff, 1.0)),
                    stroke: Some((0x0f172a, 1.0, 1.0)),
                    title: Some(format!("{cat} median: {med:.3}")),
                });
            }

            if self.show_points {
                let jitter_w = (max_half_w * 0.32).max(2.0);
                for (s_i, &v) in samples.iter().enumerate() {
                    // Deterministic Weyl sequence jitter in [-1, 1]
                    let u = ((s_i as f64 * 0.618_033_988_75 + idx as f64 * 0.314_159).fract()
                        * 2.0)
                        - 1.0;
                    let jx = match self.side {
                        ViolinSide::Both => cx + u * jitter_w,
                        ViolinSide::Left => cx - u.abs() * jitter_w,
                        ViolinSide::Right => cx + u.abs() * jitter_w,
                    };
                    prims.push(DrawPrimitive::Circle {
                        cx: jx,
                        cy: pbox.map_y(v, y_domain),
                        r: 2.4,
                        fill: Some((stroke_color, 0.78)),
                        stroke: Some((0xffffff, 0.6, 0.85)),
                        title: None,
                    });
                }
            }
        }

        let datum_count: usize = self.groups.iter().map(Vec::len).sum();
        let value_range = finite_range_owned(self.groups.iter().flat_map(|g| g.iter().copied()));
        let name = self.style.title.as_deref().unwrap_or("Violin chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "violin",
            title: self.style.title.clone(),
            series_count: k,
            datum_count,
            x_range: None,
            y_range: Some([y_domain.0, y_domain.1]),
            value_range,
            x_scale: None,
            y_scale: Some(ScaleType::Linear),
            series_labels: self.categories,
            description: format!(
                "{name}: violin chart across {k} categories ({datum_count} samples). {}.",
                format_range("Sample", value_range)
            ),
        };

        Ok(ViolinChart {
            prepared: PreparedExpressChart {
                chart_class: "violin",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: legend.into(),
                colorbar: None,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 3. Ridgeline (Joyplot) Chart
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for vertically stacked overlapping KDE ridgeline charts.
#[derive(Clone)]
pub struct RidgelineBuilder {
    labels: Vec<String>,
    series: Vec<Vec<f64>>,
    overlap: f64,
    bandwidth: Option<f64>,
    color_scale: ColorScale,
    custom_colors: Option<Vec<u32>>,
    style: ExpressStyle,
}

/// Built, validated ridgeline chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct RidgelineChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(RidgelineBuilder);
impl_express_chart!(RidgelineChart);

/// Create a ridgeline (joyplot) chart builder from row labels and sample series.
#[track_caller]
pub fn ridgeline<S: AsRef<str>>(labels: &[S], series: &[Vec<f64>]) -> RidgelineBuilder {
    RidgelineBuilder {
        labels: labels.iter().map(|s| s.as_ref().to_string()).collect(),
        series: series.to_vec(),
        overlap: 0.65,
        bandwidth: None,
        color_scale: ColorScale::Viridis,
        custom_colors: None,
        style: ExpressStyle::with_defaults(0.80, false),
    }
}

impl RidgelineBuilder {
    /// Set vertical overlap factor between adjacent ridges (`>= 0.0`, default `0.65`).
    pub fn overlap(mut self, overlap: f64) -> Self {
        self.overlap = overlap;
        self
    }

    /// Set an explicit 1D Gaussian KDE bandwidth (`> 0.0`).
    pub fn bandwidth(mut self, bandwidth: f64) -> Self {
        self.bandwidth = Some(bandwidth);
        self
    }

    /// Color ridges sequentially along a [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self.custom_colors = None;
        self
    }

    /// Set a single fill color for all ridges.
    pub fn color(mut self, color: u32) -> Self {
        self.custom_colors = Some(vec![color]);
        self
    }

    /// Set custom palette colors for ridges.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.custom_colors = Some(colors.to_vec());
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

    /// Return structured accessibility metadata for this ridgeline plot.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "ridgeline",
            title: self.style.title.clone(),
            series_count: self.series.len(),
            datum_count: self.series.iter().map(Vec::len).sum(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: Some(ScaleType::Linear),
            y_scale: None,
            series_labels: self.labels.clone(),
            description: "Invalid or empty ridgeline chart".to_string(),
        }
    }

    /// Validate series, compute overlapping 1D KDE curves, and build [`RidgelineChart`].
    pub fn build(self) -> Result<RidgelineChart, ChartError> {
        if self.labels.is_empty() {
            return Err(ChartError::EmptyData { field: "labels" });
        }
        if self.series.is_empty() {
            return Err(ChartError::EmptyData { field: "series" });
        }
        validate_data_length(self.labels.len(), self.series.len(), "labels", "series")?;
        for s in &self.series {
            validate_data_array(s, "series")?;
        }
        if !self.overlap.is_finite() || self.overlap < 0.0 {
            return Err(ChartError::InvalidData {
                field: "overlap",
                reason: "ridgeline overlap must be finite and non-negative",
            });
        }
        if let Some(bw) = self.bandwidth
            && (!bw.is_finite() || bw <= 0.0)
        {
            return Err(ChartError::InvalidData {
                field: "bandwidth",
                reason: "ridgeline bandwidth must be finite and positive",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;
        let x_domain = extent_padded_iter(
            self.series.iter().flat_map(|s| s.iter().copied()),
            DEFAULT_PADDING_FRACTION * 2.5,
        );

        let k = self.series.len();
        let pw = f64::from(plot_w);
        let ph = f64::from(plot_h);
        let left = 84.0_f64.min(pw * 0.32);
        let right = (pw - 20.0).max(left + 20.0);
        let bottom = (ph - if self.style.x_label.is_some() { 46.0 } else { 32.0 }).max(40.0);
        // Reserve head-room at the top for the tallest upper ridge.
        let avail_h = (bottom - 18.0).max(24.0);
        let row_step = avail_h / (k as f64 + self.overlap);
        let top = (bottom - row_step * k as f64).max(12.0);
        let pbox = PlotBox {
            left,
            top,
            right,
            bottom,
        };

        let mut prims = Vec::new();
        // X-axis ticks + vertical gridlines
        for step in 0..=4 {
            let t = f64::from(step) / 4.0;
            let xv = x_domain.0 + (x_domain.1 - x_domain.0) * t;
            let px_x = pbox.map_x(xv, x_domain);
            if self.style.show_grid {
                prims.push(DrawPrimitive::Line {
                    x1: px_x,
                    y1: 14.0,
                    x2: px_x,
                    y2: pbox.bottom,
                    stroke: (0xe2e8f0, 1.0, 1.0),
                    dash: None,
                });
            }
            prims.push(DrawPrimitive::Text {
                x: px_x,
                y: pbox.bottom + 15.0,
                text: super::common::format_axis_num(xv),
                font_size: 10.0,
                color: 0x475569,
                opacity: 1.0,
                anchor: TextAnchor::Middle,
            });
        }
        prims.push(DrawPrimitive::Line {
            x1: pbox.left,
            y1: pbox.bottom,
            x2: pbox.right,
            y2: pbox.bottom,
            stroke: (0x64748b, 1.0, 1.0),
            dash: None,
        });
        if let Some(xl) = &self.style.x_label
            && !xl.is_empty()
        {
            prims.push(DrawPrimitive::Text {
                x: f64::midpoint(pbox.left, pbox.right),
                y: pbox.bottom + 32.0,
                text: xl.clone(),
                font_size: 11.0,
                color: 0x1e293b,
                opacity: 1.0,
                anchor: TextAnchor::Middle,
            });
        }

        let grid_steps = 64usize;
        let x_grid: Vec<f64> = (0..grid_steps)
            .map(|i| x_domain.0 + (x_domain.1 - x_domain.0) * (i as f64 / (grid_steps - 1) as f64))
            .collect();

        let all_kdes: Vec<Vec<f64>> = self
            .series
            .iter()
            .map(|s| {
                let bw = self.bandwidth.unwrap_or_else(|| silverman_bandwidth(s));
                evaluate_kde_1d(s, &x_grid, bw)
            })
            .collect();
        let global_max_d = all_kdes
            .iter()
            .flat_map(|d| d.iter().copied())
            .fold(0.0_f64, f64::max)
            .max(1e-12);
        let peak_h = row_step * (1.0 + self.overlap);

        // Paint from top ridge (idx = 0) down to bottom ridge (idx = k - 1) for authentic joyplot occlusion.
        for (idx, (label, kde)) in self.labels.iter().zip(all_kdes.iter()).enumerate() {
            let base_y = pbox.bottom - ((k - 1 - idx) as f64) * row_step;
            let color = if let Some(colors) = &self.custom_colors {
                palette_color(Some(colors), idx)
            } else {
                let t = if k <= 1 {
                    0.5
                } else {
                    idx as f64 / (k - 1) as f64
                };
                d3_color_to_u32(self.color_scale.map(t))
            };
            let crest_color = darken_u32(color, 0.65);

            // Baseline stroke & category label
            prims.push(DrawPrimitive::Line {
                x1: pbox.left,
                y1: base_y,
                x2: pbox.right,
                y2: base_y,
                stroke: (0xcbd5e1, 1.0, 0.9),
                dash: None,
            });
            prims.push(DrawPrimitive::Text {
                x: pbox.left - 8.0,
                y: base_y - 4.0,
                text: label.clone(),
                font_size: 10.5,
                color: 0x334155,
                opacity: 1.0,
                anchor: TextAnchor::End,
            });

            let mut fill_poly = Vec::with_capacity(grid_steps + 2);
            let mut crest_line = Vec::with_capacity(grid_steps);
            fill_poly.push((pbox.left, base_y));
            for (&xv, &d) in x_grid.iter().zip(kde.iter()) {
                let px_x = pbox.map_x(xv, x_domain);
                let py_y = (base_y - (d / global_max_d) * peak_h).max(6.0);
                fill_poly.push((px_x, py_y));
                crest_line.push((px_x, py_y));
            }
            fill_poly.push((pbox.right, base_y));

            prims.push(DrawPrimitive::Polyline {
                points: fill_poly,
                closed: true,
                fill: Some((color, self.style.opacity)),
                stroke: None,
                title: Some(format!("{label} density ridge")),
            });
            prims.push(DrawPrimitive::Polyline {
                points: crest_line,
                closed: false,
                fill: None,
                stroke: Some((crest_color, 1.6, 1.0)),
                title: None,
            });
        }

        let datum_count: usize = self.series.iter().map(Vec::len).sum();
        let value_range = finite_range_owned(self.series.iter().flat_map(|s| s.iter().copied()));
        let name = self.style.title.as_deref().unwrap_or("Ridgeline chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "ridgeline",
            title: self.style.title.clone(),
            series_count: k,
            datum_count,
            x_range: Some([x_domain.0, x_domain.1]),
            y_range: None,
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: None,
            series_labels: self.labels,
            description: format!(
                "{name}: ridgeline chart with {k} stacked density series ({datum_count} samples, overlap {:.2}). {}.",
                self.overlap,
                format_range("Value", value_range)
            ),
        };

        Ok(RidgelineChart {
            prepared: PreparedExpressChart {
                chart_class: "ridgeline",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar: None,
                summary,
            },
        })
    }
}
