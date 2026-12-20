use super::box_stats::BoxStats;
use crate::error::ChartError;
use crate::{
    BoxPlotOrientation, ChartAccessibilitySummary, ChartSize, DEFAULT_COLOR, DEFAULT_HEIGHT,
    DEFAULT_PADDING_FRACTION, DEFAULT_TITLE_FONT_SIZE, DEFAULT_WIDTH, ScaleType, TITLE_AREA_HEIGHT,
    apply_chart_size, axis_ticks_for_scale, default_design, extent_padded, finite_range,
    format_range, format_scale, render_px_axis, resolved_chart_dimensions, validate_data_array,
    validate_data_length, validate_dimensions, validate_scale_values,
};
use d3rs::axis::{AxisConfig, DefaultAxisTheme};
use d3rs::color::D3Color;
use d3rs::grid::{GridConfig, render_grid};
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::scale::Scale;
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, ElementId, IntoElement, PathBuilder, canvas, div, hsla, point, px, rgb};
use gpui_design::DesignSystem;
use std::panic::Location;
use std::rc::Rc;
use std::sync::Arc;

/// Box plot builder.
#[derive(Debug, Clone)]
pub struct BoxPlotChart {
    pub(super) id: Option<ElementId>,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    pub(super) caller: &'static Location<'static>,
    pub(super) x: Arc<[f64]>,
    pub(super) y: Arc<[f64]>,
    pub(super) title: Option<String>,
    pub(super) x_label: Option<String>,
    pub(super) y_label: Option<String>,
    pub(super) orientation: BoxPlotOrientation,
    pub(super) show_outliers: bool,
    pub(super) box_color: u32,
    pub(super) median_color: u32,
    pub(super) whisker_color: u32,
    pub(super) outlier_color: u32,
    pub(super) box_opacity: f32,
    pub(super) renderer_2d: Renderer2D,
    pub(super) vello_backend: VelloBackend,
    pub(super) box_width: f32,
    pub(super) stroke_width: f32,
    pub(super) outlier_radius: f32,
    pub(super) num_bins: Option<usize>,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) chart_size: ChartSize,
    pub(super) x_scale_type: ScaleType,
    pub(super) y_scale_type: ScaleType,
    pub(super) design: Option<Arc<DesignSystem>>,
}

#[derive(Clone, Debug)]
struct BoxDrawData {
    x_px: f32,
    half_width: f32,
    box_top: f32,
    box_height: f32,
    whisker_low_px: f32,
    whisker_high_px: f32,
    q2_px: f32,
    outliers_low: Vec<f32>,
    outliers_high: Vec<f32>,
}

fn boxplot_canvas_draw_data_handle(draw_data: &Rc<Vec<BoxDrawData>>) -> Rc<Vec<BoxDrawData>> {
    Rc::clone(draw_data)
}

impl BoxPlotChart {
    /// Set an explicit GPUI element ID for stable retained rendering across sibling charts.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    #[cfg(any(feature = "vello", test))]
    pub(crate) fn resolved_vello_id(&self) -> ElementId {
        crate::resolved_chart_element_id(
            self.id.as_ref(),
            self.caller,
            self.title.as_deref(),
            "px-boxplot",
            0,
        )
    }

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

