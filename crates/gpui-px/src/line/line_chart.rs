use super::chart_axis_theme::ChartAxisTheme;
use super::chart_theme::ChartTheme;
use super::misc::format_log_tick;
use super::misc::generate_log_ticks;
use super::types::LegendClickCallback;
use super::types::LegendPosition;
use super::types::LineDataCache;
use super::types::LineSeries;
use crate::annotations::render_annotations_gpui;
use crate::error::ChartError;
use crate::{
    ChartAccessibilitySummary, ChartAnnotation, ChartAnnotationSummary, ChartLegendItem,
    ChartLegendMarker, ChartLegendSummary, ChartSize, DEFAULT_PADDING_FRACTION,
    DEFAULT_TITLE_FONT_SIZE, ErrorBarQuad, IntoTickFormatter, ScaleType, TITLE_AREA_HEIGHT,
    TickFormatter, apply_chart_size, auto_domain_for_scale, axis_ticks_for_scale, default_design,
    extent_padded_iter, finite_range_owned, format_range, format_scale, indexed_label,
    render_error_bars_gpui, render_px_axis, resolved_chart_dimensions, validate_data_array,
    validate_data_length, validate_dimensions, validate_scale_range, validate_scale_values,
};
use d3rs::axis::{AxisConfig, render_axis};
use d3rs::color::D3Color;
use d3rs::grid::{GridConfig, render_grid};
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::scale::{LinearScale, Scale};
use d3rs::shape::{CurveType, LineConfig, LinePoint, StrokeDashArray};
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, IntoElement, Window, div, px, rgb};
use gpui_design::DesignSystem;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// Build or reuse a cached `Arc<[LinePoint]>` slice keyed by the source `x` and `y`
/// `Arc` pointer equality.
fn cached_line_points(
    x: &Arc<[f64]>,
    y: &Arc<[f64]>,
    cache: &mut LineDataCache,
) -> Arc<[LinePoint]> {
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
            *point = LinePoint::new(x, y);
        }
        *cached_x = Arc::clone(x);
        *cached_y = Arc::clone(y);
        return Arc::clone(cached_points);
    }

    let mut points = Vec::with_capacity(point_count);
    points.extend(x.iter().zip(y.iter()).map(|(&x, &y)| LinePoint::new(x, y)));
    let points: Arc<[LinePoint]> = points.into();
    *cache = Some((x.clone(), y.clone(), points.clone()));
    points
}

/// Refill unique same-length storage while validating the new shared inputs.
///
/// This fuses validation with the two coordinate copies. On success the next
/// `cached_line_points` call is a pointer-identity cache hit.
fn refill_line_points_if_reusable(
    x: &Arc<[f64]>,
    y: &Arc<[f64]>,
    cache: &mut LineDataCache,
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

/// Element id scope tags distinguishing charts, the primary line, and each
/// axis' series. Every series rendered from the plot-area loop needs a distinct
/// id across all charts in the frame: the Vello element's default
/// `#[track_caller]` identity is otherwise identical and retained backend state
/// collides.
fn line_series_element_id(chart_scope: u64, axis_tag: &'static str, index: usize) -> ElementId {
    ElementId::NamedInteger(format!("{axis_tag}-{chart_scope:016x}").into(), index as u64)
}

fn legend_item_element_id(chart_scope: u64, series_idx: usize) -> ElementId {
    ElementId::NamedInteger(
        format!("legend-item-{chart_scope:016x}").into(),
        series_idx as u64,
    )
}

fn render_line_selected<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[LinePoint],
    config: &LineConfig,
    renderer: Renderer2D,
    backend: VelloBackend,
    series_id: ElementId,
) -> AnyElement
where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    let config = config.clone().renderer_2d(renderer).vello_backend(backend);
    d3rs::shape::render_line_selected_with_id(x_scale, y_scale, data, &config, series_id)
}

#[cfg(test)]
mod streaming_cache_tests {
    use super::*;

    #[test]
    fn mapped_line_points_reuse_unique_storage_and_preserve_held_frames() {
        let x1: Arc<[f64]> = Arc::from([0.0, 1.0]);
        let y1: Arc<[f64]> = Arc::from([2.0, 3.0]);
        let x2: Arc<[f64]> = Arc::from([4.0, 5.0]);
        let y2: Arc<[f64]> = Arc::from([6.0, 7.0]);
        let x3: Arc<[f64]> = Arc::from([8.0, 9.0]);
        let y3: Arc<[f64]> = Arc::from([10.0, 11.0]);
        let mut cache = None;

        let held_first = cached_line_points(&x1, &y1, &mut cache);
        let second = cached_line_points(&x2, &y2, &mut cache);
        assert_eq!((held_first[0].x, held_first[0].y), (0.0, 2.0));
        assert_eq!((second[0].x, second[0].y), (4.0, 6.0));
        assert_ne!(Arc::as_ptr(&held_first), Arc::as_ptr(&second));

        let reusable_ptr = Arc::as_ptr(&second);
        drop(second);
        let third = cached_line_points(&x3, &y3, &mut cache);
        assert_eq!(Arc::as_ptr(&third), reusable_ptr);
        assert_eq!((third[1].x, third[1].y), (9.0, 11.0));
    }

    #[test]
    fn shared_line_replacement_validates_and_prepares_primary_data() {
        let mut chart = crate::line(&[0.0], &[1.0]);
        chart
            .replace_primary_data_shared(Arc::from([2.0, 3.0]), Arc::from([4.0, 5.0]))
            .unwrap();
        assert_eq!(chart.prepare_primary_data(), 2);
        chart
            .replace_primary_data_shared(Arc::from([1.0]), Arc::from([2.0, 3.0]))
            .unwrap_err();
    }

    #[test]
    fn series_element_ids_are_distinct_per_axis_and_index() {
        // Regression guard: identical element ids across series collapse
        // retained Vello backend state so only one series paints.
        let scope = 0x1234_5678_9abc_def0;
        assert_ne!(
            line_series_element_id(scope, "px-line-series", 0),
            line_series_element_id(scope, "px-line-series", 1)
        );
        assert_ne!(
            line_series_element_id(scope, "px-line-series", 0),
            line_series_element_id(scope, "px-line-series-y2", 0)
        );
        assert_ne!(
            line_series_element_id(scope, "px-line-series", 0),
            line_series_element_id(scope, "px-line-primary", 0)
        );
        assert_eq!(
            line_series_element_id(scope, "px-line-series", 2),
            line_series_element_id(scope, "px-line-series", 2)
        );
    }

