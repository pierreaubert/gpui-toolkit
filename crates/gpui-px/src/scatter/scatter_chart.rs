use super::scatter_theme::ScatterTheme;
use super::types::ScatterDataCache;
use super::types::ScatterSeries;
use crate::error::ChartError;
use crate::line::LegendPosition;
use crate::annotations::render_annotations_gpui;
use crate::{
    ChartAccessibilitySummary, ChartAnnotation, ChartAnnotationSummary, ChartLegendItem,
    ChartLegendMarker, ChartLegendSummary, ChartSize, ColorRange, ColorScale, Colorbar,
    DEFAULT_COLOR, DEFAULT_HEIGHT, DEFAULT_PADDING_FRACTION, DEFAULT_TITLE_FONT_SIZE,
    DEFAULT_WIDTH, ErrorBarQuad, ScaleType, TITLE_AREA_HEIGHT, apply_chart_size,
    auto_domain_for_scale, axis_ticks_for_scale, default_design, extent_padded, finite_range_owned,
    format_range, format_scale, indexed_label, render_error_bars_gpui, render_px_axis,
    resolved_chart_dimensions, validate_data_array, validate_data_length, validate_dimensions,
    validate_scale_range, validate_scale_values,
};
use d3rs::axis::{AxisConfig, AxisTheme};
use d3rs::color::D3Color;
use d3rs::grid::{GridConfig, render_grid};
use d3rs::scale::Scale;
use d3rs::shape::{
    ScatterConfig, ScatterPoint, Symbol, SymbolType, render_scatter_selected_with_id,
};
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, ElementId, IntoElement, PathBuilder, Rgba, canvas, div, point, px, rgb};
use gpui_design::DesignSystem;
use std::panic::Location;
use std::sync::Arc;

/// Build or reuse a cached `Arc<[ScatterPoint]>` slice keyed by the source `x` and `y`
/// `Arc` pointer equality.
fn cached_scatter_points(
    x: &Arc<[f64]>,
    y: &Arc<[f64]>,
    cache: &mut ScatterDataCache,
) -> Arc<[ScatterPoint]> {
    if let Some((cached_x, cached_y, cached_points)) = cache
        && Arc::ptr_eq(x, cached_x)
        && Arc::ptr_eq(y, cached_y)
    {
        return cached_points.clone();
    }

    let point_count = x.len().min(y.len());
    if let Some((cached_x, cached_y, cached_points)) = cache
        && cached_points.len() == point_count
        && Arc::strong_count(cached_points) == 1
    {
        for (point, (&x, &y)) in Arc::make_mut(cached_points)
            .iter_mut()
            .zip(x.iter().zip(y.iter()))
        {
            *point = ScatterPoint::new(x, y);
        }
        *cached_x = Arc::clone(x);
        *cached_y = Arc::clone(y);
        return Arc::clone(cached_points);
    }

    let mut points = Vec::with_capacity(point_count);
    points.extend(
        x.iter()
            .zip(y.iter())
            .map(|(&x, &y)| ScatterPoint::new(x, y)),
    );
    let points: Arc<[ScatterPoint]> = points.into();
    *cache = Some((x.clone(), y.clone(), points.clone()));
    points
}

/// Refill unique same-length storage while validating the new shared inputs.
///
/// This fuses validation with the two coordinate copies. On success the next
/// `cached_scatter_points` call is a pointer-identity cache hit.
fn refill_scatter_points_if_reusable(
    x: &Arc<[f64]>,
    y: &Arc<[f64]>,
    cache: &mut ScatterDataCache,
) -> Result<bool, ChartError> {
    let Some((cached_x, cached_y, cached_points)) = cache else {
        return Ok(false);
    };
    if x.is_empty()
        || x.len() != y.len()
        || cached_points.len() != x.len()
        || Arc::strong_count(cached_points) != 1
    {
        return Ok(false);
    }

    let points = Arc::make_mut(cached_points);
    if points.iter_mut().zip(x.iter()).any(|(point, &value)| {
        point.x = value;
        !value.is_finite()
    }) {
        *cache = None;
        return Err(ChartError::InvalidData {
            field: "x",
            reason: "contains NaN or Infinity",
        });
    }
    if points.iter_mut().zip(y.iter()).any(|(point, &value)| {
        point.y = value;
        !value.is_finite()
    }) {
        *cache = None;
        return Err(ChartError::InvalidData {
            field: "y",
            reason: "contains NaN or Infinity",
        });
    }

    *cached_x = Arc::clone(x);
    *cached_y = Arc::clone(y);
    Ok(true)
}

#[cfg(test)]
mod streaming_cache_tests {
    use super::*;

    #[test]
    fn mapped_scatter_points_reuse_unique_storage_and_preserve_held_frames() {
        let x1: Arc<[f64]> = Arc::from([0.0, 1.0]);
        let y1: Arc<[f64]> = Arc::from([2.0, 3.0]);
        let x2: Arc<[f64]> = Arc::from([4.0, 5.0]);
        let y2: Arc<[f64]> = Arc::from([6.0, 7.0]);
        let x3: Arc<[f64]> = Arc::from([8.0, 9.0]);
        let y3: Arc<[f64]> = Arc::from([10.0, 11.0]);
        let mut cache = None;

        let held_first = cached_scatter_points(&x1, &y1, &mut cache);
        let second = cached_scatter_points(&x2, &y2, &mut cache);
        assert_eq!((held_first[0].x, held_first[0].y), (0.0, 2.0));
        assert_eq!((second[0].x, second[0].y), (4.0, 6.0));
        assert_ne!(Arc::as_ptr(&held_first), Arc::as_ptr(&second));

        let reusable_ptr = Arc::as_ptr(&second);
        drop(second);
        let third = cached_scatter_points(&x3, &y3, &mut cache);
        assert_eq!(Arc::as_ptr(&third), reusable_ptr);
        assert_eq!((third[1].x, third[1].y), (9.0, 11.0));
    }

    #[test]
    fn shared_scatter_replacement_validates_and_prepares_primary_data() {
        let mut chart = crate::scatter(&[0.0], &[1.0]);
        chart
            .replace_primary_data_shared(Arc::from([2.0, 3.0]), Arc::from([4.0, 5.0]))
            .unwrap();
        assert_eq!(chart.prepare_primary_data(), 2);
        chart
            .replace_primary_data_shared(Arc::from([1.0]), Arc::from([2.0, 3.0]))
            .unwrap_err();
    }

    #[test]
    fn invalid_shared_scatter_replacement_does_not_poison_current_data() {
        let original_x: Arc<[f64]> = Arc::from([0.0, 1.0]);
        let original_y: Arc<[f64]> = Arc::from([2.0, 3.0]);
        let mut chart = crate::scatter(&original_x, &original_y);
        assert_eq!(chart.prepare_primary_data(), 2);

        assert!(matches!(
            chart.replace_primary_data_shared(
                Arc::from([4.0, 5.0]),
                Arc::from([6.0, f64::INFINITY]),
            ),
            Err(ChartError::InvalidData { field: "y", .. })
        ));
        assert_eq!(chart.x.as_ref(), original_x.as_ref());
        assert_eq!(chart.y.as_ref(), original_y.as_ref());
        assert_eq!(chart.prepare_primary_data(), 2);

        let mut empty_chart = crate::scatter(&[], &[]);
        empty_chart.prepare_primary_data();
        assert!(matches!(
            empty_chart.replace_primary_data_shared(Arc::from([]), Arc::from([])),
            Err(ChartError::EmptyData { field: "x" })
        ));
    }
}

