use crate::color_range::ColorRange;
use crate::color_scale::ColorScale;
use crate::colorbar::Colorbar;
use crate::error::ChartError;
use crate::{
    ChartAccessibilitySummary, ChartSize, DEFAULT_HEIGHT, DEFAULT_TITLE_FONT_SIZE, DEFAULT_WIDTH,
    ScaleType, TITLE_AREA_HEIGHT, apply_chart_size, axis_ticks_for_scale, default_design,
    extent_padded, finite_range, format_range, format_scale, render_px_axis,
    resolved_chart_dimensions, validate_data_array, validate_dimensions, validate_grid_dimensions,
    validate_monotonic, validate_scale_range, validate_scale_values,
};
use d3rs::axis::{AxisConfig, DefaultAxisTheme};
use d3rs::grid::{GridConfig, render_grid};
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::shape::{ContourConfig, HeatmapData};
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, IntoElement, div, hsla, px, rgb};
use gpui_design::DesignSystem;
use std::sync::Arc;

/// Heatmap chart builder.
#[derive(Clone)]
pub struct HeatmapChart {
    pub(super) z: Arc<[f64]>,
    pub(super) grid_width: usize,
    pub(super) grid_height: usize,
    pub(super) x_values: Option<Vec<f64>>,
    pub(super) y_values: Option<Vec<f64>>,
    pub(super) x_scale_type: ScaleType,
    pub(super) y_scale_type: ScaleType,
    pub(super) color_scale: ColorScale,
    pub(super) show_colorbar: bool,
    pub(super) x_label: Option<String>,
    pub(super) y_label: Option<String>,
    pub(super) title: Option<String>,
    pub(super) opacity: f32,
    pub(super) renderer_2d: Renderer2D,
    pub(super) vello_backend: VelloBackend,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) chart_size: ChartSize,
    // Axis range overrides (for zoom support)
    pub(super) x_range: Option<[f64; 2]>,
    pub(super) y_range: Option<[f64; 2]>,
    pub(super) design: Option<Arc<DesignSystem>>,
}

