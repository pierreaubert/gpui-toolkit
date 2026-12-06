//! Area chart - Plotly Express style API.

use crate::annotations::render_annotations_gpui;
use crate::error::ChartError;
use crate::line::{ChartTheme, LegendPosition};
use crate::{
    AreaMode, ChartAccessibilitySummary, ChartAnnotation, ChartAnnotationSummary, ChartLegendItem,
    ChartLegendMarker, ChartLegendSummary, ChartSize, DEFAULT_COLOR, DEFAULT_HEIGHT,
    DEFAULT_PADDING_FRACTION, DEFAULT_TITLE_FONT_SIZE, DEFAULT_WIDTH, IntoTickFormatter, ScaleType,
    TITLE_AREA_HEIGHT, TickFormatter, apply_chart_size, auto_domain_for_scale,
    axis_ticks_for_scale, default_design, extent_padded_iter, finite_range_owned, format_range,
    format_scale, indexed_label, render_px_axis, resolved_chart_dimensions, validate_data_array,
    validate_data_length, validate_dimensions, validate_scale_range, validate_scale_values,
};
use d3rs::axis::{AxisConfig, AxisTheme};
use d3rs::color::D3Color;
use d3rs::grid::{GridConfig, render_grid};
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::scale::Scale;
use d3rs::shape::path::Point as D3Point;
use d3rs::shape::stack::{Stack, StackOffset, StackOrder};
use d3rs::shape::{Area, Curve};
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, ElementId, IntoElement, PathBuilder, Rgba, canvas, div, px, rgb};
use gpui_design::DesignSystem;
#[cfg(feature = "vello")]
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

#[derive(Clone, Debug)]
struct AreaSeries {
    x: Option<Arc<[f64]>>,
    y: Arc<[f64]>,
    label: Option<String>,
    color: u32,
    opacity: f32,
    stroke_width: f32,
}

struct AreaAxisTheme {
    axis_line_color: Rgba,
    axis_label_color: Rgba,
}

impl AxisTheme for AreaAxisTheme {
    fn axis_line_color(&self) -> Rgba {
        self.axis_line_color
    }

    fn axis_label_color(&self) -> Rgba {
        self.axis_label_color
    }
}

/// Area chart builder.
#[derive(Clone)]
pub struct AreaChart {
    x: Arc<[f64]>,
    y: Arc<[f64]>,
    y0: Option<Arc<[f64]>>,
    label: Option<String>,
    title: Option<String>,
    x_label: Option<String>,
    y_label: Option<String>,
    color: u32,
    opacity: f32,
    stroke_width: f32,
    mode: AreaMode,
    series: Vec<AreaSeries>,
    renderer_2d: Renderer2D,
    vello_backend: VelloBackend,
    curve: Curve,
    width: f32,
    height: f32,
    chart_size: ChartSize,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    x_tick_format: Option<TickFormatter>,
    y_tick_format: Option<TickFormatter>,
    tick_count: Option<usize>,
    show_legend: bool,
    legend_position: LegendPosition,
    legend_position_explicit: bool,
    graph_ratio: f32,
    theme: ChartTheme,
    annotations: Vec<ChartAnnotation>,
    design: Option<Arc<DesignSystem>>,
}

#[derive(Clone)]
struct PreparedAreaLayer {
    fill_points: Arc<Vec<gpui::Point<gpui::Pixels>>>,
    stroke_points: Arc<Vec<gpui::Point<gpui::Pixels>>>,
    fill_color: Rgba,
    opacity: f32,
    stroke_width: f32,
}

impl AreaChart {
    /// Select the high-level 2D renderer. Vello is the default when enabled.
    pub fn renderer_2d(mut self, renderer: Renderer2D) -> Self {
        self.renderer_2d = renderer;
        self
    }

    /// Select the Vello WGPU/CPU backend.
    pub fn vello_backend(mut self, backend: VelloBackend) -> Self {
        self.vello_backend = backend;
        self
    }