/// Axis theme adapter driven by [`ScatterTheme`](super::scatter_theme::ScatterTheme).
struct ScatterAxisTheme {
    axis_line_color: Rgba,
    axis_label_color: Rgba,
}

impl AxisTheme for ScatterAxisTheme {
    fn axis_line_color(&self) -> Rgba {
        self.axis_line_color
    }

    fn axis_label_color(&self) -> Rgba {
        self.axis_label_color
    }
}

/// Scatter chart builder.
#[derive(Debug, Clone)]
pub struct ScatterChart {
    pub(super) id: Option<ElementId>,
    pub(super) caller: &'static Location<'static>,
    // Primary series
    pub(super) x: Arc<[f64]>,
    pub(super) y: Arc<[f64]>,
    pub(super) label: Option<String>,
    pub(super) color: u32,
    pub(super) point_radius: f32,
    pub(super) symbol: SymbolType,
    pub(super) sizes: Option<Arc<[f64]>>,
    pub(super) point_colors: Option<Arc<[f64]>>,
    pub(super) color_scale: ColorScale,
    pub(super) show_colorbar: bool,
    pub(super) error_x: Option<Arc<[f64]>>,
    pub(super) error_y: Option<Arc<[f64]>>,
    pub(super) opacity: f32,
    pub(super) renderer_2d: d3rs::render2d::Renderer2D,
    #[allow(dead_code)]
    pub(super) raster_backend: d3rs::render2d::VelloBackend,
    // Additional series
    pub(super) series: Vec<ScatterSeries>,
    // Common settings
    pub(super) title: Option<String>,
    pub(super) x_label: Option<String>,
    pub(super) y_label: Option<String>,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) chart_size: ChartSize,
    pub(super) x_scale_type: ScaleType,
    pub(super) y_scale_type: ScaleType,
    // Axis range overrides (for zoom support)
    pub(super) x_range: Option<[f64; 2]>,
    pub(super) y_range: Option<[f64; 2]>,
    // Legend settings
    pub(super) show_legend: bool,
    pub(super) legend_position: LegendPosition,
    pub(super) legend_position_explicit: bool,
    pub(super) graph_ratio: f32,
    pub(super) theme: ScatterTheme,
    pub(super) design: Option<Arc<DesignSystem>>,
    /// Non-rendering annotation metadata for QA and host integrations.
    pub(super) annotations: Vec<ChartAnnotation>,
    /// Cache of mapped primary points keyed by source `(x, y)` `Arc` pointer equality.
    pub(super) primary_data_cache: ScatterDataCache,
}