impl std::fmt::Debug for HeatmapChart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeatmapChart")
            .field("grid_width", &self.grid_width)
            .field("grid_height", &self.grid_height)
            .field("x_scale_type", &self.x_scale_type)
            .field("y_scale_type", &self.y_scale_type)
            .field("color_scale", &self.color_scale)
            .field("title", &self.title)
            .field("opacity", &self.opacity)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl HeatmapChart {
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

    /// Export this heatmap chart as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this heatmap chart as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        crate::static_export::render_heatmap_svg_with_meta(
            self.title.as_deref(),
            crate::static_export::StaticHeatmapSeries {
                z: &self.z,
                grid_width: self.grid_width,
                grid_height: self.grid_height,
                x_values: self.x_values.as_deref(),
                y_values: self.y_values.as_deref(),
                x_scale_type: self.x_scale_type,
                y_scale_type: self.y_scale_type,
                x_range: self.x_range,
                y_range: self.y_range,
                color_scale: &self.color_scale,
                opacity: self.opacity,
            },
            crate::static_export::StaticHeatmapMeta {
                x_label: self.x_label.as_deref(),
                y_label: self.y_label.as_deref(),
                show_colorbar: self.show_colorbar,
            },
            options,
        )
    }

    /// Borrow the shared grid values buffer (`Arc<[f64]>`).
    pub fn z_arc(&self) -> &Arc<[f64]> {
        &self.z
    }

    /// Replace grid values with an existing shared `Arc<[f64]>` without copying.
    pub fn with_shared_z(mut self, z: Arc<[f64]>) -> Self {
        self.z = z;
        self
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let x_range = self.x_values.as_ref().and_then(finite_range);
        let y_range = self.y_values.as_ref().and_then(finite_range);
        let value_range = finite_range(&*self.z);
        let title = self.title.clone();
        let name = title.as_deref().unwrap_or("Heatmap");
        let description = format!(
            "{name}: heatmap with {} by {} cells, {} values. {}, {}, {}. X scale {}, Y scale {}.",
            self.grid_width,
            self.grid_height,
            self.z.len(),
            format_range("X", x_range),
            format_range("Y", y_range),
            format_range("Value", value_range),
            format_scale(self.x_scale_type),
            format_scale(self.y_scale_type)
        );

        ChartAccessibilitySummary {
            chart_type: "heatmap",
            title,
            series_count: 1,
            datum_count: self.z.len(),
            x_range,
            y_range,
            value_range,
            x_scale: Some(self.x_scale_type),
            y_scale: Some(self.y_scale_type),
            series_labels: vec!["Heatmap values".to_string()],
            description,
        }
    }

    /// Set custom x axis values.
    ///
    /// Values must be strictly monotonically increasing.
    /// Length must match `grid_width`.
    pub fn x(mut self, values: &[f64]) -> Self {
        self.x_values = Some(values.to_vec());
        self
    }

    /// Set custom y axis values.
    ///
    /// Values must be strictly monotonically increasing.
    /// Length must match `grid_height`.
    pub fn y(mut self, values: &[f64]) -> Self {
        self.y_values = Some(values.to_vec());
        self
    }

    /// Set x-axis scale type.
    pub fn x_scale(mut self, scale: ScaleType) -> Self {
        self.x_scale_type = scale;
        self
    }

    /// Set y-axis scale type.
    pub fn y_scale(mut self, scale: ScaleType) -> Self {
        self.y_scale_type = scale;
        self
    }

    /// Set color scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Show or hide a colorbar alongside the heatmap.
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

    /// Set chart title (rendered at top of chart).
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set fill opacity (0.0 - 1.0).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    /// Set chart dimensions.
    pub fn chart_size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self.chart_size = ChartSize::fixed(width, height);
        self
    }

    /// Set chart dimensions (alias for `chart_size`).
    pub fn size(self, width: f32, height: f32) -> Self {
        self.chart_size(width, height)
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

    /// Build and validate the chart, returning renderable element.
    pub fn build(self) -> Result<impl IntoElement, ChartError> {
        let design = self.design.clone().unwrap_or_else(default_design);
        let (layout_width, layout_height) = resolved_chart_dimensions(self.chart_size);

        // Validate inputs
        validate_data_array(&self.z, "z")?;
        validate_grid_dimensions(&self.z, self.grid_width, self.grid_height)?;
        validate_dimensions(layout_width, layout_height)?;

        // Generate or validate x values. Take ownership of explicit values
        // instead of cloning them; only allocate when falling back to defaults.
        let x_values = if let Some(v) = self.x_values {
            if v.len() != self.grid_width {
                return Err(ChartError::DataLengthMismatch {
                    x_field: "x",
                    y_field: "grid_width",
                    x_len: v.len(),
                    y_len: self.grid_width,
                });
            }
            validate_data_array(&v, "x")?;
            validate_monotonic(&v, "x")?;
            validate_scale_values(&v, self.x_scale_type, "x")?;
            v
        } else {
            if self.x_scale_type.requires_positive() {
                return Err(ChartError::InvalidData {
                    field: "x",
                    reason: "log scale requires explicit positive x values",
                });
            }
            (0..self.grid_width).map(|i| i as f64).collect()
        };

        // Generate or validate y values
        let y_values = if let Some(v) = self.y_values {
            if v.len() != self.grid_height {
                return Err(ChartError::DataLengthMismatch {
                    x_field: "y",
                    y_field: "grid_height",
                    x_len: v.len(),
                    y_len: self.grid_height,
                });
            }
            validate_data_array(&v, "y")?;
            validate_monotonic(&v, "y")?;
            validate_scale_values(&v, self.y_scale_type, "y")?;
            v
        } else {
            if self.y_scale_type.requires_positive() {
                return Err(ChartError::InvalidData {
                    field: "y",
                    reason: "log scale requires explicit positive y values",
                });
            }
            (0..self.grid_height).map(|i| i as f64).collect()
        };

        // Define margins
        let margin_left = if self.y_label.is_some() { 64.0 } else { 50.0 };
        let margin_bottom = if self.x_label.is_some() { 44.0 } else { 30.0 };
        let margin_top = 10.0;
        let margin_right = if self.show_colorbar { 76.0 } else { 20.0 };

        // Calculate plot area (reserve space for title if present)
        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        let plot_width = (f64::from(layout_width) - margin_left - margin_right).max(0.0);
        let plot_height =
            (f64::from(layout_height) - f64::from(title_height) - margin_top - margin_bottom)
                .max(0.0);

        // Validate explicit ranges
        if let Some([min, max]) = self.x_range {
            validate_scale_range(min, max, self.x_scale_type, "x_range")?;
        }
        if let Some([min, max]) = self.y_range {
            validate_scale_range(min, max, self.y_scale_type, "y_range")?;
        }

        // Calculate domains with padding, or use explicit ranges if set
        let (x_min, x_max) = if let Some([min, max]) = self.x_range {
            (min, max)
        } else {
            extent_padded(&x_values, 0.0)
        };
        let (y_min, y_max) = if let Some([min, max]) = self.y_range {
            (min, max)
        } else {
            extent_padded(&y_values, 0.0)
        };
        let (z_min, z_max) = extent_padded(&self.z, 0.0);

        // Create HeatmapData. Share the grid buffer instead of copying
        // it (A1): HeatmapData.values is Arc<[f64]>, so the clone is a
        // refcount bump and build() no longer duplicates the z buffer.
        let heatmap_data = HeatmapData::new(x_values, y_values, self.z.clone());

        // Build config with color scale
        let color_fn = self.color_scale.to_fn();
        let config = ContourConfig::from_design(&design)
            .fill(true)
            .fill_opacity(self.opacity)
            .color_scale(color_fn)
            .renderer_2d(self.renderer_2d)
            .vello_backend(self.vello_backend);

        let theme = DefaultAxisTheme;
        let mut x_axis_config = AxisConfig::bottom().with_design(&design);
        if let Some(ref xl) = self.x_label {
            x_axis_config = x_axis_config.with_title(xl.clone());
        }
        let mut y_axis_config = AxisConfig::left().with_design(&design);
        if let Some(ref yl) = self.y_label {
            y_axis_config = y_axis_config.with_title(yl.clone());
        }
        let grid_config = GridConfig::default().with_design(&design);

        let x_scale = crate::PxScale::new(self.x_scale_type, x_min, x_max, 0.0, plot_width);
        let y_scale = crate::PxScale::new(self.y_scale_type, y_min, y_max, plot_height, 0.0);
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
                &theme,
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
                            .overflow_hidden()
                            .bg(rgb(0xf8f8f8))
                            .child(render_grid(
                                &x_scale,
                                &y_scale,
                                &grid_config,
                                plot_width as f32,
                                plot_height as f32,
                                &theme,
                            ))
                            .child(div().absolute().inset_0().size_full().child({
                                render_heatmap_selected(
                                    heatmap_data,
                                    &x_scale,
                                    &y_scale,
                                    &config,
                                    self.renderer_2d,
                                    self.vello_backend,
                                )
                            })),
                    )
                    .child(render_px_axis(
                        &x_scale,
                        &x_axis_config,
                        plot_width as f32,
                        &theme,
                        x_ticks.as_deref(),
                    )),
            );

        if self.show_colorbar {
            let cb_range = if (z_max - z_min).abs() <= f64::EPSILON {
                ColorRange::Auto
            } else {
                ColorRange::Fixed {
                    min: z_min,
                    max: z_max,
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
}

/// Create a heatmap chart from z data with grid dimensions.
///
/// Data is in row-major order: `z[row * width + col]` where row 0 is at the bottom.
///
/// # Example
///
/// ```rust,no_run
/// use gpui_px::{heatmap, ColorScale, ScaleType};
///
/// // 3x3 grid
/// let z = vec![
///     1.0, 2.0, 3.0,  // row 0 (bottom)
///     4.0, 5.0, 6.0,  // row 1
///     7.0, 8.0, 9.0,  // row 2 (top)
/// ];
///
/// let chart = heatmap(&z, 3, 3)
///     .title("My Heatmap")
///     .color_scale(ColorScale::Inferno)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
///
/// # With custom axes
///
/// ```rust,no_run
/// use gpui_px::{heatmap, ColorScale, ScaleType};
///
/// let freq_bins = vec![20.0, 100.0, 1000.0, 10000.0, 20000.0];
/// let time_bins = vec![0.0, 1.0, 2.0, 3.0];
/// let z = vec![0.0; 20]; // 5x4 grid
///
/// let chart = heatmap(&z, 5, 4)
///     .x(&freq_bins)
///     .y(&time_bins)
///     .x_scale(ScaleType::Log)
///     .color_scale(ColorScale::Viridis)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
pub fn heatmap(z: &[f64], grid_width: usize, grid_height: usize) -> HeatmapChart {
    HeatmapChart {
        z: Arc::from(z),
        grid_width,
        grid_height,
        x_values: None,
        y_values: None,
        x_scale_type: ScaleType::Linear,
        y_scale_type: ScaleType::Linear,
        color_scale: ColorScale::default(),
        show_colorbar: false,
        x_label: None,
        y_label: None,
        title: None,
        opacity: 1.0,
        renderer_2d: Renderer2D::default(),
        vello_backend: VelloBackend::default(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        x_range: None,
        y_range: None,
        design: None,
    }
}

fn render_heatmap_selected<XS, YS>(
    data: HeatmapData,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    renderer: Renderer2D,
    backend: VelloBackend,
) -> AnyElement
where
    XS: d3rs::scale::Scale<f64, f64> + Clone + 'static,
    YS: d3rs::scale::Scale<f64, f64> + Clone + 'static,
{
    let config = config.clone().renderer_2d(renderer).vello_backend(backend);
    d3rs::shape::render_heatmap_selected(data, x_scale, y_scale, &config)
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::any::Any;

    fn assert_heatmap_builds(chart: HeatmapChart) {
        let result =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| chart.build().map(|_| ())));

        match result {
            Ok(result) => assert!(
                result.is_ok(),
                "expected heatmap build to succeed, got {result:?}"
            ),
            Err(payload) if is_missing_gpu_adapter_panic(payload.as_ref()) => {}
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }

    fn is_missing_gpu_adapter_panic(payload: &(dyn Any + Send)) -> bool {
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&'static str>().copied())
            .unwrap_or_default();

        message.contains("Failed to find suitable GPU adapter")
    }

    #[test]
    fn test_heatmap_empty_z() {
        let result = heatmap(&[], 0, 0).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "z" })));
    }

    #[test]
    fn test_heatmap_grid_mismatch() {
        let z = vec![1.0, 2.0, 3.0, 4.0, 5.0]; // 5 values
        let result = heatmap(&z, 2, 3).build(); // expects 6
        assert!(matches!(
            result,
            Err(ChartError::GridDimensionMismatch {
                z_len: 5,
                width: 2,
                height: 3,
                expected: 6,
            })
        ));
    }

    #[test]
    fn test_heatmap_x_length_mismatch() {
        let z = vec![1.0; 6]; // 2x3 grid
        let x = vec![0.0, 1.0, 2.0]; // 3 values, expects 2
        let result = heatmap(&z, 2, 3).x(&x).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "x",
                y_field: "grid_width",
                x_len: 3,
                y_len: 2,
            })
        ));
    }

    #[test]
    fn test_heatmap_y_length_mismatch() {
        let z = vec![1.0; 6]; // 2x3 grid
        let y = vec![0.0, 1.0]; // 2 values, expects 3
        let result = heatmap(&z, 2, 3).y(&y).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "y",
                y_field: "grid_height",
                x_len: 2,
                y_len: 3,
            })
        ));
    }

    #[test]
    fn test_heatmap_non_monotonic_x() {
        let z = vec![1.0; 4]; // 2x2 grid
        let x = vec![1.0, 0.0]; // not monotonic
        let result = heatmap(&z, 2, 2).x(&x).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "must be strictly monotonically increasing"
            })
        ));
    }

    #[test]
    fn test_heatmap_log_scale_negative() {
        let z = vec![1.0; 4]; // 2x2 grid
        let x = vec![-1.0, 1.0]; // negative values
        let result = heatmap(&z, 2, 2).x(&x).x_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_heatmap_successful_build() {
        let z = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]; // 2x3 grid
        assert_heatmap_builds(
            heatmap(&z, 2, 3)
                .title("Test Heatmap")
                .color_scale(ColorScale::Viridis),
        );
    }

    #[test]
    fn test_heatmap_with_custom_axes() {
        let z = vec![1.0; 6]; // 2x3 grid
        let x = vec![10.0, 100.0];
        let y = vec![0.0, 1.0, 2.0];
        assert_heatmap_builds(heatmap(&z, 2, 3).x(&x).y(&y));
    }

    #[test]
    fn test_heatmap_log_scale() {
        let z = vec![1.0; 4]; // 2x2 grid
        let x = vec![10.0, 100.0];
        let y = vec![1.0, 10.0];
        assert_heatmap_builds(
            heatmap(&z, 2, 2)
                .x(&x)
                .y(&y)
                .x_scale(ScaleType::Log)
                .y_scale(ScaleType::Log),
        );
    }

    #[test]
    fn test_heatmap_log_scale_auto_axes() {
        let z = vec![1.0; 4]; // 2x2 grid
        let result = heatmap(&z, 2, 2).x_scale(ScaleType::Log).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_heatmap_builder_chain() {
        let z = vec![1.0; 9]; // 3x3 grid
        assert_heatmap_builds(
            heatmap(&z, 3, 3)
                .title("My Heatmap")
                .color_scale(ColorScale::Plasma)
                .opacity(0.8)
                .size(800.0, 600.0),
        );
    }

    #[test]
    fn test_heatmap_with_explicit_ranges() {
        let z = vec![1.0; 9]; // 3x3 grid
        assert_heatmap_builds(heatmap(&z, 3, 3).x_range(0.0, 10.0).y_range(-5.0, 5.0));
    }

    #[test]
    fn test_heatmap_range_reversal_rejected() {
        let z = vec![1.0; 9];
        let result = heatmap(&z, 3, 3).x_range(10.0, 0.0).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_heatmap_log_scale_negative_range_rejected() {
        let z = vec![1.0; 9];
        let x = vec![1.0, 2.0, 3.0];
        let result = heatmap(&z, 3, 3)
            .x(&x)
            .x_scale(ScaleType::Log)
            .x_range(-1.0, 10.0)
            .build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_heatmap_responsive_size_defaults_and_fixed_opt_in() {
        let z = vec![1.0; 9];

        crate::assert_default_chart_size(heatmap(&z, 3, 3).chart_size);
        crate::assert_fixed_chart_size(
            heatmap(&z, 3, 3).size(360.0, 240.0).chart_size,
            360.0,
            240.0,
        );
        crate::assert_fill_chart_size(
            heatmap(&z, 3, 3)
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
    fn test_heatmap_invalid_dimensions() {
        let z = vec![1.0; 9];
        let result = heatmap(&z, 3, 3).size(0.0, 400.0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "width",
                value: 0.0
            })
        ));
    }

    #[test]
    fn test_heatmap_nan_in_z() {
        let z = vec![1.0, f64::NAN, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let result = heatmap(&z, 3, 3).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "z",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_heatmap_y_not_monotonic() {
        let z = vec![1.0; 6];
        let y = vec![2.0, 1.0, 0.0];
        let result = heatmap(&z, 2, 3).y(&y).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "must be strictly monotonically increasing"
            })
        ));
    }

    #[test]
    fn test_heatmap_x_log_negative() {
        let z = vec![1.0; 4];
        let x = vec![-1.0, 1.0];
        let result = heatmap(&z, 2, 2).x(&x).x_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_heatmap_log_scale_requires_explicit_axes() {
        let z = vec![1.0; 9];
        let result = heatmap(&z, 3, 3).y_scale(ScaleType::Log).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_heatmap_opacity_clamping() {
        let z = vec![1.0; 9];
        let chart = heatmap(&z, 3, 3).opacity(2.0);
        assert_eq!(chart.opacity, 1.0);
        let chart = heatmap(&z, 3, 3).opacity(-1.0);
        assert_eq!(chart.opacity, 0.0);
    }

    #[test]
    fn test_heatmap_all_scale_combinations_build() {
        let z = vec![1.0; 9];
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![1.0, 2.0, 3.0];
        for (x_scale, y_scale) in [
            (ScaleType::Linear, ScaleType::Linear),
            (ScaleType::Log, ScaleType::Linear),
            (ScaleType::Linear, ScaleType::Log),
            (ScaleType::Log, ScaleType::Log),
        ] {
            assert_heatmap_builds(
                heatmap(&z, 3, 3)
                    .x(&x)
                    .y(&y)
                    .x_scale(x_scale)
                    .y_scale(y_scale),
            );
        }
    }
}
