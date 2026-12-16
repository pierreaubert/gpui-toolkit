//! Static SVG export helpers for renderer-backed chart builders.

use crate::{
    ChartError, ColorScale, DEFAULT_PADDING_FRACTION, ScaleType, extent_log_padded_iter,
    extent_padded, extent_padded_iter, validate_data_array, validate_data_length,
    validate_dimensions, validate_grid_dimensions, validate_monotonic,
};
use std::fmt::Write;

/// Options used when exporting a chart to deterministic SVG.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticSvgOptions {
    /// SVG viewport width in CSS pixels.
    pub width: f32,
    /// SVG viewport height in CSS pixels.
    pub height: f32,
    /// Left plot margin.
    pub margin_left: f32,
    /// Right plot margin.
    pub margin_right: f32,
    /// Top plot margin.
    pub margin_top: f32,
    /// Bottom plot margin.
    pub margin_bottom: f32,
    /// Optional SVG background color.
    pub background: Option<u32>,
    /// Whether to draw lightweight axes and grid lines.
    pub show_axes: bool,
}

impl StaticSvgOptions {
    /// Create export options using chart dimensions and default margins.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }
}

impl Default for StaticSvgOptions {
    fn default() -> Self {
        Self {
            width: 800.0,
            height: 600.0,
            margin_left: 56.0,
            margin_right: 24.0,
            margin_top: 40.0,
            margin_bottom: 48.0,
            background: Some(0xffffff),
            show_axes: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticXySeries<'a> {
    pub(crate) x: &'a [f64],
    pub(crate) y: &'a [f64],
    pub(crate) label: Option<&'a str>,
    pub(crate) color: u32,
    pub(crate) opacity: f32,
    pub(crate) stroke_width: f32,
    pub(crate) point_radius: f32,
    pub(crate) use_secondary_y: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticBarSeries<'a> {
    pub(crate) values: &'a [f64],
    pub(crate) label: Option<&'a str>,
    pub(crate) color: u32,
    pub(crate) opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticAreaSeries<'a> {
    pub(crate) x: &'a [f64],
    pub(crate) y: &'a [f64],
    pub(crate) y0: Option<&'a [f64]>,
    pub(crate) color: u32,
    pub(crate) opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticPieSeries<'a> {
    pub(crate) values: &'a [f64],
    pub(crate) labels: Option<&'a [String]>,
    pub(crate) colors: Option<&'a [u32]>,
    pub(crate) inner_radius_fraction: f64,
    pub(crate) pad_angle: f64,
    pub(crate) corner_radius: f64,
    pub(crate) sort: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticHeatmapSeries<'a> {
    pub(crate) z: &'a [f64],
    pub(crate) grid_width: usize,
    pub(crate) grid_height: usize,
    pub(crate) x_values: Option<&'a [f64]>,
    pub(crate) y_values: Option<&'a [f64]>,
    pub(crate) x_scale_type: ScaleType,
    pub(crate) y_scale_type: ScaleType,
    pub(crate) x_range: Option<[f64; 2]>,
    pub(crate) y_range: Option<[f64; 2]>,
    pub(crate) color_scale: &'a ColorScale,
    pub(crate) opacity: f32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticBoxPlotSeries<'a> {
    pub(crate) x: &'a [f64],
    pub(crate) y: &'a [f64],
    pub(crate) x_scale_type: ScaleType,
    pub(crate) y_scale_type: ScaleType,
    pub(crate) num_bins: Option<usize>,
    pub(crate) box_color: u32,
    pub(crate) median_color: u32,
    pub(crate) whisker_color: u32,
    pub(crate) outlier_color: u32,
    pub(crate) box_opacity: f32,
    pub(crate) box_width: f32,
    pub(crate) stroke_width: f32,
    pub(crate) outlier_radius: f32,
}

#[derive(Clone, Default)]
pub(crate) struct StaticXyMeta<'a> {
    pub(crate) primary_symbol: d3rs::shape::SymbolType,
    pub(crate) series_symbols: &'a [d3rs::shape::SymbolType],
    pub(crate) sizes: Option<&'a [f64]>,
    pub(crate) point_colors: Option<&'a [f64]>,
    pub(crate) color_scale: Option<&'a ColorScale>,
    pub(crate) show_colorbar: bool,
    pub(crate) error_x: Option<&'a [f64]>,
    pub(crate) error_y: Option<&'a [f64]>,
    pub(crate) x_label: Option<&'a str>,
    pub(crate) y_label: Option<&'a str>,
    pub(crate) annotations: &'a [crate::ChartAnnotation],
    pub(crate) x_tick_format: Option<&'a crate::TickFormatter>,
    pub(crate) y_tick_format: Option<&'a crate::TickFormatter>,
    pub(crate) tick_count: Option<usize>,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct StaticBarMeta<'a> {
    pub(crate) mode: crate::BarMode,
    pub(crate) orientation: crate::BarOrientation,
    pub(crate) x_label: Option<&'a str>,
    pub(crate) y_label: Option<&'a str>,
    pub(crate) error_y: Option<&'a [f64]>,
    pub(crate) annotations: &'a [crate::ChartAnnotation],
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticAreaSeriesExt<'a> {
    pub(crate) x: &'a [f64],
    pub(crate) y: &'a [f64],
    pub(crate) y0: Option<&'a [f64]>,
    pub(crate) label: Option<&'a str>,
    pub(crate) color: u32,
    pub(crate) opacity: f32,
    pub(crate) stroke_width: f32,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct StaticAreaMeta<'a> {
    pub(crate) mode: crate::AreaMode,
    pub(crate) x_range: Option<[f64; 2]>,
    pub(crate) y_range: Option<[f64; 2]>,
    pub(crate) x_label: Option<&'a str>,
    pub(crate) y_label: Option<&'a str>,
    pub(crate) annotations: &'a [crate::ChartAnnotation],
}

#[derive(Clone, Copy, Default)]
pub(crate) struct StaticHeatmapMeta<'a> {
    pub(crate) x_label: Option<&'a str>,
    pub(crate) y_label: Option<&'a str>,
    pub(crate) show_colorbar: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct StaticBoxPlotMeta<'a> {
    pub(crate) orientation: crate::BoxPlotOrientation,
    pub(crate) show_outliers: bool,
    pub(crate) x_label: Option<&'a str>,
    pub(crate) y_label: Option<&'a str>,
}

impl Default for StaticBoxPlotMeta<'_> {
    fn default() -> Self {
        Self {
            orientation: crate::BoxPlotOrientation::Vertical,
            show_outliers: true,
            x_label: None,
            y_label: None,
        }
    }
}

