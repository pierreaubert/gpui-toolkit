//! Pie chart - Plotly Express style API.

use crate::error::ChartError;
use crate::line::LegendPosition;
use crate::{
    ChartAccessibilitySummary, ChartLegendItem, ChartLegendMarker, ChartLegendSummary, ChartSize,
    DEFAULT_HEIGHT, DEFAULT_TITLE_FONT_SIZE, DEFAULT_WIDTH, TITLE_AREA_HEIGHT, apply_chart_size,
    default_design, finite_range, format_range, resolved_chart_dimensions, validate_data_array,
    validate_data_length, validate_dimensions,
};
use d3rs::color::D3Color;
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::shape::{Arc, Pie};
use d3rs::text::{
    GlyphTextConfig, HorizontalTextAnchor, VerticalTextAnchor, render_glyph_text,
    render_glyph_text_anchored,
};
use gpui::prelude::*;
use gpui::{AnyElement, ElementId, IntoElement, PathBuilder, canvas, div, hsla, point, px, rgb};
use gpui_design::DesignSystem;
use std::panic::Location;
use std::sync::Arc as StdArc;

/// Default color palette (Plotly)
pub(crate) const DEFAULT_PALETTE: [u32; 10] = [
    0x1f77b4, 0xff7f0e, 0x2ca02c, 0xd62728, 0x9467bd, 0x8c564b, 0xe377c2, 0x7f7f7f, 0xbcbd22,
    0x17becf,
];

/// Pie chart builder.
#[derive(Clone)]
pub struct PieChart {
    id: Option<ElementId>,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    caller: &'static Location<'static>,
    labels: Option<Vec<String>>,
    values: StdArc<[f64]>,
    title: Option<String>,
    inner_radius_fraction: f64, // 0.0 to 1.0 of outer radius
    pad_angle: f64,
    corner_radius: f64,
    renderer_2d: Renderer2D,
    vello_backend: VelloBackend,
    colors: Option<Vec<u32>>,
    width: f32,
    height: f32,
    chart_size: ChartSize,
    sort: bool,
    show_legend: bool,
    legend_position: LegendPosition,
    legend_position_explicit: bool,
    show_callouts: bool,
    design: Option<StdArc<DesignSystem>>,
}

impl PieChart {
    /// Set an explicit GPUI element ID for stable retained rendering across sibling charts.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    #[cfg(test)]
    pub(crate) fn resolved_vello_id(&self) -> ElementId {
        crate::resolved_chart_element_id(
            self.id.as_ref(),
            self.caller,
            self.title.as_deref(),
            "px-pie",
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

    /// Export this pie or donut chart as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this pie or donut chart as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        crate::static_export::render_pie_svg(
            self.title.as_deref(),
            crate::static_export::StaticPieSeries {
                values: &self.values,
                labels: self.labels.as_deref(),
                colors: self.colors.as_deref(),
                inner_radius_fraction: self.inner_radius_fraction,
                pad_angle: self.pad_angle,
                corner_radius: self.corner_radius,
                sort: self.sort,
            },
            options,
        )
    }