    /// Export this area chart as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this area chart as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        let mut series = Vec::with_capacity(1 + self.series.len());
        series.push(crate::static_export::StaticAreaSeriesExt {
            x: &self.x,
            y: &self.y,
            y0: self.y0.as_deref(),
            label: self.label.as_deref(),
            color: self.color,
            opacity: self.opacity,
            stroke_width: self.stroke_width,
        });
        for s in &self.series {
            series.push(crate::static_export::StaticAreaSeriesExt {
                x: s.x.as_deref().unwrap_or(&self.x),
                y: &s.y,
                y0: None,
                label: s.label.as_deref(),
                color: s.color,
                opacity: s.opacity,
                stroke_width: s.stroke_width,
            });
        }
        crate::static_export::render_area_svg_multi(
            self.title.as_deref(),
            self.x_scale_type,
            self.y_scale_type,
            &series,
            crate::static_export::StaticAreaMeta {
                mode: self.mode,
                x_range: self.x_range,
                y_range: self.y_range,
                x_label: self.x_label.as_deref(),
                y_label: self.y_label.as_deref(),
                annotations: &self.annotations,
            },
            options,
        )
    }

    /// Return structured native-legend metadata for this chart.
    pub fn legend_summary(&self) -> ChartLegendSummary {
        let mut items = Vec::new();
        if self.show_legend {
            if let Some(label) = &self.label {
                items.push(ChartLegendItem {
                    series_index: 0,
                    label: label.clone(),
                    color: self.color,
                    marker: ChartLegendMarker::Square,
                    hidden: false,
                    uses_secondary_axis: false,
                });
            }
            items.extend(
                self.series
                    .iter()
                    .enumerate()
                    .filter_map(|(idx, s)| {
                        s.label.as_ref().map(|label| ChartLegendItem {
                            series_index: idx + 1,
                            label: label.clone(),
                            color: s.color,
                            marker: ChartLegendMarker::Square,
                            hidden: false,
                            uses_secondary_axis: false,
                        })
                    }),
            );
        }
        ChartLegendSummary::new(
            "area",
            self.show_legend,
            self.legend_position,
            self.legend_position_explicit,
            items,
        )
    }

    /// Return structured annotation metadata for this chart.
    pub fn annotation_summary(&self) -> ChartAnnotationSummary {
        ChartAnnotationSummary::new("area", self.annotations.clone())
    }

    /// Compute the per-series `[y0, y1]` bounds produced by [`Self::mode`].
    ///
    /// Returns `(original_series_index, bounds_per_x)` in rendering order.
    #[allow(clippy::type_complexity)]
    pub fn stacked_series_bounds(&self) -> Result<Vec<(usize, Vec<[f64; 2]>)>, ChartError> {
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        for s in &self.series {
            let sx = s.x.as_deref().unwrap_or(&self.x);
            validate_data_array(sx, "series.x")?;
            validate_data_array(&s.y, "series.y")?;
            validate_data_length(sx.len(), s.y.len(), "series.x", "series.y")?;
            if self.mode != AreaMode::Overlay {
                validate_data_length(self.x.len(), s.y.len(), "x", "series.y")?;
            }
        }
        if self.mode == AreaMode::Overlay {
            let mut out = Vec::with_capacity(1 + self.series.len());
            let base0 = if let Some(y0) = &self.y0 {
                validate_data_array(y0, "y0")?;
                validate_data_length(self.x.len(), y0.len(), "x", "y0")?;
                y0.to_vec()
            } else if self.y_scale_type.requires_positive() {
                let m = self.y.iter().copied().fold(f64::INFINITY, f64::min);
                vec![m; self.x.len()]
            } else {
                vec![0.0; self.x.len()]
            };
            out.push((
                0,
                base0
                    .into_iter()
                    .zip(self.y.iter().copied())
                    .map(|(a, b)| [a, b])
                    .collect(),
            ));
            for (idx, s) in self.series.iter().enumerate() {
                let b = if self.y_scale_type.requires_positive() {
                    s.y.iter().copied().fold(f64::INFINITY, f64::min)
                } else {
                    0.0
                };
                out.push((idx + 1, s.y.iter().map(|&y1| [b, y1]).collect()));
            }
            return Ok(out);
        }

        let n_pts = self.x.len();
        let n_ser = 1 + self.series.len();
        let mut rows = vec![vec![0.0; n_ser]; n_pts];
        let mut has_neg = false;
        for (p_idx, &v) in self.y.iter().enumerate() {
            if v < 0.0 {
                has_neg = true;
            }
            rows[p_idx][0] = v;
        }
        for (s_idx, s) in self.series.iter().enumerate() {
            for (p_idx, &v) in s.y.iter().enumerate() {
                if v < 0.0 {
                    has_neg = true;
                }
                rows[p_idx][s_idx + 1] = v;
            }
        }
        if self.mode == AreaMode::Percent && has_neg {
            return Err(ChartError::InvalidData {
                field: "y",
                reason: "percent area mode requires non-negative values",
            });
        }
        let keys: Vec<String> = (0..n_ser).map(|i| i.to_string()).collect();
        let (order, offset) = match self.mode {
            AreaMode::Stacked => (
                StackOrder::None,
                if has_neg {
                    StackOffset::Diverging
                } else {
                    StackOffset::None
                },
            ),
            AreaMode::Percent => (StackOrder::None, StackOffset::Expand),
            AreaMode::Streamgraph => (StackOrder::InsideOut, StackOffset::Wiggle),
            AreaMode::Overlay => unreachable!(),
        };
        let stacked = Stack::new().keys(keys).order(order).offset(offset).generate(&rows);
        Ok(stacked
            .into_iter()
            .map(|st| (st.key.parse::<usize>().unwrap_or(0), st.values))
            .collect())
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let series_count = 1 + self.series.len();
        let datum_count = self.x.len()
            + self
                .series
                .iter()
                .map(|s| s.y.len())
                .sum::<usize>();
        let x_range = finite_range_owned(
            self.x.iter().copied().chain(
                self.series
                    .iter()
                    .filter_map(|s| s.x.as_deref())
                    .flat_map(|xs| xs.iter().copied()),
            ),
        );
        let y_range = finite_range_owned(
            self.y
                .iter()
                .copied()
                .chain(self.y0.iter().flat_map(|values| values.iter().copied()))
                .chain(self.series.iter().flat_map(|s| s.y.iter().copied())),
        );
        let mut series_labels = vec![
            self.label
                .clone()
                .unwrap_or_else(|| "Area values".to_string()),
        ];
        series_labels.extend(
            self.series
                .iter()
                .enumerate()
                .map(|(idx, s)| indexed_label(s.label.as_ref(), "Series", idx + 1)),
        );
        let title = self.title.clone();
        let name = title.as_deref().unwrap_or("Area chart");
        let baseline = if self.y0.is_some() {
            " with an explicit baseline"
        } else {
            ""
        };
        let description = format!(
            "{name}: area chart{baseline} with {datum_count} points. {}, {}. X scale {}, Y scale {}.",
            format_range("X", x_range),
            format_range("Y", y_range),
            format_scale(self.x_scale_type),
            format_scale(self.y_scale_type)
        );

        ChartAccessibilitySummary {
            chart_type: "area",
            title,
            series_count,
            datum_count,
            x_range,
            y_range,
            value_range: y_range,
            x_scale: Some(self.x_scale_type),
            y_scale: Some(self.y_scale_type),
            series_labels,
            description,
        }
    }

    /// Set chart title (rendered at top of chart).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set X-axis title label.
    pub fn x_label(mut self, label: impl Into<String>) -> Self {
        self.x_label = Some(label.into());
        self
    }

    /// Set Y-axis title label.
    pub fn y_label(mut self, label: impl Into<String>) -> Self {
        self.y_label = Some(label.into());
        self
    }

    /// Set primary series label for legend entry.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self.show_legend = true;
        self
    }

    /// Set area stacking/layout mode (`Overlay`, `Stacked`, `Percent`, `Streamgraph`).
    pub fn mode(mut self, mode: AreaMode) -> Self {
        self.mode = mode;
        self
    }

    /// Add an additional area series sharing the primary X coordinates.
    pub fn add_series(
        mut self,
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        opacity: f32,
    ) -> Self {
        self.series.push(AreaSeries {
            x: None,
            y: Arc::from(y),
            label: label.map(Into::into),
            color,
            opacity: opacity.clamp(0.0, 1.0),
            stroke_width: self.stroke_width,
        });
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Add an additional area series with custom X coordinates (for [`AreaMode::Overlay`]).
    pub fn add_series_xy(
        mut self,
        x: &[f64],
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        opacity: f32,
    ) -> Self {
        self.series.push(AreaSeries {
            x: Some(Arc::from(x)),
            y: Arc::from(y),
            label: label.map(Into::into),
            color,
            opacity: opacity.clamp(0.0, 1.0),
            stroke_width: self.stroke_width,
        });
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Set fill color as 24-bit RGB hex value (format: 0xRRGGBB).
    pub fn color(mut self, hex: u32) -> Self {
        self.color = hex;
        self
    }

    /// Set fill opacity (0.0 - 1.0).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Set top-edge stroke width in pixels (`0.0` disables stroke).
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = if width.is_finite() { width.max(0.0) } else { 0.0 };
        self
    }

    /// Set curve interpolation type.
    pub fn curve(mut self, curve: Curve) -> Self {
        self.curve = curve;
        self
    }

    /// Set chart dimensions.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self.chart_size = ChartSize::fixed(width, height);
        self
    }

    /// Fill the parent using the current minimum chart dimensions.
    pub fn fill(mut self) -> Self {
        self.chart_size = ChartSize::fill().min_size(self.width, self.height);
        self
    }

    /// Set minimum dimensions for responsive fill sizing.
    pub fn min_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self.chart_size = self.chart_size.min_size(width, height);
        self
    }

    /// Set preferred fill-layout aspect ratio.
    pub fn aspect_ratio(mut self, ratio: f32) -> Self {
        self.chart_size = self.chart_size.aspect_ratio(ratio);
        self
    }

    /// Override the design system used for chart defaults.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set the chart theme.
    pub fn theme(mut self, theme: ChartTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Set X-axis scale type.
    pub fn x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale_type = scale;
        self
    }

    /// Set Y-axis scale type.
    pub fn y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale_type = scale;
        self
    }

    /// Set explicit X-axis range.
    pub fn x_range(mut self, min: f64, max: f64) -> Self {
        self.x_range = Some([min, max]);
        self
    }

    /// Set explicit Y-axis range.
    pub fn y_range(mut self, min: f64, max: f64) -> Self {
        self.y_range = Some([min, max]);
        self
    }

    /// Set custom X-axis tick formatter (`d3-format` specifier or closure).
    pub fn x_tick_format(mut self, format: impl IntoTickFormatter) -> Self {
        self.x_tick_format = Some(format.into_tick_formatter());
        self
    }

    /// Set custom Y-axis tick formatter (`d3-format` specifier or closure).
    pub fn y_tick_format(mut self, format: impl IntoTickFormatter) -> Self {
        self.y_tick_format = Some(format.into_tick_formatter());
        self
    }

    /// Set approximate tick count for both axes.
    pub fn tick_count(mut self, count: usize) -> Self {
        self.tick_count = Some(count.max(2));
        self
    }

    /// Set baseline Y values (y0). Defaults to 0.0 if not specified.
    pub fn y0(mut self, y0: &[f64]) -> Self {
        self.y0 = Some(Arc::from(y0));
        self
    }

    /// Set legend position (`Right`, `Left`, `Top`, `Bottom`, `Hidden`).
    pub fn legend_position(mut self, position: LegendPosition) -> Self {
        self.legend_position = position;
        self.legend_position_explicit = true;
        self
    }

    /// Set target graph aspect ratio (`height / width`) for automatic legend placement.
    pub fn graph_ratio(mut self, ratio: f32) -> Self {
        self.graph_ratio = ratio;
        self
    }

    /// Add an annotation to render over the chart.
    pub fn annotation(mut self, annotation: ChartAnnotation) -> Self {
        self.annotations.push(annotation);
        self
    }

    /// Replace annotations for this chart.
    pub fn annotations(mut self, annotations: impl Into<Vec<ChartAnnotation>>) -> Self {
        self.annotations = annotations.into();
        self
    }

    /// Build and validate the chart, returning renderable element.
    pub fn build(self) -> Result<impl IntoElement, ChartError> {
        let design = self.design.clone().unwrap_or_else(default_design);
        let (layout_width, layout_height) = resolved_chart_dimensions(self.chart_size);

        // Validate inputs
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        validate_dimensions(layout_width, layout_height)?;
        validate_scale_values(&self.x, self.x_scale_type, "x")?;

        if let Some(ref y0) = self.y0 {
            validate_data_array(y0, "y0")?;
            validate_data_length(self.x.len(), y0.len(), "x", "y0")?;
            if self.mode == AreaMode::Overlay {
                validate_scale_values(y0, self.y_scale_type, "y0")?;
            }
        }

        if self.mode == AreaMode::Overlay {
            validate_scale_values(&self.y, self.y_scale_type, "y")?;
        }

        for s in &self.series {
            let sx = s.x.as_deref().unwrap_or(&self.x);
            validate_data_array(sx, "series.x")?;
            validate_data_array(&s.y, "series.y")?;
            validate_data_length(sx.len(), s.y.len(), "series.x", "series.y")?;
            if self.mode != AreaMode::Overlay {
                validate_data_length(self.x.len(), s.y.len(), "x", "series.y")?;
            }
            validate_scale_values(sx, self.x_scale_type, "series.x")?;
            if self.mode == AreaMode::Overlay {
                validate_scale_values(&s.y, self.y_scale_type, "series.y")?;
            }
        }

        let stacked_bounds = self.stacked_series_bounds()?;
        if self.y_scale_type.requires_positive() {
            for (_, bounds) in &stacked_bounds {
                if bounds.iter().any(|pair| pair[0] <= 0.0 || pair[1] <= 0.0) {
                    return Err(ChartError::InvalidData {
                        field: "y",
                        reason: "contains non-positive values for log scale",
                    });
                }
            }
        }

        if let Some([min, max]) = self.x_range {
            validate_scale_range(min, max, self.x_scale_type, "x_range")?;
        }
        if let Some([min, max]) = self.y_range {
            validate_scale_range(min, max, self.y_scale_type, "y_range")?;
        }

        let margin_left = 50.0 + if self.y_label.is_some() { 20.0 } else { 0.0 };
        let margin_bottom = 30.0 + if self.x_label.is_some() { 20.0 } else { 0.0 };
        let margin_top = 10.0;
        let margin_right = 20.0;

        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        let legend_gap = 20.0;
        let mut legend_item_count = 0usize;
        let mut max_label_len = 0usize;
        if self.show_legend {
            if let Some(ref label) = self.label {
                legend_item_count += 1;
                max_label_len = max_label_len.max(label.len());
            }
            for s in &self.series {
                if let Some(ref label) = s.label {
                    legend_item_count += 1;
                    max_label_len = max_label_len.max(label.len());
                }
            }
        }
        let has_legend_items = legend_item_count > 0;
        let estimated_text_width = (max_label_len as f32) * 7.0;
        let single_item_width = 16.0 + 8.0 + estimated_text_width + 16.0;
        let single_item_height = 24.0;
        let vertical_legend_width = single_item_width;
        let vertical_legend_height = (legend_item_count as f32) * single_item_height + 16.0;
        let horizontal_legend_width = (legend_item_count as f32) * (single_item_width + 16.0);
        let horizontal_legend_height = single_item_height + 8.0;

        let base_available_width = f64::from(layout_width) - margin_left - margin_right;
        let base_available_height =
            f64::from(layout_height) - f64::from(title_height) - margin_top - margin_bottom;

        let legend_position = if has_legend_items && !self.legend_position_explicit {
            let target_ratio = f64::from(self.graph_ratio);
            let ratio_distance = |plot_w: f64, plot_h: f64| -> f64 {
                if plot_w <= 0.0 || plot_h <= 0.0 {
                    return f64::MAX;
                }
                ((plot_h / plot_w) - target_ratio).abs()
            };
            let lr_dist = ratio_distance(
                base_available_width - f64::from(vertical_legend_width + legend_gap),
                base_available_height,
            );
            let tb_dist = ratio_distance(
                base_available_width,
                base_available_height - f64::from(horizontal_legend_height + legend_gap),
            );
            if lr_dist <= tb_dist {
                LegendPosition::Right
            } else {
                LegendPosition::Bottom
            }
        } else {
            self.legend_position
        };

        let (legend_width, legend_height) = if has_legend_items {
            match legend_position {
                LegendPosition::Left | LegendPosition::Right => {
                    (vertical_legend_width, vertical_legend_height)
                }
                LegendPosition::Top | LegendPosition::Bottom => {
                    (horizontal_legend_width, horizontal_legend_height)
                }
                LegendPosition::Hidden => (0.0, 0.0),
            }
        } else {
            (0.0, 0.0)
        };
        let width_for_legend = match legend_position {
            LegendPosition::Left | LegendPosition::Right if has_legend_items => {
                legend_width + legend_gap
            }
            _ => 0.0,
        };
        let height_for_legend = match legend_position {
            LegendPosition::Top | LegendPosition::Bottom if has_legend_items => {
                legend_height + legend_gap
            }
            _ => 0.0,
        };

        let plot_width =
            (f64::from(layout_width) - margin_left - margin_right - f64::from(width_for_legend))
                .max(0.0);
        let plot_height = (f64::from(layout_height)
            - f64::from(title_height)
            - margin_top
            - margin_bottom
            - f64::from(height_for_legend))
        .max(0.0);

        // Calculate domains with padding
        let (x_min, x_max) = if let Some([min, max]) = self.x_range {
            (min, max)
        } else {
            auto_domain_for_scale(
                self.x_scale_type,
                self.x.iter().copied().chain(
                    self.series
                        .iter()
                        .filter_map(|s| s.x.as_deref())
                        .flat_map(|xs| xs.iter().copied()),
                ),
                DEFAULT_PADDING_FRACTION,
            )
        };

        let (y_min, y_max) = if let Some([min, max]) = self.y_range {
            (min, max)
        } else if self.mode == AreaMode::Percent {
            (0.0, 1.0)
        } else {
            let bounds_iter = stacked_bounds
                .iter()
                .flat_map(|(_, bounds)| bounds.iter().flat_map(|pair| [pair[0], pair[1]]));
            if self.y_scale_type.requires_positive() {
                auto_domain_for_scale(
                    self.y_scale_type,
                    bounds_iter.filter(|&v| v > 0.0),
                    DEFAULT_PADDING_FRACTION,
                )
            } else {
                extent_padded_iter(bounds_iter, DEFAULT_PADDING_FRACTION)
            }
        };

        let x_scale = crate::PxScale::new(self.x_scale_type, x_min, x_max, 0.0, plot_width);
        let y_scale = crate::PxScale::new(self.y_scale_type, y_min, y_max, plot_height, 0.0);

        struct AreaDatum {
            x: f64,
            y0: f64,
            y1: f64,
        }

        let curve = self.curve;
        let mut prepared_layers = Vec::with_capacity(stacked_bounds.len());
        for (orig_idx, bounds) in &stacked_bounds {
            let (xs, color_hex, opacity, stroke_w) = if *orig_idx == 0 {
                (&self.x, self.color, self.opacity, self.stroke_width)
            } else {
                let s = &self.series[orig_idx - 1];
                (
                    s.x.as_ref().unwrap_or(&self.x),
                    s.color,
                    s.opacity,
                    s.stroke_width,
                )
            };

            let data: Vec<AreaDatum> = xs
                .iter()
                .zip(bounds.iter())
                .map(|(&x, &[y0, y1])| AreaDatum { x, y0, y1 })
                .collect();

            let xs_a = x_scale;
            let ys_a0 = y_scale;
            let ys_a1 = y_scale;
            let area_gen = Area::new()
                .x(move |d: &AreaDatum| xs_a.scale(d.x))
                .y0(move |d: &AreaDatum| ys_a0.scale(d.y0))
                .y1(move |d: &AreaDatum| ys_a1.scale(d.y1))
                .curve(curve);
            let fill_points = Arc::new(
                area_gen
                    .generate(&data)
                    .flatten(0.5)
                    .into_iter()
                    .map(|p| gpui::point(px(p.x as f32), px(p.y as f32)))
                    .collect::<Vec<_>>(),
            );

            let top_raw: Vec<D3Point> = data
                .iter()
                .map(|d| D3Point::new(x_scale.scale(d.x), y_scale.scale(d.y1)))
                .collect();
            let stroke_points = Arc::new(
                curve
                    .interpolate(&top_raw)
                    .into_iter()
                    .map(|p| gpui::point(px(p.x as f32), px(p.y as f32)))
                    .collect::<Vec<_>>(),
            );

            prepared_layers.push(PreparedAreaLayer {
                fill_points,
                stroke_points,
                fill_color: D3Color::from_hex(color_hex).to_rgba(),
                opacity,
                stroke_width: stroke_w,
            });
        }

        let axis_theme = AreaAxisTheme {
            axis_line_color: self.theme.axis_line_color,
            axis_label_color: self.theme.axis_label_color,
        };
        let grid_config = GridConfig::default().with_design(&design);
        let mut x_axis_config = AxisConfig::bottom().with_design(&design);
        if let Some(tc) = self.tick_count {
            x_axis_config = x_axis_config.with_ticks(tc);
        }
        if let Some(ref xl) = self.x_label {
            x_axis_config = x_axis_config.with_title(xl.clone());
        }
        let mut y_axis_config = AxisConfig::left().with_design(&design);
        if let Some(tc) = self.tick_count {
            y_axis_config = y_axis_config.with_ticks(tc);
        }
        if let Some(ref yl) = self.y_label {
            y_axis_config = y_axis_config.with_title(yl.clone());
        }

        let mut plot_area = div()
            .w(px(plot_width as f32))
            .h(px(plot_height as f32))
            .relative()
            .overflow_hidden()
            .bg(self.theme.plot_background)
            .child(render_grid(
                &x_scale,
                &y_scale,
                &grid_config,
                plot_width as f32,
                plot_height as f32,
                &axis_theme,
            ));

        let renderer_2d = self.renderer_2d;
        let vello_backend = self.vello_backend;
        let pw = plot_width as f32;
        let ph = plot_height as f32;
        for (layer_idx, layer) in prepared_layers.into_iter().enumerate() {
            plot_area = plot_area.child(render_area_layer(
                layer,
                layer_idx,
                pw,
                ph,
                renderer_2d,
                vello_backend,
            ));
        }

        if let Some(ann_el) = render_annotations_gpui(
            &self.annotations,
            &x_scale,
            &y_scale,
            None,
            pw,
            ph,
        ) {
            plot_area = plot_area.child(ann_el);
        }

        let x_ticks = axis_ticks_for_scale(
            &x_scale,
            self.x_scale_type,
            x_axis_config.tick_count,
            self.x_tick_format.as_ref(),
        );
        let y_ticks = axis_ticks_for_scale(
            &y_scale,
            self.y_scale_type,
            y_axis_config.tick_count,
            self.y_tick_format.as_ref(),
        );

        let chart_content: AnyElement = div()
            .flex()
            .child(render_px_axis(
                &y_scale,
                &y_axis_config,
                ph,
                &axis_theme,
                y_ticks.as_deref(),
            ))
            .child(div().flex().flex_col().child(plot_area).child(render_px_axis(
                &x_scale,
                &x_axis_config,
                pw,
                &axis_theme,
                x_ticks.as_deref(),
            )))
            .into_any_element();

        let mut legend_items = Vec::new();
        if has_legend_items {
            if let Some(label) = &self.label {
                legend_items.push((self.color, label.clone()));
            }
            for s in &self.series {
                if let Some(label) = &s.label {
                    legend_items.push((s.color, label.clone()));
                }
            }
        }

        let mut container = apply_chart_size(div(), self.chart_size)
            .relative()
            .flex()
            .flex_col();

        if let Some(title) = &self.title {
            let font_config = GlyphTextConfig::horizontal(
                design.typography.large_size.max(DEFAULT_TITLE_FONT_SIZE),
                self.theme.title_color,
            );
            container = container.child(
                div()
                    .w_full()
                    .h(px(title_height))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(render_glyph_text(title, &font_config)),
            );
        }

        if legend_items.is_empty() {
            container = container.child(div().relative().child(chart_content));
        } else {
            let legend_item = |color: u32, label: String| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(12.0)).h(px(12.0)).bg(rgb(color)))
                    .child(
                        div()
                            .text_xs()
                            .text_color(self.theme.legend_text_color)
                            .child(label),
                    )
            };

            match legend_position {
                LegendPosition::Right => {
                    let mut col = div().flex().flex_col().gap_2().p_2();
                    for (color, label) in legend_items {
                        col = col.child(legend_item(color, label));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(legend_gap))
                            .child(chart_content)
                            .child(div().w(px(legend_width)).child(col)),
                    );
                }
                LegendPosition::Left => {
                    let mut col = div().flex().flex_col().gap_2().p_2();
                    for (color, label) in legend_items {
                        col = col.child(legend_item(color, label));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(legend_gap))
                            .child(div().w(px(legend_width)).child(col))
                            .child(chart_content),
                    );
                }
                LegendPosition::Top => {
                    let mut row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .p_2()
                        .justify_center();
                    for (color, label) in legend_items {
                        row = row.child(legend_item(color, label));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(legend_gap))
                            .child(div().h(px(legend_height)).child(row))
                            .child(chart_content),
                    );
                }
                LegendPosition::Bottom => {
                    let mut row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .p_2()
                        .justify_center();
                    for (color, label) in legend_items {
                        row = row.child(legend_item(color, label));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(legend_gap))
                            .child(chart_content)
                            .child(div().h(px(legend_height)).child(row)),
                    );
                }
                LegendPosition::Hidden => {
                    container = container.child(div().relative().child(chart_content));
                }
            }
        }

        Ok(container)
    }
}

