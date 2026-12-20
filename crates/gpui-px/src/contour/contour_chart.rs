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
use d3rs::color::D3Color;
use d3rs::contour::{ContourBand, ContourGenerator};
use d3rs::grid::{GridConfig, render_grid};
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::shape::ContourConfig;
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, IntoElement, div, hsla, px, rgb};
use gpui_design::DesignSystem;
use std::collections::hash_map::DefaultHasher;
use std::fmt::Write;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub(super) struct CachedContourBands {
    key: u64,
    z: Arc<[f64]>,
    grid_width: usize,
    grid_height: usize,
    contour_upsample_factor: usize,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_extent: (f64, f64),
    y_extent: (f64, f64),
    z_extent: (f64, f64),
    bands: Arc<[ContourBand]>,
}

pub(super) type ContourBandsCache = Arc<Mutex<Option<CachedContourBands>>>;

/// Contour chart builder (filled bands between thresholds).
#[derive(Clone)]
pub struct ContourChart {
    pub(super) z: Arc<[f64]>,
    pub(super) grid_width: usize,
    pub(super) grid_height: usize,
    pub(super) x_values: Option<Vec<f64>>,
    pub(super) y_values: Option<Vec<f64>>,
    pub(super) x_scale_type: ScaleType,
    pub(super) y_scale_type: ScaleType,
    pub(super) thresholds: Option<Vec<f64>>,
    pub(super) color_scale: ColorScale,
    pub(super) show_colorbar: bool,
    pub(super) x_label: Option<String>,
    pub(super) y_label: Option<String>,
    pub(super) title: Option<String>,
    pub(super) opacity: f32,
    pub(super) contour_upsample_factor: usize,
    pub(super) renderer_2d: Renderer2D,
    pub(super) vello_backend: VelloBackend,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) chart_size: ChartSize,
    // Axis range overrides (for zoom support)
    pub(super) x_range: Option<[f64; 2]>,
    pub(super) y_range: Option<[f64; 2]>,
    pub(super) design: Option<Arc<DesignSystem>>,
    pub(super) bands_cache: ContourBandsCache,
    pub(super) compute_count: Arc<AtomicUsize>,
}

impl std::fmt::Debug for ContourChart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContourChart")
            .field("grid_width", &self.grid_width)
            .field("grid_height", &self.grid_height)
            .field("x_scale_type", &self.x_scale_type)
            .field("y_scale_type", &self.y_scale_type)
            .field("thresholds", &self.thresholds)
            .field("color_scale", &self.color_scale)
            .field("title", &self.title)
            .field("opacity", &self.opacity)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

fn available_plot_dimensions(
    layout_width: f32,
    layout_height: f32,
    title_height: f32,
) -> (f64, f64) {
    (
        (f64::from(layout_width) - 60.0).max(0.0),
        (f64::from(layout_height) - f64::from(title_height) - 40.0).max(0.0),
    )
}

impl ContourChart {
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

    /// Borrow the shared grid values buffer (`Arc<[f64]>`).
    pub fn z_arc(&self) -> &Arc<[f64]> {
        &self.z
    }

    /// Replace grid values with an existing shared `Arc<[f64]>` without copying.
    pub fn with_shared_z(mut self, z: Arc<[f64]>) -> Self {
        self.z = z;
        self
    }

    /// Number of times Marching Squares has executed for this chart (and its clones).
    pub fn marching_squares_runs(&self) -> usize {
        self.compute_count.load(Ordering::Relaxed)
    }