    /// Export this box plot as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this box plot as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        crate::static_export::render_boxplot_svg_with_meta(
            self.title.as_deref(),
            crate::static_export::StaticBoxPlotSeries {
                x: &self.x,
                y: &self.y,
                x_scale_type: self.x_scale_type,
                y_scale_type: self.y_scale_type,
                num_bins: self.num_bins,
                box_color: self.box_color,
                median_color: self.median_color,
                whisker_color: self.whisker_color,
                outlier_color: self.outlier_color,
                box_opacity: self.box_opacity,
                box_width: self.box_width,
                stroke_width: self.stroke_width,
                outlier_radius: self.outlier_radius,
            },
            crate::static_export::StaticBoxPlotMeta {
                orientation: self.orientation,
                show_outliers: self.show_outliers,
                x_label: self.x_label.as_deref(),
                y_label: self.y_label.as_deref(),
            },
            options,
        )
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let x_range = finite_range(self.x.iter());
        let y_range = finite_range(self.y.iter());
        let title = self.title.clone();
        let name = title.as_deref().unwrap_or("Box plot");
        let bins = self.num_bins.map_or_else(
            || "automatic bins".to_string(),
            |count| format!("{count} bins"),
        );
        let description = format!(
            "{name}: box plot with {} observations grouped into {bins}. {}, {}. X scale {}, Y scale {}.",
            self.y.len(),
            format_range("X", x_range),
            format_range("Y", y_range),
            format_scale(self.x_scale_type),
            format_scale(self.y_scale_type)
        );

        ChartAccessibilitySummary {
            chart_type: "boxplot",
            title,
            series_count: 1,
            datum_count: self.y.len(),
            x_range,
            y_range,
            value_range: y_range,
            x_scale: Some(self.x_scale_type),
            y_scale: Some(self.y_scale_type),
            series_labels: vec!["Box plot values".to_string()],
            description,
        }
    }

    /// Set chart title (rendered at top of chart).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set box fill color as 24-bit RGB hex value (format: 0xRRGGBB).
    pub fn box_color(mut self, hex: u32) -> Self {
        self.box_color = hex;
        self
    }

    /// Set median line color.
    pub fn median_color(mut self, hex: u32) -> Self {
        self.median_color = hex;
        self
    }

    /// Set whisker line color.
    pub fn whisker_color(mut self, hex: u32) -> Self {
        self.whisker_color = hex;
        self
    }

    /// Set outlier point color.
    pub fn outlier_color(mut self, hex: u32) -> Self {
        self.outlier_color = hex;
        self
    }

    /// Set box opacity (0.0 - 1.0).
    pub fn box_opacity(mut self, opacity: f32) -> Self {
        self.box_opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Set box width in pixels.
    pub fn box_width(mut self, width: f32) -> Self {
        self.box_width = width;
        self
    }

    /// Set stroke width for median and whisker lines.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = width;
        self
    }

    /// Set outlier point radius.
    pub fn outlier_radius(mut self, radius: f32) -> Self {
        self.outlier_radius = radius;
        self
    }

    /// Set the number of bins for grouping data.
    /// If not set, automatically calculated based on chart width.
    pub fn bins(mut self, n: usize) -> Self {
        self.num_bins = Some(n);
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

    /// Set X-axis scale type (linear or log).
    pub fn x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale_type = scale;
        self
    }

    /// Set Y-axis scale type (linear or log).
    pub fn y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale_type = scale;
        self
    }

    /// Set box plot orientation (`Vertical` or `Horizontal`).
    pub fn orientation(mut self, orientation: BoxPlotOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Show or hide outlier points (`true` by default).
    pub fn show_outliers(mut self, show: bool) -> Self {
        self.show_outliers = show;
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

    /// Compute padded `(x_domain, y_domain, boxes)` using multiplicative log padding
    /// (`min * 0.9 .. max * 1.1` when `requires_positive()`) and transformed X binning.
    #[allow(clippy::type_complexity)]
    pub fn computed_domains_and_boxes(
        &self,
        plot_span: f64,
    ) -> Result<((f64, f64), (f64, f64), Vec<BoxStats>), ChartError> {
        validate_data_array(&self.x, "x")?;
        validate_data_array(&self.y, "y")?;
        validate_data_length(self.x.len(), self.y.len(), "x", "y")?;
        validate_scale_values(&self.x, self.x_scale_type, "x")?;
        validate_scale_values(&self.y, self.y_scale_type, "y")?;

        let padded_domain = |vals: &[f64], st: ScaleType| -> (f64, f64) {
            if st.requires_positive() {
                let min = vals.iter().copied().fold(f64::INFINITY, f64::min);
                let max = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                (min * 0.9, max * 1.1)
            } else {
                extent_padded(vals, DEFAULT_PADDING_FRACTION)
            }
        };

        let x_dom = padded_domain(&self.x, self.x_scale_type);
        let y_dom = padded_domain(&self.y, self.y_scale_type);
        let num_bins = self
            .num_bins
            .unwrap_or_else(|| (plot_span / 40.0).max(3.0) as usize);
        if num_bins == 0 {
            return Err(ChartError::InvalidData {
                field: "bins",
                reason: "boxplot bin count must be at least 1",
            });
        }
        let boxes = self.calculate_boxes(x_dom.0, x_dom.1, num_bins);
        Ok((x_dom, y_dom, boxes))
    }

    /// Build and validate the chart, returning renderable element.
    pub fn build(self) -> Result<impl IntoElement, ChartError> {
        let design = self.design.clone().unwrap_or_else(default_design);
        let (layout_width, layout_height) = resolved_chart_dimensions(self.chart_size);
        validate_dimensions(layout_width, layout_height)?;

        let margin_left = 60.0 + if self.y_label.is_some() { 20.0 } else { 0.0 };
        let margin_bottom = 30.0 + if self.x_label.is_some() { 20.0 } else { 0.0 };
        let margin_top = 10.0;
        let margin_right = 20.0;

        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        let plot_width = (f64::from(layout_width) - margin_left - margin_right).max(0.0);
        let plot_height =
            (f64::from(layout_height) - f64::from(title_height) - margin_top - margin_bottom)
                .max(0.0);

        let bin_span = if self.orientation == BoxPlotOrientation::Horizontal {
            plot_height
        } else {
            plot_width
        };
        let ((x_min, x_max), (y_min, y_max), boxes) = self.computed_domains_and_boxes(bin_span)?;

        // Build based on scale types
        let chart_content = self.render_chart(
            &boxes,
            x_min,
            x_max,
            y_min,
            y_max,
            plot_width,
            plot_height,
            &design,
        );

        // Build container with optional title
        let mut container = apply_chart_size(div(), self.chart_size)
            .relative()
            .flex()
            .flex_col();

        // Add title if present
        if let Some(title) = &self.title {
            let font_config = GlyphTextConfig::horizontal(
                design.typography.large_size.max(DEFAULT_TITLE_FONT_SIZE),
                hsla(0.0, 0.0, 0.2, 1.0),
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

        // Add chart content
        container = container.child(div().relative().child(chart_content));

        Ok(container)
    }

    /// Calculate box statistics for each bin (binning in transformed `x_scale_type` space
    /// and computing `O(N)` quartiles via `select_nth_unstable_by`).
    pub(super) fn calculate_boxes(&self, x_min: f64, x_max: f64, num_bins: usize) -> Vec<BoxStats> {
        let use_transform = if self.x_scale_type.requires_positive() {
            x_min > 0.0 && x_max > 0.0
        } else {
            self.x_scale_type != ScaleType::Linear
        };
        let t_min = if use_transform {
            self.x_scale_type.transform(x_min)
        } else {
            x_min
        };
        let t_max = if use_transform {
            self.x_scale_type.transform(x_max)
        } else {
            x_max
        };
        let bin_width = (t_max - t_min) / num_bins as f64;

        let mut bins: Vec<Vec<f64>> = vec![Vec::new(); num_bins];
        for (&x, &y) in self.x.iter().zip(self.y.iter()) {
            let tx = if use_transform {
                self.x_scale_type.transform(x)
            } else {
                x
            };
            let bin_idx = if bin_width.abs() <= f64::EPSILON {
                0
            } else {
                ((tx - t_min) / bin_width).floor().max(0.0) as usize
            };
            let bin_idx = bin_idx.min(num_bins - 1);
            bins[bin_idx].push(y);
        }

        bins.into_iter()
            .enumerate()
            .filter_map(|(i, mut bin)| {
                if bin.is_empty() {
                    return None;
                }
                let t_center = t_min + (i as f64 + 0.5) * bin_width;
                let x_center = if use_transform {
                    self.x_scale_type.invert(t_center)
                } else {
                    t_center
                };
                BoxStats::from_unsorted(x_center, &mut bin)
            })
            .collect()
    }

    /// Render the chart content
    pub(super) fn render_chart(
        &self,
        boxes: &[BoxStats],
        x_min: f64,
        x_max: f64,
        y_min: f64,
        y_max: f64,
        plot_width: f64,
        plot_height: f64,
        design: &DesignSystem,
    ) -> AnyElement {
        let theme = DefaultAxisTheme;
        if self.orientation == BoxPlotOrientation::Horizontal {
            let bin_scale = crate::PxScale::new(self.x_scale_type, x_min, x_max, plot_height, 0.0);
            let val_scale = crate::PxScale::new(self.y_scale_type, y_min, y_max, 0.0, plot_width);
            self.render_with_scales(
                &bin_scale,
                &val_scale,
                boxes,
                plot_width,
                plot_height,
                &theme,
                design,
            )
        } else {
            let x_scale = crate::PxScale::new(self.x_scale_type, x_min, x_max, 0.0, plot_width);
            let y_scale = crate::PxScale::new(self.y_scale_type, y_min, y_max, plot_height, 0.0);
            self.render_with_scales(
                &x_scale,
                &y_scale,
                boxes,
                plot_width,
                plot_height,
                &theme,
                design,
            )
        }
    }

    /// Render with specific scale types using a single batched canvas layer.
    pub(super) fn render_with_scales(
        &self,
        bin_scale: &crate::PxScale,
        val_scale: &crate::PxScale,
        boxes: &[BoxStats],
        plot_width: f64,
        plot_height: f64,
        theme: &DefaultAxisTheme,
        design: &DesignSystem,
    ) -> AnyElement {
        let box_color = D3Color::from_hex(self.box_color).to_rgba();
        let median_color = D3Color::from_hex(self.median_color).to_rgba();
        let whisker_color = D3Color::from_hex(self.whisker_color).to_rgba();
        let outlier_color = D3Color::from_hex(self.outlier_color).to_rgba();
        let mut x_axis_config = AxisConfig::bottom().with_design(design);
        if let Some(ref xl) = self.x_label {
            x_axis_config = x_axis_config.with_title(xl.clone());
        }
        let mut y_axis_config = AxisConfig::left().with_design(design);
        if let Some(ref yl) = self.y_label {
            y_axis_config = y_axis_config.with_title(yl.clone());
        }
        let grid_config = GridConfig::default().with_design(design);

        let box_width = self.box_width;
        let show_outliers = self.show_outliers;
        let is_horizontal = self.orientation == BoxPlotOrientation::Horizontal;

        let draw_data: Vec<BoxDrawData> = boxes
            .iter()
            .map(|stats| {
                let x_px = bin_scale.scale(stats.x) as f32;
                let half_width = box_width / 2.0;

                let q1_px = val_scale.scale(stats.q1) as f32;
                let q2_px = val_scale.scale(stats.q2) as f32;
                let q3_px = val_scale.scale(stats.q3) as f32;
                let whisker_low_px = val_scale.scale(stats.whisker_low) as f32;
                let whisker_high_px = val_scale.scale(stats.whisker_high) as f32;

                let box_top = q3_px.min(q1_px);
                let box_bottom = q3_px.max(q1_px);
                let box_height = (box_bottom - box_top).max(1.0);

                let outliers_low = if show_outliers {
                    stats
                        .outliers_low
                        .iter()
                        .map(|&o| val_scale.scale(o) as f32)
                        .collect()
                } else {
                    Vec::new()
                };
                let outliers_high = if show_outliers {
                    stats
                        .outliers_high
                        .iter()
                        .map(|&o| val_scale.scale(o) as f32)
                        .collect()
                } else {
                    Vec::new()
                };

                BoxDrawData {
                    x_px,
                    half_width,
                    box_top,
                    box_height,
                    whisker_low_px,
                    whisker_high_px,
                    q2_px,
                    outliers_low,
                    outliers_high,
                }
            })
            .collect();

        let draw_data = Rc::new(draw_data);
        let stroke_width = self.stroke_width;
        let box_opacity = self.box_opacity;
        let outlier_radius = self.outlier_radius;
        let renderer_2d = self.renderer_2d;
        let vello_backend = self.vello_backend;

        let build_legacy_plot = |draw_data: Rc<Vec<BoxDrawData>>| {
            canvas(
                move |_bounds, _window, _cx| boxplot_canvas_draw_data_handle(&draw_data),
                move |bounds, draw_data, window, _cx| {
                    let origin_x: f32 = bounds.origin.x.into();
                    let origin_y: f32 = bounds.origin.y.into();

                    let mut whisker_builder = PathBuilder::stroke(px(stroke_width));
                    let mut box_builder = PathBuilder::fill();
                    let mut median_builder = PathBuilder::stroke(px(stroke_width * 2.0));
                    let mut outlier_builder = PathBuilder::fill();

                    for box_data in draw_data.iter() {
                        if is_horizontal {
                            let y = origin_y + box_data.x_px;
                            let whisker_left =
                                origin_x + box_data.whisker_high_px.min(box_data.whisker_low_px);
                            let whisker_right =
                                origin_x + box_data.whisker_high_px.max(box_data.whisker_low_px);
                            whisker_builder.move_to(point(px(whisker_left), px(y)));
                            whisker_builder.line_to(point(px(whisker_right), px(y)));

                            let cap_x_low = origin_x + box_data.whisker_low_px;
                            whisker_builder
                                .move_to(point(px(cap_x_low), px(y - box_data.half_width * 0.5)));
                            whisker_builder
                                .line_to(point(px(cap_x_low), px(y + box_data.half_width * 0.5)));

                            let cap_x_high = origin_x + box_data.whisker_high_px;
                            whisker_builder
                                .move_to(point(px(cap_x_high), px(y - box_data.half_width * 0.5)));
                            whisker_builder
                                .line_to(point(px(cap_x_high), px(y + box_data.half_width * 0.5)));

                            add_rect_to_path(
                                &mut box_builder,
                                origin_x + box_data.box_top,
                                y - box_data.half_width,
                                box_data.box_height,
                                box_width,
                            );

                            let median_x = origin_x + box_data.q2_px;
                            median_builder
                                .move_to(point(px(median_x), px(y - box_data.half_width)));
                            median_builder
                                .line_to(point(px(median_x), px(y + box_data.half_width)));

                            let r = outlier_radius;
                            let diameter = r * 2.0;
                            for &x_px in box_data.outliers_low.iter().chain(&box_data.outliers_high)
                            {
                                let cx = origin_x + x_px;
                                add_rect_to_path(
                                    &mut outlier_builder,
                                    cx - r,
                                    y - r,
                                    diameter,
                                    diameter,
                                );
                            }
                        } else {
                            let x = origin_x + box_data.x_px;
                            let whisker_top =
                                origin_y + box_data.whisker_high_px.min(box_data.whisker_low_px);
                            let whisker_bottom =
                                origin_y + box_data.whisker_high_px.max(box_data.whisker_low_px);
                            whisker_builder.move_to(point(px(x), px(whisker_top)));
                            whisker_builder.line_to(point(px(x), px(whisker_bottom)));

                            let cap_y_low = origin_y + box_data.whisker_low_px;
                            whisker_builder
                                .move_to(point(px(x - box_data.half_width * 0.5), px(cap_y_low)));
                            whisker_builder
                                .line_to(point(px(x + box_data.half_width * 0.5), px(cap_y_low)));

                            let cap_y_high = origin_y + box_data.whisker_high_px;
                            whisker_builder
                                .move_to(point(px(x - box_data.half_width * 0.5), px(cap_y_high)));
                            whisker_builder
                                .line_to(point(px(x + box_data.half_width * 0.5), px(cap_y_high)));

                            add_rect_to_path(
                                &mut box_builder,
                                x - box_data.half_width,
                                origin_y + box_data.box_top,
                                box_width,
                                box_data.box_height,
                            );

                            let median_y = origin_y + box_data.q2_px;
                            median_builder
                                .move_to(point(px(x - box_data.half_width), px(median_y)));
                            median_builder
                                .line_to(point(px(x + box_data.half_width), px(median_y)));

                            let r = outlier_radius;
                            let diameter = r * 2.0;
                            for &y_px in box_data.outliers_low.iter().chain(&box_data.outliers_high)
                            {
                                let cy = origin_y + y_px;
                                add_rect_to_path(
                                    &mut outlier_builder,
                                    x - r,
                                    cy - r,
                                    diameter,
                                    diameter,
                                );
                            }
                        }
                    }

                    if let Ok(path) = whisker_builder.build() {
                        window.paint_path(path, whisker_color);
                    }
                    if let Ok(path) = box_builder.build() {
                        let mut fill = box_color;
                        fill.a *= box_opacity;
                        window.paint_path(path, fill);
                    }
                    if let Ok(path) = median_builder.build() {
                        window.paint_path(path, median_color);
                    }
                    if let Ok(path) = outlier_builder.build() {
                        let mut fill = outlier_color;
                        fill.a *= 0.7;
                        window.paint_path(path, fill);
                    }
                },
            )
            .size_full()
            .absolute()
            .inset_0()
            .into_any_element()
        };

        let plot: AnyElement = {
            #[cfg(feature = "vello")]
            if renderer_2d == Renderer2D::Vello {
                let elem_id = self.resolved_vello_id();
                return_vello_boxplot(
                    draw_data,
                    plot_width as f32,
                    plot_height as f32,
                    box_color,
                    median_color,
                    whisker_color,
                    outlier_color,
                    box_opacity,
                    outlier_radius,
                    stroke_width,
                    is_horizontal,
                    vello_backend,
                    elem_id,
                )
            } else {
                build_legacy_plot(draw_data)
            }
            #[cfg(not(feature = "vello"))]
            {
                let _ = (renderer_2d, vello_backend);
                build_legacy_plot(draw_data)
            }
        };

        let (x_axis_scale, x_st, y_axis_scale, y_st) = if is_horizontal {
            (val_scale, self.y_scale_type, bin_scale, self.x_scale_type)
        } else {
            (bin_scale, self.x_scale_type, val_scale, self.y_scale_type)
        };
        let x_ticks = axis_ticks_for_scale(x_axis_scale, x_st, x_axis_config.tick_count, None);
        let y_ticks = axis_ticks_for_scale(y_axis_scale, y_st, y_axis_config.tick_count, None);

        div()
            .flex()
            .child(render_px_axis(
                y_axis_scale,
                &y_axis_config,
                plot_height as f32,
                theme,
                y_ticks.as_deref(),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .w(px(plot_width as f32))
                            .h(px(plot_height as f32))
                            .relative()
                            .bg(rgb(0xf8f8f8))
                            .child(render_grid(
                                x_axis_scale,
                                y_axis_scale,
                                &grid_config,
                                plot_width as f32,
                                plot_height as f32,
                                theme,
                            ))
                            .child(plot),
                    )
                    .child(render_px_axis(
                        x_axis_scale,
                        &x_axis_config,
                        plot_width as f32,
                        theme,
                        x_ticks.as_deref(),
                    )),
            )
            .into_any_element()
    }
}

/// Create a box plot from x and y data.
///
/// The data is binned by x values, and for each bin, box-and-whisker statistics
/// are calculated from the y values.
///
/// # Example
///
/// ```rust,ignore
/// use gpui_px::boxplot;
///
/// // Generate some sample data
/// let x: Vec<f64> = (0..100).map(|i| (i / 10) as f64).collect();
/// let y: Vec<f64> = x.iter().map(|&xi| xi * 2.0 + rand::random::<f64>() * 10.0).collect();
///
/// let chart = boxplot(&x, &y)
///     .title("Distribution by Group")
///     .box_color(0xdddddd)
///     .median_color(0x000000)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
#[track_caller]
pub fn boxplot(x: &[f64], y: &[f64]) -> BoxPlotChart {
    BoxPlotChart {
        id: None,
        caller: Location::caller(),
        x: Arc::from(x),
        y: Arc::from(y),
        title: None,
        x_label: None,
        y_label: None,
        orientation: BoxPlotOrientation::Vertical,
        show_outliers: true,
        box_color: 0xdddddd,
        median_color: 0x000000,
        whisker_color: 0x333333,
        outlier_color: DEFAULT_COLOR,
        box_opacity: 1.0,
        renderer_2d: Renderer2D::default(),
        vello_backend: VelloBackend::default(),
        box_width: 20.0,
        stroke_width: 2.0,
        outlier_radius: 3.0,
        num_bins: None,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        x_scale_type: ScaleType::Linear,
        y_scale_type: ScaleType::Linear,
        design: None,
    }
}

#[cfg(feature = "vello")]
#[allow(clippy::too_many_arguments)]
fn return_vello_boxplot(
    draw_data: Rc<Vec<BoxDrawData>>,
    plot_width: f32,
    plot_height: f32,
    box_color: gpui::Rgba,
    median_color: gpui::Rgba,
    whisker_color: gpui::Rgba,
    outlier_color: gpui::Rgba,
    box_opacity: f32,
    outlier_radius: f32,
    stroke_width: f32,
    is_horizontal: bool,
    backend: VelloBackend,
    elem_id: ElementId,
) -> AnyElement {
    let mut cache_key = d3rs::vello2d::SceneCacheKey::new();
    cache_key
        .add_f32(plot_width)
        .add_f32(plot_height)
        .add_f32(box_opacity)
        .add_f32(outlier_radius)
        .add_f32(stroke_width)
        .add(is_horizontal);
    for color in [box_color, median_color, whisker_color, outlier_color] {
        cache_key
            .add_f32(color.r)
            .add_f32(color.g)
            .add_f32(color.b)
            .add_f32(color.a);
    }
    for data in draw_data.iter() {
        cache_key
            .add_f32(data.x_px)
            .add_f32(data.half_width)
            .add_f32(data.box_top)
            .add_f32(data.box_height)
            .add_f32(data.whisker_low_px)
            .add_f32(data.whisker_high_px)
            .add_f32(data.q2_px);
        for value in data.outliers_low.iter().chain(&data.outliers_high) {
            cache_key.add_f32(*value);
        }
    }
    let cache_key = cache_key.finish();
    d3rs::vello2d::VelloChartElement::with_builder(move |width, height| {
        box_plot_chart_scene(
            &draw_data,
            plot_width,
            plot_height,
            width,
            height,
            box_color,
            median_color,
            whisker_color,
            outlier_color,
            box_opacity,
            outlier_radius,
            stroke_width,
            is_horizontal,
        )
    })
    .id(elem_id)
    .cache_key(cache_key)
    .backend(backend)
    .absolute()
    .into_any_element()
}

#[cfg(feature = "vello")]
#[allow(clippy::too_many_arguments)]
fn box_plot_chart_scene(
    draw_data: &[BoxDrawData],
    plot_width: f32,
    plot_height: f32,
    width: f32,
    height: f32,
    box_color: gpui::Rgba,
    median_color: gpui::Rgba,
    whisker_color: gpui::Rgba,
    outlier_color: gpui::Rgba,
    box_opacity: f32,
    outlier_radius: f32,
    stroke_width: f32,
    is_horizontal: bool,
) -> d3rs::vello2d::ChartScene {
    use d3rs::vello2d::kurbo::{BezPath, PathEl, Stroke};
    use d3rs::vello2d::peniko::{Brush, Color};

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
    let brush = |color: gpui::Rgba, alpha: f32| {
        Brush::Solid(Color::new([color.r, color.g, color.b, color.a * alpha]))
    };
    let mut scene = d3rs::vello2d::ChartScene::new();
    let mut whiskers = BezPath::new();
    let mut boxes = BezPath::new();
    let mut medians = BezPath::new();
    let mut outliers = Vec::new();
    for data in draw_data {
        if is_horizontal {
            let y = data.x_px * sy;
            let half = data.half_width * sy;
            let low = data.whisker_low_px * sx;
            let high = data.whisker_high_px * sx;
            whiskers.push(PathEl::MoveTo((f64::from(low), f64::from(y)).into()));
            whiskers.push(PathEl::LineTo((f64::from(high), f64::from(y)).into()));
            for x in [low, high] {
                whiskers.push(PathEl::MoveTo(
                    (f64::from(x), f64::from(y - half * 0.5)).into(),
                ));
                whiskers.push(PathEl::LineTo(
                    (f64::from(x), f64::from(y + half * 0.5)).into(),
                ));
            }
            let left = data.box_top * sx;
            let right = (data.box_top + data.box_height) * sx;
            boxes.push(PathEl::MoveTo((f64::from(left), f64::from(y - half)).into()));
            boxes.push(PathEl::LineTo((f64::from(right), f64::from(y - half)).into()));
            boxes.push(PathEl::LineTo((f64::from(right), f64::from(y + half)).into()));
            boxes.push(PathEl::LineTo((f64::from(left), f64::from(y + half)).into()));
            boxes.push(PathEl::ClosePath);
            let median = data.q2_px * sx;
            medians.push(PathEl::MoveTo(
                (f64::from(median), f64::from(y - half)).into(),
            ));
            medians.push(PathEl::LineTo(
                (f64::from(median), f64::from(y + half)).into(),
            ));
            for x in data.outliers_low.iter().chain(data.outliers_high.iter()) {
                outliers.push((*x * sx, y));
            }
        } else {
            let x = data.x_px * sx;
            let half = data.half_width * sx;
            let low = data.whisker_low_px * sy;
            let high = data.whisker_high_px * sy;
            whiskers.push(PathEl::MoveTo((f64::from(x), f64::from(low)).into()));
            whiskers.push(PathEl::LineTo((f64::from(x), f64::from(high)).into()));
            for y in [low, high] {
                whiskers.push(PathEl::MoveTo(
                    (f64::from(x - half * 0.5), f64::from(y)).into(),
                ));
                whiskers.push(PathEl::LineTo(
                    (f64::from(x + half * 0.5), f64::from(y)).into(),
                ));
            }
            let top = data.box_top * sy;
            let bottom = (data.box_top + data.box_height) * sy;
            boxes.push(PathEl::MoveTo((f64::from(x - half), f64::from(top)).into()));
            boxes.push(PathEl::LineTo((f64::from(x + half), f64::from(top)).into()));
            boxes.push(PathEl::LineTo(
                (f64::from(x + half), f64::from(bottom)).into(),
            ));
            boxes.push(PathEl::LineTo(
                (f64::from(x - half), f64::from(bottom)).into(),
            ));
            boxes.push(PathEl::ClosePath);
            let median = data.q2_px * sy;
            medians.push(PathEl::MoveTo(
                (f64::from(x - half), f64::from(median)).into(),
            ));
            medians.push(PathEl::LineTo(
                (f64::from(x + half), f64::from(median)).into(),
            ));
            for y in data.outliers_low.iter().chain(data.outliers_high.iter()) {
                outliers.push((x, *y * sy));
            }
        }
    }
    if !whiskers.is_empty() {
        scene.stroke_path(
            whiskers,
            Stroke::new(f64::from(stroke_width)),
            brush(whisker_color, 1.0),
        );
    }
    if !boxes.is_empty() {
        scene.fill_path(boxes, brush(box_color, box_opacity));
    }
    if !medians.is_empty() {
        scene.stroke_path(
            medians,
            Stroke::new(f64::from(stroke_width) * 2.0),
            brush(median_color, 1.0),
        );
    }
    if !outliers.is_empty() {
        let radius = f64::from(outlier_radius * sx.min(sy));
        let mut outlier_path = BezPath::new();
        for (x, y) in outliers {
            crate::push_circle_path(&mut outlier_path, f64::from(x), f64::from(y), radius);
        }
        if !outlier_path.is_empty() {
            scene.fill_path(outlier_path, brush(outlier_color, 0.7));
        }
    }
    scene
}

/// Append a rectangle outline to a GPUI path builder.
pub(crate) fn add_rect_to_path(builder: &mut PathBuilder, x: f32, y: f32, width: f32, height: f32) {
    builder.move_to(point(px(x), px(y)));
    builder.line_to(point(px(x + width), px(y)));
    builder.line_to(point(px(x + width), px(y + height)));
    builder.line_to(point(px(x), px(y + height)));
    builder.line_to(point(px(x), px(y)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_boxplot_data_shared_via_arc_on_clone() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let chart = boxplot(&x, &y);
        let cloned = chart.clone();

        assert!(Arc::ptr_eq(&chart.x, &cloned.x));
        assert!(Arc::ptr_eq(&chart.y, &cloned.y));
    }

    #[test]
    fn boxplot_canvas_prepaint_reuses_retained_draw_data() {
        let draw_data = Rc::<Vec<BoxDrawData>>::default();

        let canvas_draw_data = boxplot_canvas_draw_data_handle(&draw_data);

        assert!(Rc::ptr_eq(&draw_data, &canvas_draw_data));
    }

    #[test]
    fn test_boxplot_empty_x() {
        let result = boxplot(&[], &[1.0, 2.0]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "x" })));
    }

    #[test]
    fn test_boxplot_empty_y() {
        let result = boxplot(&[1.0, 2.0], &[]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "y" })));
    }

    #[test]
    fn test_boxplot_length_mismatch() {
        let result = boxplot(&[1.0, 2.0, 3.0], &[1.0, 2.0]).build();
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
    fn test_boxplot_nan_in_data() {
        let result = boxplot(&[1.0, f64::NAN], &[1.0, 2.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_boxplot_invalid_dimensions() {
        let result = boxplot(&[1.0, 2.0], &[1.0, 2.0]).size(0.0, 400.0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "width",
                value: 0.0
            })
        ));
    }

    #[test]
    fn test_boxplot_log_scale_negative_x() {
        let result = boxplot(&[-1.0, 1.0], &[1.0, 2.0])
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
    fn test_boxplot_log_scale_negative_y() {
        let result = boxplot(&[1.0, 2.0], [-1.0, 1.0].as_slice())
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
    fn test_boxplot_zero_bins_rejected() {
        let result = boxplot(&[1.0, 2.0, 3.0], &[1.0, 2.0, 3.0]).bins(0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "bins",
                reason: "boxplot bin count must be at least 1"
            })
        ));
    }

    #[test]
    fn test_boxplot_successful_build() {
        let x: Vec<f64> = (0..30).map(f64::from).collect();
        let y: Vec<f64> = x.iter().map(|&xi| xi + 1.0).collect();
        let result = boxplot(&x, &y).title("Box Plot").build();
        result.unwrap();
    }

    #[test]
    fn test_boxplot_all_scale_combinations_build() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        for (x_scale, y_scale) in [
            (ScaleType::Linear, ScaleType::Linear),
            (ScaleType::Log, ScaleType::Linear),
            (ScaleType::Linear, ScaleType::Log),
            (ScaleType::Log, ScaleType::Log),
        ] {
            let result = boxplot(&x, &y).x_scale(x_scale).y_scale(y_scale).build();
            assert!(result.is_ok(), "failed for x={x_scale:?}, y={y_scale:?}");
        }
    }

    #[test]
    fn test_calculate_boxes_single_bin() {
        let chart = boxplot(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0]).bins(1);
        let boxes = chart.calculate_boxes(0.0, 4.0, 1);
        assert_eq!(boxes.len(), 1);
        // Linear interpolation on sorted [10,20,30]
        assert_eq!(boxes[0].q1, 15.0);
        assert_eq!(boxes[0].q2, 20.0);
        assert_eq!(boxes[0].q3, 25.0);
    }

    #[test]
    fn test_calculate_boxes_multiple_bins() {
        let x = vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
        let y = vec![1.0; 10];
        let chart = boxplot(&x, &y).bins(2);
        let boxes = chart.calculate_boxes(-1.0, 10.0, 2);
        assert!(!boxes.is_empty());
    }

    #[test]
    fn test_calculate_boxes_empty_bins_filtered() {
        // Sparse data so some bins are empty
        let x = vec![0.0, 9.0];
        let y = vec![1.0, 2.0];
        let chart = boxplot(&x, &y).bins(5);
        let boxes = chart.calculate_boxes(0.0, 10.0, 5);
        assert_eq!(boxes.len(), 2);
    }

    #[test]
    fn test_add_rect_to_path_builds_rectangle() {
        use gpui::PathBuilder;
        let mut builder = PathBuilder::fill();
        add_rect_to_path(&mut builder, 0.0, 0.0, 10.0, 20.0);
        // Building should succeed for a closed rectangle
        let _ = builder.build();
    }

    #[test]
    fn test_boxplot_builder_chain() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let result = boxplot(&x, &y)
            .title("My Box Plot")
            .box_color(0xdddddd)
            .median_color(0x000000)
            .whisker_color(0x333333)
            .outlier_color(0xff0000)
            .box_opacity(0.8)
            .box_width(15.0)
            .stroke_width(1.5)
            .outlier_radius(4.0)
            .bins(3)
            .size(800.0, 600.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_boxplot_responsive_size_defaults_and_fixed_opt_in() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![1.0, 2.0, 3.0, 4.0, 5.0];

        crate::assert_default_chart_size(boxplot(&x, &y).chart_size);
        crate::assert_fixed_chart_size(boxplot(&x, &y).size(360.0, 240.0).chart_size, 360.0, 240.0);
        crate::assert_fill_chart_size(
            boxplot(&x, &y)
                .size(360.0, 240.0)
                .fill()
                .min_size(300.0, 220.0)
                .aspect_ratio(1.2)
                .chart_size,
            300.0,
            220.0,
            Some(1.2),
        );
    }

    #[test]
    fn boxplot_sibling_element_ids_do_not_collide_and_explicit_id_overrides() {
        let x = [1.0, 2.0, 3.0];
        let y = [1.0, 2.0, 3.0];
        let a = boxplot(&x, &y);
        let b = boxplot(&x, &y);
        assert_ne!(a.resolved_vello_id(), b.resolved_vello_id());

        let make = |title: &str| boxplot(&x, &y).title(title);
        assert_ne!(make("A").resolved_vello_id(), make("B").resolved_vello_id());
        assert_eq!(make("A").resolved_vello_id(), make("A").resolved_vello_id());

        let explicit = boxplot(&x, &y).id("custom-boxplot");
        assert_eq!(
            explicit.resolved_vello_id(),
            ElementId::Name("custom-boxplot".into())
        );
    }

    #[cfg(feature = "vello")]
    #[test]
    fn boxplot_vello_scene_batches_all_outliers_into_one_fill_command() {
        let draw_data = vec![BoxDrawData {
            x_px: 50.0,
            half_width: 10.0,
            box_top: 40.0,
            box_height: 30.0,
            whisker_low_px: 20.0,
            whisker_high_px: 90.0,
            q2_px: 55.0,
            outliers_low: vec![5.0, 10.0, 15.0],
            outliers_high: vec![95.0, 100.0, 105.0],
        }];
        let c = D3Color::from_hex(0x1f77b4).to_rgba();
        let scene = box_plot_chart_scene(
            &draw_data, 100.0, 120.0, 100.0, 120.0, c, c, c, c, 0.8, 3.0, 2.0, false,
        );
        // 1 whiskers stroke + 1 boxes fill + 1 medians stroke + 1 batched outliers fill = 4 cmds
        assert_eq!(scene.commands().len(), 4);
    }
}