fn render_area_layer(
    layer: PreparedAreaLayer,
    layer_idx: usize,
    source_width: f32,
    source_height: f32,
    renderer_2d: Renderer2D,
    vello_backend: VelloBackend,
) -> AnyElement {
    #[cfg(feature = "vello")]
    if renderer_2d == Renderer2D::Vello {
        let mut cache_key = DefaultHasher::new();
        for p in layer.fill_points.iter() {
            f32::from(p.x).to_bits().hash(&mut cache_key);
            f32::from(p.y).to_bits().hash(&mut cache_key);
        }
        source_width.to_bits().hash(&mut cache_key);
        source_height.to_bits().hash(&mut cache_key);
        layer.fill_color.r.to_bits().hash(&mut cache_key);
        layer.fill_color.g.to_bits().hash(&mut cache_key);
        layer.fill_color.b.to_bits().hash(&mut cache_key);
        layer.fill_color.a.to_bits().hash(&mut cache_key);
        layer.opacity.to_bits().hash(&mut cache_key);
        layer.stroke_width.to_bits().hash(&mut cache_key);
        let cache_key = cache_key.finish();
        let fill_pts = Arc::clone(&layer.fill_points);
        let stroke_pts = Arc::clone(&layer.stroke_points);
        let fill_color = layer.fill_color;
        let opacity = layer.opacity;
        let stroke_width = layer.stroke_width;
        return d3rs::vello2d::VelloChartElement::with_builder(move |width, height| {
            area_layer_scene(
                &fill_pts,
                &stroke_pts,
                source_width,
                source_height,
                width,
                height,
                fill_color,
                opacity,
                stroke_width,
            )
        })
        .id(ElementId::NamedInteger("px-area-layer".into(), layer_idx as u64))
        .cache_key(cache_key)
        .backend(vello_backend)
        .absolute()
        .into_any_element();
    }
    let _ = (layer_idx, source_width, source_height, renderer_2d, vello_backend);

    canvas(
        move |bounds, _, _| (layer.clone(), bounds),
        move |_, (layer, bounds), window, _| {
            let origin_x: f32 = bounds.origin.x.into();
            let origin_y: f32 = bounds.origin.y.into();

            if let Some(first) = layer.fill_points.first() {
                let mut path_builder = PathBuilder::fill();
                path_builder.move_to(gpui::point(
                    px(origin_x + f32::from(first.x)),
                    px(origin_y + f32::from(first.y)),
                ));
                for p in layer.fill_points.iter().skip(1) {
                    path_builder.line_to(gpui::point(
                        px(origin_x + f32::from(p.x)),
                        px(origin_y + f32::from(p.y)),
                    ));
                }
                path_builder.close();
                if let Ok(gpui_path) = path_builder.build() {
                    window.paint_path(
                        gpui_path,
                        Rgba {
                            r: layer.fill_color.r,
                            g: layer.fill_color.g,
                            b: layer.fill_color.b,
                            a: layer.fill_color.a * layer.opacity,
                        },
                    );
                }
            }

            if layer.stroke_width > 0.0
                && let Some(first) = layer.stroke_points.first()
                && layer.stroke_points.len() >= 2
            {
                let mut stroke_builder = PathBuilder::stroke(px(layer.stroke_width));
                stroke_builder.move_to(gpui::point(
                    px(origin_x + f32::from(first.x)),
                    px(origin_y + f32::from(first.y)),
                ));
                for p in layer.stroke_points.iter().skip(1) {
                    stroke_builder.line_to(gpui::point(
                        px(origin_x + f32::from(p.x)),
                        px(origin_y + f32::from(p.y)),
                    ));
                }
                if let Ok(stroke_path) = stroke_builder.build() {
                    window.paint_path(
                        stroke_path,
                        Rgba {
                            r: layer.fill_color.r,
                            g: layer.fill_color.g,
                            b: layer.fill_color.b,
                            a: (layer.fill_color.a * (layer.opacity + 0.25)).clamp(0.0, 1.0),
                        },
                    );
                }
            }
        },
    )
    .size_full()
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Build the backend-neutral Vello scene for a prepared area polygon.
#[cfg(feature = "vello")]
pub fn area_chart_scene(
    points: &[gpui::Point<gpui::Pixels>],
    source_width: f32,
    source_height: f32,
    width: f32,
    height: f32,
    fill: gpui::Rgba,
    opacity: f32,
) -> d3rs::vello2d::ChartScene {
    use d3rs::vello2d::kurbo::{BezPath, PathEl};
    use d3rs::vello2d::peniko::{Brush, Color};

    let sx = if source_width > 0.0 {
        f64::from(width) / f64::from(source_width)
    } else {
        1.0
    };
    let sy = if source_height > 0.0 {
        f64::from(height) / f64::from(source_height)
    } else {
        1.0
    };
    let mut scene = d3rs::vello2d::ChartScene::new();
    let Some(first) = points.first() else {
        return scene;
    };
    let mut path = BezPath::new();
    path.push(PathEl::MoveTo(
        (
            f64::from(f32::from(first.x)) * sx,
            f64::from(f32::from(first.y)) * sy,
        )
            .into(),
    ));
    for point in points.iter().skip(1) {
        path.push(PathEl::LineTo(
            (
                f64::from(f32::from(point.x)) * sx,
                f64::from(f32::from(point.y)) * sy,
            )
                .into(),
        ));
    }
    path.push(PathEl::ClosePath);
    scene.fill_path(
        path,
        Brush::Solid(Color::new([fill.r, fill.g, fill.b, fill.a * opacity])),
    );
    scene
}

#[cfg(feature = "vello")]
#[allow(clippy::too_many_arguments)]
fn area_layer_scene(
    fill_points: &[gpui::Point<gpui::Pixels>],
    stroke_points: &[gpui::Point<gpui::Pixels>],
    source_width: f32,
    source_height: f32,
    width: f32,
    height: f32,
    fill: gpui::Rgba,
    opacity: f32,
    stroke_width: f32,
) -> d3rs::vello2d::ChartScene {
    use d3rs::vello2d::kurbo::{BezPath, PathEl, Stroke};
    use d3rs::vello2d::peniko::{Brush, Color};

    let mut scene = area_chart_scene(
        fill_points,
        source_width,
        source_height,
        width,
        height,
        fill,
        opacity,
    );
    let sx = if source_width > 0.0 {
        f64::from(width) / f64::from(source_width)
    } else {
        1.0
    };
    let sy = if source_height > 0.0 {
        f64::from(height) / f64::from(source_height)
    } else {
        1.0
    };

    if stroke_width > 0.0
        && stroke_points.len() >= 2
        && let Some(first) = stroke_points.first()
    {
        let mut spath = BezPath::new();
        spath.push(PathEl::MoveTo(
            (
                f64::from(f32::from(first.x)) * sx,
                f64::from(f32::from(first.y)) * sy,
            )
                .into(),
        ));
        for point in stroke_points.iter().skip(1) {
            spath.push(PathEl::LineTo(
                (
                    f64::from(f32::from(point.x)) * sx,
                    f64::from(f32::from(point.y)) * sy,
                )
                    .into(),
            ));
        }
        let stroke_alpha = (fill.a * (opacity + 0.25)).clamp(0.0, 1.0);
        scene.stroke_path(
            spath,
            Stroke::new(f64::from(stroke_width)),
            Brush::Solid(Color::new([fill.r, fill.g, fill.b, stroke_alpha])),
        );
    }

    scene
}

/// Create an area chart from x and y data.
///
/// # Example
///
/// ```rust,ignore
/// use gpui_px::{area, CurveType};
///
/// let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
/// let y = vec![2.0, 4.0, 3.0, 5.0, 4.5];
///
/// let chart = area(&x, &y)
///     .title("My Area Chart")
///     .color(0xff7f0e)
///     .curve(CurveType::MonotoneX)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
pub fn area(x: &[f64], y: &[f64]) -> AreaChart {
    AreaChart {
        x: Arc::from(x),
        y: Arc::from(y),
        y0: None,
        label: None,
        title: None,
        x_label: None,
        y_label: None,
        color: DEFAULT_COLOR,
        opacity: 0.6,
        stroke_width: 1.0,
        mode: AreaMode::Overlay,
        series: Vec::new(),
        renderer_2d: Renderer2D::default(),
        vello_backend: VelloBackend::default(),
        curve: Curve::Linear,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        x_scale_type: ScaleType::Linear,
        y_scale_type: ScaleType::Linear,
        x_range: None,
        y_range: None,
        x_tick_format: None,
        y_tick_format: None,
        tick_count: None,
        show_legend: false,
        legend_position: LegendPosition::default(),
        legend_position_explicit: false,
        graph_ratio: 1.414,
        theme: ChartTheme::default(),
        annotations: Vec::new(),
        design: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_area_log_scale_without_y0_uses_data_min() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let result = area(&x, &y).y_scale(ScaleType::Log).build();
        result.unwrap();
    }

    #[test]
    fn test_area_log_scale_with_y0_validates_positive() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![10.0, 20.0, 30.0];
        let y0 = vec![0.0, 0.0, 0.0];
        let result = area(&x, &y).y0(&y0).y_scale(ScaleType::Log).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_area_responsive_size_defaults_and_fixed_opt_in() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 4.0];

        crate::assert_default_chart_size(area(&x, &y).chart_size);
        crate::assert_fixed_chart_size(area(&x, &y).size(320.0, 180.0).chart_size, 320.0, 180.0);
        crate::assert_fill_chart_size(
            area(&x, &y)
                .size(320.0, 180.0)
                .fill()
                .min_size(240.0, 160.0)
                .aspect_ratio(1.5)
                .chart_size,
            240.0,
            160.0,
            Some(1.5),
        );
    }

    #[test]
    fn test_area_data_shared_via_arc_on_clone() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 4.0];
        let y0 = vec![0.0, 0.0, 0.0];
        let chart = area(&x, &y).y0(&y0);
        let cloned = chart.clone();

        assert!(Arc::ptr_eq(&chart.x, &cloned.x));
        assert!(Arc::ptr_eq(&chart.y, &cloned.y));
        assert!(Arc::ptr_eq(
            chart.y0.as_ref().unwrap(),
            cloned.y0.as_ref().unwrap()
        ));
    }

    #[test]
    fn test_area_empty_x() {
        let result = area(&[], &[1.0, 2.0]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "x" })));
    }

    #[test]
    fn test_area_empty_y() {
        let result = area(&[1.0, 2.0], &[]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "y" })));
    }

    #[test]
    fn test_area_length_mismatch() {
        let result = area(&[1.0, 2.0, 3.0], &[1.0, 2.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "x",
                y_field: "y",
                x_len: 3,
                y_len: 2,
            })
        ));
    }

    #[test]
    fn test_area_nan_in_data() {
        let result = area(&[1.0, f64::NAN], &[1.0, 2.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_area_invalid_dimensions() {
        let result = area(&[1.0, 2.0], &[1.0, 2.0]).size(-100.0, 400.0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "width",
                value: -100.0
            })
        ));
    }

    #[test]
    fn test_area_y0_length_mismatch() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 4.0];
        let y0 = vec![0.0, 0.0];
        let result = area(&x, &y).y0(&y0).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "x",
                y_field: "y0",
                ..
            })
        ));
    }

    #[test]
    fn test_area_y0_nan() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 4.0];
        let y0 = vec![0.0, f64::NAN, 0.0];
        let result = area(&x, &y).y0(&y0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y0",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_area_log_x_negative() {
        let result = area(&[-1.0, 1.0], &[1.0, 2.0])
            .x_scale(ScaleType::Log)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_area_log_y_zero() {
        let result = area(&[1.0, 2.0], &[0.0, 1.0])
            .y_scale(ScaleType::Log)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_area_all_scale_combinations_build() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        for (x_scale, y_scale) in [
            (ScaleType::Linear, ScaleType::Linear),
            (ScaleType::Log, ScaleType::Linear),
            (ScaleType::Linear, ScaleType::Log),
            (ScaleType::Log, ScaleType::Log),
        ] {
            let result = area(&x, &y).x_scale(x_scale).y_scale(y_scale).build();
            assert!(result.is_ok(), "failed for x={x_scale:?}, y={y_scale:?}");
        }
    }

    #[test]
    fn test_area_builder_chain() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 3.0, 5.0, 4.5];
        let result = area(&x, &y)
            .title("My Area Chart")
            .color(0xff7f0e)
            .opacity(0.8)
            .curve(Curve::MonotoneX)
            .size(800.0, 600.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_area_opacity_clamping() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 4.0];
        let chart = area(&x, &y).opacity(2.0);
        assert_eq!(chart.opacity, 1.0);
        let chart = area(&x, &y).opacity(-1.0);
        assert_eq!(chart.opacity, 0.0);
    }

    #[test]
    fn test_area_with_y0_linear() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 4.0];
        let y0 = vec![0.5, 1.0, 1.5];
        let result = area(&x, &y).y0(&y0).build();
        result.unwrap();
    }

    #[test]
    fn test_area_with_y0_log_positive() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![10.0, 20.0, 30.0];
        let y0 = vec![1.0, 1.0, 1.0];
        let result = area(&x, &y).y0(&y0).y_scale(ScaleType::Log).build();
        result.unwrap();
    }
}