    fn bands_cache_key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        (Arc::as_ptr(&self.z).cast::<f64>() as usize).hash(&mut hasher);
        self.z.len().hash(&mut hasher);
        self.grid_width.hash(&mut hasher);
        self.grid_height.hash(&mut hasher);
        self.contour_upsample_factor.hash(&mut hasher);
        self.x_scale_type.hash(&mut hasher);
        self.y_scale_type.hash(&mut hasher);
        if let Some(ref xv) = self.x_values {
            xv.len().hash(&mut hasher);
            for &v in xv {
                v.to_bits().hash(&mut hasher);
            }
        } else {
            0usize.hash(&mut hasher);
        }
        if let Some(ref yv) = self.y_values {
            yv.len().hash(&mut hasher);
            for &v in yv {
                v.to_bits().hash(&mut hasher);
            }
        } else {
            0usize.hash(&mut hasher);
        }
        if let Some(ref th) = self.thresholds {
            th.len().hash(&mut hasher);
            for &v in th {
                v.to_bits().hash(&mut hasher);
            }
        } else {
            0usize.hash(&mut hasher);
        }
        hasher.finish()
    }

    /// Compute or retrieve memoized Marching Squares `ContourBand`s for this chart.
    pub fn contour_bands(&self) -> Result<Arc<[ContourBand]>, ChartError> {
        let (_, _, _, bands) = self.resolved_extents_and_bands()?;
        Ok(bands)
    }

    #[allow(clippy::type_complexity)]
    fn resolved_extents_and_bands(
        &self,
    ) -> Result<((f64, f64), (f64, f64), (f64, f64), Arc<[ContourBand]>), ChartError> {
        // Consult the cache BEFORE O(W*H) Z validation/scans and axis copies.
        // Cache entries are only populated after all validations succeed and hold
        // a strong `Arc` reference to `z` so pointer identity cannot suffer ABA.
        let key = self.bands_cache_key();
        if let Ok(guard) = self.bands_cache.lock()
            && let Some(ref cached) = *guard
            && cached.key == key
            && Arc::ptr_eq(&cached.z, &self.z)
            && cached.grid_width == self.grid_width
            && cached.grid_height == self.grid_height
            && cached.contour_upsample_factor == self.contour_upsample_factor
            && cached.x_scale_type == self.x_scale_type
            && cached.y_scale_type == self.y_scale_type
        {
            return Ok((
                cached.x_extent,
                cached.y_extent,
                cached.z_extent,
                Arc::clone(&cached.bands),
            ));
        }

        validate_data_array(&self.z, "z")?;
        validate_grid_dimensions(&self.z, self.grid_width, self.grid_height)?;

        let x_values = self.resolve_static_axis_values(
            self.x_values.as_deref(),
            self.grid_width,
            self.x_scale_type,
            "x",
            "grid_width",
            "log scale requires explicit positive x values",
        )?;
        let y_values = self.resolve_static_axis_values(
            self.y_values.as_deref(),
            self.grid_height,
            self.y_scale_type,
            "y",
            "grid_height",
            "log scale requires explicit positive y values",
        )?;

        let x_extent = extent_padded(&x_values, 0.0);
        let y_extent = extent_padded(&y_values, 0.0);
        let z_extent @ (z_min, z_max) = extent_padded(&self.z, 0.0);
        let thresholds = self.thresholds.clone().unwrap_or_else(|| {
            let n = 10;
            (0..=n)
                .map(|i| z_min + (z_max - z_min) * f64::from(i) / f64::from(n))
                .collect()
        });

        let generator = ContourGenerator::new(self.grid_width, self.grid_height)
            .x_values(x_values)
            .y_values(y_values)
            .upsample_factor(self.contour_upsample_factor)
            .x_log_interpolation(self.x_scale_type.requires_positive())
            .y_log_interpolation(self.y_scale_type.requires_positive());
        let bands: Arc<[ContourBand]> = Arc::from(generator.contour_bands(&self.z, &thresholds));
        self.compute_count.fetch_add(1, Ordering::Relaxed);

        if let Ok(mut guard) = self.bands_cache.lock() {
            *guard = Some(CachedContourBands {
                key,
                z: Arc::clone(&self.z),
                grid_width: self.grid_width,
                grid_height: self.grid_height,
                contour_upsample_factor: self.contour_upsample_factor,
                x_scale_type: self.x_scale_type,
                y_scale_type: self.y_scale_type,
                x_extent,
                y_extent,
                z_extent,
                bands: Arc::clone(&bands),
            });
        }
        Ok((x_extent, y_extent, z_extent, bands))
    }

    /// Export this contour chart as deterministic SVG.
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(crate::StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this contour chart as deterministic SVG with explicit export options.
    pub fn to_svg_with_options(
        &self,
        mut options: crate::StaticSvgOptions,
    ) -> Result<String, ChartError> {
        let (x_extent, y_extent, (z_min, z_max), bands) = self.resolved_extents_and_bands()?;
        validate_dimensions(options.width, options.height)?;

        // A2: the colorbar's tick labels are sized from `band_domain`, which
        // depends on the contour bands — so compute it (and the z extent it
        // falls back to) before the margin reservation and make the
        // reservation label-aware. Pure functions of `self`; no options.
        let band_domain = if bands.is_empty() {
            (z_min, z_max)
        } else {
            let min = bands
                .iter()
                .map(|band| band.lower)
                .fold(f64::INFINITY, f64::min);
            let max = bands
                .iter()
                .map(|band| band.upper)
                .fold(f64::NEG_INFINITY, f64::max);
            (min, max)
        };
        if self.show_colorbar {
            options.margin_right += crate::static_export::colorbar_margin_right(band_domain);
        }
        crate::static_export::validate_plot_area(options)?;

        if let Some([min, max]) = self.x_range {
            validate_scale_range(min, max, self.x_scale_type, "x_range")?;
        }
        if let Some([min, max]) = self.y_range {
            validate_scale_range(min, max, self.y_scale_type, "y_range")?;
        }

        let x_domain = self
            .x_range
            .map_or(x_extent, |[min, max]| (min, max));
        let y_domain = self
            .y_range
            .map_or(y_extent, |[min, max]| (min, max));
        let x_domain = if self.x_scale_type.requires_positive() {
            (x_domain.0.max(1e-10), x_domain.1)
        } else {
            x_domain
        };
        let y_domain = if self.y_scale_type.requires_positive() {
            (y_domain.0.max(1e-10), y_domain.1)
        } else {
            y_domain
        };

        let layout = crate::static_export::StaticLayout::new(options)?;
        let plot_left = layout.left;
        let plot_top = layout.top;
        let plot_right = layout.right;
        let plot_bottom = layout.bottom;

        let mut svg = crate::static_export::svg_header(options);
        crate::static_export::draw_title(&mut svg, self.title.as_deref(), options.width);
        draw_static_contour_axes(
            &mut svg,
            options,
            x_domain,
            y_domain,
            self.x_scale_type,
            self.y_scale_type,
        );
        crate::static_export::draw_axis_labels(
            &mut svg,
            options,
            &layout,
            self.x_label.as_deref(),
            self.y_label.as_deref(),
        );
        svg.push_str("<g class=\"gpui-px-contour\">\n");

        let opacity = self.opacity.clamp(0.0, 1.0);
        for band in bands.iter() {
            let normalized = normalize_static_band_value(band.mid_value(), band_domain);
            let fill = d3_color_to_hex(self.color_scale.map(normalized));
            for ring in &band.polygons {
                if ring.points.len() < 3 {
                    continue;
                }

                let mut path = String::new();
                for (index, point) in ring.points.iter().enumerate() {
                    let x = map_static_contour_axis_value(
                        point.x,
                        x_domain,
                        self.x_scale_type,
                        plot_left,
                        plot_right,
                    );
                    let y = map_static_contour_axis_value(
                        point.y,
                        y_domain,
                        self.y_scale_type,
                        plot_bottom,
                        plot_top,
                    );
                    let command = if index == 0 { 'M' } else { 'L' };
                    let _ = write!(path, "{command}{x:.2},{y:.2}");
                }
                if ring.is_closed() {
                    path.push('Z');
                }

                let _ = writeln!(
                    svg,
                    "<path d=\"{path}\" fill=\"{fill}\" opacity=\"{opacity:.3}\" stroke=\"{fill}\" stroke-width=\"0.50\" stroke-opacity=\"0.300\"><title>band {:.3} to {:.3}</title></path>",
                    band.lower, band.upper
                );
            }
        }

        svg.push_str("</g>\n");
        if self.show_colorbar {
            crate::static_export::draw_svg_colorbar(
                &mut svg,
                &layout,
                &self.color_scale,
                band_domain,
            );
        }
        svg.push_str("</svg>\n");
        Ok(svg)
    }

    fn resolve_static_axis_values(
        &self,
        values: Option<&[f64]>,
        expected_len: usize,
        scale_type: ScaleType,
        field: &'static str,
        expected_field: &'static str,
        log_auto_axis_reason: &'static str,
    ) -> Result<Vec<f64>, ChartError> {
        if let Some(values) = values {
            if values.len() != expected_len {
                return Err(ChartError::DataLengthMismatch {
                    x_field: field,
                    y_field: expected_field,
                    x_len: values.len(),
                    y_len: expected_len,
                });
            }
            validate_data_array(values, field)?;
            validate_monotonic(values, field)?;
            validate_scale_values(values, scale_type, field)?;
            Ok(values.to_vec())
        } else {
            if scale_type.requires_positive() {
                return Err(ChartError::InvalidData {
                    field,
                    reason: log_auto_axis_reason,
                });
            }
            Ok((0..expected_len).map(|index| index as f64).collect())
        }
    }

    /// Return structured accessibility metadata for this chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let x_range = self.x_values.as_ref().and_then(finite_range);
        let y_range = self.y_values.as_ref().and_then(finite_range);
        let value_range = finite_range(&*self.z);
        let title = self.title.clone();
        let name = title.as_deref().unwrap_or("Contour chart");
        let threshold_text = self.thresholds.as_ref().map_or_else(
            || "automatic thresholds".to_string(),
            |thresholds| format!("{} thresholds", thresholds.len()),
        );
        let description = format!(
            "{name}: filled contour chart with {} by {} cells, {} values, and {threshold_text}. {}, {}, {}. X scale {}, Y scale {}.",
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
            chart_type: "contour",
            title,
            series_count: 1,
            datum_count: self.z.len(),
            x_range,
            y_range,
            value_range,
            x_scale: Some(self.x_scale_type),
            y_scale: Some(self.y_scale_type),
            series_labels: vec!["Contour values".to_string()],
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

    /// Set threshold values for contour bands.
    ///
    /// Bands are created between consecutive threshold values.
    /// If not set, auto-generates 10 evenly spaced thresholds.
    pub fn thresholds(mut self, thresholds: Vec<f64>) -> Self {
        self.thresholds = Some(thresholds);
        self
    }

    /// Set color scale.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Show or hide a colorbar alongside the contour chart.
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

    /// Set the contour upsample factor used before marching squares.
    pub fn contour_upsample_factor(mut self, factor: usize) -> Self {
        self.contour_upsample_factor = factor.clamp(1, 8);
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

        validate_dimensions(layout_width, layout_height)?;
        let (x_extent, y_extent, (z_min, z_max), bands) = self.resolved_extents_and_bands()?;

        // Calculate plot area (reserve space for title and axes)
        let title_height = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };

        // Reserve space for axes (and optional colorbar / axis titles)
        let extra_w = if self.show_colorbar { 56.0 } else { 0.0 }
            + if self.y_label.is_some() { 14.0 } else { 0.0 };
        let extra_h = if self.x_label.is_some() { 14.0 } else { 0.0 };
        let (base_w, base_h) =
            available_plot_dimensions(layout_width, layout_height, title_height);
        let plot_width = (base_w - extra_w).max(0.0);
        let plot_height = (base_h - extra_h).max(0.0);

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

        // Validate explicit ranges
        if let Some([min, max]) = self.x_range {
            validate_scale_range(min, max, self.x_scale_type, "x_range")?;
        }
        if let Some([min, max]) = self.y_range {
            validate_scale_range(min, max, self.y_scale_type, "y_range")?;
        }

        // Calculate domains with padding, or use explicit ranges if set
        let (x_min, x_max) = self.x_range.map_or(x_extent, |[min, max]| (min, max));
        let (y_min, y_max) = self.y_range.map_or(y_extent, |[min, max]| (min, max));

        // Build config with color scale
        let color_fn = self.color_scale.to_fn();
        let config = ContourConfig::from_design(&design)
            .fill(true)
            .fill_opacity(self.opacity)
            .stroke_width(0.5)
            .stroke_opacity(0.3)
            .color_scale(color_fn)
            .renderer_2d(self.renderer_2d)
            .vello_backend(self.vello_backend);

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
                            .child(div().absolute().inset_0().child(
                                render_contour_bands_selected(
                                    bands,
                                    &x_scale,
                                    &y_scale,
                                    &config,
                                    self.renderer_2d,
                                    self.vello_backend,
                                ),
                            )),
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
        let contour_element: AnyElement = chart_row.into_any_element();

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

        // Add plot area with axes
        container = container.child(contour_element);

        Ok(container)
    }
}