impl ScatterChart {
    /// Set an explicit GPUI element ID for stable retained rendering across sibling charts.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    pub(crate) fn resolved_vello_id_for(&self, tag: &'static str, slot: u64) -> ElementId {
        crate::resolved_chart_element_id(
            self.id.as_ref(),
            self.caller,
            self.title.as_deref(),
            tag,
            slot,
        )
    }

    #[cfg(test)]
    pub(crate) fn resolved_vello_id(&self) -> ElementId {
        let tag = if self.sizes.is_some() || self.point_colors.is_some() {
            "px-scatter-bubbles"
        } else {
            "px-scatter-series"
        };
        self.resolved_vello_id_for(tag, 0)
    }

    /// Replace primary data using shared slices without copying the inputs.
    ///
    /// Same-length streaming updates reuse the mapped point allocation after
    /// the previous render element releases its clone.
    pub fn replace_primary_data_shared(
        &mut self,
        x: Arc<[f64]>,
        y: Arc<[f64]>,
    ) -> Result<&mut Self, ChartError> {
        if !refill_scatter_points_if_reusable(&x, &y, &mut self.primary_data_cache)? {
            validate_data_array(&x, "x")?;
            validate_data_array(&y, "y")?;
            validate_data_length(x.len(), y.len(), "x", "y")?;
        }
        self.x = x;
        self.y = y;
        Ok(self)
    }

    /// Prepare the primary mapped-point cache ahead of rendering.
    pub fn prepare_primary_data(&mut self) -> usize {
        cached_scatter_points(&self.x, &self.y, &mut self.primary_data_cache).len()
    }

    /// Export this scatter chart as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this scatter chart as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        let mut series = Vec::with_capacity(1 + self.series.len());
        series.push(crate::static_export::StaticXySeries {
            x: &self.x,
            y: &self.y,
            label: self.label.as_deref(),
            color: self.color,
            opacity: self.opacity,
            stroke_width: 0.0,
            point_radius: self.point_radius,
            use_secondary_y: false,
        });

        let mut series_symbols = Vec::with_capacity(self.series.len());
        for scatter_series in &self.series {
            series_symbols.push(scatter_series.symbol.unwrap_or(self.symbol));
            series.push(crate::static_export::StaticXySeries {
                x: &scatter_series.x,
                y: &scatter_series.y,
                label: scatter_series.label.as_deref(),
                color: scatter_series.color,
                opacity: scatter_series.opacity,
                stroke_width: 0.0,
                point_radius: scatter_series.point_radius,
                use_secondary_y: false,
            });
        }

        crate::static_export::render_scatter_svg_with_meta(
            self.title.as_deref(),
            self.x_scale_type,
            self.y_scale_type,
            self.x_range,
            self.y_range,
            &series,
            crate::static_export::StaticXyMeta {
                primary_symbol: self.symbol,
                series_symbols: &series_symbols,
                sizes: self.sizes.as_deref(),
                point_colors: self.point_colors.as_deref(),
                color_scale: Some(&self.color_scale),
                show_colorbar: self.show_colorbar,
                error_x: self.error_x.as_deref(),
                error_y: self.error_y.as_deref(),
                x_label: self.x_label.as_deref(),
                y_label: self.y_label.as_deref(),
                annotations: &self.annotations,
                x_tick_format: None,
                y_tick_format: None,
                tick_count: None,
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
                    marker: ChartLegendMarker::Circle,
                    hidden: false,
                    uses_secondary_axis: false,
                });
            }

            items.extend(
                self.series
                    .iter()
                    .enumerate()
                    .filter_map(|(index, series)| {
                        series.label.as_ref().map(|label| ChartLegendItem {
                            series_index: index + 1,
                            label: label.clone(),
                            color: series.color,
                            marker: ChartLegendMarker::Circle,
                            hidden: false,
                            uses_secondary_axis: false,
                        })
                    }),
            );
        }

        ChartLegendSummary::new(
            "scatter",
            self.show_legend,
            self.legend_position,
            self.legend_position_explicit,
            items,
        )
    }

    /// Return structured annotation metadata for this chart.
    pub fn annotation_summary(&self) -> ChartAnnotationSummary {
        ChartAnnotationSummary::new("scatter", self.annotations.clone())
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let series_count = 1 + self.series.len();
        let datum_count = self.x.len()
            + self
                .series
                .iter()
                .map(|series| series.x.len())
                .sum::<usize>();
        let x_range = finite_range_owned(
            self.x.iter().copied().chain(
                self.series
                    .iter()
                    .flat_map(|series| series.x.iter().copied()),
            ),
        );
        let y_range = finite_range_owned(
            self.y.iter().copied().chain(
                self.series
                    .iter()
                    .flat_map(|series| series.y.iter().copied()),
            ),
        );
        let mut series_labels = vec![indexed_label(self.label.as_ref(), "Series", 0)];
        series_labels.extend(
            self.series
                .iter()
                .enumerate()
                .map(|(index, series)| indexed_label(series.label.as_ref(), "Series", index + 1)),
        );
        let title = self.title.clone();
        let name = title.as_deref().unwrap_or("Scatter chart");
        let description = format!(
            "{name}: scatter chart with {series_count} series and {datum_count} points. {}, {}. X scale {}, Y scale {}.",
            format_range("X", x_range),
            format_range("Y", y_range),
            format_scale(self.x_scale_type),
            format_scale(self.y_scale_type)
        );

        ChartAccessibilitySummary {
            chart_type: "scatter",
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

    /// Set point color as 24-bit RGB hex value (format: 0xRRGGBB).
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::scatter;
    /// let chart = scatter(&[1.0], &[1.0])
    ///     .color(0x1f77b4)  // Plotly blue
    ///     .build();
    /// ```
    pub fn color(mut self, hex: u32) -> Self {
        self.color = hex;
        self
    }

    /// Set point radius in pixels.
    pub fn point_radius(mut self, radius: f32) -> Self {
        self.point_radius = radius;
        self
    }

    /// Set marker symbol shape (circle, square, diamond, triangle, cross, star, wye).
    pub fn symbol(mut self, symbol: SymbolType) -> Self {
        self.symbol = symbol;
        self
    }

    /// Override marker symbol shape for an additional series (`0` = first added series).
    pub fn series_symbol(mut self, series_index: usize, symbol: SymbolType) -> Self {
        if let Some(series) = self.series.get_mut(series_index) {
            series.symbol = Some(symbol);
        }
        self
    }

    /// Set per-point radii in pixels for bubble charts.
    pub fn sizes(mut self, sizes: &[f64]) -> Self {
        self.sizes = Some(Arc::from(sizes));
        self
    }

    /// Set per-point continuous color values mapped through [`Self::color_scale`].
    pub fn point_colors(mut self, values: &[f64]) -> Self {
        self.point_colors = Some(Arc::from(values));
        self
    }

    /// Set the continuous color scale used when [`Self::point_colors`] is provided.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Show or hide a continuous colorbar when [`Self::point_colors`] is provided.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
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

    /// Set symmetric X error-bar half-widths for the primary series.
    pub fn error_x(mut self, errors: &[f64]) -> Self {
        self.error_x = Some(Arc::from(errors));
        self
    }

    /// Set symmetric Y error-bar half-heights for the primary series.
    pub fn error_y(mut self, errors: &[f64]) -> Self {
        self.error_y = Some(Arc::from(errors));
        self
    }

    /// Set point opacity (0.0 - 1.0).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Rasterize markers through vello instead of GPUI paths.
    pub fn raster_backend(mut self, backend: d3rs::render2d::VelloBackend) -> Self {
        self.raster_backend = backend;
        self.renderer_2d = d3rs::render2d::Renderer2D::Vello;
        self
    }

    /// Select the high-level 2D renderer. Vello is the default.
    pub fn renderer_2d(mut self, renderer: d3rs::render2d::Renderer2D) -> Self {
        self.renderer_2d = renderer;
        self
    }

    /// Add non-rendering annotation metadata for host rendering or release QA.
    pub fn annotation(mut self, annotation: ChartAnnotation) -> Self {
        self.annotations.push(annotation);
        self
    }

    /// Replace annotation metadata for this chart.
    pub fn annotations(mut self, annotations: impl Into<Vec<ChartAnnotation>>) -> Self {
        self.annotations = annotations.into();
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

    /// Set X-axis scale type (linear or log).
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::{scatter, ScaleType};
    /// let chart = scatter(&[10.0, 100.0, 1000.0], &[1.0, 2.0, 3.0])
    ///     .x_scale(ScaleType::Log)
    ///     .build();
    /// ```
    pub fn x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale_type = scale;
        self
    }

    /// Set Y-axis scale type (linear or log).
    pub fn y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale_type = scale;
        self
    }

    /// Set explicit X-axis range (for zoom support).
    pub fn x_range(mut self, min: f64, max: f64) -> Self {
        self.x_range = Some([min, max]);
        self
    }

    /// Set explicit Y-axis range (for zoom support).
    pub fn y_range(mut self, min: f64, max: f64) -> Self {
        self.y_range = Some([min, max]);
        self
    }

    /// Set label for legend entry.
    ///
    /// When a label is set, the legend will automatically be shown.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::scatter;
    /// let chart = scatter(&[1.0, 2.0], &[1.0, 2.0])
    ///     .label("Series A")
    ///     .build();
    /// ```
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self.show_legend = true;
        self
    }

    /// Add an additional data series to the chart.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::scatter;
    /// let x1 = vec![1.0, 2.0, 3.0];
    /// let y1 = vec![1.0, 2.0, 3.0];
    /// let x2 = vec![1.5, 2.5, 3.5];
    /// let y2 = vec![3.0, 2.0, 1.0];
    /// let chart = scatter(&x1, &y1)
    ///     .label("Series 1")
    ///     .color(0x3b82f6)
    ///     .add_series(&x2, &y2, Some("Series 2"), 0xff7f0e, 5.0, 0.7)
    ///     .build();
    /// ```
    pub fn add_series(
        mut self,
        x: &[f64],
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        point_radius: f32,
        opacity: f32,
    ) -> Self {
        self.series.push(ScatterSeries {
            x: Arc::from(x),
            y: Arc::from(y),
            label: label.map(std::convert::Into::into),
            color,
            point_radius,
            opacity,
            symbol: None,
            data_cache: None,
        });
        // Auto-enable legend if any series has a label
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Set the chart theme.
    pub fn theme(mut self, theme: ScatterTheme) -> Self {
        self.theme = theme;
        self
    }

    /// Set an explicit design system for chart spacing and typography defaults.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set the legend position.
    ///
    /// Controls where the legend is displayed relative to the chart area.
    /// Available positions: `Right` (default), `Left`, `Top`, `Bottom`.
    ///
    /// When not explicitly set, the legend position is automatically chosen
    /// to achieve a graph aspect ratio closest to `graph_ratio`.
    pub fn legend_position(mut self, position: LegendPosition) -> Self {
        self.legend_position = position;
        self.legend_position_explicit = true;
        self
    }

    /// Set the target aspect ratio for the graph area.
    ///
    /// The ratio is defined as `height / width`. Default is `1.414` (≈ √2, similar to A4 paper).
    ///
    /// When a legend is shown and `legend_position` is not explicitly set,
    /// the legend position is automatically chosen to achieve an aspect ratio
    /// closest to this target ratio.
    pub fn graph_ratio(mut self, ratio: f32) -> Self {
        self.graph_ratio = ratio;
        self
    }

    /// Build and validate the chart, returning renderable element.
    pub fn build(mut self) -> Result<impl IntoElement, ChartError> {
        let design = self.design.clone().unwrap_or_else(default_design);
        let (layout_width, layout_height) = resolved_chart_dimensions(self.chart_size);
        // Validate inputs
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        validate_dimensions(layout_width, layout_height)?;

        validate_scale_values(&self.x, self.x_scale_type, "x")?;
        validate_scale_values(&self.y, self.y_scale_type, "y")?;

        if let Some(sizes) = &self.sizes {
            validate_data_array(sizes, "sizes")?;
            validate_data_length(self.x.len(), sizes.len(), "x", "sizes")?;
            if sizes.iter().any(|&v| v < 0.0) {
                return Err(ChartError::InvalidData {
                    field: "sizes",
                    reason: "sizes must be non-negative",
                });
            }
        }
        if let Some(point_colors) = &self.point_colors {
            validate_data_array(point_colors, "point_colors")?;
            validate_data_length(self.x.len(), point_colors.len(), "x", "point_colors")?;
        }
        if let Some(err_x) = &self.error_x {
            validate_data_array(err_x, "error_x")?;
            validate_data_length(self.x.len(), err_x.len(), "x", "error_x")?;
            if err_x.iter().any(|&v| v < 0.0) {
                return Err(ChartError::InvalidData {
                    field: "error_x",
                    reason: "error_x values must be non-negative",
                });
            }
        }
        if let Some(err_y) = &self.error_y {
            validate_data_array(err_y, "error_y")?;
            validate_data_length(self.y.len(), err_y.len(), "y", "error_y")?;
            if err_y.iter().any(|&v| v < 0.0) {
                return Err(ChartError::InvalidData {
                    field: "error_y",
                    reason: "error_y values must be non-negative",
                });
            }
        }

        // Validate all additional series
        for series in &self.series {
            validate_data_array(&series.x, "series.x")?;
            validate_data_array(&series.y, "series.y")?;
            validate_data_length(series.x.len(), series.y.len(), "series.x", "series.y")?;
            validate_scale_values(&series.x, self.x_scale_type, "series.x")?;
            validate_scale_values(&series.y, self.y_scale_type, "series.y")?;
        }

        let has_colorbar = self.show_colorbar && self.point_colors.is_some();
        let colorbar_space = if has_colorbar { 72.0 } else { 0.0 };

        // Define margins (expanding when axis titles or colorbar are present)
        let margin_left = 50.0 + if self.y_label.is_some() { 20.0 } else { 0.0 };
        let margin_bottom = 30.0 + if self.x_label.is_some() { 20.0 } else { 0.0 };
        let margin_top = 10.0;
        let margin_right = 20.0 + colorbar_space;

        // Calculate plot area (reserve space for title if present)
        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        // Calculate legend dimensions based on position
        let legend_gap = 20.0;

        // Count legend items and calculate max label length
        let mut legend_item_count = 0;
        let mut max_label_len = 0;

        if self.show_legend {
            if let Some(ref label) = self.label {
                legend_item_count += 1;
                max_label_len = max_label_len.max(label.len());
            }

            for series in &self.series {
                if let Some(ref label) = series.label {
                    legend_item_count += 1;
                    max_label_len = max_label_len.max(label.len());
                }
            }
        }

        let has_legend_items = legend_item_count > 0;

        // Calculate base legend dimensions for each orientation
        let estimated_text_width = (max_label_len as f32) * 7.0;
        let single_item_width = 16.0 + 8.0 + estimated_text_width + 16.0;
        let single_item_height = 24.0;

        // Vertical legend dimensions (for Left/Right)
        let vertical_legend_width = single_item_width;
        let vertical_legend_height = (legend_item_count as f32) * single_item_height + 16.0;

        // Horizontal legend dimensions (for Top/Bottom)
        let horizontal_legend_width = (legend_item_count as f32) * (single_item_width + 16.0);
        let horizontal_legend_height = single_item_height + 8.0;

        // Base available dimensions (without legend)
        let base_available_width = f64::from(layout_width) - margin_left - margin_right;
        let base_available_height =
            f64::from(layout_height) - f64::from(title_height) - margin_top - margin_bottom;

        // Determine legend position (auto-select if not explicit)
        let legend_position = if has_legend_items && !self.legend_position_explicit {
            let target_ratio = f64::from(self.graph_ratio);

            let ratio_distance = |plot_w: f64, plot_h: f64| -> f64 {
                if plot_w <= 0.0 || plot_h <= 0.0 {
                    return f64::MAX;
                }
                let ratio = plot_h / plot_w;
                (ratio - target_ratio).abs()
            };

            let lr_plot_width =
                base_available_width - f64::from(vertical_legend_width + legend_gap);
            let lr_plot_height = base_available_height;
            let lr_distance = ratio_distance(lr_plot_width, lr_plot_height);

            let tb_plot_width = base_available_width;
            let tb_plot_height =
                base_available_height - f64::from(horizontal_legend_height + legend_gap);
            let tb_distance = ratio_distance(tb_plot_width, tb_plot_height);

            if lr_distance <= tb_distance {
                LegendPosition::Right
            } else {
                LegendPosition::Bottom
            }
        } else {
            self.legend_position
        };

        // Calculate final legend dimensions based on chosen position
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

        // Calculate plot dimensions, accounting for legend position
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

        // Validate explicit ranges
        if let Some([min, max]) = self.x_range {
            validate_scale_range(min, max, self.x_scale_type, "x_range")?;
        }
        if let Some([min, max]) = self.y_range {
            validate_scale_range(min, max, self.y_scale_type, "y_range")?;
        }

        // Calculate domains with padding - include all series & error bars, or use explicit ranges if set
        let (x_min, x_max) = if let Some([min, max]) = self.x_range {
            (min, max)
        } else {
            let err_x_iter = self.error_x.iter().flat_map(|errs| {
                self.x
                    .iter()
                    .zip(errs.iter())
                    .flat_map(|(&x, &e)| [x - e, x + e])
            });
            let iter = self
                .x
                .iter()
                .chain(self.series.iter().flat_map(|s| s.x.iter()))
                .copied()
                .chain(err_x_iter);
            if self.x_scale_type.requires_positive() {
                auto_domain_for_scale(
                    self.x_scale_type,
                    iter.filter(|&v| v > 0.0),
                    DEFAULT_PADDING_FRACTION,
                )
            } else {
                auto_domain_for_scale(self.x_scale_type, iter, DEFAULT_PADDING_FRACTION)
            }
        };
        let (y_min, y_max) = if let Some([min, max]) = self.y_range {
            (min, max)
        } else {
            let err_y_iter = self.error_y.iter().flat_map(|errs| {
                self.y
                    .iter()
                    .zip(errs.iter())
                    .flat_map(|(&y, &e)| [y - e, y + e])
            });
            let iter = self
                .y
                .iter()
                .chain(self.series.iter().flat_map(|s| s.y.iter()))
                .copied()
                .chain(err_y_iter);
            if self.y_scale_type.requires_positive() {
                auto_domain_for_scale(
                    self.y_scale_type,
                    iter.filter(|&v| v > 0.0),
                    DEFAULT_PADDING_FRACTION,
                )
            } else {
                auto_domain_for_scale(self.y_scale_type, iter, DEFAULT_PADDING_FRACTION)
            }
        };

        let x_scale = crate::PxScale::new(self.x_scale_type, x_min, x_max, 0.0, plot_width);
        let y_scale = crate::PxScale::new(self.y_scale_type, y_min, y_max, plot_height, 0.0);

        // Create data points for primary series, reusing the cache when the
        // source `Arc`s have not changed.
        let primary_data = cached_scatter_points(&self.x, &self.y, &mut self.primary_data_cache);
        let x_range = self.x_range;
        let y_range = self.y_range;

        // Prepare additional series data and configs with distinct ElementIds so
        // 2+ Vello scatter series never collide on `"vello-scatter"` state.
        let primary_symbol = self.symbol;
        let explicit_id = self.id.clone();
        let caller = self.caller;
        let title_for_id = self.title.clone();
        let series_data_configs: Vec<(Arc<[ScatterPoint]>, ScatterConfig, ElementId)> = self
            .series
            .iter_mut()
            .enumerate()
            .map(|(idx, s)| {
                let points = cached_scatter_points(&s.x, &s.y, &mut s.data_cache);
                let points = crate::decimation::decimate_scatter_points_in_viewport(
                    &points,
                    x_range,
                    y_range,
                    crate::decimation::DECIMATION_BUDGET,
                );
                let elem_id = crate::resolved_chart_element_id(
                    explicit_id.as_ref(),
                    caller,
                    title_for_id.as_deref(),
                    "px-scatter-series",
                    (idx + 1) as u64,
                );
                let config = ScatterConfig::new()
                    .fill_color(D3Color::from_hex(s.color))
                    .point_radius(s.point_radius)
                    .point_symbol(s.symbol.unwrap_or(primary_symbol))
                    .opacity(s.opacity)
                    .renderer_2d(self.renderer_2d)
                    .vello_backend(self.raster_backend)
                    .id(elem_id.clone());
                (points, config, elem_id)
            })
            .collect();

        let axis_theme = ScatterAxisTheme {
            axis_line_color: self.theme.axis_line_color,
            axis_label_color: self.theme.axis_label_color,
        };
        let grid_config = GridConfig::default().with_design(&design);
        let mut x_axis_config = AxisConfig::bottom().with_design(&design);
        if let Some(ref xl) = self.x_label {
            x_axis_config = x_axis_config.with_title(xl.clone());
        }
        let mut y_axis_config = AxisConfig::left().with_design(&design);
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

        // Render error bars under primary markers if configured
        if self.error_x.is_some() || self.error_y.is_some() {
            let mut ebars = Vec::new();
            if let Some(errs_x) = &self.error_x {
                for ((&x, &y), &ex) in self.x.iter().zip(self.y.iter()).zip(errs_x.iter()) {
                    if ex <= 0.0 {
                        continue;
                    }
                    let lo = if self.x_scale_type.requires_positive() {
                        (x - ex).max(x_min.max(1e-10))
                    } else {
                        x - ex
                    };
                    let sx0 = x_scale.scale(lo) as f32;
                    let sx1 = x_scale.scale(x + ex) as f32;
                    let sy = y_scale.scale(y) as f32;
                    ebars.push(ErrorBarQuad {
                        x0: sx0,
                        y0: sy,
                        x1: sx1,
                        y1: sy,
                        cap_dx: 0.0,
                        cap_dy: 3.0,
                    });
                }
            }
            if let Some(errs_y) = &self.error_y {
                for ((&x, &y), &ey) in self.x.iter().zip(self.y.iter()).zip(errs_y.iter()) {
                    if ey <= 0.0 {
                        continue;
                    }
                    let lo = if self.y_scale_type.requires_positive() {
                        (y - ey).max(y_min.max(1e-10))
                    } else {
                        y - ey
                    };
                    let sx = x_scale.scale(x) as f32;
                    let sy0 = y_scale.scale(lo) as f32;
                    let sy1 = y_scale.scale(y + ey) as f32;
                    ebars.push(ErrorBarQuad {
                        x0: sx,
                        y0: sy0,
                        x1: sx,
                        y1: sy1,
                        cap_dx: 3.0,
                        cap_dy: 0.0,
                    });
                }
            }
            let mut err_rgba = D3Color::from_hex(self.color).to_rgba();
            err_rgba.a = (self.opacity * 0.85).clamp(0.25, 0.9);
            if let Some(err_el) = render_error_bars_gpui(ebars, err_rgba, 1.25) {
                plot_area = plot_area.child(err_el);
            }
        }

        // Render additional series first with distinct per-series ElementIds
        for (series_data, series_config, elem_id) in &series_data_configs {
            let child: AnyElement = render_scatter_selected_with_id(
                &x_scale,
                &y_scale,
                series_data.as_ref(),
                series_config,
                elem_id.clone(),
            );
            plot_area = plot_area.child(child);
        }

        // Render primary series on top (either per-point styled bubbles/colors or uniform fast path)
        let color_domain = self
            .point_colors
            .as_deref()
            .map_or((0.0, 1.0), |vals| extent_padded(vals, 0.0));
        if self.sizes.is_some() || self.point_colors.is_some() {
            let bubbles_id = self.resolved_vello_id_for("px-scatter-bubbles", 0);
            let styled_child = render_styled_scatter_points(
                &x_scale,
                &y_scale,
                &self.x,
                &self.y,
                self.x_range,
                self.y_range,
                self.sizes.as_deref(),
                self.point_colors.as_deref(),
                &self.color_scale,
                color_domain,
                self.color,
                self.point_radius,
                self.symbol,
                self.opacity,
                plot_width as f32,
                plot_height as f32,
                self.renderer_2d,
                self.raster_backend,
                bubbles_id,
            );
            plot_area = plot_area.child(styled_child);
        } else {
            let primary_render_data = crate::decimation::decimate_scatter_points_in_viewport(
                &primary_data,
                self.x_range,
                self.y_range,
                crate::decimation::DECIMATION_BUDGET,
            );
            let primary_id = self.resolved_vello_id_for("px-scatter-series", 0);
            let primary_config = ScatterConfig::new()
                .fill_color(D3Color::from_hex(self.color))
                .point_radius(self.point_radius)
                .point_symbol(self.symbol)
                .opacity(self.opacity)
                .renderer_2d(self.renderer_2d)
                .vello_backend(self.raster_backend)
                .id(primary_id.clone());
            let child: AnyElement = render_scatter_selected_with_id(
                &x_scale,
                &y_scale,
                primary_render_data.as_ref(),
                &primary_config,
                primary_id,
            );
            plot_area = plot_area.child(child);
        }

        // Render chart annotations
        if let Some(ann_el) = render_annotations_gpui(
            &self.annotations,
            &x_scale,
            &y_scale,
            None,
            plot_width as f32,
            plot_height as f32,
        ) {
            plot_area = plot_area.child(ann_el);
        }

        let x_ticks =
            axis_ticks_for_scale(&x_scale, self.x_scale_type, x_axis_config.tick_count, None);
        let y_ticks =
            axis_ticks_for_scale(&y_scale, self.y_scale_type, y_axis_config.tick_count, None);

        let mut chart_row = div()
            .flex()
            .child(render_px_axis(
                &y_scale,
                &y_axis_config,
                plot_height as f32,
                &axis_theme,
                y_ticks.as_deref(),
            ))
            .child(div().flex().flex_col().child(plot_area).child(render_px_axis(
                &x_scale,
                &x_axis_config,
                plot_width as f32,
                &axis_theme,
                x_ticks.as_deref(),
            )));

        if has_colorbar {
            let cb_range = if (color_domain.1 - color_domain.0).abs() <= f64::EPSILON {
                ColorRange::Auto
            } else {
                ColorRange::Fixed {
                    min: color_domain.0,
                    max: color_domain.1,
                }
            };
            let cb = Colorbar::new("")
                .color_scale(self.color_scale.clone())
                .range(cb_range);
            chart_row = chart_row.child(
                div()
                    .ml(px(8.0))
                    .child(cb.render(&design, (plot_height as f32).max(24.0))),
            );
        }

        let chart_content: AnyElement = chart_row.into_any_element();

        // Collect legend items if enabled
        let mut legend_items = Vec::new();
        if has_legend_items {
            if let Some(label) = &self.label {
                legend_items.push((self.color, label.clone()));
            }
            for series in &self.series {
                if let Some(label) = &series.label {
                    legend_items.push((series.color, label.clone()));
                }
            }
        }

        // Build container with optional title
        let mut container = apply_chart_size(div(), self.chart_size)
            .relative()
            .flex()
            .flex_col();

        // Add title if present
        if let Some(title) = &self.title {
            let font_config =
                GlyphTextConfig::horizontal(DEFAULT_TITLE_FONT_SIZE, self.theme.title_color);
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

        // Add chart content and legend based on position
        if legend_items.is_empty() {
            container = container.child(div().relative().child(chart_content));
        } else {
            // Build legend element (individual item for each series)
            // Use circle indicator for scatter plots
            let legend_item = |color: u32, label: String| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(10.0))
                            .h(px(10.0))
                            .rounded(px(5.0))
                            .bg(rgb(color)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(self.theme.legend_text_color)
                            .child(label),
                    )
            };

            match legend_position {
                LegendPosition::Right => {
                    let mut legend_column = div().flex().flex_col().gap_2().p_2();
                    for (color, label) in legend_items {
                        legend_column = legend_column.child(legend_item(color, label));
                    }

                    container = container.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(legend_gap))
                            .child(chart_content)
                            .child(div().w(px(legend_width)).child(legend_column)),
                    );
                }
                LegendPosition::Left => {
                    let mut legend_column = div().flex().flex_col().gap_2().p_2();
                    for (color, label) in legend_items {
                        legend_column = legend_column.child(legend_item(color, label));
                    }

                    container = container.child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(legend_gap))
                            .child(div().w(px(legend_width)).child(legend_column))
                            .child(chart_content),
                    );
                }
                LegendPosition::Top => {
                    let mut legend_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .p_2()
                        .justify_center();
                    for (color, label) in legend_items {
                        legend_row = legend_row.child(legend_item(color, label));
                    }

                    container = container.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(legend_gap))
                            .child(div().h(px(legend_height)).child(legend_row))
                            .child(chart_content),
                    );
                }
                LegendPosition::Bottom => {
                    let mut legend_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .p_2()
                        .justify_center();
                    for (color, label) in legend_items {
                        legend_row = legend_row.child(legend_item(color, label));
                    }

                    container = container.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(legend_gap))
                            .child(chart_content)
                            .child(div().h(px(legend_height)).child(legend_row)),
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