    /// Return structured native-legend metadata for this chart.
    pub fn legend_summary(&self) -> ChartLegendSummary {
        let chart_kind = if self.inner_radius_fraction > 0.0 {
            "donut"
        } else {
            "pie"
        };
        let mut items = Vec::new();
        if self.show_legend {
            let palette = self
                .colors
                .as_deref()
                .filter(|c| !c.is_empty())
                .unwrap_or(&DEFAULT_PALETTE);
            for idx in 0..self.values.len() {
                let label = self
                    .labels
                    .as_ref()
                    .and_then(|l| l.get(idx))
                    .cloned()
                    .unwrap_or_else(|| format!("Slice {}", idx + 1));
                items.push(ChartLegendItem {
                    series_index: idx,
                    label,
                    color: palette[idx % palette.len()],
                    marker: ChartLegendMarker::Square,
                    hidden: false,
                    uses_secondary_axis: false,
                });
            }
        }
        ChartLegendSummary::new(
            chart_kind,
            self.show_legend,
            self.legend_position,
            self.legend_position_explicit,
            items,
        )
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let value_range = finite_range(self.values.iter());
        let total: f64 = self.values.iter().filter(|value| value.is_finite()).sum();
        let series_labels = self.labels.clone().unwrap_or_else(|| {
            (0..self.values.len())
                .map(|index| format!("Slice {}", index + 1))
                .collect()
        });
        let title = self.title.clone();
        let chart_kind = if self.inner_radius_fraction > 0.0 {
            "donut"
        } else {
            "pie"
        };
        let name = title.as_deref().unwrap_or("Pie chart");
        let description = format!(
            "{name}: {chart_kind} chart with {} slices and total value {total:.3}. {}.",
            self.values.len(),
            format_range("Value", value_range)
        );

        ChartAccessibilitySummary {
            chart_type: chart_kind,
            title,
            series_count: 1,
            datum_count: self.values.len(),
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels,
            description,
        }
    }

    /// Set chart title (rendered at top of chart).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set custom colors for slices.
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Set hole size fraction (0.0 to 1.0).
    /// 0.0 = full pie, 0.5 = donut with hole half the radius.
    pub fn hole(mut self, fraction: f64) -> Self {
        self.inner_radius_fraction = fraction.clamp(0.0, 0.99);
        self
    }