/// Create a contour chart (filled bands) from z data with grid dimensions.
///
/// Data is in row-major order: `z[row * width + col]` where row 0 is at the bottom.
///
/// # Example
///
/// ```rust,no_run
/// use gpui_px::{contour, ColorScale};
///
/// // 3x3 grid
/// let z = vec![
///     1.0, 2.0, 3.0,  // row 0 (bottom)
///     4.0, 5.0, 6.0,  // row 1
///     7.0, 8.0, 9.0,  // row 2 (top)
/// ];
///
/// let chart = contour(&z, 3, 3)
///     .title("My Contour Plot")
///     .thresholds(vec![0.0, 3.0, 6.0, 9.0])
///     .color_scale(ColorScale::Viridis)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
pub fn contour(z: &[f64], grid_width: usize, grid_height: usize) -> ContourChart {
    ContourChart {
        z: Arc::from(z),
        grid_width,
        grid_height,
        x_values: None,
        y_values: None,
        x_scale_type: ScaleType::Linear,
        y_scale_type: ScaleType::Linear,
        thresholds: None,
        color_scale: ColorScale::default(),
        show_colorbar: false,
        x_label: None,
        y_label: None,
        title: None,
        opacity: 0.8,
        contour_upsample_factor: 1,
        renderer_2d: Renderer2D::default(),
        vello_backend: VelloBackend::default(),
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        x_range: None,
        y_range: None,
        design: None,
        bands_cache: Arc::new(Mutex::new(None)),
        compute_count: Arc::new(AtomicUsize::new(0)),
    }
}