#[derive(Clone, Copy)]
struct StyledMarker {
    x_px: f32,
    y_px: f32,
    radius: f32,
    fill: Rgba,
}

#[allow(clippy::too_many_arguments)]
fn render_styled_scatter_points<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    x: &[f64],
    y: &[f64],
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    sizes: Option<&[f64]>,
    point_colors: Option<&[f64]>,
    color_scale: &ColorScale,
    color_domain: (f64, f64),
    fallback_hex: u32,
    fallback_radius: f32,
    symbol_type: SymbolType,
    opacity: f32,
    plot_width: f32,
    plot_height: f32,
    renderer: d3rs::render2d::Renderer2D,
    backend: d3rs::render2d::VelloBackend,
    elem_id: ElementId,
) -> AnyElement
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let selected_indices: Option<Vec<usize>> =
        (x.len() > crate::decimation::DECIMATION_THRESHOLD).then(|| {
            crate::decimation::grid_bin_2d_indices(
                x,
                y,
                x_range,
                y_range,
                crate::decimation::DECIMATION_BUDGET,
            )
        });

    let fallback_rgba = D3Color::from_hex(fallback_hex).to_rgba();
    let span = color_domain.1 - color_domain.0;
    let map_idx = |i: usize| -> StyledMarker {
        let sx = x_scale.scale(x[i]) as f32;
        let sy = y_scale.scale(y[i]) as f32;
        let r = sizes
            .and_then(|s| s.get(i).copied())
            .map_or(fallback_radius, |v| v.max(0.5) as f32);
        let mut fill = if let Some(cvals) = point_colors {
            let t = if span.abs() <= f64::EPSILON {
                0.5
            } else {
                ((cvals[i] - color_domain.0) / span).clamp(0.0, 1.0)
            };
            color_scale.map(t).to_rgba()
        } else {
            fallback_rgba
        };
        fill.a *= opacity;
        StyledMarker {
            x_px: sx,
            y_px: sy,
            radius: r,
            fill,
        }
    };

    let markers: Arc<[StyledMarker]> = if let Some(indices) = selected_indices {
        indices.into_iter().map(map_idx).collect::<Vec<_>>().into()
    } else {
        (0..x.len()).map(map_idx).collect::<Vec<_>>().into()
    };

    #[cfg(feature = "vello")]
    if renderer == d3rs::render2d::Renderer2D::Vello {
        use d3rs::vello2d::kurbo::BezPath;
        use d3rs::vello2d::peniko::{Brush, Color};

        let mut cache_key = d3rs::vello2d::SceneCacheKey::new();
        cache_key
            .add_f32(plot_width)
            .add_f32(plot_height)
            .add(symbol_type);
        for m in markers.iter() {
            cache_key
                .add_f32(m.x_px)
                .add_f32(m.y_px)
                .add_f32(m.radius)
                .add_f32(m.fill.r)
                .add_f32(m.fill.g)
                .add_f32(m.fill.b)
                .add_f32(m.fill.a);
        }
        let key = cache_key.finish();
        return d3rs::vello2d::VelloChartElement::with_builder(move |width, height| {
            let sx = if plot_width > 0.0 {
                width / plot_width
            } else {
                1.0
            };
            let sy = if plot_height > 0.0 {
                height / plot_height
            } else {
                1.0
            };
            let scale_min = sx.min(sy);
            let color_bits =
                |c: Rgba| (c.r.to_bits(), c.g.to_bits(), c.b.to_bits(), c.a.to_bits());
            let mut scene = d3rs::vello2d::ChartScene::new();
            let mut batch_path = BezPath::new();
            let mut batch_color: Option<(Rgba, (u32, u32, u32, u32))> = None;

            for m in markers.iter() {
                if m.radius <= 0.0 {
                    continue;
                }
                let bits = color_bits(m.fill);
                if let Some((prev_fill, prev_bits)) = batch_color
                    && prev_bits != bits
                {
                    if !batch_path.is_empty() {
                        scene.fill_path(
                            std::mem::take(&mut batch_path),
                            Brush::Solid(Color::new([
                                prev_fill.r,
                                prev_fill.g,
                                prev_fill.b,
                                prev_fill.a,
                            ])),
                        );
                    }
                    batch_color = Some((m.fill, bits));
                } else if batch_color.is_none() {
                    batch_color = Some((m.fill, bits));
                }

                let cx = f64::from(m.x_px * sx);
                let cy = f64::from(m.y_px * sy);
                let r = f64::from(m.radius * scale_min);
                if symbol_type == SymbolType::Circle {
                    crate::push_circle_path(&mut batch_path, cx, cy, r);
                } else {
                    let size = r * 2.0;
                    let sym = Symbol::new(symbol_type, size * size);
                    for cmd in sym.generate_at(cx, cy).commands() {
                        match *cmd {
                            d3rs::shape::PathCommand::MoveTo { x, y } => batch_path.move_to((x, y)),
                            d3rs::shape::PathCommand::LineTo { x, y } => batch_path.line_to((x, y)),
                            d3rs::shape::PathCommand::ClosePath => batch_path.close_path(),
                            _ => {}
                        }
                    }
                }
            }
            if let Some((fill, _)) = batch_color
                && !batch_path.is_empty()
            {
                scene.fill_path(
                    batch_path,
                    Brush::Solid(Color::new([fill.r, fill.g, fill.b, fill.a])),
                );
            }
            scene
        })
        .id(elem_id)
        .cache_key(key)
        .backend(backend)
        .absolute()
        .into_any_element();
    }
    let _ = (renderer, backend, elem_id);

    canvas(
        move |_bounds, _window, _cx| Arc::clone(&markers),
        move |bounds, markers, window, _cx| {
            let ox: f32 = bounds.origin.x.into();
            let oy: f32 = bounds.origin.y.into();
            for m in markers.iter() {
                if m.radius <= 0.0 {
                    continue;
                }
                let mut builder = PathBuilder::fill();
                let cx = ox + m.x_px;
                let cy = oy + m.y_px;
                if symbol_type == SymbolType::Circle {
                    const KAPPA: f32 = 0.552_284_8;
                    let r = m.radius;
                    let k = r * KAPPA;
                    builder.move_to(point(px(cx + r), px(cy)));
                    builder.cubic_bezier_to(
                        point(px(cx), px(cy - r)),
                        point(px(cx + r), px(cy - k)),
                        point(px(cx + k), px(cy - r)),
                    );
                    builder.cubic_bezier_to(
                        point(px(cx - r), px(cy)),
                        point(px(cx - k), px(cy - r)),
                        point(px(cx - r), px(cy - k)),
                    );
                    builder.cubic_bezier_to(
                        point(px(cx), px(cy + r)),
                        point(px(cx - r), px(cy + k)),
                        point(px(cx - k), px(cy + r)),
                    );
                    builder.cubic_bezier_to(
                        point(px(cx + r), px(cy)),
                        point(px(cx + k), px(cy + r)),
                        point(px(cx + r), px(cy + k)),
                    );
                    builder.close();
                } else {
                    let size = f64::from(m.radius * 2.0);
                    let sym = Symbol::new(symbol_type, size * size);
                    for cmd in sym.generate_at(f64::from(cx), f64::from(cy)).commands() {
                        match *cmd {
                            d3rs::shape::PathCommand::MoveTo { x, y } => {
                                builder.move_to(point(px(x as f32), px(y as f32)));
                            }
                            d3rs::shape::PathCommand::LineTo { x, y } => {
                                builder.line_to(point(px(x as f32), px(y as f32)));
                            }
                            d3rs::shape::PathCommand::ClosePath => builder.close(),
                            _ => {}
                        }
                    }
                }
                if let Ok(path) = builder.build() {
                    window.paint_path(path, m.fill);
                }
            }
        },
    )
    .size_full()
    .absolute()
    .inset_0()
    .into_any_element()
}