#[allow(dead_code)]
pub(crate) fn render_line_svg(
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    y2_range: Option<[f64; 2]>,
    series: &[StaticXySeries<'_>],
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    render_line_svg_with_meta(
        title,
        x_scale_type,
        y_scale_type,
        x_range,
        y_range,
        y2_range,
        series,
        StaticXyMeta::default(),
        options,
    )
}

pub(crate) fn render_line_svg_with_meta(
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    y2_range: Option<[f64; 2]>,
    series: &[StaticXySeries<'_>],
    meta: StaticXyMeta<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_xy_series_with_meta(series, x_scale_type, y_scale_type, &meta)?;
    render_xy_svg(
        "line",
        title,
        x_scale_type,
        y_scale_type,
        x_range,
        y_range,
        y2_range,
        series,
        &meta,
        options,
    )
}

#[allow(dead_code)]
pub(crate) fn render_scatter_svg(
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    series: &[StaticXySeries<'_>],
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    render_scatter_svg_with_meta(
        title,
        x_scale_type,
        y_scale_type,
        x_range,
        y_range,
        series,
        StaticXyMeta::default(),
        options,
    )
}

pub(crate) fn render_scatter_svg_with_meta(
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    series: &[StaticXySeries<'_>],
    meta: StaticXyMeta<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_xy_series_with_meta(series, x_scale_type, y_scale_type, &meta)?;
    render_xy_svg(
        "scatter",
        title,
        x_scale_type,
        y_scale_type,
        x_range,
        y_range,
        None,
        series,
        &meta,
        options,
    )
}

#[allow(dead_code)]
pub(crate) fn render_bar_svg(
    title: Option<&str>,
    categories: &[String],
    y_scale_type: ScaleType,
    y_range: Option<[f64; 2]>,
    series: &[StaticBarSeries<'_>],
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    render_bar_svg_with_meta(
        title,
        categories,
        y_scale_type,
        y_range,
        series,
        StaticBarMeta::default(),
        options,
    )
}

pub(crate) fn render_bar_svg_with_meta(
    title: Option<&str>,
    categories: &[String],
    y_scale_type: ScaleType,
    y_range: Option<[f64; 2]>,
    series: &[StaticBarSeries<'_>],
    meta: StaticBarMeta<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_dimensions(options.width, options.height)?;
    validate_plot_area(options)?;
    if categories.is_empty() {
        return Err(ChartError::EmptyData {
            field: "categories",
        });
    }
    if series.is_empty() {
        return Err(ChartError::EmptyData { field: "values" });
    }

    for (index, bar_series) in series.iter().enumerate() {
        let field_name = if index == 0 {
            "values"
        } else {
            "series.values"
        };
        validate_data_array(bar_series.values, field_name)?;
        validate_data_length(
            categories.len(),
            bar_series.values.len(),
            "categories",
            field_name,
        )?;
        crate::validate_scale_values(bar_series.values, y_scale_type, field_name)?;
    }

    if let Some(err_y) = meta.error_y {
        validate_data_array(err_y, "error_y")?;
        validate_data_length(categories.len(), err_y.len(), "categories", "error_y")?;
        if err_y.iter().any(|&v| v < 0.0) {
            return Err(ChartError::InvalidData {
                field: "error_y",
                reason: "error_y values must be non-negative",
            });
        }
    }

    // Compute stacked intervals if Stacked or Percent mode
    let n_cats = categories.len();
    let n_series = series.len();
    let stacked_series = if meta.mode == crate::BarMode::Grouped {
        None
    } else {
        use d3rs::shape::stack::{Stack, StackOffset, StackOrder};
        let mut rows = vec![vec![0.0; n_series]; n_cats];
        let mut has_neg = false;
        for (s_idx, s) in series.iter().enumerate() {
            for (c_idx, &v) in s.values.iter().enumerate() {
                if v < 0.0 {
                    has_neg = true;
                }
                rows[c_idx][s_idx] = v;
            }
        }
        if meta.mode == crate::BarMode::Percent && has_neg {
            return Err(ChartError::InvalidData {
                field: "values",
                reason: "percent bar mode requires non-negative values",
            });
        }
        let keys: Vec<String> = (0..n_series).map(|i| i.to_string()).collect();
        let offset = match meta.mode {
            crate::BarMode::Percent => StackOffset::Expand,
            crate::BarMode::Stacked if has_neg => StackOffset::Diverging,
            _ => StackOffset::None,
        };
        Some(
            Stack::new()
                .keys(keys)
                .order(StackOrder::None)
                .offset(offset)
                .generate(&rows),
        )
    };

    let domain = match y_range {
        Some([min, max]) => {
            crate::validate_scale_range(min, max, y_scale_type, "y_range")?;
            (min, max)
        }
        None => match meta.mode {
            crate::BarMode::Percent => {
                if y_scale_type.requires_positive() {
                    return Err(ChartError::InvalidData {
                        field: "y_scale",
                        reason: "percent bar mode includes 0.0 baseline and cannot use log scale",
                    });
                }
                (0.0, 1.0)
            }
            crate::BarMode::Stacked => {
                let stack_ref = stacked_series.as_ref().unwrap();
                let iter = stack_ref
                    .iter()
                    .flat_map(|s| s.values.iter().flat_map(|pair| [pair[0], pair[1]]))
                    .chain(meta.error_y.into_iter().flat_map(|errs| {
                        errs.iter().enumerate().filter_map(|(c_idx, &e)| {
                            stack_ref.last().map(|top| top.values[c_idx][1] + e)
                        })
                    }));
                if y_scale_type.requires_positive() {
                    extent_log_padded_iter(iter.filter(|&v| v > 0.0), DEFAULT_PADDING_FRACTION)
                } else {
                    extent_padded_iter(
                        iter.chain((y_scale_type == ScaleType::Linear).then_some(0.0)),
                        DEFAULT_PADDING_FRACTION,
                    )
                }
            }
            crate::BarMode::Grouped => {
                let err_ext = meta.error_y.into_iter().flat_map(|errs| {
                    series[0]
                        .values
                        .iter()
                        .zip(errs.iter())
                        .flat_map(|(&v, &e)| [v - e, v + e])
                });
                let iter = series
                    .iter()
                    .flat_map(|bar_series| bar_series.values.iter().copied())
                    .chain(err_ext);
                if y_scale_type.requires_positive() {
                    extent_log_padded_iter(iter.filter(|&v| v > 0.0), DEFAULT_PADDING_FRACTION)
                } else {
                    extent_padded_iter(
                        iter.chain((y_scale_type == ScaleType::Linear).then_some(0.0)),
                        DEFAULT_PADDING_FRACTION,
                    )
                }
            }
        },
    };

    let layout = StaticLayout::new(options)?;
    let mut svg = svg_header(options);
    draw_title(&mut svg, title, options.width);

    let is_horizontal = meta.orientation == crate::BarOrientation::Horizontal;
    if is_horizontal {
        draw_horizontal_bar_axes(&mut svg, options, &layout, categories, domain, y_scale_type);
    } else {
        draw_axes(
            &mut svg,
            options,
            &layout,
            Some(categories),
            domain,
            y_scale_type,
        );
    }
    draw_axis_labels(
        &mut svg,
        options,
        &layout,
        meta.x_label,
        meta.y_label,
    );

    let plot_height = layout.bottom - layout.top;
    let cat_axis_span = if is_horizontal {
        plot_height
    } else {
        layout.width
    };
    let group_count = categories.len() as f32;
    let series_count = series.len() as f32;
    let group_gap = 8.0_f32.min(cat_axis_span / group_count.max(1.0) * 0.25);
    let group_width = (cat_axis_span - group_gap * (group_count - 1.0).max(0.0)) / group_count;

    let (val_start, val_end) = if is_horizontal {
        (layout.left, layout.right)
    } else {
        (layout.bottom, layout.top)
    };
    let baseline = if !y_scale_type.requires_positive() && domain.0 <= 0.0 && domain.1 >= 0.0 {
        map_scaled(0.0, domain, y_scale_type, val_start, val_end)
    } else {
        map_scaled(domain.0, domain, y_scale_type, val_start, val_end)
    };

    let mut error_segments: Vec<(f32, f32, f32, f32, bool)> = Vec::new();

    svg.push_str("<g class=\"gpui-px-bars\">\n");
    if let Some(stack_ref) = &stacked_series {
        for category_index in 0..n_cats {
            let band_pos = (if is_horizontal { layout.top } else { layout.left })
                + category_index as f32 * (group_width + group_gap);
            for (series_index, bar_series) in series.iter().enumerate() {
                let [v0, v1] = stack_ref[series_index].values[category_index];
                let p0 = if y_scale_type.requires_positive() && v0 <= 0.0 {
                    map_scaled(domain.0, domain, y_scale_type, val_start, val_end)
                } else {
                    map_scaled(v0, domain, y_scale_type, val_start, val_end)
                };
                let p1 = map_scaled(v1, domain, y_scale_type, val_start, val_end);
                let (rx, ry, rw, rh) = if is_horizontal {
                    let x = p0.min(p1);
                    let w = (p1 - p0).abs().max(1.0);
                    (x, band_pos, w, group_width.max(1.0))
                } else {
                    let y = p0.min(p1);
                    let h = (p1 - p0).abs().max(1.0);
                    (band_pos, y, group_width.max(1.0), h)
                };
                let _ = writeln!(
                    svg,
                    "<rect x=\"{rx:.2}\" y=\"{ry:.2}\" width=\"{rw:.2}\" height=\"{rh:.2}\" fill=\"{}\" opacity=\"{:.3}\"/>",
                    hex_color(bar_series.color),
                    clamp_opacity(bar_series.opacity),
                );
            }
            if let Some(err_y) = meta.error_y {
                let e = err_y[category_index];
                if e > 0.0 {
                    let top_val = stack_ref
                        .last()
                        .map_or(series[0].values[category_index], |s| {
                            s.values[category_index][1]
                        });
                    let lo_v = if y_scale_type.requires_positive() {
                        (top_val - e).max(domain.0.max(1e-10))
                    } else {
                        top_val - e
                    };
                    let hi_v = top_val + e;
                    let p_lo = map_scaled(lo_v, domain, y_scale_type, val_start, val_end);
                    let p_hi = map_scaled(hi_v, domain, y_scale_type, val_start, val_end);
                    let center = band_pos + group_width * 0.5;
                    if is_horizontal {
                        error_segments.push((p_lo, center, p_hi, center, true));
                    } else {
                        error_segments.push((center, p_lo, center, p_hi, false));
                    }
                }
            }
        }
    } else {
        let bar_gap = 3.0_f32.min(group_width * 0.15);
        let bar_width =
            ((group_width - bar_gap * (series_count - 1.0).max(0.0)) / series_count).max(1.0);
        for category_index in 0..categories.len() {
            let group_origin = (if is_horizontal { layout.top } else { layout.left })
                + category_index as f32 * (group_width + group_gap)
                + ((group_width
                    - (bar_width * series_count + bar_gap * (series_count - 1.0).max(0.0)))
                    / 2.0);

            for (series_index, bar_series) in series.iter().enumerate() {
                let value = bar_series.values[category_index];
                let slot = group_origin + series_index as f32 * (bar_width + bar_gap);
                let p = map_scaled(value, domain, y_scale_type, val_start, val_end);
                let (rx, ry, rw, rh) = if is_horizontal {
                    let left_x = p.min(baseline);
                    let width = (baseline - p).abs().max(1.0);
                    (left_x, slot, width, bar_width)
                } else {
                    let top = p.min(baseline);
                    let height = (baseline - p).abs().max(1.0);
                    (slot, top, bar_width, height)
                };
                let _ = writeln!(
                    svg,
                    "<rect x=\"{rx:.2}\" y=\"{ry:.2}\" width=\"{rw:.2}\" height=\"{rh:.2}\" fill=\"{}\" opacity=\"{:.3}\"/>",
                    hex_color(bar_series.color),
                    clamp_opacity(bar_series.opacity),
                );
                if series_index == 0
                    && let Some(err_y) = meta.error_y
                {
                    let e = err_y[category_index];
                    if e > 0.0 {
                        let lo_v = if y_scale_type.requires_positive() {
                            (value - e).max(domain.0.max(1e-10))
                        } else {
                            value - e
                        };
                        let hi_v = value + e;
                        let p_lo = map_scaled(lo_v, domain, y_scale_type, val_start, val_end);
                        let p_hi = map_scaled(hi_v, domain, y_scale_type, val_start, val_end);
                        let center = slot + bar_width * 0.5;
                        if is_horizontal {
                            error_segments.push((p_lo, center, p_hi, center, true));
                        } else {
                            error_segments.push((center, p_lo, center, p_hi, false));
                        }
                    }
                }
            }
        }
    }
    svg.push_str("</g>\n");

    if !error_segments.is_empty() {
        svg.push_str("<g class=\"gpui-px-error-bars\">\n");
        for (x0, y0, x1, y1, horiz) in error_segments {
            let _ = writeln!(
                svg,
                "<line x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"#333333\" stroke-width=\"1.25\"/>"
            );
            if horiz {
                let _ = writeln!(
                    svg,
                    "<line x1=\"{x0:.2}\" y1=\"{:.2}\" x2=\"{x0:.2}\" y2=\"{:.2}\" stroke=\"#333333\" stroke-width=\"1.25\"/>",
                    y0 - 3.5,
                    y0 + 3.5
                );
                let _ = writeln!(
                    svg,
                    "<line x1=\"{x1:.2}\" y1=\"{:.2}\" x2=\"{x1:.2}\" y2=\"{:.2}\" stroke=\"#333333\" stroke-width=\"1.25\"/>",
                    y1 - 3.5,
                    y1 + 3.5
                );
            } else {
                let _ = writeln!(
                    svg,
                    "<line x1=\"{:.2}\" y1=\"{y0:.2}\" x2=\"{:.2}\" y2=\"{y0:.2}\" stroke=\"#333333\" stroke-width=\"1.25\"/>",
                    x0 - 3.5,
                    x0 + 3.5
                );
                let _ = writeln!(
                    svg,
                    "<line x1=\"{:.2}\" y1=\"{y1:.2}\" x2=\"{:.2}\" y2=\"{y1:.2}\" stroke=\"#333333\" stroke-width=\"1.25\"/>",
                    x1 - 3.5,
                    x1 + 3.5
                );
            }
        }
        svg.push_str("</g>\n");
    }

    if !meta.annotations.is_empty() {
        let cat_domain = (0.0, categories.len() as f64);
        if is_horizontal {
            crate::annotations::render_annotations_svg(
                &mut svg,
                meta.annotations,
                |vx| map_scaled(vx, domain, y_scale_type, layout.left, layout.right),
                |vy| map_linear(vy, cat_domain.0, cat_domain.1, layout.top, layout.bottom),
                Some(categories),
                layout.left,
                layout.top,
                layout.right,
                layout.bottom,
            );
        } else {
            crate::annotations::render_annotations_svg(
                &mut svg,
                meta.annotations,
                |vx| map_linear(vx, cat_domain.0, cat_domain.1, layout.left, layout.right),
                |vy| map_scaled(vy, domain, y_scale_type, layout.bottom, layout.top),
                Some(categories),
                layout.left,
                layout.top,
                layout.right,
                layout.bottom,
            );
        }
    }

    draw_legend(
        &mut svg,
        series
            .iter()
            .filter_map(|series| series.label.map(|label| (label, series.color, "square"))),
        &layout,
    );
    svg.push_str("</svg>\n");
    Ok(svg)
}

#[allow(dead_code)]
pub(crate) fn render_area_svg(
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    series: StaticAreaSeries<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    let ext = [StaticAreaSeriesExt {
        x: series.x,
        y: series.y,
        y0: series.y0,
        label: None,
        color: series.color,
        opacity: series.opacity,
        stroke_width: 1.0,
    }];
    render_area_svg_multi(
        title,
        x_scale_type,
        y_scale_type,
        &ext,
        StaticAreaMeta::default(),
        options,
    )
}

pub(crate) fn render_area_svg_multi(
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    series: &[StaticAreaSeriesExt<'_>],
    meta: StaticAreaMeta<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_dimensions(options.width, options.height)?;
    validate_plot_area(options)?;
    if series.is_empty() {
        return Err(ChartError::EmptyData { field: "x" });
    }

    let primary = &series[0];
    validate_data_array(primary.x, "x")?;
    validate_data_array(primary.y, "y")?;
    validate_data_length(primary.x.len(), primary.y.len(), "x", "y")?;
    crate::validate_scale_values(primary.x, x_scale_type, "x")?;

    if let Some(y0) = primary.y0 {
        validate_data_array(y0, "y0")?;
        validate_data_length(primary.x.len(), y0.len(), "x", "y0")?;
        if meta.mode == crate::AreaMode::Overlay {
            crate::validate_scale_values(y0, y_scale_type, "y0")?;
        }
    }

    for s in series.iter().skip(1) {
        validate_data_array(s.x, "series.x")?;
        validate_data_array(s.y, "series.y")?;
        validate_data_length(s.x.len(), s.y.len(), "series.x", "series.y")?;
        if meta.mode != crate::AreaMode::Overlay {
            validate_data_length(primary.x.len(), s.y.len(), "x", "series.y")?;
        }
        crate::validate_scale_values(s.x, x_scale_type, "series.x")?;
    }

    if meta.mode == crate::AreaMode::Overlay {
        for (idx, s) in series.iter().enumerate() {
            crate::validate_scale_values(s.y, y_scale_type, if idx == 0 { "y" } else { "series.y" })?;
        }
    }

    let x_domain = resolve_xy_domain(
        meta.x_range,
        x_scale_type,
        "x_range",
        series.iter().flat_map(|s| s.x.iter().copied()),
    )?;

    // Build layers: (x_slice, y0_vec, y1_vec, color, opacity, stroke_width)
    type StaticAreaLayer<'a> = (&'a [f64], Vec<f64>, Vec<f64>, u32, f32, f32);
    let mut layers: Vec<StaticAreaLayer<'_>> = Vec::with_capacity(series.len());

    if meta.mode == crate::AreaMode::Overlay {
        for (idx, s) in series.iter().enumerate() {
            let y0_vec = if idx == 0
                && let Some(y0) = s.y0
            {
                y0.to_vec()
            } else if y_scale_type.requires_positive() {
                let min_v = s.y.iter().copied().fold(f64::INFINITY, f64::min);
                vec![min_v; s.x.len()]
            } else {
                vec![0.0; s.x.len()]
            };
            layers.push((s.x, y0_vec, s.y.to_vec(), s.color, s.opacity, s.stroke_width));
        }
    } else {
        use d3rs::shape::stack::{Stack, StackOffset, StackOrder};
        let n_pts = primary.x.len();
        let n_ser = series.len();
        let mut rows = vec![vec![0.0; n_ser]; n_pts];
        let mut has_neg = false;
        for (s_idx, s) in series.iter().enumerate() {
            for (p_idx, &v) in s.y.iter().enumerate() {
                if v < 0.0 {
                    has_neg = true;
                }
                rows[p_idx][s_idx] = v;
            }
        }
        if meta.mode == crate::AreaMode::Percent && has_neg {
            return Err(ChartError::InvalidData {
                field: "y",
                reason: "percent area mode requires non-negative values",
            });
        }
        let keys: Vec<String> = (0..n_ser).map(|i| i.to_string()).collect();
        let (order, offset) = match meta.mode {
            crate::AreaMode::Stacked => (
                StackOrder::None,
                if has_neg {
                    StackOffset::Diverging
                } else {
                    StackOffset::None
                },
            ),
            crate::AreaMode::Percent => (StackOrder::None, StackOffset::Expand),
            crate::AreaMode::Streamgraph => (StackOrder::InsideOut, StackOffset::Wiggle),
            crate::AreaMode::Overlay => unreachable!(),
        };
        let stacked = Stack::new().keys(keys).order(order).offset(offset).generate(&rows);
        for st in stacked {
            let orig_idx = st.key.parse::<usize>().unwrap_or(0);
            let s = &series[orig_idx];
            let y0_vec: Vec<f64> = st.values.iter().map(|pair| pair[0]).collect();
            let y1_vec: Vec<f64> = st.values.iter().map(|pair| pair[1]).collect();
            if y_scale_type.requires_positive()
                && (y0_vec.iter().any(|&v| v <= 0.0) || y1_vec.iter().any(|&v| v <= 0.0))
            {
                return Err(ChartError::InvalidData {
                    field: "y",
                    reason: "stacked area contains non-positive values for log scale",
                });
            }
            layers.push((primary.x, y0_vec, y1_vec, s.color, s.opacity, s.stroke_width));
        }
    }

    let y_domain = if let Some([min, max]) = meta.y_range {
        crate::validate_scale_range(min, max, y_scale_type, "y_range")?;
        (min, max)
    } else if meta.mode == crate::AreaMode::Percent {
        (0.0, 1.0)
    } else {
        auto_xy_domain(
            y_scale_type,
            layers
                .iter()
                .flat_map(|(_, y0, y1, _, _, _)| y0.iter().copied().chain(y1.iter().copied())),
        )
    };

    let layout = StaticLayout::new(options)?;
    let mut svg = svg_header(options);
    draw_title(&mut svg, title, options.width);
    draw_axes(&mut svg, options, &layout, None, y_domain, y_scale_type);
    draw_axis_labels(&mut svg, options, &layout, meta.x_label, meta.y_label);

    for (xs, y0s, y1s, color, opacity, stroke_w) in &layers {
        let mut path = String::new();
        for (index, (&x, &y)) in xs.iter().zip(y1s.iter()).enumerate() {
            let sx = map_scaled(x, x_domain, x_scale_type, layout.left, layout.right);
            let sy = map_scaled(y, y_domain, y_scale_type, layout.bottom, layout.top);
            let command = if index == 0 { 'M' } else { 'L' };
            let _ = write!(path, "{command}{sx:.2},{sy:.2}");
        }

        for index in (0..xs.len()).rev() {
            let x = xs[index];
            let y0 = y0s[index];
            let sx = map_scaled(x, x_domain, x_scale_type, layout.left, layout.right);
            let sy = map_scaled(y0, y_domain, y_scale_type, layout.bottom, layout.top);
            let _ = write!(path, "L{sx:.2},{sy:.2}");
        }

        let _ = writeln!(
            svg,
            "<path class=\"gpui-px-area\" d=\"{path}Z\" fill=\"{}\" opacity=\"{:.3}\" stroke=\"{}\" stroke-width=\"{:.0}\"/>",
            hex_color(*color),
            clamp_opacity(*opacity),
            hex_color(*color),
            stroke_w.max(1.0),
        );
    }

    if !meta.annotations.is_empty() {
        crate::annotations::render_annotations_svg(
            &mut svg,
            meta.annotations,
            |vx| map_scaled(vx, x_domain, x_scale_type, layout.left, layout.right),
            |vy| map_scaled(vy, y_domain, y_scale_type, layout.bottom, layout.top),
            None,
            layout.left,
            layout.top,
            layout.right,
            layout.bottom,
        );
    }

    draw_legend(
        &mut svg,
        series
            .iter()
            .filter_map(|s| s.label.map(|label| (label, s.color, "square"))),
        &layout,
    );
    svg.push_str("</svg>\n");
    Ok(svg)
}

pub(crate) fn render_pie_svg(
    title: Option<&str>,
    series: StaticPieSeries<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    use d3rs::shape::{Arc as D3Arc, Pie};

    validate_dimensions(options.width, options.height)?;
    validate_plot_area(options)?;
    validate_data_array(series.values, "values")?;

    if let Some(labels) = series.labels {
        validate_data_length(labels.len(), series.values.len(), "labels", "values")?;
    }

    if series.values.iter().any(|&value| value < 0.0) {
        return Err(ChartError::InvalidData {
            field: "values",
            reason: "pie chart values must be non-negative",
        });
    }

    let total: f64 = series.values.iter().sum();
    if total <= 0.0 {
        return Err(ChartError::InvalidData {
            field: "values",
            reason: "pie chart values must sum to a positive number",
        });
    }

    let layout = StaticLayout::new(options)?;
    let radius = (f64::from(layout.width.min(layout.bottom - layout.top)) / 2.0) * 0.9;
    let inner_radius = radius * series.inner_radius_fraction.clamp(0.0, 0.99);
    let center_x = f64::from(layout.left + layout.right) / 2.0;
    let center_y = f64::from(layout.top + layout.bottom) / 2.0;
    let pie = Pie::new()
        .pad_angle(series.pad_angle)
        .corner_radius(series.corner_radius)
        .inner_radius(inner_radius)
        .outer_radius(radius)
        .sort(series.sort);
    let arc = D3Arc::new().center(center_x, center_y);
    let palette = series.colors.filter(|colors| !colors.is_empty());

    let mut svg = svg_header(options);
    draw_title(&mut svg, title, options.width);
    svg.push_str("<g class=\"gpui-px-pie\">\n");

    let mut legend_items = Vec::new();
    for slice in pie.generate(series.values, |value| *value) {
        if slice.value <= 0.0 {
            continue;
        }

        let color = color_at(slice.index, palette);
        let label = series
            .labels
            .and_then(|labels| labels.get(slice.index))
            .map(String::as_str);
        let fallback_label;
        let label = if let Some(label) = label {
            label
        } else {
            fallback_label = format!("Slice {}", slice.index + 1);
            &fallback_label
        };
        let percent = (slice.value / total) * 100.0;
        let path = arc
            .generate(&slice.arc)
            .flatten(0.5)
            .into_iter()
            .enumerate()
            .fold(String::new(), |mut path, (index, point)| {
                let command = if index == 0 { 'M' } else { 'L' };
                let _ = write!(path, "{command}{:.2},{:.2}", point.x, point.y);
                path
            });

        if path.is_empty() {
            continue;
        }

        let _ = writeln!(
            svg,
            "<path d=\"{path}Z\" fill=\"{}\"><title>{}: {:.3} ({percent:.2}%)</title></path>",
            hex_color(color),
            escape_xml(label),
            slice.value,
        );
        if percent >= 4.0 {
            let c = slice.arc.centroid();
            let cx = center_x + c.x;
            let cy = center_y + c.y;
            let callout = if series.labels.is_some() {
                format!("{} ({percent:.1}%)", escape_xml(label))
            } else {
                format!("{percent:.1}%")
            };
            let _ = writeln!(
                svg,
                "<text class=\"gpui-px-pie-callout\" x=\"{cx:.2}\" y=\"{cy:.2}\" text-anchor=\"middle\" dominant-baseline=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"#ffffff\">{callout}</text>"
            );
        }
        legend_items.push((label.to_string(), color, "square"));
    }
    svg.push_str("</g>\n");

    draw_legend(
        &mut svg,
        legend_items
            .iter()
            .map(|(label, color, marker)| (label.as_str(), *color, *marker)),
        &layout,
    );
    svg.push_str("</svg>\n");
    Ok(svg)
}

#[allow(dead_code)]
pub(crate) fn render_heatmap_svg(
    title: Option<&str>,
    series: StaticHeatmapSeries<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    render_heatmap_svg_with_meta(title, series, StaticHeatmapMeta::default(), options)
}

pub(crate) fn render_heatmap_svg_with_meta(
    title: Option<&str>,
    series: StaticHeatmapSeries<'_>,
    meta: StaticHeatmapMeta<'_>,
    mut options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_dimensions(options.width, options.height)?;
    validate_data_array(series.z, "z")?;
    if meta.show_colorbar {
        // A2: reserve room for the actual tick labels — domain = z extent,
        // the same domain draw time uses (see z_domain below).
        options.margin_right += colorbar_margin_right(extent_padded(series.z, 0.0));
    }
    validate_plot_area(options)?;
    validate_grid_dimensions(series.z, series.grid_width, series.grid_height)?;

    let x_values = resolve_heatmap_axis(
        series.x_values,
        series.grid_width,
        series.x_scale_type,
        "x",
        "grid_width",
        "log scale requires explicit positive x values",
    )?;
    let y_values = resolve_heatmap_axis(
        series.y_values,
        series.grid_height,
        series.y_scale_type,
        "y",
        "grid_height",
        "log scale requires explicit positive y values",
    )?;

    if let Some([min, max]) = series.x_range {
        crate::validate_scale_range(min, max, series.x_scale_type, "x_range")?;
    }
    if let Some([min, max]) = series.y_range {
        crate::validate_scale_range(min, max, series.y_scale_type, "y_range")?;
    }

    let x_domain = series
        .x_range
        .map_or_else(|| extent_padded(&x_values, 0.0), |[min, max]| (min, max));
    let y_domain = series
        .y_range
        .map_or_else(|| extent_padded(&y_values, 0.0), |[min, max]| (min, max));
    let z_domain = extent_padded(series.z, 0.0);

    let layout = StaticLayout::new(options)?;
    let mut svg = svg_header(options);
    draw_title(&mut svg, title, options.width);
    draw_heatmap_axes(&mut svg, options, &layout, x_domain, y_domain);
    draw_axis_labels(&mut svg, options, &layout, meta.x_label, meta.y_label);

    let cell_width = layout.width / series.grid_width as f32;
    let plot_height = layout.bottom - layout.top;
    let cell_height = plot_height / series.grid_height as f32;
    let opacity = clamp_opacity(series.opacity);
    svg.push_str("<g class=\"gpui-px-heatmap\">\n");
    for row in 0..series.grid_height {
        for col in 0..series.grid_width {
            let value = series.z[row * series.grid_width + col];
            let normalized = normalize_value(value, z_domain);
            let color = series.color_scale.map(normalized).to_hex();
            let x = layout.left + col as f32 * cell_width;
            let y = layout.top + (series.grid_height - row - 1) as f32 * cell_height;
            let _ = writeln!(
                svg,
                "<rect x=\"{x:.2}\" y=\"{y:.2}\" width=\"{cell_width:.2}\" height=\"{cell_height:.2}\" fill=\"{color}\" opacity=\"{opacity:.3}\"><title>row {row}, column {col}: {value:.3}</title></rect>",
            );
        }
    }
    svg.push_str("</g>\n");
    if meta.show_colorbar {
        draw_svg_colorbar(&mut svg, &layout, series.color_scale, z_domain);
    }
    svg.push_str("</svg>\n");
    Ok(svg)
}

#[allow(dead_code)]
pub(crate) fn render_boxplot_svg(
    title: Option<&str>,
    series: StaticBoxPlotSeries<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    render_boxplot_svg_with_meta(title, series, StaticBoxPlotMeta::default(), options)
}

pub(crate) fn render_boxplot_svg_with_meta(
    title: Option<&str>,
    series: StaticBoxPlotSeries<'_>,
    meta: StaticBoxPlotMeta<'_>,
    options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_dimensions(options.width, options.height)?;
    validate_plot_area(options)?;
    validate_data_array(series.x, "x")?;
    validate_data_array(series.y, "y")?;
    validate_data_length(series.x.len(), series.y.len(), "x", "y")?;
    crate::validate_scale_values(series.x, series.x_scale_type, "x")?;
    crate::validate_scale_values(series.y, series.y_scale_type, "y")?;

    let x_domain = if series.x_scale_type.requires_positive() {
        extent_log_padded_iter(series.x.iter().copied(), DEFAULT_PADDING_FRACTION)
    } else {
        extent_padded(series.x, DEFAULT_PADDING_FRACTION)
    };
    let y_domain = if series.y_scale_type.requires_positive() {
        extent_log_padded_iter(series.y.iter().copied(), DEFAULT_PADDING_FRACTION)
    } else {
        extent_padded(series.y, DEFAULT_PADDING_FRACTION)
    };
    let plot_width = (options.width - options.margin_left - options.margin_right).max(0.0);
    let num_bins = series
        .num_bins
        .unwrap_or_else(|| ((f64::from(plot_width) / 40.0).max(3.0)) as usize);
    if num_bins == 0 {
        return Err(ChartError::InvalidData {
            field: "bins",
            reason: "boxplot bin count must be at least 1",
        });
    }

    let boxes = calculate_boxplot_bins(series.x, series.y, x_domain, series.x_scale_type, num_bins);
    let x_domain = if series.x_scale_type.requires_positive() {
        (x_domain.0.max(1e-10), x_domain.1)
    } else {
        x_domain
    };
    let y_domain = if series.y_scale_type.requires_positive() {
        (y_domain.0.max(1e-10), y_domain.1)
    } else {
        y_domain
    };

    let layout = StaticLayout::new(options)?;
    let mut svg = svg_header(options);
    draw_title(&mut svg, title, options.width);
    let is_horizontal = meta.orientation == crate::BoxPlotOrientation::Horizontal;
    if is_horizontal {
        draw_axes(
            &mut svg,
            options,
            &layout,
            None,
            x_domain,
            series.x_scale_type,
        );
    } else {
        draw_axes(
            &mut svg,
            options,
            &layout,
            None,
            y_domain,
            series.y_scale_type,
        );
    }
    draw_axis_labels(&mut svg, options, &layout, meta.x_label, meta.y_label);

    svg.push_str("<g class=\"gpui-px-boxplot\">\n");
    for stats in boxes {
        let half_width = series.box_width.max(1.0) / 2.0;
        let stroke_width = series.stroke_width.max(0.0);
        if is_horizontal {
            let y_center = map_scaled(
                stats.x,
                x_domain,
                series.x_scale_type,
                layout.bottom,
                layout.top,
            );
            let q1 = map_scaled(
                stats.q1,
                y_domain,
                series.y_scale_type,
                layout.left,
                layout.right,
            );
            let q2 = map_scaled(
                stats.q2,
                y_domain,
                series.y_scale_type,
                layout.left,
                layout.right,
            );
            let q3 = map_scaled(
                stats.q3,
                y_domain,
                series.y_scale_type,
                layout.left,
                layout.right,
            );
            let whisker_low = map_scaled(
                stats.whisker_low,
                y_domain,
                series.y_scale_type,
                layout.left,
                layout.right,
            );
            let whisker_high = map_scaled(
                stats.whisker_high,
                y_domain,
                series.y_scale_type,
                layout.left,
                layout.right,
            );
            let box_left = q1.min(q3);
            let box_w = (q3.max(q1) - box_left).max(1.0);
            let box_y = y_center - half_width;
            let box_h = half_width * 2.0;
            let cap_top = y_center - half_width * 0.5;
            let cap_bottom = y_center + half_width * 0.5;
            let _ = writeln!(
                svg,
                "<line x1=\"{whisker_low:.2}\" y1=\"{y_center:.2}\" x2=\"{whisker_high:.2}\" y2=\"{y_center:.2}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"/>",
                hex_color(series.whisker_color)
            );
            let _ = writeln!(
                svg,
                "<line x1=\"{whisker_low:.2}\" y1=\"{cap_top:.2}\" x2=\"{whisker_low:.2}\" y2=\"{cap_bottom:.2}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"/>",
                hex_color(series.whisker_color)
            );
            let _ = writeln!(
                svg,
                "<line x1=\"{whisker_high:.2}\" y1=\"{cap_top:.2}\" x2=\"{whisker_high:.2}\" y2=\"{cap_bottom:.2}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"/>",
                hex_color(series.whisker_color)
            );
            let _ = writeln!(
                svg,
                "<rect x=\"{box_left:.2}\" y=\"{box_y:.2}\" width=\"{box_w:.2}\" height=\"{box_h:.2}\" fill=\"{}\" opacity=\"{:.3}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"><title>x {:.3}: q1 {:.3}, median {:.3}, q3 {:.3}</title></rect>",
                hex_color(series.box_color),
                clamp_opacity(series.box_opacity),
                hex_color(series.whisker_color),
                stats.x,
                stats.q1,
                stats.q2,
                stats.q3,
            );
            let _ = writeln!(
                svg,
                "<line x1=\"{q2:.2}\" y1=\"{box_y:.2}\" x2=\"{q2:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-width=\"{:.2}\"/>",
                box_y + box_h,
                hex_color(series.median_color),
                (stroke_width * 2.0).max(0.0)
            );
            if meta.show_outliers {
                for outlier in stats
                    .outliers_low
                    .iter()
                    .chain(stats.outliers_high.iter())
                    .copied()
                {
                    let ox = map_scaled(
                        outlier,
                        y_domain,
                        series.y_scale_type,
                        layout.left,
                        layout.right,
                    );
                    let radius = series.outlier_radius.max(1.0);
                    let _ = writeln!(
                        svg,
                        "<circle cx=\"{ox:.2}\" cy=\"{y_center:.2}\" r=\"{radius:.2}\" fill=\"{}\" opacity=\"0.700\"><title>outlier {outlier:.3}</title></circle>",
                        hex_color(series.outlier_color)
                    );
                }
            }
        } else {
            let x = map_scaled(
                stats.x,
                x_domain,
                series.x_scale_type,
                layout.left,
                layout.right,
            );
            let q1 = map_scaled(
                stats.q1,
                y_domain,
                series.y_scale_type,
                layout.bottom,
                layout.top,
            );
            let q2 = map_scaled(
                stats.q2,
                y_domain,
                series.y_scale_type,
                layout.bottom,
                layout.top,
            );
            let q3 = map_scaled(
                stats.q3,
                y_domain,
                series.y_scale_type,
                layout.bottom,
                layout.top,
            );
            let whisker_low = map_scaled(
                stats.whisker_low,
                y_domain,
                series.y_scale_type,
                layout.bottom,
                layout.top,
            );
            let whisker_high = map_scaled(
                stats.whisker_high,
                y_domain,
                series.y_scale_type,
                layout.bottom,
                layout.top,
            );
            let box_top = q3.min(q1);
            let box_height = (q3.max(q1) - box_top).max(1.0);
            let box_x = x - half_width;
            let box_width = half_width * 2.0;
            let cap_left = x - half_width * 0.5;
            let cap_right = x + half_width * 0.5;
            let _ = writeln!(
                svg,
                "<line x1=\"{x:.2}\" y1=\"{whisker_low:.2}\" x2=\"{x:.2}\" y2=\"{whisker_high:.2}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"/>",
                hex_color(series.whisker_color)
            );
            let _ = writeln!(
                svg,
                "<line x1=\"{cap_left:.2}\" y1=\"{whisker_low:.2}\" x2=\"{cap_right:.2}\" y2=\"{whisker_low:.2}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"/>",
                hex_color(series.whisker_color)
            );
            let _ = writeln!(
                svg,
                "<line x1=\"{cap_left:.2}\" y1=\"{whisker_high:.2}\" x2=\"{cap_right:.2}\" y2=\"{whisker_high:.2}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"/>",
                hex_color(series.whisker_color)
            );
            let _ = writeln!(
                svg,
                "<rect x=\"{box_x:.2}\" y=\"{box_top:.2}\" width=\"{box_width:.2}\" height=\"{box_height:.2}\" fill=\"{}\" opacity=\"{:.3}\" stroke=\"{}\" stroke-width=\"{stroke_width:.2}\"><title>x {:.3}: q1 {:.3}, median {:.3}, q3 {:.3}</title></rect>",
                hex_color(series.box_color),
                clamp_opacity(series.box_opacity),
                hex_color(series.whisker_color),
                stats.x,
                stats.q1,
                stats.q2,
                stats.q3,
            );
            let _ = writeln!(
                svg,
                "<line x1=\"{box_x:.2}\" y1=\"{q2:.2}\" x2=\"{:.2}\" y2=\"{q2:.2}\" stroke=\"{}\" stroke-width=\"{:.2}\"/>",
                box_x + box_width,
                hex_color(series.median_color),
                (stroke_width * 2.0).max(0.0)
            );

            if meta.show_outliers {
                for outlier in stats
                    .outliers_low
                    .iter()
                    .chain(stats.outliers_high.iter())
                    .copied()
                {
                    let y = map_scaled(
                        outlier,
                        y_domain,
                        series.y_scale_type,
                        layout.bottom,
                        layout.top,
                    );
                    let radius = series.outlier_radius.max(1.0);
                    let _ = writeln!(
                        svg,
                        "<circle cx=\"{x:.2}\" cy=\"{y:.2}\" r=\"{radius:.2}\" fill=\"{}\" opacity=\"0.700\"><title>outlier {outlier:.3}</title></circle>",
                        hex_color(series.outlier_color)
                    );
                }
            }
        }
    }
    svg.push_str("</g>\n</svg>\n");
    Ok(svg)
}

#[derive(Debug, Clone)]
struct StaticBoxStats {
    x: f64,
    q1: f64,
    q2: f64,
    q3: f64,
    whisker_low: f64,
    whisker_high: f64,
    outliers_low: Vec<f64>,
    outliers_high: Vec<f64>,
}

fn calculate_boxplot_bins(
    x_values: &[f64],
    y_values: &[f64],
    x_domain: (f64, f64),
    x_scale_type: ScaleType,
    num_bins: usize,
) -> Vec<StaticBoxStats> {
    let t_min = x_scale_type.transform(x_domain.0);
    let t_max = x_scale_type.transform(x_domain.1);
    let bin_width = (t_max - t_min) / num_bins as f64;
    let mut bins = vec![Vec::new(); num_bins];
    for (&x, &y) in x_values.iter().zip(y_values.iter()) {
        let tx = x_scale_type.transform(x);
        let bin_index = if bin_width.abs() < f64::EPSILON {
            0
        } else {
            ((tx - t_min) / bin_width).floor().max(0.0) as usize
        };
        bins[bin_index.min(num_bins - 1)].push(y);
    }

    bins.into_iter()
        .enumerate()
        .filter_map(|(index, mut bin)| {
            if bin.is_empty() {
                return None;
            }
            let tc = t_min + (index as f64 + 0.5) * bin_width;
            let x = x_scale_type.invert(tc);
            static_box_stats_from_unsorted(x, &mut bin)
        })
        .collect()
}

fn quantile_unsorted(values: &mut [f64], p: f64) -> f64 {
    if values.len() == 1 {
        return values[0];
    }
    let position = p.clamp(0.0, 1.0) * (values.len() - 1) as f64;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    values.select_nth_unstable_by(lower, f64::total_cmp);
    let lower_val = values[lower];
    if lower == upper {
        lower_val
    } else {
        let upper_val = values[lower + 1..]
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let weight = position - lower as f64;
        lower_val * (1.0 - weight) + upper_val * weight
    }
}

fn static_box_stats_from_unsorted(x: f64, values: &mut [f64]) -> Option<StaticBoxStats> {
    if values.is_empty() {
        return None;
    }

    let q1 = quantile_unsorted(values, 0.25);
    let q2 = quantile_unsorted(values, 0.5);
    let q3 = quantile_unsorted(values, 0.75);
    let iqr = q3 - q1;
    let low_limit = q1 - 1.5 * iqr;
    let high_limit = q3 + 1.5 * iqr;
    let mut whisker_low = f64::INFINITY;
    let mut whisker_high = f64::NEG_INFINITY;
    for &value in values.iter() {
        if value >= low_limit && value < whisker_low {
            whisker_low = value;
        }
        if value <= high_limit && value > whisker_high {
            whisker_high = value;
        }
    }
    if whisker_low.is_infinite() {
        whisker_low = values.iter().copied().fold(f64::INFINITY, f64::min);
    }
    if whisker_high.is_infinite() {
        whisker_high = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    }

    Some(StaticBoxStats {
        x,
        q1,
        q2,
        q3,
        whisker_low,
        whisker_high,
        outliers_low: values
            .iter()
            .copied()
            .filter(|&value| value < whisker_low)
            .collect(),
        outliers_high: values
            .iter()
            .copied()
            .filter(|&value| value > whisker_high)
            .collect(),
    })
}

fn resolve_heatmap_axis(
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
        crate::validate_scale_values(values, scale_type, field)?;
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

fn normalize_value(value: f64, domain: (f64, f64)) -> f64 {
    if domain.0 == domain.1 {
        return 0.5;
    }
    ((value - domain.0) / (domain.1 - domain.0)).clamp(0.0, 1.0)
}

fn render_xy_svg(
    class_name: &str,
    title: Option<&str>,
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    x_range: Option<[f64; 2]>,
    y_range: Option<[f64; 2]>,
    y2_range: Option<[f64; 2]>,
    series: &[StaticXySeries<'_>],
    meta: &StaticXyMeta<'_>,
    mut options: StaticSvgOptions,
) -> Result<String, ChartError> {
    validate_dimensions(options.width, options.height)?;
    if meta.show_colorbar && meta.point_colors.is_some() {
        // A2: reserve room for the actual tick labels — domain = point_colors
        // extent, the same domain draw time uses (see color_domain below).
        options.margin_right += colorbar_margin_right(
            meta.point_colors.map_or((0.0, 1.0), |vals| extent_padded(vals, 0.0)),
        );
    }
    validate_plot_area(options)?;

    let err_x_iter = meta.error_x.into_iter().flat_map(|errs| {
        series
            .first()
            .into_iter()
            .flat_map(move |s| s.x.iter().zip(errs.iter()).flat_map(|(&x, &e)| [x - e, x + e]))
    });
    let x_vals = series
        .iter()
        .flat_map(|series| series.x.iter().copied())
        .chain(err_x_iter);
    let x_domain = if x_scale_type.requires_positive() {
        resolve_xy_domain(
            x_range,
            x_scale_type,
            "x_range",
            x_vals.filter(|&v| v > 0.0),
        )?
    } else {
        resolve_xy_domain(x_range, x_scale_type, "x_range", x_vals)?
    };

    let err_y_iter = meta.error_y.into_iter().flat_map(|errs| {
        series
            .first()
            .filter(|s| !s.use_secondary_y)
            .into_iter()
            .flat_map(move |s| s.y.iter().zip(errs.iter()).flat_map(|(&y, &e)| [y - e, y + e]))
    });
    let has_primary_y_series = series.iter().any(|series| !series.use_secondary_y);
    let y_domain = if has_primary_y_series {
        let y_vals = series
            .iter()
            .filter(|series| !series.use_secondary_y)
            .flat_map(|series| series.y.iter().copied())
            .chain(err_y_iter);
        if y_scale_type.requires_positive() {
            resolve_xy_domain(
                y_range,
                y_scale_type,
                "y_range",
                y_vals.filter(|&v| v > 0.0),
            )?
        } else {
            resolve_xy_domain(y_range, y_scale_type, "y_range", y_vals)?
        }
    } else {
        resolve_xy_domain(
            y2_range.or(y_range),
            y_scale_type,
            "y2_range",
            series.iter().flat_map(|series| series.y.iter().copied()),
        )?
    };
    let y2_domain = if series.iter().any(|series| series.use_secondary_y) {
        Some(resolve_xy_domain(
            y2_range,
            y_scale_type,
            "y2_range",
            series
                .iter()
                .filter(|series| series.use_secondary_y)
                .flat_map(|series| series.y.iter().copied()),
        )?)
    } else {
        None
    };

    let layout = StaticLayout::new(options)?;
    let mut svg = svg_header(options);
    draw_title(&mut svg, title, options.width);
    draw_axes_with_format(
        &mut svg,
        options,
        &layout,
        None,
        Some((x_domain, x_scale_type)),
        y_domain,
        y_scale_type,
        meta.x_tick_format,
        meta.y_tick_format,
        meta.tick_count,
    );
    draw_axis_labels(&mut svg, options, &layout, meta.x_label, meta.y_label);

    let color_domain = meta
        .point_colors
        .map_or((0.0, 1.0), |vals| extent_padded(vals, 0.0));
    let active_color_scale = meta.color_scale.cloned().unwrap_or(ColorScale::Viridis);

    if (meta.error_x.is_some() || meta.error_y.is_some())
        && let Some(primary) = series.first()
    {
        svg.push_str("<g class=\"gpui-px-error-bars\">\n");
        let stroke_hex = hex_color(primary.color);
        if let Some(errs_x) = meta.error_x {
            for ((&x, &y), &ex) in primary.x.iter().zip(primary.y.iter()).zip(errs_x.iter()) {
                if ex <= 0.0 {
                    continue;
                }
                let lo = if x_scale_type.requires_positive() {
                    (x - ex).max(x_domain.0.max(1e-10))
                } else {
                    x - ex
                };
                let sx0 = map_scaled(lo, x_domain, x_scale_type, layout.left, layout.right);
                let sx1 = map_scaled(x + ex, x_domain, x_scale_type, layout.left, layout.right);
                let sy = map_scaled(y, y_domain, y_scale_type, layout.bottom, layout.top);
                let _ = writeln!(
                    svg,
                    "<line x1=\"{sx0:.2}\" y1=\"{sy:.2}\" x2=\"{sx1:.2}\" y2=\"{sy:.2}\" stroke=\"{stroke_hex}\" stroke-width=\"1.25\" opacity=\"0.750\"/>"
                );
                let _ = writeln!(
                    svg,
                    "<line x1=\"{sx0:.2}\" y1=\"{:.2}\" x2=\"{sx0:.2}\" y2=\"{:.2}\" stroke=\"{stroke_hex}\" stroke-width=\"1.25\" opacity=\"0.750\"/>",
                    sy - 3.0,
                    sy + 3.0
                );
                let _ = writeln!(
                    svg,
                    "<line x1=\"{sx1:.2}\" y1=\"{:.2}\" x2=\"{sx1:.2}\" y2=\"{:.2}\" stroke=\"{stroke_hex}\" stroke-width=\"1.25\" opacity=\"0.750\"/>",
                    sy - 3.0,
                    sy + 3.0
                );
            }
        }
        if let Some(errs_y) = meta.error_y {
            for ((&x, &y), &ey) in primary.x.iter().zip(primary.y.iter()).zip(errs_y.iter()) {
                if ey <= 0.0 {
                    continue;
                }
                let lo = if y_scale_type.requires_positive() {
                    (y - ey).max(y_domain.0.max(1e-10))
                } else {
                    y - ey
                };
                let sx = map_scaled(x, x_domain, x_scale_type, layout.left, layout.right);
                let sy0 = map_scaled(lo, y_domain, y_scale_type, layout.bottom, layout.top);
                let sy1 = map_scaled(y + ey, y_domain, y_scale_type, layout.bottom, layout.top);
                let _ = writeln!(
                    svg,
                    "<line x1=\"{sx:.2}\" y1=\"{sy0:.2}\" x2=\"{sx:.2}\" y2=\"{sy1:.2}\" stroke=\"{stroke_hex}\" stroke-width=\"1.25\" opacity=\"0.750\"/>"
                );
                let _ = writeln!(
                    svg,
                    "<line x1=\"{:.2}\" y1=\"{sy0:.2}\" x2=\"{:.2}\" y2=\"{sy0:.2}\" stroke=\"{stroke_hex}\" stroke-width=\"1.25\" opacity=\"0.750\"/>",
                    sx - 3.0,
                    sx + 3.0
                );
                let _ = writeln!(
                    svg,
                    "<line x1=\"{:.2}\" y1=\"{sy1:.2}\" x2=\"{:.2}\" y2=\"{sy1:.2}\" stroke=\"{stroke_hex}\" stroke-width=\"1.25\" opacity=\"0.750\"/>",
                    sx - 3.0,
                    sx + 3.0
                );
            }
        }
        svg.push_str("</g>\n");
    }

    let _ = writeln!(svg, "<g class=\"gpui-px-{class_name}\">");
    for (series_idx, chart_series) in series.iter().enumerate() {
        let y_domain_for_series = if chart_series.use_secondary_y {
            y2_domain.unwrap_or(y_domain)
        } else {
            y_domain
        };

        if class_name == "line" {
            let points = chart_series
                .x
                .iter()
                .zip(chart_series.y.iter())
                .map(|(&x, &y)| {
                    let sx = map_scaled(x, x_domain, x_scale_type, layout.left, layout.right);
                    let sy = map_scaled(
                        y,
                        y_domain_for_series,
                        y_scale_type,
                        layout.bottom,
                        layout.top,
                    );
                    format!("{sx:.2},{sy:.2}")
                })
                .collect::<Vec<_>>()
                .join(" ");
            let _ = writeln!(
                svg,
                "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{:.2}\" opacity=\"{:.3}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>",
                points,
                hex_color(chart_series.color),
                chart_series.stroke_width.max(0.0),
                clamp_opacity(chart_series.opacity),
            );
        }

        if class_name == "scatter" || chart_series.point_radius > 0.0 {
            let symbol = if series_idx == 0 {
                meta.primary_symbol
            } else {
                meta.series_symbols
                    .get(series_idx - 1)
                    .copied()
                    .unwrap_or(meta.primary_symbol)
            };
            for (pt_idx, (&x, &y)) in chart_series.x.iter().zip(chart_series.y.iter()).enumerate() {
                let sx = map_scaled(x, x_domain, x_scale_type, layout.left, layout.right);
                let sy = map_scaled(
                    y,
                    y_domain_for_series,
                    y_scale_type,
                    layout.bottom,
                    layout.top,
                );
                let radius = if series_idx == 0
                    && let Some(sizes) = meta.sizes
                {
                    sizes[pt_idx].max(0.5) as f32
                } else {
                    chart_series.point_radius.max(1.0)
                };
                let fill_hex = if series_idx == 0
                    && let Some(cvals) = meta.point_colors
                {
                    let t = normalize_value(cvals[pt_idx], color_domain);
                    active_color_scale.map(t).to_hex()
                } else {
                    hex_color(chart_series.color)
                };
                let op = clamp_opacity(chart_series.opacity);
                if symbol == d3rs::shape::SymbolType::Circle {
                    let _ = writeln!(
                        svg,
                        "<circle cx=\"{sx:.2}\" cy=\"{sy:.2}\" r=\"{radius:.2}\" fill=\"{fill_hex}\" opacity=\"{op:.3}\"/>"
                    );
                } else {
                    let d = svg_symbol_path(symbol, sx, sy, radius);
                    let _ = writeln!(
                        svg,
                        "<path class=\"gpui-px-marker\" d=\"{d}\" fill=\"{fill_hex}\" opacity=\"{op:.3}\"/>"
                    );
                }
            }
        }
    }
    svg.push_str("</g>\n");

    if !meta.annotations.is_empty() {
        crate::annotations::render_annotations_svg(
            &mut svg,
            meta.annotations,
            |vx| map_scaled(vx, x_domain, x_scale_type, layout.left, layout.right),
            |vy| map_scaled(vy, y_domain, y_scale_type, layout.bottom, layout.top),
            None,
            layout.left,
            layout.top,
            layout.right,
            layout.bottom,
        );
    }

    if meta.show_colorbar && meta.point_colors.is_some() {
        draw_svg_colorbar(&mut svg, &layout, &active_color_scale, color_domain);
    }

    draw_legend(
        &mut svg,
        series
            .iter()
            .filter_map(|series| series.label.map(|label| (label, series.color, class_name))),
        &layout,
    );
    svg.push_str("</svg>\n");
    Ok(svg)
}

fn svg_symbol_path(
    symbol_type: d3rs::shape::SymbolType,
    cx: f32,
    cy: f32,
    radius: f32,
) -> String {
    let size = f64::from(radius * 2.0);
    let sym = d3rs::shape::Symbol::new(symbol_type, size * size);
    let path = sym.generate_at(f64::from(cx), f64::from(cy));
    let mut out = String::new();
    for cmd in path.commands() {
        match *cmd {
            d3rs::shape::PathCommand::MoveTo { x, y } => {
                let _ = write!(out, "M{x:.2},{y:.2}");
            }
            d3rs::shape::PathCommand::LineTo { x, y } => {
                let _ = write!(out, "L{x:.2},{y:.2}");
            }
            d3rs::shape::PathCommand::ClosePath => {
                out.push('Z');
            }
            _ => {}
        }
    }
    out
}

fn validate_xy_series_with_meta(
    series: &[StaticXySeries<'_>],
    x_scale_type: ScaleType,
    y_scale_type: ScaleType,
    meta: &StaticXyMeta<'_>,
) -> Result<(), ChartError> {
    if series.is_empty() {
        return Err(ChartError::EmptyData { field: "x" });
    }

    for (index, chart_series) in series.iter().enumerate() {
        let x_field = if index == 0 { "x" } else { "series.x" };
        let y_field = if index == 0 { "y" } else { "series.y" };
        validate_data_array(chart_series.x, x_field)?;
        validate_data_array(chart_series.y, y_field)?;
        validate_data_length(chart_series.x.len(), chart_series.y.len(), x_field, y_field)?;
        crate::validate_scale_values(chart_series.x, x_scale_type, x_field)?;
        crate::validate_scale_values(chart_series.y, y_scale_type, y_field)?;
    }

    let primary_len = series[0].x.len();
    if let Some(sizes) = meta.sizes {
        validate_data_array(sizes, "sizes")?;
        validate_data_length(primary_len, sizes.len(), "x", "sizes")?;
        if sizes.iter().any(|&v| v < 0.0) {
            return Err(ChartError::InvalidData {
                field: "sizes",
                reason: "sizes must be non-negative",
            });
        }
    }
    if let Some(point_colors) = meta.point_colors {
        validate_data_array(point_colors, "point_colors")?;
        validate_data_length(primary_len, point_colors.len(), "x", "point_colors")?;
    }
    if let Some(err_x) = meta.error_x {
        validate_data_array(err_x, "error_x")?;
        validate_data_length(primary_len, err_x.len(), "x", "error_x")?;
        if err_x.iter().any(|&v| v < 0.0) {
            return Err(ChartError::InvalidData {
                field: "error_x",
                reason: "error_x values must be non-negative",
            });
        }
    }
    if let Some(err_y) = meta.error_y {
        validate_data_array(err_y, "error_y")?;
        validate_data_length(primary_len, err_y.len(), "y", "error_y")?;
        if err_y.iter().any(|&v| v < 0.0) {
            return Err(ChartError::InvalidData {
                field: "error_y",
                reason: "error_y values must be non-negative",
            });
        }
    }

    Ok(())
}

fn resolve_xy_domain(
    range: Option<[f64; 2]>,
    scale_type: ScaleType,
    field: &'static str,
    values: impl Iterator<Item = f64>,
) -> Result<(f64, f64), ChartError> {
    if let Some([min, max]) = range {
        crate::validate_scale_range(min, max, scale_type, field)?;
        Ok((min, max))
    } else {
        Ok(auto_xy_domain(scale_type, values))
    }
}

fn auto_xy_domain(scale_type: ScaleType, values: impl Iterator<Item = f64>) -> (f64, f64) {
    if scale_type.requires_positive() {
        extent_log_padded_iter(values, DEFAULT_PADDING_FRACTION)
    } else {
        extent_padded_iter(values, DEFAULT_PADDING_FRACTION)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct StaticLayout {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) right: f32,
    pub(crate) bottom: f32,
    pub(crate) width: f32,
}

impl StaticLayout {
    pub(crate) fn new(options: StaticSvgOptions) -> Result<Self, ChartError> {
        let left = options.margin_left;
        let top = options.margin_top;
        let right = options.width - options.margin_right;
        let bottom = options.height - options.margin_bottom;
        if right <= left || bottom <= top {
            return Err(ChartError::InvalidDimension {
                field: "width",
                value: options.width,
            });
        }

        Ok(Self {
            left,
            top,
            right,
            bottom,
            width: right - left,
        })
    }
}

pub(crate) fn validate_plot_area(options: StaticSvgOptions) -> Result<(), ChartError> {
    for (field, value) in [
        ("margin_left", options.margin_left),
        ("margin_right", options.margin_right),
        ("margin_top", options.margin_top),
        ("margin_bottom", options.margin_bottom),
    ] {
        if !value.is_finite() || value < 0.0 {
            return Err(ChartError::InvalidDimension { field, value });
        }
    }
    Ok(())
}

pub(crate) fn svg_header(options: StaticSvgOptions) -> String {
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.0}\" height=\"{:.0}\" viewBox=\"0 0 {:.0} {:.0}\" role=\"img\">",
        options.width, options.height, options.width, options.height
    );
    if let Some(background) = options.background {
        let _ = writeln!(
            svg,
            "<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>",
            hex_color(background)
        );
    }
    svg
}

pub(crate) fn draw_title(svg: &mut String, title: Option<&str>, width: f32) {
    if let Some(title) = title {
        let _ = writeln!(
            svg,
            "<title>{}</title><text x=\"{:.2}\" y=\"24\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"16\" fill=\"#222\">{}</text>",
            escape_xml(title),
            width / 2.0,
            escape_xml(title)
        );
    }
}

fn draw_axes(
    svg: &mut String,
    options: StaticSvgOptions,
    layout: &StaticLayout,
    categories: Option<&[String]>,
    y_domain: (f64, f64),
    y_scale_type: ScaleType,
) {
    if !options.show_axes {
        return;
    }

    let axis_color = "#666";
    let grid_color = "#e6e6e6";
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let y = layout.bottom + (layout.top - layout.bottom) * t;
        let value = {
            let t0 = y_scale_type.transform(y_domain.0);
            let t1 = y_scale_type.transform(y_domain.1);
            y_scale_type.invert(t0 + (t1 - t0) * f64::from(t))
        };
        let _ = writeln!(
            svg,
            "<line x1=\"{:.2}\" y1=\"{y:.2}\" x2=\"{:.2}\" y2=\"{y:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
            layout.left, layout.right
        );
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"end\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{:.3}</text>",
            layout.left - 6.0,
            y + 3.0,
            value
        );
    }

    let _ = writeln!(
        svg,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left, layout.bottom, layout.right, layout.bottom
    );
    let _ = writeln!(
        svg,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left, layout.top, layout.left, layout.bottom
    );

        if let Some(categories) = categories {
        let slot = layout.width / categories.len().max(1) as f32;
        for (index, category) in categories.iter().enumerate() {
            let x = layout.left + slot * (index as f32 + 0.5);
            let _ = writeln!(
                svg,
                "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{}</text>",
                layout.bottom + 18.0,
                escape_xml(category)
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_axes_with_format(
    svg: &mut String,
    options: StaticSvgOptions,
    layout: &StaticLayout,
    categories: Option<&[String]>,
    x_axis_spec: Option<((f64, f64), ScaleType)>,
    y_domain: (f64, f64),
    y_scale_type: ScaleType,
    x_tick_format: Option<&crate::TickFormatter>,
    y_tick_format: Option<&crate::TickFormatter>,
    tick_count: Option<usize>,
) {
    if !options.show_axes {
        return;
    }

    let axis_color = "#666";
    let grid_color = "#e6e6e6";
    let steps = tick_count.map_or(4, |c| c.max(2) - 1);
    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let y = layout.bottom + (layout.top - layout.bottom) * t;
        let value = {
            let t0 = y_scale_type.transform(y_domain.0);
            let t1 = y_scale_type.transform(y_domain.1);
            y_scale_type.invert(t0 + (t1 - t0) * f64::from(t))
        };
        let label = if let Some(fmt) = y_tick_format {
            escape_xml(&fmt.format(value))
        } else if y_scale_type == ScaleType::Time {
            escape_xml(&y_scale_type.format_tick(value))
        } else {
            format!("{value:.3}")
        };
        let _ = writeln!(
            svg,
            "<line x1=\"{:.2}\" y1=\"{y:.2}\" x2=\"{:.2}\" y2=\"{y:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
            layout.left, layout.right
        );
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"end\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{label}</text>",
            layout.left - 6.0,
            y + 3.0,
        );
    }

    let _ = writeln!(
        svg,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left, layout.bottom, layout.right, layout.bottom
    );
    let _ = writeln!(
        svg,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left, layout.top, layout.left, layout.bottom
    );

    if let Some(categories) = categories {
        let slot = layout.width / categories.len().max(1) as f32;
        for (index, category) in categories.iter().enumerate() {
            let x = layout.left + slot * (index as f32 + 0.5);
            let _ = writeln!(
                svg,
                "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{}</text>",
                layout.bottom + 18.0,
                escape_xml(category)
            );
        }
    } else if let Some((x_domain, x_scale_type)) = x_axis_spec
        && (x_tick_format.is_some() || x_scale_type == ScaleType::Time || tick_count.is_some())
    {
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let x = layout.left + (layout.right - layout.left) * t;
            let value = {
                let t0 = x_scale_type.transform(x_domain.0);
                let t1 = x_scale_type.transform(x_domain.1);
                x_scale_type.invert(t0 + (t1 - t0) * f64::from(t))
            };
            let label = if let Some(fmt) = x_tick_format {
                escape_xml(&fmt.format(value))
            } else {
                escape_xml(&x_scale_type.format_tick(value))
            };
            let _ = writeln!(
                svg,
                "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{label}</text>",
                layout.bottom + 18.0,
            );
        }
    }
}

fn draw_horizontal_bar_axes(
    svg: &mut String,
    options: StaticSvgOptions,
    layout: &StaticLayout,
    categories: &[String],
    val_domain: (f64, f64),
    val_scale_type: ScaleType,
) {
    if !options.show_axes {
        return;
    }

    let axis_color = "#666";
    let grid_color = "#e6e6e6";
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let x = layout.left + (layout.right - layout.left) * t;
        let value = {
            let t0 = val_scale_type.transform(val_domain.0);
            let t1 = val_scale_type.transform(val_domain.1);
            val_scale_type.invert(t0 + (t1 - t0) * f64::from(t))
        };
        let _ = writeln!(
            svg,
            "<line x1=\"{x:.2}\" y1=\"{:.2}\" x2=\"{x:.2}\" y2=\"{:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
            layout.top, layout.bottom
        );
        let _ = writeln!(
            svg,
            "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{value:.3}</text>",
            layout.bottom + 18.0
        );
    }

    let _ = writeln!(
        svg,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left, layout.bottom, layout.right, layout.bottom
    );
    let _ = writeln!(
        svg,
        "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left, layout.top, layout.left, layout.bottom
    );

    let plot_h = layout.bottom - layout.top;
    let slot = plot_h / categories.len().max(1) as f32;
    for (index, category) in categories.iter().enumerate() {
        let y = layout.top + slot * (index as f32 + 0.5);
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"end\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{}</text>",
            layout.left - 6.0,
            y + 3.0,
            escape_xml(category)
        );
    }
}

pub(crate) fn draw_axis_labels(
    svg: &mut String,
    options: StaticSvgOptions,
    layout: &StaticLayout,
    x_label: Option<&str>,
    y_label: Option<&str>,
) {
    if let Some(xl) = x_label
        && !xl.is_empty()
    {
        let _ = writeln!(
            svg,
            "<text class=\"gpui-px-axis-label\" x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"11\" fill=\"#333\">{}</text>",
            f32::midpoint(layout.left, layout.right),
            (options.height - 8.0).max(layout.bottom + 28.0),
            escape_xml(xl)
        );
    }
    if let Some(yl) = y_label
        && !yl.is_empty()
    {
        let cy = f32::midpoint(layout.top, layout.bottom);
        let _ = writeln!(
            svg,
            "<text class=\"gpui-px-axis-label\" x=\"14.00\" y=\"{cy:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"11\" fill=\"#333\" transform=\"rotate(-90 14.00 {cy:.2})\">{}</text>",
            escape_xml(yl)
        );
    }
}

/// Right-margin reservation for a chart-embedded colorbar (A2).
///
/// [`draw_svg_colorbar`] places the bar at `layout.right + 10` (12px wide)
/// and its three `{:.2}` tick labels 4px past the bar at font-size 9. The
/// old flat 52px only covered labels of four characters or fewer; wide
/// domains (e.g. 1e6) overflowed the canvas and clipped. 52px is exactly
/// reproduced for four-character labels, so typical layouts are unchanged.
pub(crate) fn colorbar_margin_right(domain: (f64, f64)) -> f32 {
    const BAR_OFFSET: f32 = 10.0;
    const BAR_W: f32 = 12.0;
    const LABEL_GAP: f32 = 4.0;
    /// ~0.6em per character at font-size 9 (conservative upper bound).
    const LABEL_CHAR_W: f32 = 5.5;
    const PAD: f32 = 4.0;
    let widest = [domain.0, f64::midpoint(domain.0, domain.1), domain.1]
        .iter()
        .map(|v| format!("{v:.2}").chars().count())
        .max()
        .unwrap_or(0);
    BAR_OFFSET + BAR_W + LABEL_GAP + widest as f32 * LABEL_CHAR_W + PAD
}

pub(crate) fn draw_svg_colorbar(
    svg: &mut String,
    layout: &StaticLayout,
    color_scale: &ColorScale,
    domain: (f64, f64),
) {
    let bar_x = layout.right + 10.0;
    let bar_w = 12.0_f32;
    let bar_h = (layout.bottom - layout.top).max(16.0);
    let stop_count = 16usize;
    let stop_h = bar_h / stop_count as f32;
    svg.push_str("<g class=\"gpui-px-colorbar\">\n");
    for idx in 0..stop_count {
        let t = 1.0 - idx as f64 / (stop_count - 1) as f64;
        let hex = color_scale.map(t).to_hex();
        let y = layout.top + idx as f32 * stop_h;
        let _ = writeln!(
            svg,
            "<rect x=\"{bar_x:.2}\" y=\"{y:.2}\" width=\"{bar_w:.2}\" height=\"{stop_h:.2}\" fill=\"{hex}\"/>"
        );
    }
    let _ = writeln!(
        svg,
        "<rect x=\"{bar_x:.2}\" y=\"{:.2}\" width=\"{bar_w:.2}\" height=\"{bar_h:.2}\" fill=\"none\" stroke=\"#555\" stroke-width=\"1\"/>",
        layout.top
    );
    let mid = f64::midpoint(domain.0, domain.1);
    for (val, y) in [
        (domain.1, layout.top + 8.0),
        (mid, f32::midpoint(layout.top, layout.bottom) + 3.0),
        (domain.0, layout.bottom),
    ] {
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{y:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"9\" fill=\"#444\">{val:.2}</text>",
            bar_x + bar_w + 4.0
        );
    }
    svg.push_str("</g>\n");
}

fn draw_heatmap_axes(
    svg: &mut String,
    options: StaticSvgOptions,
    layout: &StaticLayout,
    x_domain: (f64, f64),
    y_domain: (f64, f64),
) {
    if !options.show_axes {
        return;
    }

    let axis_color = "#666";
    let grid_color = "#e6e6e6";
    for step in 0..=4 {
        let t = step as f32 / 4.0;
        let x = layout.left + (layout.right - layout.left) * t;
        let y = layout.bottom + (layout.top - layout.bottom) * t;
        let x_value = x_domain.0 + (x_domain.1 - x_domain.0) * f64::from(t);
        let y_value = y_domain.0 + (y_domain.1 - y_domain.0) * f64::from(t);
        let _ = writeln!(
            svg,
            "<line x1=\"{x:.2}\" y1=\"{:.2}\" x2=\"{x:.2}\" y2=\"{:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
            layout.top, layout.bottom
        );
        let _ = writeln!(
            svg,
            "<line x1=\"{:.2}\" y1=\"{y:.2}\" x2=\"{:.2}\" y2=\"{y:.2}\" stroke=\"{grid_color}\" stroke-width=\"1\"/>",
            layout.left, layout.right
        );
        let _ = writeln!(
            svg,
            "<text x=\"{x:.2}\" y=\"{:.2}\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{x_value:.3}</text>",
            layout.bottom + 18.0
        );
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{y:.2}\" text-anchor=\"end\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{axis_color}\">{y_value:.3}</text>",
            layout.left - 6.0
        );
    }

    let _ = writeln!(
        svg,
        "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"none\" stroke=\"{axis_color}\" stroke-width=\"1\"/>",
        layout.left,
        layout.top,
        layout.right - layout.left,
        layout.bottom - layout.top
    );
}

fn draw_legend<'a>(
    svg: &mut String,
    items: impl Iterator<Item = (&'a str, u32, &'a str)>,
    layout: &StaticLayout,
) {
    let mut y = layout.top + 12.0;
    let x = layout.right + 8.0;
    let mut wrote_group = false;
    for (label, color, marker) in items {
        if !wrote_group {
            svg.push_str("<g class=\"gpui-px-legend\">\n");
            wrote_group = true;
        }
        match marker {
            "square" => {
                let _ = writeln!(
                    svg,
                    "<rect x=\"{x:.2}\" y=\"{:.2}\" width=\"10\" height=\"10\" fill=\"{}\"/>",
                    y - 8.0,
                    hex_color(color)
                );
            }
            "line" => {
                let _ = writeln!(
                    svg,
                    "<line x1=\"{x:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-width=\"2\"/>",
                    y - 4.0,
                    x + 12.0,
                    y - 4.0,
                    hex_color(color)
                );
            }
            _ => {
                let _ = writeln!(
                    svg,
                    "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"5\" fill=\"{}\"/>",
                    x + 5.0,
                    y - 4.0,
                    hex_color(color)
                );
            }
        }
        let _ = writeln!(
            svg,
            "<text x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"11\" fill=\"#333\">{}</text>",
            x + 16.0,
            y,
            escape_xml(label)
        );
        y += 16.0;
    }
    if wrote_group {
        svg.push_str("</g>\n");
    }
}

fn map_scaled(
    value: f64,
    domain: (f64, f64),
    scale_type: ScaleType,
    range_start: f32,
    range_end: f32,
) -> f32 {
    let t0 = scale_type.transform(domain.0);
    let t1 = scale_type.transform(domain.1);
    let tv = scale_type.transform(value);
    map_linear(tv, t0, t1, range_start, range_end)
}

fn map_linear(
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

fn clamp_opacity(opacity: f32) -> f32 {
    opacity.clamp(0.0, 1.0)
}

fn hex_color(color: u32) -> String {
    format!("#{:06x}", color & 0x00ff_ffff)
}

fn color_at(index: usize, palette: Option<&[u32]>) -> u32 {
    let palette = palette.unwrap_or(crate::pie::DEFAULT_PALETTE.as_slice());
    palette[index % palette.len()]
}

pub(crate) fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ChartError, ColorScale, ScaleType, area, bar, boxplot, donut, heatmap, line, pie, scatter,
    };

    #[test]
    fn static_svg_options_default_has_positive_plot_area() {
        let options = StaticSvgOptions::default();
        StaticLayout::new(options).unwrap();
    }

    #[test]
    fn line_static_export_writes_svg_polyline_and_legend() {
        let x = [1.0, 2.0, 3.0];
        let y = [2.0, 4.0, 3.0];
        let y2 = [1.0, 3.0, 2.0];

        let svg = line(&x, &y)
            .title("A <line> & chart")
            .label("primary")
            .show_points(true)
            .add_series(&y2, Some("secondary"), 0xff7f0e, 2.0, 0.75)
            .to_svg()
            .expect("line svg export should succeed");

        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("A &lt;line&gt; &amp; chart"));
        assert!(svg.contains("<polyline"));
        assert!(svg.contains("<circle"));
        assert!(svg.contains("secondary"));
    }

    #[test]
    fn line_static_export_supports_secondary_y_when_primary_is_hidden() {
        let x = [1.0, 2.0, 3.0];
        let y = [2.0, 4.0, 3.0];
        let y2 = [10.0, 30.0, 20.0];

        let svg = line(&x, &y)
            .add_series_y2(&y2, Some("right"), 0xff7f0e, 2.0, 1.0)
            .hidden_series(&[0])
            .to_svg()
            .expect("secondary-only visible line svg export should succeed");

        assert!(svg.contains("<polyline"));
        assert!(svg.contains("right"));
        assert!(!svg.contains("inf"));
    }

    #[test]
    fn scatter_static_export_writes_svg_circles() {
        let x = [1.0, 2.0, 3.0];
        let y = [2.0, 4.0, 3.0];

        let svg = scatter(&x, &y)
            .title("points")
            .label("samples")
            .to_svg_with_options(StaticSvgOptions::new(360.0, 240.0))
            .expect("scatter svg export should succeed");

        assert!(svg.contains("width=\"360\""));
        assert!(svg.contains("<circle"));
        assert!(svg.contains("samples"));
    }

    #[test]
    fn bar_static_export_writes_grouped_rects_and_categories() {
        let categories = ["Q1", "Q2"];
        let current = [10.0, 20.0];
        let previous = [8.0, 16.0];

        let svg = bar(&categories, &current)
            .label("current")
            .add_series(&previous, Some("previous"), 0xff7f0e, 0.8)
            .to_svg()
            .expect("bar svg export should succeed");

        assert!(svg.contains("<rect"));
        assert!(svg.contains("Q1"));
        assert!(svg.contains("previous"));
    }

    #[test]
    fn area_static_export_writes_closed_path() {
        let x = [1.0, 2.0, 3.0];
        let y = [2.0, 4.0, 3.0];

        let svg = area(&x, &y)
            .title("area export")
            .color(0x2ca02c)
            .opacity(0.5)
            .to_svg_with_options(StaticSvgOptions::new(420.0, 240.0))
            .expect("area svg export should succeed");

        assert!(svg.contains("width=\"420\""));
        assert!(svg.contains("area export"));
        assert!(svg.contains("class=\"gpui-px-area\""));
        assert!(svg.contains("<path"));
        assert!(svg.contains("Z\""));
        assert!(svg.contains("fill=\"#2ca02c\""));
        assert!(svg.contains("opacity=\"0.500\""));
    }

    #[test]
    fn area_static_export_supports_explicit_baseline() {
        let x = [1.0, 2.0, 3.0];
        let y = [2.0, 4.0, 3.0];
        let y0 = [1.0, 2.0, 1.5];

        let svg = area(&x, &y)
            .y0(&y0)
            .to_svg()
            .expect("area svg export with baseline should succeed");

        assert!(svg.contains("class=\"gpui-px-area\""));
        assert!(!svg.contains("inf"));
        assert!(!svg.contains("NaN"));
    }

    #[test]
    fn static_export_auto_log_domains_stay_finite() {
        let x = [1.0, 2.0];
        let y = [0.001, 1.0];

        for svg in [
            line(&x, &y)
                .y_scale(ScaleType::Log)
                .to_svg()
                .expect("line SVG with an automatic log domain should export"),
            scatter(&x, &y)
                .y_scale(ScaleType::Log)
                .to_svg()
                .expect("scatter SVG with an automatic log domain should export"),
            area(&x, &y)
                .y_scale(ScaleType::Log)
                .to_svg()
                .expect("area SVG with an automatic log domain should export"),
        ] {
            assert!(!svg.contains("NaN"));
            assert!(!svg.contains("inf"));
        }
    }

    #[test]
    fn pie_static_export_writes_slice_paths_labels_and_legend() {
        let values = [10.0, 20.0, 30.0];

        let svg = pie(&values)
            .title("pie <export>")
            .labels(&["Alpha", "Beta", "Gamma"])
            .sort(false)
            .to_svg_with_options(StaticSvgOptions::new(360.0, 320.0))
            .expect("pie svg export should succeed");

        assert!(svg.contains("width=\"360\""));
        assert!(svg.contains("pie &lt;export&gt;"));
        assert!(svg.contains("class=\"gpui-px-pie\""));
        assert_eq!(svg.matches("<path").count(), 3);
        assert!(svg.contains("Alpha: 10.000"));
        assert!(svg.contains("Beta"));
        assert!(svg.contains("Gamma"));
        assert!(svg.contains("gpui-px-legend"));
    }

    #[test]
    fn donut_static_export_supports_custom_colors_and_holes() {
        let values = [10.0, 20.0];

        let svg = donut(&values)
            .colors(&[0xff0000, 0x00ff00])
            .pad_angle(0.02)
            .corner_radius(2.0)
            .to_svg()
            .expect("donut svg export should succeed");

        assert!(svg.contains("class=\"gpui-px-pie\""));
        assert!(svg.contains("fill=\"#ff0000\""));
        assert!(svg.contains("fill=\"#00ff00\""));
        assert!(!svg.contains("NaN"));
        assert!(!svg.contains("inf"));
    }

    #[test]
    fn heatmap_static_export_writes_grid_rects_and_title() {
        let z = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];

        let svg = heatmap(&z, 3, 2)
            .title("heat <map>")
            .color_scale(ColorScale::Inferno)
            .opacity(0.75)
            .to_svg_with_options(StaticSvgOptions::new(420.0, 260.0))
            .expect("heatmap svg export should succeed");

        assert!(svg.contains("width=\"420\""));
        assert!(svg.contains("heat &lt;map&gt;"));
        assert!(svg.contains("class=\"gpui-px-heatmap\""));
        assert_eq!(svg.matches("<rect").count(), 8);
        assert!(svg.contains("row 0, column 0: 1.000"));
        assert!(svg.contains("opacity=\"0.750\""));
    }

    #[test]
    fn heatmap_static_export_supports_custom_log_axes_and_ranges() {
        let z = [1.0, 2.0, 3.0, 4.0];
        let x = [10.0, 100.0];
        let y = [1.0, 10.0];

        let svg = heatmap(&z, 2, 2)
            .x(&x)
            .y(&y)
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .x_range(10.0, 100.0)
            .y_range(1.0, 10.0)
            .to_svg()
            .expect("heatmap svg export with log axes should succeed");

        assert!(svg.contains("class=\"gpui-px-heatmap\""));
        assert!(!svg.contains("NaN"));
        assert!(!svg.contains("inf"));
    }

    #[test]
    fn boxplot_static_export_writes_boxes_medians_and_outliers() {
        let x = [1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
        let y = [1.0, 2.0, 3.0, 4.0, 5.0, 100.0];

        let svg = boxplot(&x, &y)
            .title("box <plot>")
            .bins(1)
            .box_color(0xabcdef)
            .median_color(0x111111)
            .outlier_color(0xff0000)
            .to_svg_with_options(StaticSvgOptions::new(420.0, 260.0))
            .expect("boxplot svg export should succeed");

        assert!(svg.contains("width=\"420\""));
        assert!(svg.contains("box &lt;plot&gt;"));
        assert!(svg.contains("class=\"gpui-px-boxplot\""));
        assert!(svg.contains("fill=\"#abcdef\""));
        assert!(svg.contains("stroke=\"#111111\""));
        assert!(svg.contains("<circle"));
        assert!(svg.contains("outlier 100.000"));
    }

    #[test]
    fn boxplot_static_export_supports_log_scales() {
        let x = [1.0, 10.0, 100.0, 1000.0];
        let y = [1.0, 2.0, 4.0, 8.0];

        let svg = boxplot(&x, &y)
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .bins(2)
            .to_svg()
            .expect("boxplot svg export with log scales should succeed");

        assert!(svg.contains("class=\"gpui-px-boxplot\""));
        assert!(!svg.contains("NaN"));
        assert!(!svg.contains("inf"));
    }

    #[test]
    fn static_export_preserves_chart_validation_errors() {
        let result = scatter(&[1.0, 2.0], &[1.0, f64::NAN]).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn heatmap_static_export_preserves_axis_validation_errors() {
        let z = [1.0; 4];
        let result = heatmap(&z, 2, 2).x(&[2.0, 1.0]).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "must be strictly monotonically increasing"
            })
        ));
    }

    #[test]
    fn heatmap_static_export_requires_explicit_log_axes() {
        let z = [1.0; 4];
        let result = heatmap(&z, 2, 2).x_scale(ScaleType::Log).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "log scale requires explicit positive x values"
            })
        ));
    }

    #[test]
    fn boxplot_static_export_preserves_zero_bin_validation_errors() {
        let result = boxplot(&[1.0, 2.0], &[3.0, 4.0]).bins(0).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "bins",
                reason: "boxplot bin count must be at least 1"
            })
        ));
    }

    #[test]
    fn area_static_export_preserves_baseline_validation_errors() {
        let result = area(&[1.0, 2.0], &[2.0, 3.0]).y0(&[1.0]).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "x",
                y_field: "y0",
                x_len: 2,
                y_len: 1
            })
        ));
    }

    #[test]
    fn pie_static_export_preserves_label_validation_errors() {
        let result = pie(&[10.0, 20.0, 30.0]).labels(&["A", "B"]).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "labels",
                y_field: "values",
                x_len: 2,
                y_len: 3
            })
        ));
    }

    #[test]
    fn pie_static_export_rejects_non_positive_totals() {
        let result = pie(&[0.0, 0.0]).to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "values",
                reason: "pie chart values must sum to a positive number"
            })
        ));
    }

    #[test]
    fn static_export_validates_log_scale_ranges() {
        let result = bar(&["A", "B"], &[0.0, 2.0])
            .y_scale(ScaleType::Log)
            .to_svg();

        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "values",
                reason: "contains non-positive values for log scale"
            })
        ));
    }
}