    /// Set padding angle between slices (in radians).
    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = angle;
        self
    }

    /// Set corner radius for slices.
    pub fn corner_radius(mut self, radius: f64) -> Self {
        self.corner_radius = if radius.is_finite() {
            radius.max(0.0)
        } else {
            0.0
        };
        self
    }

    /// Set legend position (`Right`, `Left`, `Top`, `Bottom`, `Hidden`).
    pub fn legend_position(mut self, position: LegendPosition) -> Self {
        self.legend_position = position;
        self.legend_position_explicit = true;
        self.show_legend = position != LegendPosition::Hidden;
        self
    }

    /// Show or hide the legend.
    pub fn show_legend(mut self, show: bool) -> Self {
        self.show_legend = show;
        self
    }

    /// Show or hide slice percentage/label callout overlays (`true` by default).
    pub fn show_callouts(mut self, show: bool) -> Self {
        self.show_callouts = show;
        self
    }

    /// Sort slices by value (descending). Default is true.
    pub fn sort(mut self, sort: bool) -> Self {
        self.sort = sort;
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
    pub fn design(mut self, design: impl Into<StdArc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Build and validate the chart, returning renderable element.
    pub fn build(self) -> Result<impl IntoElement, ChartError> {
        let design = self.design.clone().unwrap_or_else(default_design);
        let (layout_width, layout_height) = resolved_chart_dimensions(self.chart_size);

        // Validate inputs
        validate_data_array(&self.values, "values")?;
        validate_dimensions(layout_width, layout_height)?;

        if let Some(ref labels) = self.labels {
            validate_data_length(labels.len(), self.values.len(), "labels", "values")?;
        }

        // Reject negative values
        if self.values.iter().any(|&v| v < 0.0) {
            return Err(ChartError::InvalidData {
                field: "values",
                reason: "pie chart values must be non-negative",
            });
        }

        // Ensure sum is strictly positive
        let total: f64 = self.values.iter().sum();
        if total <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "values",
                reason: "pie chart values must sum to a positive number",
            });
        }

        // Calculate plot area (reserving space for legend when active)
        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        let has_legend = self.show_legend && self.legend_position != LegendPosition::Hidden;
        let legend_gap = 16.0_f32;
        let max_label_len = self
            .labels
            .as_ref()
            .and_then(|l| l.iter().map(String::len).max())
            .unwrap_or(8);
        let item_w = 16.0 + 8.0 + (max_label_len as f32) * 7.0 + 24.0;
        let legend_width = if has_legend
            && matches!(
                self.legend_position,
                LegendPosition::Left | LegendPosition::Right
            ) {
            item_w.min(layout_width * 0.38)
        } else {
            0.0
        };
        let legend_height = if has_legend
            && matches!(
                self.legend_position,
                LegendPosition::Top | LegendPosition::Bottom
            ) {
            32.0
        } else {
            0.0
        };

        let plot_width = (layout_width
            - if legend_width > 0.0 {
                legend_width + legend_gap
            } else {
                0.0
            })
        .max(1.0);
        let plot_height = (layout_height
            - title_height
            - if legend_height > 0.0 {
                legend_height + legend_gap
            } else {
                0.0
            })
        .max(1.0);

        // Calculate radius
        let radius = f64::from(plot_width.min(plot_height) / 2.0) * 0.9; // 90% fit
        let inner_radius = radius * self.inner_radius_fraction;

        // Prepare pie generator
        let pie = Pie::new()
            .pad_angle(self.pad_angle)
            .corner_radius(self.corner_radius)
            .inner_radius(inner_radius)
            .outer_radius(radius)
            .sort(self.sort);

        // Generate slices
        let slices = pie.generate(&self.values, |v| *v);

        let custom_palette: Option<Vec<u32>> = self.colors.filter(|c| !c.is_empty());
        let palette_ref: &[u32] = custom_palette.as_deref().unwrap_or(&DEFAULT_PALETTE);
        let slice_colors: Vec<u32> = slices
            .iter()
            .map(|s| palette_ref[s.index % palette_ref.len()])
            .collect();

        let center_x = f64::from(plot_width) / 2.0;
        let center_y = f64::from(plot_height) / 2.0;
        let arc_gen = Arc::new().center(center_x, center_y);
        let slice_paths: StdArc<[Vec<gpui::Point<gpui::Pixels>>]> = slices
            .iter()
            .map(|slice| {
                arc_gen
                    .generate(&slice.arc)
                    .flatten(0.5)
                    .into_iter()
                    .map(|p| point(px(p.x as f32), px(p.y as f32)))
                    .collect()
            })
            .collect::<Vec<_>>()
            .into();

        // Build callout labels at slice centroids
        let mut callout_elements = Vec::new();
        if self.show_callouts && radius >= 24.0 {
            let callout_font = GlyphTextConfig::horizontal(10.0, hsla(0.0, 0.0, 1.0, 0.96));
            for slice in &slices {
                if slice.value <= 0.0 {
                    continue;
                }
                let pct = (slice.value / total) * 100.0;
                if pct < 5.0 {
                    continue;
                }
                let c = slice.arc.centroid();
                let cx = (center_x + c.x) as f32;
                let cy = (center_y + c.y) as f32;
                let text = if let Some(lbl) = self.labels.as_ref().and_then(|l| l.get(slice.index))
                {
                    if radius >= 70.0 {
                        format!("{lbl} {pct:.0}%")
                    } else {
                        format!("{pct:.0}%")
                    }
                } else {
                    format!("{pct:.0}%")
                };
                callout_elements.push(
                    div().absolute().left(px(cx)).top(px(cy)).child(
                        render_glyph_text_anchored(
                            &text,
                            &callout_font,
                            HorizontalTextAnchor::Middle,
                            VerticalTextAnchor::Middle,
                        ),
                    ),
                );
            }
        }

        // Render function
        let renderer_2d = self.renderer_2d;
        let vello_backend = self.vello_backend;
        let build_legacy_pie = |slice_paths: StdArc<[Vec<gpui::Point<gpui::Pixels>>]>,
                                slice_colors: Vec<u32>| {
            canvas(
                move |bounds, _, _| (slice_paths, slice_colors, bounds),
                move |_, (slice_paths, slice_colors, bounds), window, _| {
                    let origin_x: f32 = bounds.origin.x.into();
                    let origin_y: f32 = bounds.origin.y.into();

                    for (i, path_points) in slice_paths.iter().enumerate() {
                        if path_points.is_empty() {
                            continue;
                        }

                        let hex = slice_colors.get(i).copied().unwrap_or(DEFAULT_PALETTE[0]);
                        let fill_color = D3Color::from_hex(hex).to_rgba();

                        let mut builder = PathBuilder::fill();

                        let first = path_points[0];
                        builder.move_to(point(
                            px(origin_x + f32::from(first.x)),
                            px(origin_y + f32::from(first.y)),
                        ));
                        for p in path_points.iter().skip(1) {
                            builder.line_to(point(
                                px(origin_x + f32::from(p.x)),
                                px(origin_y + f32::from(p.y)),
                            ));
                        }

                        builder.close();

                        if let Ok(gpui_path) = builder.build() {
                            window.paint_path(gpui_path, fill_color);
                        }
                    }
                },
            )
            .size_full()
            .absolute()
            .inset_0()
            .into_any_element()
        };
        let render_element: AnyElement = {
            #[cfg(feature = "vello")]
            if renderer_2d == Renderer2D::Vello {
                let mut cache_key = d3rs::vello2d::SceneCacheKey::new();
                cache_key.add_f32(plot_width).add_f32(plot_height);
                for path in slice_paths.iter() {
                    for point in path {
                        cache_key
                            .add_f32(f32::from(point.x))
                            .add_f32(f32::from(point.y));
                    }
                }
                for color in &slice_colors {
                    cache_key.add(*color);
                }
                let cache_key = cache_key.finish();
                let elem_id = crate::resolved_chart_element_id(
                    self.id.as_ref(),
                    self.caller,
                    self.title.as_deref(),
                    "px-pie",
                    0,
                );
                d3rs::vello2d::VelloChartElement::with_builder(move |width, height| {
                    pie_chart_scene(
                        &slice_paths,
                        if slice_colors.is_empty() {
                            &DEFAULT_PALETTE
                        } else {
                            &slice_colors
                        },
                        plot_width,
                        plot_height,
                        width,
                        height,
                    )
                })
                .id(elem_id)
                .cache_key(cache_key)
                .backend(vello_backend)
                .absolute()
                .into_any_element()
            } else {
                build_legacy_pie(slice_paths, slice_colors)
            }
            #[cfg(not(feature = "vello"))]
            {
                let _ = (renderer_2d, vello_backend);
                build_legacy_pie(slice_paths, slice_colors)
            }
        };

        let mut pie_box = div()
            .w(px(plot_width))
            .h(px(plot_height))
            .relative()
            .child(render_element);
        for callout in callout_elements {
            pie_box = pie_box.child(callout);
        }

        // Build container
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

        if has_legend {
            let mut legend_entries = Vec::with_capacity(self.values.len());
            for (idx, &val) in self.values.iter().enumerate() {
                if val <= 0.0 {
                    continue;
                }
                let pct = (val / total) * 100.0;
                let base_label = self
                    .labels
                    .as_ref()
                    .and_then(|l| l.get(idx))
                    .cloned()
                    .unwrap_or_else(|| format!("Slice {}", idx + 1));
                let display = format!("{base_label} ({pct:.1}%)");
                legend_entries.push((palette_ref[idx % palette_ref.len()], display));
            }
            let make_item = |hex: u32, text: String| {
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().w(px(12.0)).h(px(12.0)).bg(rgb(hex)))
                    .child(div().text_xs().text_color(hsla(0.0, 0.0, 0.25, 1.0)).child(text))
            };
            match self.legend_position {
                LegendPosition::Right => {
                    let mut col = div().flex().flex_col().gap_2().p_2();
                    for (hex, txt) in legend_entries {
                        col = col.child(make_item(hex, txt));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(legend_gap))
                            .child(pie_box)
                            .child(div().w(px(legend_width)).child(col)),
                    );
                }
                LegendPosition::Left => {
                    let mut col = div().flex().flex_col().gap_2().p_2();
                    for (hex, txt) in legend_entries {
                        col = col.child(make_item(hex, txt));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(legend_gap))
                            .child(div().w(px(legend_width)).child(col))
                            .child(pie_box),
                    );
                }
                LegendPosition::Top => {
                    let mut row = div().flex().flex_row().flex_wrap().gap_4().p_2().justify_center();
                    for (hex, txt) in legend_entries {
                        row = row.child(make_item(hex, txt));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(legend_gap))
                            .child(div().h(px(legend_height)).child(row))
                            .child(pie_box),
                    );
                }
                LegendPosition::Bottom => {
                    let mut row = div().flex().flex_row().flex_wrap().gap_4().p_2().justify_center();
                    for (hex, txt) in legend_entries {
                        row = row.child(make_item(hex, txt));
                    }
                    container = container.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(legend_gap))
                            .child(pie_box)
                            .child(div().h(px(legend_height)).child(row)),
                    );
                }
                LegendPosition::Hidden => {
                    container = container.child(pie_box);
                }
            }
        } else {
            container = container.child(pie_box);
        }

        Ok(container)
    }
}