/// Create a scatter chart from x and y data.
///
/// # Example
///
/// ```rust,no_run
/// use gpui_px::scatter;
///
/// let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
/// let y = vec![2.0, 4.0, 3.0, 5.0, 4.5];
///
/// let chart = scatter(&x, &y)
///     .title("My Scatter Plot")
///     .color(0x1f77b4)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
#[track_caller]
pub fn scatter(x: &[f64], y: &[f64]) -> ScatterChart {
    ScatterChart {
        id: None,
        caller: Location::caller(),
        x: Arc::from(x),
        y: Arc::from(y),
        label: None,
        color: DEFAULT_COLOR,
        point_radius: 5.0,
        symbol: SymbolType::Circle,
        sizes: None,
        point_colors: None,
        color_scale: ColorScale::Viridis,
        show_colorbar: false,
        error_x: None,
        error_y: None,
        opacity: 0.7,
        renderer_2d: d3rs::render2d::Renderer2D::default(),
        raster_backend: d3rs::render2d::VelloBackend::default(),
        series: Vec::new(),
        title: None,
        x_label: None,
        y_label: None,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        x_scale_type: ScaleType::Linear,
        y_scale_type: ScaleType::Linear,
        x_range: None,
        y_range: None,
        show_legend: false,
        legend_position: LegendPosition::default(),
        legend_position_explicit: false,
        graph_ratio: 1.414,
        theme: ScatterTheme::default(),
        design: None,
        annotations: Vec::new(),
        primary_data_cache: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scatter_empty_x_data() {
        let result = scatter(&[], &[1.0, 2.0, 3.0]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "x" })));
    }

    #[test]
    fn test_scatter_empty_y_data() {
        let result = scatter(&[1.0, 2.0, 3.0], &[]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "y" })));
    }

    #[test]
    fn test_scatter_data_length_mismatch() {
        let result = scatter(&[1.0, 2.0], &[1.0, 2.0, 3.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "x",
                y_field: "y",
                x_len: 2,
                y_len: 3,
            })
        ));
    }

    #[test]
    fn test_scatter_nan_in_x() {
        let result = scatter(&[1.0, f64::NAN, 3.0], &[1.0, 2.0, 3.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_scatter_infinity_in_y() {
        let result = scatter(&[1.0, 2.0, 3.0], &[1.0, f64::INFINITY, 3.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_scatter_zero_width() {
        let result = scatter(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0])
            .size(0.0, 400.0)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "width",
                value: 0.0
            })
        ));
    }

    #[test]
    fn test_scatter_negative_height() {
        let result = scatter(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0])
            .size(600.0, -100.0)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "height",
                value: -100.0
            })
        ));
    }

    #[test]
    fn test_scatter_successful_build() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 3.0, 5.0, 4.5];
        let result = scatter(&x, &y).title("Test Chart").color(0x1f77b4).build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_builder_chain() {
        let result = scatter(&[1.0, 2.0], &[3.0, 4.0])
            .title("My Plot")
            .color(0xff0000)
            .point_radius(10.0)
            .opacity(0.5)
            .size(800.0, 600.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_log_x_scale() {
        let x = vec![10.0, 100.0, 1000.0, 10000.0];
        let y = vec![1.0, 2.0, 3.0, 4.0];
        let result = scatter(&x, &y).x_scale(ScaleType::Log).build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_log_y_scale() {
        let x = vec![1.0, 2.0, 3.0, 4.0];
        let y = vec![10.0, 100.0, 1000.0, 10000.0];
        let result = scatter(&x, &y).y_scale(ScaleType::Log).build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_log_xy_scale() {
        let x = vec![10.0, 100.0, 1000.0];
        let y = vec![20.0, 200.0, 2000.0];
        let result = scatter(&x, &y)
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_log_x_negative_values() {
        let x = vec![-10.0, -5.0, 5.0, 10.0];
        let y = vec![1.0, 2.0, 3.0, 4.0];
        let result = scatter(&x, &y).x_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_scatter_log_y_zero_value() {
        let x = vec![1.0, 2.0, 3.0, 4.0];
        let y = vec![0.0, 1.0, 2.0, 3.0];
        let result = scatter(&x, &y).y_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_scatter_log_scale_with_title() {
        let x = vec![10.0, 100.0, 1000.0];
        let y = vec![1.0, 2.0, 3.0];
        let result = scatter(&x, &y)
            .title("Log Scale Plot")
            .x_scale(ScaleType::Log)
            .color(0x1f77b4)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_multiple_series_auto_domain() {
        let x1 = vec![1.0, 2.0, 3.0];
        let y1 = vec![10.0, 20.0, 30.0];
        let x2 = vec![4.0, 5.0, 6.0];
        let y2 = vec![5.0, 15.0, 25.0];
        let result = scatter(&x1, &y1)
            .add_series(&x2, &y2, Some("Series 2"), 0xff7f0e, 4.0, 1.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_range_reversal_rejected() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![10.0, 20.0, 30.0];
        let result = scatter(&x, &y).x_range(100.0, 10.0).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_scatter_log_scale_negative_range_rejected() {
        let x = vec![10.0, 100.0, 1000.0];
        let y = vec![1.0, 2.0, 3.0];
        let result = scatter(&x, &y)
            .y_scale(ScaleType::Log)
            .y_range(-1.0, 100.0)
            .build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_scatter_responsive_size_defaults_and_fixed_opt_in() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 4.0, 8.0];

        crate::assert_default_chart_size(scatter(&x, &y).chart_size);
        crate::assert_fixed_chart_size(scatter(&x, &y).size(320.0, 200.0).chart_size, 320.0, 200.0);
        crate::assert_fill_chart_size(
            scatter(&x, &y)
                .size(320.0, 200.0)
                .fill()
                .min_size(280.0, 180.0)
                .aspect_ratio(1.25)
                .chart_size,
            280.0,
            180.0,
            Some(1.25),
        );
    }

    #[test]
    fn test_scatter_data_shared_via_arc_on_clone() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 4.0, 8.0];
        let x2 = vec![1.5, 2.5, 3.5];
        let y2 = vec![8.0, 4.0, 2.0];
        let chart = scatter(&x, &y).add_series(&x2, &y2, Some("Series 2"), 0xff7f0e, 4.0, 1.0);
        let cloned = chart.clone();

        assert!(Arc::ptr_eq(&chart.x, &cloned.x));
        assert!(Arc::ptr_eq(&chart.y, &cloned.y));
        assert!(Arc::ptr_eq(&chart.series[0].x, &cloned.series[0].x));
        assert!(Arc::ptr_eq(&chart.series[0].y, &cloned.series[0].y));
    }

    #[test]
    fn test_scatter_series_nan() {
        let x1 = vec![1.0, 2.0, 3.0];
        let y1 = vec![1.0, 2.0, 3.0];
        let x2 = vec![1.0, 2.0, 3.0];
        let y2 = vec![1.0, f64::NAN, 3.0];
        let result = scatter(&x1, &y1)
            .add_series(&x2, &y2, Some("Bad"), 0xff0000, 4.0, 1.0)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "series.y",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_scatter_series_length_mismatch() {
        let x1 = vec![1.0, 2.0, 3.0];
        let y1 = vec![1.0, 2.0, 3.0];
        let x2 = vec![1.0, 2.0];
        let y2 = vec![1.0, 2.0, 3.0];
        let result = scatter(&x1, &y1)
            .add_series(&x2, &y2, Some("Short"), 0xff0000, 4.0, 1.0)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "series.x",
                y_field: "series.y",
                ..
            })
        ));
    }

    #[test]
    fn test_scatter_log_x_series_negative() {
        let x1 = vec![10.0, 100.0, 1000.0];
        let y1 = vec![1.0, 2.0, 3.0];
        let x2 = vec![-1.0, 1.0, 10.0];
        let y2 = vec![1.0, 2.0, 3.0];
        let result = scatter(&x1, &y1)
            .x_scale(ScaleType::Log)
            .add_series(&x2, &y2, Some("Bad"), 0xff0000, 4.0, 1.0)
            .build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "series.x",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_scatter_legend_positions_build() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![1.0, 2.0, 3.0];
        for position in [
            LegendPosition::Left,
            LegendPosition::Right,
            LegendPosition::Top,
            LegendPosition::Bottom,
            LegendPosition::Hidden,
        ] {
            let result = scatter(&x, &y)
                .label("Primary")
                .legend_position(position)
                .build();
            assert!(result.is_ok(), "failed for {position:?}");
        }
    }

    #[test]
    fn test_scatter_theme_override() {
        use crate::scatter::ScatterTheme;
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![1.0, 2.0, 3.0];
        let result = scatter(&x, &y).theme(ScatterTheme::default()).build();
        result.unwrap();
    }

    #[test]
    fn test_scatter_graph_ratio() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![1.0, 2.0, 3.0];
        let chart = scatter(&x, &y).graph_ratio(1.0);
        assert_eq!(chart.graph_ratio, 1.0);
    }

    #[test]
    fn scatter_sibling_and_multi_series_element_ids_do_not_collide() {
        let x = [1.0, 2.0, 3.0];
        let y = [1.0, 2.0, 3.0];
        let a = scatter(&x, &y);
        let b = scatter(&x, &y);
        assert_ne!(a.resolved_vello_id(), b.resolved_vello_id());

        let bubble_a = scatter(&x, &y).sizes(&[3.0, 5.0, 7.0]);
        let bubble_b = scatter(&x, &y).sizes(&[3.0, 5.0, 7.0]);
        assert_ne!(bubble_a.resolved_vello_id(), bubble_b.resolved_vello_id());

        // Primary and secondary series slots within the same chart must not collide.
        let explicit = scatter(&x, &y).id("my-scatter");
        assert_eq!(
            explicit.resolved_vello_id(),
            ElementId::Name("my-scatter".into())
        );
        assert_ne!(
            explicit.resolved_vello_id_for("px-scatter-series", 0),
            explicit.resolved_vello_id_for("px-scatter-series", 1),
        );
    }
}