    #[test]
    fn series_and_legend_element_ids_are_distinct_across_charts() {
        let chart_a = crate::line(&[1.0, 2.0], &[3.0, 4.0]).id("cea2034-orig");
        let chart_b = crate::line(&[1.0, 2.0], &[3.0, 4.0]).id("cea2034-eq");
        let scope_a = chart_a.chart_scope();
        let scope_b = chart_b.chart_scope();

        assert_ne!(scope_a, scope_b);
        assert_eq!(scope_a, chart_a.chart_scope());
        assert_ne!(
            line_series_element_id(scope_a, "px-line-primary", 0),
            line_series_element_id(scope_b, "px-line-primary", 0)
        );
        assert_ne!(
            line_series_element_id(scope_a, "px-line-series", 0),
            line_series_element_id(scope_b, "px-line-series", 0)
        );
        assert_ne!(
            line_series_element_id(scope_a, "px-line-series-y2", 0),
            line_series_element_id(scope_b, "px-line-series-y2", 0)
        );
        assert_ne!(
            legend_item_element_id(scope_a, 0),
            legend_item_element_id(scope_b, 0)
        );

        // Fallback scope without explicit .id() distinguishes charts by metadata.
        let unlabeled_a = crate::line(&[1.0, 2.0], &[3.0, 4.0]).title("Chart A");
        let unlabeled_b = crate::line(&[1.0, 2.0], &[3.0, 4.0]).title("Chart B");
        assert_ne!(unlabeled_a.chart_scope(), unlabeled_b.chart_scope());
        assert_eq!(unlabeled_a.chart_scope(), unlabeled_a.chart_scope());
    }

    #[test]
    fn invalid_shared_line_replacement_does_not_poison_current_data() {
        let original_x: Arc<[f64]> = Arc::from([0.0, 1.0]);
        let original_y: Arc<[f64]> = Arc::from([2.0, 3.0]);
        let mut chart = crate::line(&original_x, &original_y);
        assert_eq!(chart.prepare_primary_data(), 2);

        assert!(matches!(
            chart.replace_primary_data_shared(Arc::from([4.0, f64::NAN]), Arc::from([5.0, 6.0]),),
            Err(ChartError::InvalidData { field: "x", .. })
        ));
        assert_eq!(chart.x.as_ref(), original_x.as_ref());
        assert_eq!(chart.y.as_ref(), original_y.as_ref());
        assert_eq!(chart.prepare_primary_data(), 2);

        let mut empty_chart = crate::line(&[], &[]);
        empty_chart.prepare_primary_data();
        assert!(matches!(
            empty_chart.replace_primary_data_shared(Arc::from([]), Arc::from([])),
            Err(ChartError::EmptyData { field: "x" })
        ));
    }
}

/// Line chart builder.
#[derive(Clone)]
pub struct LineChart {
    pub(super) x: Arc<[f64]>,
    // Primary series (backwards compatible)
    pub(super) y: Arc<[f64]>,
    pub(super) label: Option<String>,
    pub(super) color: u32,
    pub(super) stroke_width: f32,
    pub(super) opacity: f32,
    pub(super) renderer_2d: Renderer2D,
    pub(super) vello_backend: VelloBackend,
    // Additional series
    pub(super) series: Vec<LineSeries>,
    // Common settings
    pub(super) title: Option<String>,
    pub(super) x_label: Option<String>,
    pub(super) y_label: Option<String>,
    pub(super) curve: CurveType,
    pub(super) show_points: bool,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) chart_size: ChartSize,
    pub(super) right_margin: Option<f64>,
    pub(super) x_scale_type: ScaleType,
    pub(super) y_scale_type: ScaleType,
    pub(super) x_range: Option<[f64; 2]>,
    pub(super) y_range: Option<[f64; 2]>,
    pub(super) show_legend: bool,
    pub(super) legend_position: LegendPosition,
    /// Whether `legend_position` was explicitly set by user
    pub(super) legend_position_explicit: bool,
    /// Target aspect ratio for the graph (height = width * ratio)
    pub(super) graph_ratio: f32,
    pub(super) theme: ChartTheme,
    pub(super) design: Option<Arc<DesignSystem>>,
    // Secondary Y-axis settings
    pub(super) y2_label: Option<String>,
    pub(super) y2_range: Option<[f64; 2]>,
    /// Set of hidden series indices (0 = primary series, 1+ = additional series)
    pub(super) hidden_series: HashSet<usize>,
    /// Callback when a legend item is clicked (receives series index)
    pub(super) on_legend_click: Option<LegendClickCallback>,
    /// Optional dash pattern for the primary series
    pub(super) dash_array: Option<StrokeDashArray>,
    /// Optional symmetric Y error bars on the primary series
    pub(super) error_y: Option<Arc<[f64]>>,
    /// Custom tick formatters & tick count
    pub(super) x_tick_format: Option<TickFormatter>,
    pub(super) y_tick_format: Option<TickFormatter>,
    pub(super) tick_count: Option<usize>,
    /// Annotations rendered over the plot area and exposed for QA/host integrations.
    pub(super) annotations: Vec<ChartAnnotation>,
    /// Optional explicit element scope identifier so multiple charts in the
    /// same view do not collide on retained Vello state or legend item IDs.
    pub(super) chart_id: Option<ElementId>,
    /// Cache of mapped primary points keyed by source `(x, y)` `Arc` pointer equality.
    pub(super) primary_data_cache: LineDataCache,
}

impl std::fmt::Debug for LineChart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineChart")
            .field("x_len", &self.x.len())
            .field("y_len", &self.y.len())
            .field("series_count", &self.series.len())
            .field("title", &self.title)
            .field("hidden_series", &self.hidden_series)
            .finish_non_exhaustive()
    }
}