fn render_contour_bands_selected<XS, YS>(
    bands: impl Into<Arc<[d3rs::contour::ContourBand]>>,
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
    d3rs::shape::render_contour_bands_selected(bands, x_scale, y_scale, &config)
}

fn draw_static_contour_axes(
    svg: &mut String,
    options: crate::StaticSvgOptions,
    x_domain: (f64, f64),
    y_domain: (f64, f64),
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
) {
    if !options.show_axes {
        return;
    }

    let plot_left = options.margin_left;
    let plot_top = options.margin_top;
    let plot_right = options.width - options.margin_right;
    let plot_bottom = options.height - options.margin_bottom;
    let axis_color = "#666";
    let grid_color = "#e6e6e6";
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let x = plot_left + (plot_right - plot_left) * t;
        let y = plot_bottom + (plot_top - plot_bottom) * t;
        let x_value = static_contour_axis_tick_value(x_domain, x_scale_type, f64::from(t));
        let y_value = static_contour_axis_tick_value(y_domain, y_scale_type, f64::from(t));
        let _ = writeln!(
            svg,
            "<line x1=\"{x:.2}\" y1=\"{plot_top:.2}\" x2=\"{x:.2}\" y2=\"{plot_bottom:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
        );
        let _ = writeln!(
            svg,
            "<line x1=\"{plot_left:.2}\" y1=\"{y:.2}\" x2=\"{plot_right:.2}\" y2=\"{y:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
        );
        let _ = writeln!(
            svg,
            "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{x_value:.3}</text>",
            plot_bottom + 18.0
        );
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{y:.2}\" text-anchor=\"end\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{y_value:.3}</text>",
            plot_left - 6.0
        );
    }

    let _ = writeln!(
        svg,
        "<rect x=\"{plot_left:.2}\" y=\"{plot_top:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        plot_right - plot_left,
        plot_bottom - plot_top
    );
}