/// Build a backend-neutral Vello scene for prepared pie or donut slice paths.
#[cfg(feature = "vello")]
pub fn pie_chart_scene(
    paths: &[Vec<gpui::Point<gpui::Pixels>>],
    colors: &[u32],
    source_width: f32,
    source_height: f32,
    width: f32,
    height: f32,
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
    if colors.is_empty() {
        return scene;
    }
    for (index, points) in paths.iter().enumerate() {
        let Some(first) = points.first() else {
            continue;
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
        let color = D3Color::from_hex(colors[index % colors.len()]).to_rgba();
        scene.fill_path(
            path,
            Brush::Solid(Color::new([color.r, color.g, color.b, color.a])),
        );
    }
    scene
}

/// Create a pie chart from values.
///
/// # Example
///
/// ```rust,no_run
/// use gpui_px::pie;
///
/// let values = vec![10.0, 20.0, 30.0, 40.0];
/// let labels = vec!["A", "B", "C", "D"];
///
/// let chart = pie(&values)
///     .labels(&labels)
///     .title("My Pie Chart")
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
#[track_caller]
pub fn pie(values: &[f64]) -> PieChart {
    PieChart {
        id: None,
        caller: Location::caller(),
        labels: None,
        values: StdArc::from(values),
        title: None,
        inner_radius_fraction: 0.0,
        pad_angle: 0.0,
        corner_radius: 0.0,
        renderer_2d: Renderer2D::default(),
        vello_backend: VelloBackend::default(),
        colors: None,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        sort: true,
        show_legend: false,
        legend_position: LegendPosition::default(),
        legend_position_explicit: false,
        show_callouts: true,
        design: None,
    }
}

impl PieChart {
    /// Set labels for slices and enable the slice legend.
    pub fn labels(mut self, labels: &[impl ToString]) -> Self {
        self.labels = Some(
            labels
                .iter()
                .map(std::string::ToString::to_string)
                .collect(),
        );
        self.show_legend = true;
        self
    }
}

/// Create a donut chart from values (shorthand for pie with hole).
///
/// # Example
///
/// ```rust,no_run
/// use gpui_px::donut;
///
/// let values = vec![10.0, 20.0, 30.0];
/// let chart = donut(&values).title("My Donut").build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
#[track_caller]
pub fn donut(values: &[f64]) -> PieChart {
    pie(values).hole(0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pie_negative_values_rejected() {
        let values = vec![10.0, -5.0, 30.0];
        let result = pie(&values).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_pie_all_zero_values_rejected() {
        let values = vec![0.0, 0.0, 0.0];
        let result = pie(&values).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_pie_valid_values() {
        let values = vec![10.0, 20.0, 30.0];
        let result = pie(&values).build();
        result.unwrap();
    }

    #[test]
    fn test_pie_responsive_size_defaults_and_fixed_opt_in() {
        let values = vec![10.0, 20.0, 30.0];

        crate::assert_default_chart_size(pie(&values).chart_size);
        crate::assert_default_chart_size(donut(&values).chart_size);
        crate::assert_fixed_chart_size(pie(&values).size(260.0, 260.0).chart_size, 260.0, 260.0);
        crate::assert_fill_chart_size(
            pie(&values)
                .size(260.0, 260.0)
                .fill()
                .min_size(220.0, 220.0)
                .aspect_ratio(1.0)
                .chart_size,
            220.0,
            220.0,
            Some(1.0),
        );
    }

    #[test]
    fn test_pie_data_shared_via_arc_on_clone() {
        let values = vec![10.0, 20.0, 30.0];
        let chart = pie(&values);
        let cloned = chart.clone();

        assert!(StdArc::ptr_eq(&chart.values, &cloned.values));
    }

    #[test]
    fn test_pie_empty_values() {
        let result = pie(&[]).build();
        assert!(matches!(
            result,
            Err(ChartError::EmptyData { field: "values" })
        ));
    }

    #[test]
    fn test_pie_nan_values() {
        let result = pie(&[10.0, f64::NAN, 30.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "values",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_pie_invalid_dimensions() {
        let result = pie(&[10.0, 20.0]).size(0.0, 400.0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "width",
                value: 0.0
            })
        ));
    }

    #[test]
    fn test_pie_labels_mismatch() {
        let result = pie(&[10.0, 20.0, 30.0]).labels(&["A", "B"]).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "labels",
                y_field: "values",
                x_len: 2,
                y_len: 3,
            })
        ));
    }

    #[test]
    fn test_pie_hole_clamping() {
        let chart = pie(&[10.0, 20.0]).hole(2.0);
        assert_eq!(chart.inner_radius_fraction, 0.99);
        let chart = pie(&[10.0, 20.0]).hole(-1.0);
        assert_eq!(chart.inner_radius_fraction, 0.0);
    }

    #[test]
    fn test_pie_donut_builds() {
        let result = donut(&[10.0, 20.0, 30.0]).title("Donut").build();
        result.unwrap();
    }

    #[test]
    fn test_pie_custom_colors() {
        let result = pie(&[10.0, 20.0, 30.0])
            .colors(&[0xff0000, 0x00ff00, 0x0000ff])
            .build();
        result.unwrap();
    }

    #[test]
    fn test_pie_empty_custom_colors_treated_as_default() {
        let result = pie(&[10.0, 20.0, 30.0]).colors(&[]).build();
        result.unwrap();
    }

    #[test]
    fn test_pie_builder_chain() {
        let result = pie(&[10.0, 20.0, 30.0])
            .title("My Pie")
            .hole(0.5)
            .pad_angle(0.02)
            .corner_radius(2.0)
            .sort(false)
            .colors(&[0xff0000, 0x00ff00, 0x0000ff])
            .size(500.0, 500.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_pie_all_zero_but_one() {
        // Sum is positive, should build
        let result = pie(&[0.0, 0.0, 10.0]).build();
        result.unwrap();
    }

    #[test]
    fn pie_and_donut_sibling_element_ids_do_not_collide() {
        let vals = [10.0, 20.0, 30.0];
        let a = pie(&vals);
        let b = pie(&vals);
        let c = donut(&vals);
        let d = donut(&vals);
        assert_ne!(a.resolved_vello_id(), b.resolved_vello_id());
        assert_ne!(c.resolved_vello_id(), d.resolved_vello_id());

        let make = |title: &str| pie(&vals).title(title);
        assert_ne!(make("P1").resolved_vello_id(), make("P2").resolved_vello_id());

        let explicit = pie(&vals).id("custom-pie");
        assert_eq!(
            explicit.resolved_vello_id(),
            ElementId::Name("custom-pie".into())
        );
    }
}