impl LineChart {
    /// Set an explicit element identifier scope for this chart.
    ///
    /// When multiple line charts render in the same view, give each chart a
    /// distinct identifier so retained backend series state and interactive
    /// legend items stay isolated per chart.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.chart_id = Some(id.into());
        self
    }

    fn chart_scope(&self) -> u64 {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();
        if let Some(id) = &self.chart_id {
            "id".hash(&mut hasher);
            format!("{id:?}").hash(&mut hasher);
        } else {
            "auto".hash(&mut hasher);
            self.title.hash(&mut hasher);
            self.x_label.hash(&mut hasher);
            self.y_label.hash(&mut hasher);
            self.y2_label.hash(&mut hasher);
            self.label.hash(&mut hasher);
            self.color.hash(&mut hasher);
            self.x.len().hash(&mut hasher);
            self.series.len().hash(&mut hasher);
            for s in &self.series {
                s.label.hash(&mut hasher);
                s.color.hash(&mut hasher);
                s.use_secondary_axis.hash(&mut hasher);
                s.y.len().hash(&mut hasher);
            }
            self.width.to_bits().hash(&mut hasher);
            self.height.to_bits().hash(&mut hasher);
            self.x.first().copied().map(f64::to_bits).hash(&mut hasher);
            self.y.first().copied().map(f64::to_bits).hash(&mut hasher);
            self.y.last().copied().map(f64::to_bits).hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Set right-side plot padding when no secondary axis is present.
    ///
    /// Defaults to 20 pixels. Non-finite and negative values resolve to zero.
    /// Secondary-axis charts retain the space required by their axis.
    pub fn right_margin(mut self, pixels: f64) -> Self {
        self.right_margin = Some(if pixels.is_finite() {
            pixels.max(0.0)
        } else {
            0.0
        });
        self
    }

    /// Select the high-level 2D renderer. Vello is the default when enabled.
    pub fn renderer_2d(mut self, renderer: Renderer2D) -> Self {
        self.renderer_2d = renderer;
        self
    }

    /// Select the Vello WGPU/CPU backend used when [`Renderer2D::Vello`] is
    /// selected.
    pub fn vello_backend(mut self, backend: VelloBackend) -> Self {
        self.vello_backend = backend;
        self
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
        if !refill_line_points_if_reusable(&x, &y, &mut self.primary_data_cache)? {
            validate_data_array(&x, "x")?;
            validate_data_array(&y, "y")?;
            validate_data_length(x.len(), y.len(), "x", "y")?;
        }
        self.x = x;
        self.y = y;
        Ok(self)
    }

    /// Prepare the primary mapped-point cache ahead of rendering.
    ///
    /// Returns the number of prepared points. This is useful for streaming
    /// hosts that update data before GPUI constructs the next element.
    pub fn prepare_primary_data(&mut self) -> usize {
        cached_line_points(&self.x, &self.y, &mut self.primary_data_cache).len()
    }

    /// Export this line chart as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this line chart as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        let mut series = Vec::with_capacity(1 + self.series.len());

        if !self.hidden_series.contains(&0) {
            series.push(crate::static_export::StaticXySeries {
                x: &self.x,
                y: &self.y,
                label: self.label.as_deref(),
                color: self.color,
                opacity: self.opacity,
                stroke_width: self.stroke_width,
                point_radius: if self.show_points { 3.0 } else { 0.0 },
                use_secondary_y: false,
            });
        }

        for (index, line_series) in self.series.iter().enumerate() {
            let series_index = index + 1;
            if self.hidden_series.contains(&series_index) {
                continue;
            }

            series.push(crate::static_export::StaticXySeries {
                x: line_series.x.as_deref().unwrap_or(&self.x),
                y: &line_series.y,
                label: line_series.label.as_deref(),
                color: line_series.color,
                opacity: line_series.opacity,
                stroke_width: line_series.stroke_width,
                point_radius: if self.show_points { 3.0 } else { 0.0 },
                use_secondary_y: line_series.use_secondary_axis,
            });
        }

        crate::static_export::render_line_svg_with_meta(
            self.title.as_deref(),
            self.x_scale_type,
            self.y_scale_type,
            self.x_range,
            self.y_range,
            self.y2_range,
            &series,
            crate::static_export::StaticXyMeta {
                primary_symbol: d3rs::shape::SymbolType::Circle,
                series_symbols: &[],
                sizes: None,
                point_colors: None,
                color_scale: None,
                show_colorbar: false,
                error_x: None,
                error_y: (!self.hidden_series.contains(&0))
                    .then_some(self.error_y.as_deref())
                    .flatten(),
                x_label: self.x_label.as_deref(),
                y_label: self.y_label.as_deref(),
                annotations: &self.annotations,
                x_tick_format: self.x_tick_format.as_ref(),
                y_tick_format: self.y_tick_format.as_ref(),
                tick_count: self.tick_count,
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
                    marker: ChartLegendMarker::Line,
                    hidden: self.hidden_series.contains(&0),
                    uses_secondary_axis: false,
                });
            }

            items.extend(
                self.series
                    .iter()
                    .enumerate()
                    .filter_map(|(index, series)| {
                        series.label.as_ref().map(|label| {
                            let series_index = index + 1;
                            ChartLegendItem {
                                series_index,
                                label: label.clone(),
                                color: series.color,
                                marker: ChartLegendMarker::Line,
                                hidden: self.hidden_series.contains(&series_index),
                                uses_secondary_axis: series.use_secondary_axis,
                            }
                        })
                    }),
            );
        }

        ChartLegendSummary::new(
            "line",
            self.show_legend,
            self.legend_position,
            self.legend_position_explicit,
            items,
        )
    }

    /// Return structured annotation metadata for this chart.
    pub fn annotation_summary(&self) -> ChartAnnotationSummary {
        ChartAnnotationSummary::new("line", self.annotations.clone())
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let series_count = 1 + self.series.len();
        let datum_count = self.x.len()
            + self
                .series
                .iter()
                .map(|series| series.x.as_deref().unwrap_or(&self.x).len())
                .sum::<usize>();
        let x_range = finite_range_owned(
            self.x.iter().copied().chain(
                self.series
                    .iter()
                    .flat_map(|series| series.x.as_deref().unwrap_or(&self.x).iter().copied()),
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
        let hidden_count = self.hidden_series.len();
        let secondary_count = self
            .series
            .iter()
            .filter(|series| series.use_secondary_axis)
            .count();
        let title = self.title.clone();
        let name = title.as_deref().unwrap_or("Line chart");
        let secondary = if secondary_count > 0 {
            format!(" {secondary_count} series use the secondary Y axis.")
        } else {
            String::new()
        };
        let hidden = if hidden_count > 0 {
            format!(" {hidden_count} series are hidden.")
        } else {
            String::new()
        };
        let description = format!(
            "{name}: line chart with {series_count} series and {datum_count} points. {}, {}. X scale {}, Y scale {}.{secondary}{hidden}",
            format_range("X", x_range),
            format_range("Y", y_range),
            format_scale(self.x_scale_type),
            format_scale(self.y_scale_type)
        );

        ChartAccessibilitySummary {
            chart_type: "line",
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

    /// Set X-axis label.
    pub fn x_label(mut self, label: impl Into<String>) -> Self {
        self.x_label = Some(label.into());
        self
    }

    /// Set Y-axis label.
    pub fn y_label(mut self, label: impl Into<String>) -> Self {
        self.y_label = Some(label.into());
        self
    }

    /// Set label for legend entry.
    ///
    /// When a label is set, the legend will automatically be shown.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// let chart = line(&[1.0, 2.0], &[1.0, 2.0])
    ///     .label("Series A")
    ///     .build();
    /// ```
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self.show_legend = true;
        self
    }

    /// Set line color as 24-bit RGB hex value (format: 0xRRGGBB).
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// let chart = line(&[1.0], &[1.0])
    ///     .color(0xff7f0e)  // Plotly orange
    ///     .build();
    /// ```
    pub fn color(mut self, hex: u32) -> Self {
        self.color = hex;
        self
    }

    /// Set line stroke width in pixels.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width;
        self
    }

    /// Set line opacity (0.0 - 1.0).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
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

    /// Set the stroke dash array pattern for the primary series.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::{line, StrokeDashArray};
    /// let chart = line(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0])
    ///     .dash_array(StrokeDashArray::Dashed)
    ///     .build();
    /// ```
    pub fn dash_array(mut self, pattern: StrokeDashArray) -> Self {
        self.dash_array = Some(pattern);
        self
    }

    /// Set a named dash style without exposing the underlying D3 type identity.
    pub fn dash_style(mut self, style: &str) -> Self {
        self.dash_array = match style {
            "dotted" => Some(StrokeDashArray::Dotted),
            "dashed" => Some(StrokeDashArray::Dashed),
            "dash_dot" => Some(StrokeDashArray::DashDot),
            _ => None,
        };
        self
    }

    /// Set curve interpolation type.
    pub fn curve(mut self, curve: CurveType) -> Self {
        self.curve = curve;
        self
    }

    /// Show data points on the line.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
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
    /// use gpui_px::{line, ScaleType};
    /// let chart = line(&[10.0, 100.0, 1000.0], &[1.0, 2.0, 3.0])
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

    /// Set the X-axis display range.
    ///
    /// When set, only data points within this range are displayed, and the
    /// axis is scaled to show exactly this range. Points outside the range
    /// are clipped.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// // Show only the range from 100 Hz to 10000 Hz
    /// let chart = line(&[20.0, 100.0, 1000.0, 10000.0, 20000.0], &[1.0, 2.0, 3.0, 4.0, 5.0])
    ///     .x_range(100.0, 10000.0)
    ///     .build();
    /// ```
    pub fn x_range(mut self, min: f64, max: f64) -> Self {
        self.x_range = Some([min, max]);
        self
    }

    /// Set the Y-axis display range.
    ///
    /// When set, only data points within this range are displayed, and the
    /// axis is scaled to show exactly this range. Points outside the range
    /// are clipped.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// // Show only Y values from -10 dB to +10 dB
    /// let chart = line(&[1.0, 2.0, 3.0, 4.0], &[-20.0, 5.0, -5.0, 15.0])
    ///     .y_range(-10.0, 10.0)
    ///     .build();
    /// ```
    pub fn y_range(mut self, min: f64, max: f64) -> Self {
        self.y_range = Some([min, max]);
        self
    }

    /// Set custom X-axis tick formatter (`d3-format` specifier such as `".2s"` or closure).
    pub fn x_tick_format(mut self, format: impl IntoTickFormatter) -> Self {
        self.x_tick_format = Some(format.into_tick_formatter());
        self
    }

    /// Set custom Y-axis tick formatter (`d3-format` specifier such as `".1f"` or closure).
    pub fn y_tick_format(mut self, format: impl IntoTickFormatter) -> Self {
        self.y_tick_format = Some(format.into_tick_formatter());
        self
    }

    /// Set approximate tick count for X and Y axes.
    pub fn tick_count(mut self, count: usize) -> Self {
        self.tick_count = Some(count.max(2));
        self
    }

    /// Set symmetric Y error-bar half-heights on the primary series.
    pub fn error_y(mut self, errors: &[f64]) -> Self {
        self.error_y = Some(Arc::from(errors));
        self
    }

    /// Compute the effective `(x_domain, y_domain)` resolved by this chart,
    /// including visible per-series `series.x` and excluding [`Self::hidden_series`].
    #[allow(clippy::type_complexity)]
    pub fn effective_domains(&self) -> Result<((f64, f64), (f64, f64)), ChartError> {
        let primary_hidden = self.hidden_series.contains(&0);

        let x_domain = if let Some([min, max]) = self.x_range {
            validate_scale_range(min, max, self.x_scale_type, "x_range")?;
            (min, max)
        } else {
            let mut x_iter = (!primary_hidden)
                .then(|| self.x.iter().copied())
                .into_iter()
                .flatten()
                .chain(
                    self.series
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| !self.hidden_series.contains(&(i + 1)))
                        .flat_map(|(_, s)| s.x.as_deref().unwrap_or(&self.x).iter().copied()),
                )
                .peekable();
            if x_iter.peek().is_none() {
                auto_domain_for_scale(
                    self.x_scale_type,
                    self.x.iter().copied(),
                    DEFAULT_PADDING_FRACTION,
                )
            } else {
                auto_domain_for_scale(self.x_scale_type, x_iter, DEFAULT_PADDING_FRACTION)
            }
        };

        let y_domain = if let Some([min, max]) = self.y_range {
            validate_scale_range(min, max, self.y_scale_type, "y_range")?;
            (min, max)
        } else {
            let err_y_iter = (!primary_hidden)
                .then(|| {
                    self.error_y.iter().flat_map(|errs| {
                        self.y
                            .iter()
                            .zip(errs.iter())
                            .flat_map(|(&y, &e)| [y - e, y + e])
                    })
                })
                .into_iter()
                .flatten();
            let mut y_iter = (!primary_hidden)
                .then(|| self.y.iter().copied())
                .into_iter()
                .flatten()
                .chain(
                    self.series
                        .iter()
                        .enumerate()
                        .filter(|(i, s)| {
                            !s.use_secondary_axis && !self.hidden_series.contains(&(i + 1))
                        })
                        .flat_map(|(_, s)| s.y.iter().copied()),
                )
                .chain(err_y_iter)
                .peekable();
            if y_iter.peek().is_none() {
                auto_domain_for_scale(
                    self.y_scale_type,
                    self.y.iter().copied(),
                    DEFAULT_PADDING_FRACTION,
                )
            } else if self.y_scale_type.requires_positive() {
                auto_domain_for_scale(
                    self.y_scale_type,
                    y_iter.filter(|&v| v > 0.0),
                    DEFAULT_PADDING_FRACTION,
                )
            } else {
                auto_domain_for_scale(self.y_scale_type, y_iter, DEFAULT_PADDING_FRACTION)
            }
        };

        Ok((x_domain, y_domain))
    }

    /// Add an additional data series to the chart.
    ///
    /// All series share the same X-axis data. This allows overlaying multiple
    /// lines on a single chart.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// let x = vec![1.0, 2.0, 3.0];
    /// let y1 = vec![1.0, 2.0, 3.0];
    /// let y2 = vec![3.0, 2.0, 1.0];
    /// let chart = line(&x, &y1)
    ///     .label("Series 1")
    ///     .color(0x3b82f6)
    ///     .add_series(&y2, Some("Series 2"), 0xff7f0e, 2.0, 1.0)
    ///     .build();
    /// ```
    pub fn add_series(
        mut self,
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        stroke_width: f32,
        opacity: f32,
    ) -> Self {
        self.series.push(LineSeries {
            x: None,
            y: Arc::from(y),
            label: label.map(std::convert::Into::into),
            color,
            stroke_width,
            opacity,
            use_secondary_axis: false,
            dash_array: None,
            data_cache: None,
        });
        // Auto-enable legend if any series has a label
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Add an additional series with custom X values.
    ///
    /// Use this when the series has different X coordinates than the primary series.
    /// Useful for reference lines or overlaying data with different sampling.
    pub fn add_series_with_x(
        mut self,
        x: &[f64],
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        stroke_width: f32,
        opacity: f32,
    ) -> Self {
        self.series.push(LineSeries {
            x: Some(Arc::from(x)),
            y: Arc::from(y),
            label: label.map(std::convert::Into::into),
            color,
            stroke_width,
            opacity,
            use_secondary_axis: false,
            dash_array: None,
            data_cache: None,
        });
        // Auto-enable legend if any series has a label
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Set label for secondary Y-axis (right side).
    ///
    /// When a secondary axis label is set, series added with `add_series_y2`
    /// will be plotted against the right Y-axis.
    pub fn y2_label(mut self, label: impl Into<String>) -> Self {
        self.y2_label = Some(label.into());
        self
    }

    /// Set the secondary Y-axis display range.
    ///
    /// This sets the range for series added with `add_series_y2`.
    pub fn y2_range(mut self, min: f64, max: f64) -> Self {
        self.y2_range = Some([min, max]);
        self
    }

    /// Add a series that uses the secondary (right) Y-axis.
    ///
    /// Series added with this method will be plotted against a separate
    /// Y-axis on the right side of the chart.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// let x = vec![1.0, 2.0, 3.0];
    /// let spl = vec![80.0, 85.0, 82.0];  // SPL in dB
    /// let di = vec![5.0, 6.0, 5.5];      // Directivity Index
    /// let chart = line(&x, &spl)
    ///     .label("SPL")
    ///     .y_label("SPL (dB)")
    ///     .y2_label("DI (dB)")
    ///     .add_series_y2(&di, Some("DI"), 0xff7f0e, 2.0, 1.0)
    ///     .build();
    /// ```
    pub fn add_series_y2(
        mut self,
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        stroke_width: f32,
        opacity: f32,
    ) -> Self {
        self.series.push(LineSeries {
            x: None,
            y: Arc::from(y),
            label: label.map(std::convert::Into::into),
            color,
            stroke_width,
            opacity,
            use_secondary_axis: true,
            dash_array: None,
            data_cache: None,
        });
        // Auto-enable legend if any series has a label
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Add a series with custom X values that uses the secondary (right) Y-axis.
    pub fn add_series_y2_with_x(
        mut self,
        x: &[f64],
        y: &[f64],
        label: Option<impl Into<String>>,
        color: u32,
        stroke_width: f32,
        opacity: f32,
    ) -> Self {
        self.series.push(LineSeries {
            x: Some(Arc::from(x)),
            y: Arc::from(y),
            label: label.map(std::convert::Into::into),
            color,
            stroke_width,
            opacity,
            use_secondary_axis: true,
            dash_array: None,
            data_cache: None,
        });
        // Auto-enable legend if any series has a label
        if self.series.iter().any(|s| s.label.is_some()) {
            self.show_legend = true;
        }
        self
    }

    /// Set the stroke dash pattern for the most recently added series.
    ///
    /// This applies to whichever series was last pushed via `add_series*`
    /// (primary or secondary axis). If no additional series has been added,
    /// this is a no-op — use [`Self::dash_array`] to style the primary series
    /// supplied to [`line`].
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::{line, StrokeDashArray};
    /// let x = vec![1.0, 2.0, 3.0];
    /// let spl = vec![80.0, 85.0, 82.0];
    /// let di = vec![5.0, 6.0, 5.5];
    /// let chart = line(&x, &spl)
    ///     .label("SPL")
    ///     .add_series_y2(&di, Some("DI"), 0xff7f0e, 2.0, 1.0)
    ///     .series_dash_array(StrokeDashArray::Dashed)
    ///     .build();
    /// ```
    pub fn series_dash_array(mut self, pattern: StrokeDashArray) -> Self {
        if let Some(last) = self.series.last_mut() {
            last.dash_array = Some(pattern);
        }
        self
    }

    /// Set named dash style most recently appended series.
    pub fn series_dash_style(mut self, style: &str) -> Self {
        if let Some(last) = self.series.last_mut() {
            last.dash_array = match style {
                "dotted" => Some(StrokeDashArray::Dotted),
                "dashed" => Some(StrokeDashArray::Dashed),
                "dash_dot" => Some(StrokeDashArray::DashDot),
                _ => None,
            };
        }
        self
    }

    /// Set the chart theme.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::{line, ChartTheme};
    /// let chart = line(&[1.0, 2.0], &[1.0, 2.0])
    ///     .theme(ChartTheme::default())
    ///     .build();
    /// ```
    pub fn theme(mut self, theme: ChartTheme) -> Self {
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
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::{line, LegendPosition};
    /// let chart = line(&[1.0, 2.0], &[1.0, 2.0])
    ///     .label("Data")
    ///     .legend_position(LegendPosition::Bottom)
    ///     .build();
    /// ```
    pub fn legend_position(mut self, position: LegendPosition) -> Self {
        self.legend_position = position;
        self.legend_position_explicit = true;
        self
    }

    /// Set which series are hidden (not rendered).
    ///
    /// Series are indexed starting from 0 (primary series), then 1, 2, etc. for
    /// additional series added via `add_series()`.
    ///
    /// Hidden series still appear in the legend (grayed out) and can be toggled
    /// back on by clicking if `on_legend_click` is set.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    ///
    /// let chart = line(&[1.0, 2.0], &[1.0, 2.0])
    ///     .hidden_series(&[1, 2]) // Hide series 1 and 2
    ///     .build();
    /// ```
    pub fn hidden_series(mut self, indices: &[usize]) -> Self {
        self.hidden_series = indices.iter().copied().collect();
        self
    }

    /// Set callback for when a legend item is clicked.
    ///
    /// The callback receives the series index (0 = primary, 1+ = additional series).
    /// Use this to implement toggle visibility by updating `hidden_series` and re-rendering.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// use std::rc::Rc;
    /// use std::cell::RefCell;
    ///
    /// let hidden = Rc::new(RefCell::new(std::collections::HashSet::new()));
    /// let hidden_clone = hidden.clone();
    ///
    /// let chart = line(&[1.0, 2.0], &[1.0, 2.0])
    ///     .on_legend_click(move |index, _window, _cx| {
    ///         let mut set = hidden_clone.borrow_mut();
    ///         if set.contains(&index) {
    ///             set.remove(&index);
    ///         } else {
    ///             set.insert(index);
    ///         }
    ///         // Trigger re-render here
    ///     })
    ///     .build();
    /// ```
    pub fn on_legend_click<F>(mut self, callback: F) -> Self
    where
        F: Fn(usize, &mut Window, &mut App) + 'static,
    {
        self.on_legend_click = Some(Rc::new(callback));
        self
    }

    /// Set the target aspect ratio for the graph area.
    ///
    /// The ratio is defined as `height / width`. Default is `1.414` (≈ √2, similar to A4 paper).
    ///
    /// When a legend is shown and `legend_position` is not explicitly set,
    /// the legend position is automatically chosen to achieve an aspect ratio
    /// closest to this target ratio.
    ///
    /// # Example
    /// ```rust,no_run
    /// use gpui_px::line;
    /// let chart = line(&[1.0, 2.0], &[1.0, 2.0])
    ///     .label("Data")
    ///     .graph_ratio(1.0)  // Square aspect ratio
    ///     .build();
    /// ```
    pub fn graph_ratio(mut self, ratio: f32) -> Self {
        self.graph_ratio = ratio;
        self
    }

    /// Generic chart content builder for any X/Y scale combination.
    #[allow(clippy::too_many_arguments)]
    fn build_chart_with_scales(
        &self,
        x_scale: &crate::PxScale,
        y_scale: &crate::PxScale,
        y2_scale: &LinearScale,
        x_axis_config: AxisConfig,
        y_axis_config: AxisConfig,
        y2_axis_config: AxisConfig,
        plot_width: f64,
        plot_height: f64,
        grid_config: &GridConfig,
        axis_theme: &ChartAxisTheme,
        primary_hidden: bool,
        primary_data: &[LinePoint],
        primary_config: &LineConfig,
        series_data_configs: &[(Arc<[LinePoint]>, LineConfig)],
        secondary_series_data_configs: &[(Arc<[LinePoint]>, LineConfig)],
        has_secondary_axis: bool,
    ) -> AnyElement {
        let chart_scope = self.chart_scope();
        let mut plot_area = div()
            .id(ElementId::Name(format!("px-plot-{chart_scope:016x}").into()))
            .w(px(plot_width as f32))
            .h(px(plot_height as f32))
            .relative()
            .overflow_hidden()
            .bg(self.theme.plot_background)
            .child(render_grid(
                x_scale,
                y_scale,
                grid_config,
                plot_width as f32,
                plot_height as f32,
                axis_theme,
            ));

        if !primary_hidden
            && let Some(errs_y) = &self.error_y
        {
            let (y_dom_min, _) = y_scale.domain();
            let mut ebars = Vec::new();
            for ((&x, &y), &ey) in self.x.iter().zip(self.y.iter()).zip(errs_y.iter()) {
                if ey <= 0.0 {
                    continue;
                }
                let lo = if self.y_scale_type.requires_positive() {
                    (y - ey).max(y_dom_min.max(1e-10))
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
            let mut err_rgba = D3Color::from_hex(self.color).to_rgba();
            err_rgba.a = (self.opacity * 0.75).clamp(0.25, 0.9);
            if let Some(err_el) = render_error_bars_gpui(ebars, err_rgba, 1.25) {
                plot_area = plot_area.child(err_el);
            }
        }

        for (index, (series_data, series_config)) in series_data_configs.iter().enumerate() {
            plot_area = plot_area.child(render_line_selected(
                x_scale,
                y_scale,
                series_data.as_ref(),
                series_config,
                self.renderer_2d,
                self.vello_backend,
                line_series_element_id(chart_scope, "px-line-series", index),
            ));
        }

        if !primary_hidden {
            plot_area = plot_area.child(render_line_selected(
                x_scale,
                y_scale,
                primary_data,
                primary_config,
                self.renderer_2d,
                self.vello_backend,
                line_series_element_id(chart_scope, "px-line-primary", 0),
            ));
        }

        for (index, (series_data, series_config)) in
            secondary_series_data_configs.iter().enumerate()
        {
            plot_area = plot_area.child(render_line_selected(
                x_scale,
                y2_scale,
                series_data.as_ref(),
                series_config,
                self.renderer_2d,
                self.vello_backend,
                line_series_element_id(chart_scope, "px-line-series-y2", index),
            ));
        }

        if let Some(ann_el) = render_annotations_gpui(
            &self.annotations,
            x_scale,
            y_scale,
            None,
            plot_width as f32,
            plot_height as f32,
        ) {
            plot_area = plot_area.child(ann_el);
        }

        let x_ticks = axis_ticks_for_scale(
            x_scale,
            self.x_scale_type,
            x_axis_config.tick_count,
            self.x_tick_format.as_ref(),
        );
        let y_ticks = axis_ticks_for_scale(
            y_scale,
            self.y_scale_type,
            y_axis_config.tick_count,
            self.y_tick_format.as_ref(),
        );

        let left_axis = render_px_axis(
            y_scale,
            &y_axis_config,
            plot_height as f32,
            axis_theme,
            y_ticks.as_deref(),
        );
        let bottom_axis = render_px_axis(
            x_scale,
            &x_axis_config,
            plot_width as f32,
            axis_theme,
            x_ticks.as_deref(),
        );

        if has_secondary_axis {
            div()
                .flex()
                .child(left_axis)
                .child(div().flex().flex_col().child(plot_area).child(bottom_axis))
                .child(render_axis(
                    y2_scale,
                    &y2_axis_config,
                    plot_height as f32,
                    axis_theme,
                ))
                .into_any_element()
        } else {
            div()
                .flex()
                .child(left_axis)
                .child(div().flex().flex_col().child(plot_area).child(bottom_axis))
                .into_any_element()
        }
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

        if let Some(ref err_y) = self.error_y {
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
            validate_data_array(&series.y, "series.y")?;
            if let Some(ref x) = series.x {
                // Series has custom X values
                validate_data_array(x, "series.x")?;
                validate_data_length(x.len(), series.y.len(), "series.x", "series.y")?;
                validate_scale_values(x, self.x_scale_type, "series.x")?;
            } else {
                // Series shares primary X values
                validate_data_length(self.x.len(), series.y.len(), "x", "series.y")?;
            }
            if !series.use_secondary_axis {
                validate_scale_values(&series.y, self.y_scale_type, "series.y")?;
            }
        }

        validate_scale_values(&self.x, self.x_scale_type, "x")?;
        validate_scale_values(&self.y, self.y_scale_type, "y")?;

        // Check if we have secondary axis series
        let has_secondary_axis = self.series.iter().any(|s| s.use_secondary_axis);

        // Define margins - must match the rendered axis sizes
        // Left margin must match the Y-axis total_size() so control point overlays align
        let margin_left = {
            let mut axis = d3rs::axis::AxisConfig::left().with_design(&design);
            if self.y_label.is_some() {
                // title_font_size(12) + title_padding(8) = 20 added to base 60
                axis = axis.with_title(String::new());
            }
            f64::from(axis.total_size())
        };
        let margin_bottom = 30.0 + if self.x_label.is_some() { 18.0 } else { 0.0 };
        let margin_top = 10.0;
        let margin_right = if has_secondary_axis {
            let mut axis = d3rs::axis::AxisConfig::right().with_design(&design);
            if self.y2_label.is_some() {
                axis = axis.with_title(String::new());
            }
            f64::from(axis.total_size())
        } else {
            self.right_margin.unwrap_or(20.0)
        };

        // Calculate plot area (reserve space for title if present)
        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        let legend_gap = 20.0; // Gap between chart and legend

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
        // Estimate ~7 pixels per character for text_xs font
        let estimated_text_width = (max_label_len as f32) * 7.0;
        let single_item_width = 16.0 + 8.0 + estimated_text_width + 16.0; // color + gap + text + padding
        let single_item_height = 24.0; // Approximate height for a legend item with padding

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

        // Compute effective X and Y domains (including visible custom `series.x` and excluding `hidden_series`)
        let ((x_min, x_max), (y_min, y_max)) = self.effective_domains()?;

        // Calculate secondary Y axis domain if needed (excluding hidden series)
        let (y2_min, y2_max) = if has_secondary_axis {
            if let Some([min, max]) = self.y2_range {
                validate_scale_range(min, max, ScaleType::Linear, "y2_range")?;
                (min, max)
            } else {
                let mut secondary_iter = self
                    .series
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| {
                        s.use_secondary_axis && !self.hidden_series.contains(&(i + 1))
                    })
                    .flat_map(|(_, s)| s.y.iter())
                    .copied()
                    .peekable();
                if secondary_iter.peek().is_none() {
                    (0.0, 1.0) // Default fallback
                } else {
                    extent_padded_iter(secondary_iter, DEFAULT_PADDING_FRACTION)
                }
            }
        } else {
            (0.0, 1.0) // Placeholder, won't be used
        };

        // Create data points for primary series, reusing the cache when the
        // source `Arc`s have not changed.
        let primary_hidden = self.hidden_series.contains(&0);

        let primary_data = cached_line_points(&self.x, &self.y, &mut self.primary_data_cache);
        let x_viewport = self.x_range;
        let primary_render_data = crate::decimation::decimate_line_points_in_viewport(
            &primary_data,
            x_viewport,
            crate::decimation::DECIMATION_BUDGET,
        );

        // Create configs for primary series
        let mut primary_config = LineConfig::from_design(&design)
            .stroke_color(D3Color::from_hex(self.color))
            .stroke_width(self.stroke_width)
            .opacity(self.opacity)
            .curve(self.curve)
            .show_points(self.show_points);
        if let Some(da) = self.dash_array.clone() {
            primary_config = primary_config.dash_array(da);
        }

        // Prepare additional series data and configs, separating primary and secondary axis series
        // Skip hidden series
        let mut series_data_configs: Vec<(Arc<[LinePoint]>, LineConfig)> = Vec::new();
        let mut secondary_series_data_configs: Vec<(Arc<[LinePoint]>, LineConfig)> = Vec::new();
        for (i, series) in self.series.iter_mut().enumerate() {
            if self.hidden_series.contains(&(i + 1)) {
                continue;
            }

            let x_values = series.x.as_ref().unwrap_or(&self.x);
            let series_points = cached_line_points(x_values, &series.y, &mut series.data_cache);
            let series_points = crate::decimation::decimate_line_points_in_viewport(
                &series_points,
                x_viewport,
                crate::decimation::DECIMATION_BUDGET,
            );

            let mut series_config = LineConfig::from_design(&design)
                .stroke_color(D3Color::from_hex(series.color))
                .stroke_width(series.stroke_width)
                .opacity(series.opacity)
                .curve(self.curve)
                .show_points(self.show_points);
            if let Some(da) = series.dash_array.clone() {
                series_config = series_config.dash_array(da);
            }

            if series.use_secondary_axis {
                secondary_series_data_configs.push((series_points, series_config));
            } else {
                series_data_configs.push((series_points, series_config));
            }
        }

        let axis_theme = ChartAxisTheme {
            axis_line_color: self.theme.axis_line_color,
            axis_label_color: self.theme.axis_label_color,
        };

        let grid_config = GridConfig::with_lines()
            .with_design(&design)
            .with_line_opacity(0.3);

        // Build the element based on scale types
        let y2_scale = LinearScale::new()
            .domain(y2_min, y2_max)
            .range(plot_height, 0.0);

        let x_scale = crate::PxScale::new(self.x_scale_type, x_min, x_max, 0.0, plot_width);
        let y_scale = crate::PxScale::new(self.y_scale_type, y_min, y_max, plot_height, 0.0);

        let mut y_axis_config = AxisConfig::left().with_design(&design);
        if let Some(tc) = self.tick_count {
            y_axis_config = y_axis_config.with_ticks(tc);
        }
        if matches!(self.y_scale_type, ScaleType::Log) && self.y_tick_format.is_none() {
            let y_ticks = generate_log_ticks(y_min, y_max);
            y_axis_config = y_axis_config
                .with_tick_values(y_ticks.to_vec())
                .with_formatter(format_log_tick);
        }
        if let Some(ref label) = self.y_label {
            y_axis_config = y_axis_config.with_title(label.clone());
        }

        let mut x_axis_config = AxisConfig::bottom().with_design(&design);
        if matches!(self.x_scale_type, ScaleType::Log) && self.x_tick_format.is_none() {
            let x_ticks = generate_log_ticks(x_min, x_max);
            x_axis_config = x_axis_config
                .with_tick_values(x_ticks.to_vec())
                .with_label_angle(-45.0)
                .with_formatter(format_log_tick);
        } else {
            let default_tc = ((plot_width / 56.0) as usize).clamp(2, 20);
            x_axis_config = x_axis_config.with_ticks(self.tick_count.unwrap_or(default_tc));
        }
        if let Some(ref label) = self.x_label {
            x_axis_config = x_axis_config.with_title(label.clone());
        }

        let mut y2_axis_config = AxisConfig::right().with_design(&design);
        if let Some(tc) = self.tick_count {
            y2_axis_config = y2_axis_config.with_ticks(tc);
        }
        if let Some(ref label) = self.y2_label {
            y2_axis_config = y2_axis_config.with_title(label.clone());
        }

        let chart_content = self.build_chart_with_scales(
            &x_scale,
            &y_scale,
            &y2_scale,
            x_axis_config,
            y_axis_config,
            y2_axis_config,
            plot_width,
            plot_height,
            &grid_config,
            &axis_theme,
            primary_hidden,
            &primary_render_data,
            &primary_config,
            &series_data_configs,
            &secondary_series_data_configs,
            has_secondary_axis,
        );

        // Collect legend items if enabled
        // Collect legend items: (series_index, color, label)
        let mut legend_items: Vec<(usize, u32, String)> = Vec::new();
        if has_legend_items {
            // Add primary series to legend if it has a label (index 0)
            if let Some(label) = &self.label {
                legend_items.push((0, self.color, label.clone()));
            }

            // Add all additional series to legend (index 1, 2, ...)
            for (i, series) in self.series.iter().enumerate() {
                if let Some(label) = &series.label {
                    legend_items.push((i + 1, series.color, label.clone()));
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
            // No legend, just add chart content
            container = container.child(div().relative().child(chart_content));
        } else {
            // Build interactive legend element
            let hidden_series = self.hidden_series.clone();
            let on_click = self.on_legend_click.clone();
            let legend_text_color = self.theme.legend_text_color;

            let chart_scope = self.chart_scope();
            let build_legend_item = move |series_idx: usize, color: u32, label: String| {
                let is_hidden = hidden_series.contains(&series_idx);
                let callback = on_click.clone();

                // Base item div with ID for click handling
                let mut item = div()
                    .id(legend_item_element_id(chart_scope, series_idx))
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded_sm()
                    .px_1()
                    .cursor_pointer();

                // Add hover effect
                item = item.hover(|s| s.bg(gpui::rgba(0x00000010)));

                // Color swatch - grayed out if hidden
                let swatch_color = if is_hidden {
                    gpui::rgba(0xccccccff)
                } else {
                    rgb(color)
                };
                item = item.child(div().w(px(16.0)).h(px(3.0)).bg(swatch_color));

                // Label - with strikethrough and faded if hidden
                let label_color = if is_hidden {
                    gpui::rgba(0x00000040)
                } else {
                    legend_text_color
                };
                let label_div = div().text_xs().text_color(label_color).child(label);
                item = item.child(label_div);

                // Add click handler if callback provided
                if let Some(cb) = callback {
                    item = item.on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                        cb(series_idx, window, cx);
                    });
                }

                item
            };

            match legend_position {
                LegendPosition::Right => {
                    // Vertical legend on the right (current default behavior)
                    let mut legend_column = div().flex().flex_col().gap_2().p_2();
                    for (idx, color, label) in legend_items {
                        legend_column =
                            legend_column.child(build_legend_item(idx, color, label.clone()));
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
                    // Vertical legend on the left
                    let mut legend_column = div().flex().flex_col().gap_2().p_2();
                    for (idx, color, label) in legend_items {
                        legend_column =
                            legend_column.child(build_legend_item(idx, color, label.clone()));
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
                    // Horizontal legend above the chart
                    let mut legend_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .p_2()
                        .justify_center();
                    for (idx, color, label) in legend_items {
                        legend_row = legend_row.child(build_legend_item(idx, color, label.clone()));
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
                    // Horizontal legend below the chart
                    let mut legend_row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap_4()
                        .p_2()
                        .justify_center();
                    for (idx, color, label) in legend_items {
                        legend_row = legend_row.child(build_legend_item(idx, color, label.clone()));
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
                    // No legend, just add chart content
                    container = container.child(div().relative().child(chart_content));
                }
            }
        }

        Ok(container)
    }
}