fn static_contour_axis_tick_value(domain: (f64, f64), scale_type: ScaleType, t: f64) -> f64 {
    let t0 = scale_type.transform(domain.0);
    let t1 = scale_type.transform(domain.1);
    scale_type.invert(t0 + (t1 - t0) * t)
}

fn map_static_contour_axis_value(
    value: f64,
    domain: (f64, f64),
    scale_type: ScaleType,
    range_start: f32,
    range_end: f32,
) -> f32 {
    let value = scale_type.transform(value);
    let domain = (scale_type.transform(domain.0), scale_type.transform(domain.1));
    map_static_contour_linear(value, domain.0, domain.1, range_start, range_end)
}

fn map_static_contour_linear(
    value: f64,
    domain_min: f64,
    domain_max: f64,
    range_start: f32,
    range_end: f32,
) -> f32 {
    if domain_max == domain_min {
        return f32::midpoint(range_start, range_end);
    }
    let t = ((value - domain_min) / (domain_max - domain_min)).clamp(0.0, 1.0) as f32;
    range_start + (range_end - range_start) * t
}

fn normalize_static_band_value(value: f64, domain: (f64, f64)) -> f64 {
    if (domain.1 - domain.0).abs() < 1e-10 {
        return 0.5;
    }
    ((value - domain.0) / (domain.1 - domain.0)).clamp(0.0, 1.0)
}

fn d3_color_to_hex(color: D3Color) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        d3_channel_to_u8(color.r),
        d3_channel_to_u8(color.g),
        d3_channel_to_u8(color.b)
    )
}

fn d3_channel_to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_contour_empty_z() {
        let result = contour(&[], 0, 0).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "z" })));
    }

    #[test]
    fn test_contour_grid_mismatch() {
        let z = vec![1.0, 2.0, 3.0, 4.0, 5.0]; // 5 values
        let result = contour(&z, 2, 3).build(); // expects 6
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
    fn test_contour_successful_build() {
        let z = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]; // 3x3 grid
        let result = contour(&z, 3, 3)
            .title("Test Contour")
            .color_scale(ColorScale::Viridis)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_contour_with_custom_thresholds() {
        let z = vec![1.0; 9]; // 3x3 grid
        let result = contour(&z, 3, 3)
            .thresholds(vec![0.0, 0.5, 1.0, 1.5])
            .build();
        result.unwrap();
    }

    #[test]
    fn test_contour_with_custom_axes() {
        let z = vec![1.0; 6]; // 2x3 grid
        let x = vec![10.0, 100.0];
        let y = vec![0.0, 1.0, 2.0];
        let result = contour(&z, 2, 3).x(&x).y(&y).build();
        result.unwrap();
    }

    #[test]
    fn test_contour_log_scale() {
        let z = vec![1.0; 4]; // 2x2 grid
        let x = vec![10.0, 100.0];
        let y = vec![1.0, 10.0];
        let result = contour(&z, 2, 2)
            .x(&x)
            .y(&y)
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_contour_builder_chain() {
        let z = vec![1.0; 9]; // 3x3 grid
        let result = contour(&z, 3, 3)
            .title("My Contour")
            .color_scale(ColorScale::Plasma)
            .thresholds(vec![0.0, 0.5, 1.0])
            .contour_upsample_factor(2)
            .opacity(0.8)
            .size(800.0, 600.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_contour_with_explicit_ranges() {
        let z = vec![1.0; 9]; // 3x3 grid
        let result = contour(&z, 3, 3)
            .x_range(0.0, 10.0)
            .y_range(-5.0, 5.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn contour_static_export_writes_filled_band_paths_and_title() {
        let z = vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];

        let svg = contour(&z, 3, 3)
            .title("contour <bands>")
            .thresholds(vec![0.0, 0.5, 1.0])
            .color_scale(ColorScale::Greys)
            .opacity(0.6)
            .to_svg_with_options(crate::StaticSvgOptions::new(420.0, 260.0))
            .expect("contour svg export should succeed");

        assert!(svg.contains("width=\"420\""));
        assert!(svg.contains("contour &lt;bands&gt;"));
        assert!(svg.contains("class=\"gpui-px-contour\""));
        assert!(svg.contains("<path"));
        assert!(svg.contains("opacity=\"0.600\""));
        assert!(svg.contains("band 0.000 to 0.500"));
        assert!(!svg.contains("NaN"));
        assert!(!svg.contains("inf"));
    }

    #[test]
    fn contour_static_export_supports_log_axes() {
        let z = vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
        let x = vec![1.0, 10.0, 100.0];
        let y = vec![1.0, 10.0, 100.0];

        let svg = contour(&z, 3, 3)
            .x(&x)
            .y(&y)
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .thresholds(vec![0.0, 0.5, 1.0])
            .to_svg()
            .expect("contour svg export with log axes should succeed");

        assert!(svg.contains("class=\"gpui-px-contour\""));
        assert!(svg.contains("<path"));
        assert!(!svg.contains("NaN"));
        assert!(!svg.contains("inf"));
    }

    #[test]
    fn test_contour_range_reversal_rejected() {
        let z = vec![1.0; 9];
        let result = contour(&z, 3, 3).x_range(10.0, 0.0).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_contour_log_scale_negative_range_rejected() {
        let z = vec![1.0; 9];
        let x = vec![1.0, 2.0, 3.0];
        let result = contour(&z, 3, 3)
            .x(&x)
            .x_scale(ScaleType::Log)
            .x_range(-1.0, 10.0)
            .build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn contour_tiny_layout_has_no_negative_plot_dimensions() {
        assert_eq!(
            available_plot_dimensions(50.0, 50.0, TITLE_AREA_HEIGHT),
            (0.0, 0.0)
        );
        assert_eq!(available_plot_dimensions(160.0, 160.0, 0.0), (100.0, 120.0));
    }

    #[test]
    fn test_contour_responsive_size_defaults_and_fixed_opt_in() {
        let z = vec![1.0; 9];

        crate::assert_default_chart_size(contour(&z, 3, 3).chart_size);
        crate::assert_fixed_chart_size(
            contour(&z, 3, 3).size(360.0, 240.0).chart_size,
            360.0,
            240.0,
        );
        crate::assert_fill_chart_size(
            contour(&z, 3, 3)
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
    fn test_contour_invalid_dimensions() {
        let z = vec![1.0; 9];
        let result = contour(&z, 3, 3).size(0.0, 400.0).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidDimension {
                field: "width",
                value: 0.0
            })
        ));
    }

    #[test]
    fn test_contour_nan_in_z() {
        let z = vec![1.0, f64::NAN, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let result = contour(&z, 3, 3).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "z",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_contour_x_not_monotonic() {
        let z = vec![1.0; 6];
        let x = vec![2.0, 1.0];
        let result = contour(&z, 2, 3).x(&x).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "must be strictly monotonically increasing"
            })
        ));
    }

    #[test]
    fn test_contour_y_log_negative() {
        let z = vec![1.0; 4];
        let y = vec![-1.0, 1.0];
        let result = contour(&z, 2, 2).y(&y).y_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_contour_log_scale_requires_explicit_axes() {
        let z = vec![1.0; 9];
        let result = contour(&z, 3, 3).x_scale(ScaleType::Log).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn contour_static_export_preserves_log_axis_validation_errors() {
        let z = vec![1.0; 9];
        let result = contour(&z, 3, 3).x_scale(ScaleType::Log).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "log scale requires explicit positive x values"
            })
        ));
    }

    #[test]
    fn contour_static_export_preserves_range_validation_errors() {
        let z = vec![1.0; 9];
        let result = contour(&z, 3, 3).x_range(10.0, 0.0).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x_range",
                reason: "range min must be less than max"
            })
        ));
    }

    #[test]
    fn test_contour_opacity_clamping() {
        let z = vec![1.0; 9];
        let chart = contour(&z, 3, 3).opacity(2.0);
        assert_eq!(chart.opacity, 1.0);
        let chart = contour(&z, 3, 3).opacity(-1.0);
        assert_eq!(chart.opacity, 0.0);
    }

    #[test]
    fn test_contour_upsample_factor_clamping() {
        let z = vec![1.0; 9];
        let chart = contour(&z, 3, 3).contour_upsample_factor(20);
        assert_eq!(chart.contour_upsample_factor, 8);
        let chart = contour(&z, 3, 3).contour_upsample_factor(0);
        assert_eq!(chart.contour_upsample_factor, 1);
    }

    #[test]
    fn contour_cache_hits_on_steady_state_and_revalidates_on_z_replacement() {
        let z: Arc<[f64]> = Arc::from([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        let chart = contour(&[], 3, 3).with_shared_z(Arc::clone(&z));
        assert_eq!(chart.marching_squares_runs(), 0);

        let first = chart.contour_bands().expect("initial compute succeeds");
        assert_eq!(chart.marching_squares_runs(), 1);

        // Steady-state re-render and SVG export hit the cache without re-running Marching Squares.
        let second = chart.contour_bands().expect("cached compute succeeds");
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(chart.marching_squares_runs(), 1);
        chart.clone().build().expect("cached build succeeds");
        assert_eq!(chart.marching_squares_runs(), 1);
        chart.to_svg().expect("cached svg export succeeds");
        assert_eq!(chart.marching_squares_runs(), 1);

        // Replacing `z` with an invalid buffer misses the cache and reports the validation error.
        let bad_z: Arc<[f64]> = Arc::from([1.0, f64::NAN, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        let invalid = chart.clone().with_shared_z(bad_z);
        assert!(matches!(
            invalid.build(),
            Err(ChartError::InvalidData { field: "z", .. })
        ));
        assert_eq!(chart.marching_squares_runs(), 1);
    }
}
