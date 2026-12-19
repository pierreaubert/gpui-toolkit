use d3rs::axis::{AxisConfig, render_axis};
use d3rs::grid::{GridConfig, render_grid};
use d3rs::scale::{LinearScale, LogScale, Scale};
use d3rs::shape::{CurveType, LineConfig, LinePoint, PathCommand, Symbol, SymbolType, render_line};
use gpui::prelude::FluentBuilder;
use gpui::prelude::IntoElement;
use gpui::{
    BorderStyle, Bounds, Corners, Div, Edges, PaintQuad, ParentElement, PathBuilder, Rgba, Styled,
    canvas, div, px, transparent_black,
};
use gpui_ui_kit::theme::Theme;

use super::types::{BrushOverlay, PlotCurve, SecondaryAxisConfig};
use super::utils::ChartTheme;

pub mod generic;

/// Leaves roughly two dozen symbols across a typical frequency plot.
/// Selection happens in screen space so linear and log grids behave alike.
const MARKER_SPACING_PX: f64 = 40.0;

fn marker_points<XS: Scale<f64, f64>>(xs: &XS, points: &[LinePoint]) -> Vec<LinePoint> {
    let (a, b) = xs.range();
    let mut last = None;
    points
        .iter()
        .copied()
        .filter(|point| {
            let x = xs.scale(point.x);
            if !x.is_finite() || !point.y.is_finite() || x < a.min(b) || x > a.max(b) {
                return false;
            }
            if last.is_some_and(|previous: f64| (x - previous).abs() < MARKER_SPACING_PX) {
                return false;
            }
            last = Some(x);
            true
        })
        .collect()
}

/// Projects sparse marker points into normalized `(0..=1, 0..=1)` plot
/// coordinates matching `d3rs::shape::render_line`'s y-axis convention,
/// dropping markers outside the visible plot region.
fn normalized_marker_positions<XS, YS>(
    xs: &XS,
    ys: &YS,
    markers: &[LinePoint],
) -> Vec<(f32, f32)>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let (x_min, x_max) = xs.range();
    let (y_min, y_max) = ys.range();
    let x_range_span = x_max - x_min;
    let y_range_span = y_max - y_min;

    markers
        .iter()
        .filter_map(|point| {
            let x_range = xs.scale(point.x);
            let x_rel = if x_range_span == 0.0 {
                0.5_f32
            } else {
                ((x_range - x_min) / x_range_span) as f32
            };
            let y_range = ys.scale(point.y);
            let y_rel = if y_range_span == 0.0 {
                0.5_f32
            } else if y_min > y_max {
                ((y_range - y_max) / (y_min - y_max)) as f32
            } else {
                ((y_range - y_min) / y_range_span) as f32
            };
            ((0.0..=1.0).contains(&x_rel) && (0.0..=1.0).contains(&y_rel))
                .then_some((x_rel, y_rel))
        })
        .collect()
}

/// Renders all measurement markers for a curve in a single batched GPUI
/// `canvas` element (instead of spawning one `render_line` element per marker).
fn render_batched_markers(
    rel_points: Vec<(f32, f32)>,
    config: &LineConfig,
) -> impl IntoElement {
    let point_symbol = config.point_symbol;
    let point_radius =
        config.point_radius * crate::utils::markers::scale(point_symbol) as f32;
    let point_fill = config
        .point_fill_color
        .as_ref()
        .unwrap_or(&config.stroke_color)
        .to_rgba();
    let color_with_opacity = Rgba {
        r: point_fill.r,
        g: point_fill.g,
        b: point_fill.b,
        a: point_fill.a * config.opacity,
    };

    canvas(
        move |_bounds, _window, _cx| (),
        move |bounds, (), window, _cx| {
            let width: f32 = bounds.size.width.into();
            let height: f32 = bounds.size.height.into();
            let origin_x: f32 = bounds.origin.x.into();
            let origin_y: f32 = bounds.origin.y.into();

            if point_symbol == SymbolType::Circle {
                let diameter = px(point_radius * 2.0);
                let radii = Corners::all(px(point_radius));
                for &(x_rel, y_rel) in &rel_points {
                    let px_x = origin_x + x_rel * width;
                    let px_y = origin_y + y_rel * height;
                    window.paint_quad(PaintQuad {
                        bounds: Bounds {
                            origin: gpui::point(px(px_x - point_radius), px(px_y - point_radius)),
                            size: gpui::size(diameter, diameter),
                        },
                        corner_radii: radii,
                        background: color_with_opacity.into(),
                        border_widths: Edges::default(),
                        border_color: transparent_black(),
                        border_style: BorderStyle::default(),
                    });
                }
            } else {
                let size = f64::from(point_radius) * 2.0;
                let symbol = Symbol::new(point_symbol, size * size);
                let mut builder = PathBuilder::fill();
                let mut any = false;
                for &(x_rel, y_rel) in &rel_points {
                    let cx = f64::from(origin_x + x_rel * width);
                    let cy = f64::from(origin_y + y_rel * height);
                    for cmd in symbol.generate_at(cx, cy).commands() {
                        match *cmd {
                            PathCommand::MoveTo { x, y } => {
                                builder.move_to(gpui::point(px(x as f32), px(y as f32)));
                                any = true;
                            }
                            PathCommand::LineTo { x, y } => {
                                builder.line_to(gpui::point(px(x as f32), px(y as f32)));
                            }
                            PathCommand::ClosePath => builder.close(),
                            _ => {}
                        }
                    }
                }
                if any && let Ok(path) = builder.build() {
                    window.paint_path(path, color_with_opacity);
                }
            }
        },
    )
    .size_full()
    .absolute()
    .inset_0()
}

/// Draws the complete curve and a sparse batched overlay of measurement symbols.
fn render_marked_line<XS, YS>(xs: &XS, ys: &YS, points: &[LinePoint], config: &LineConfig) -> Div
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let line = config.clone().show_points(false);
    let mut layer = div()
        .absolute()
        .inset_0()
        .child(render_line(xs, ys, points, &line));
    if config.show_points {
        let markers = marker_points(xs, points);
        let rel_points = normalized_marker_positions(xs, ys, &markers);
        if !rel_points.is_empty() {
            layer = layer.child(render_batched_markers(rel_points, config));
        }
    }
    layer
}

/// Padding between a vertical axis title and its tick values.
///
/// Kept small so the SPL/DI titles sit close to the values on both the
/// left and right axes; used by every axis config (and the matching
/// margin computations) so widths stay consistent.
pub(crate) const AXIS_TITLE_PADDING: f32 = 2.0;
pub use generic::{
    render_generic_bars, render_generic_freq_chart, render_generic_polar, render_generic_subplots,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreqSplPlotMargins {
    pub left_axis_width: f32,
    pub right_axis_width: f32,
}

fn freq_spl_plot_axis_sizes(chart_width: f32) -> (f32, f32, f32) {
    let scale = (chart_width / 800.0).clamp(0.7, 1.2);
    let label_size = (10.0 * scale).round();
    let title_size = (12.0 * scale).round();
    let tick_size = (6.0 * scale).round().max(4.0);

    (label_size, title_size, tick_size)
}

pub fn freq_spl_plot_margins(chart_width: f32, has_secondary_axis: bool) -> FreqSplPlotMargins {
    let (label_size, title_size, tick_size) = freq_spl_plot_axis_sizes(chart_width);
    let left_axis_width = AxisConfig::left()
        .with_title("SPL (dB)")
        .with_label_font_size(label_size)
        .with_title_font_size(title_size)
        .with_tick_size(tick_size)
        .with_title_padding(AXIS_TITLE_PADDING)
        .total_size();
    // Always reserve the secondary (DI) axis width, even on charts
    // without one, so every SPL-vs-frequency graph has the same plot
    // width and graphs line up when compared side by side.
    let _ = has_secondary_axis;
    let right_axis_width = AxisConfig::right()
        .with_title("DI (dB)")
        .with_label_font_size(label_size)
        .with_title_font_size(title_size)
        .with_tick_size(tick_size)
        .with_title_padding(AXIS_TITLE_PADDING)
        .total_size();

    FreqSplPlotMargins {
        left_axis_width,
        right_axis_width,
    }
}

/// Width of the plot area itself: `total_width` minus both Y axes.
///
/// Callers pass the total available width; the axes live inside it.
/// Using the total as the plot width instead makes the chart row wider
/// than its container, and flex shrink then scales the chart row and
/// the bottom-axis row by different factors, drifting the frequency
/// labels away from the grid lines and curves.
fn plot_area_width(total_width: f32, margins: &FreqSplPlotMargins) -> f32 {
    (total_width - margins.left_axis_width - margins.right_axis_width).max(1.0)
}

/// Renders a reusable frequency/SPL plot with optional secondary Y-axis
///
/// This is the common chart used for CEA2034, horizontal SPL, and vertical SPL plots.
/// All use a log frequency X-axis and linear SPL Y-axis.
///
/// `chart_width` is the total width including the left (and optional
/// right) Y axis; the plot area is what remains after subtracting them,
/// so the bottom axis, grid, and curves share one coordinate system.
pub fn render_freq_spl_plot(
    curves: Vec<PlotCurve>,
    freq_domain: (f64, f64),
    spl_domain: (f64, f64),
    grid_tickvals: Option<&(Vec<f64>, Vec<f64>)>,
    secondary_axis: Option<SecondaryAxisConfig>,
    chart_width: f32,
    chart_height: f32,
    brush_overlay: Option<BrushOverlay>,
    ui_theme: &Theme,
) -> Div {
    let theme = ChartTheme::from_theme(ui_theme);

    // Scale font sizes relative to a 800px reference width, clamped to [8, 14] range
    let scale = (chart_width / 800.0).clamp(0.7, 1.2);
    let (label_size, title_size, tick_size) = freq_spl_plot_axis_sizes(chart_width);
    let margins = freq_spl_plot_margins(chart_width, secondary_axis.is_some());
    let plot_width = plot_area_width(chart_width, &margins);

    // Create log frequency scale with zoom support
    let freq_scale = LogScale::new()
        .domain(freq_domain.0, freq_domain.1)
        .range(0.0, f64::from(plot_width));
    // Create linear SPL scale for main curves
    let spl_scale = LinearScale::new()
        .domain(spl_domain.0, spl_domain.1)
        .range(f64::from(chart_height), 0.0);

    // All possible major frequency ticks
    let all_major_ticks = [
        20.0, 50.0, 100.0, 200.0, 500.0, 1000.0, 2000.0, 5000.0, 10000.0, 20000.0,
    ];

    // Filter ticks to those within the current domain
    let major_freq_ticks: Vec<f64> = all_major_ticks
        .iter()
        .copied()
        .filter(|&f| f >= freq_domain.0 && f <= freq_domain.1)
        .collect();

    // All possible minor frequency ticks
    let all_minor_ticks: Vec<f64> = vec![
        // 20-100 range
        30.0, 40.0, 60.0, 70.0, 80.0, 90.0, // 100-1000 range
        300.0, 400.0, 600.0, 700.0, 800.0, 900.0, // 1000-10000 range
        3000.0, 4000.0, 6000.0, 7000.0, 8000.0, 9000.0,
    ];

    // Filter minor ticks to those within the current domain
    let minor_freq_ticks: Vec<f64> = all_minor_ticks
        .iter()
        .copied()
        .filter(|&f| f >= freq_domain.0 && f <= freq_domain.1)
        .collect();


    // Generate SPL tick values: a label every 5 dB, as in the Python
    // layout (generate_yaxis_spl with range_step=5 for spinorama plots).
    let spl_step = 5.0;
    let spl_ticks: Vec<f64> = {
        let start = (spl_domain.0 / spl_step).ceil() as i32;
        let end = (spl_domain.1 / spl_step).floor() as i32;
        (start..=end).map(|i| f64::from(i) * spl_step).collect()
    };

    // Create secondary scale if needed
    let secondary_scale = secondary_axis.as_ref().map(|cfg| {
        LinearScale::new()
            .domain(cfg.domain.0, cfg.domain.1)
            .range(f64::from(chart_height), 0.0)
    });

    // Separate curves by axis
    let primary_curves: Vec<&PlotCurve> = curves.iter().filter(|c| !c.use_secondary_axis).collect();
    let secondary_curves: Vec<&PlotCurve> =
        curves.iter().filter(|c| c.use_secondary_axis).collect();
    let left_axis_config = AxisConfig::left()
        .with_ticks_inside(true)
        .with_tick_values(spl_ticks)
        .with_formatter(|v| format!("{v:.0}"))
        .with_title("SPL (dB)")
        .with_label_font_size(label_size)
        .with_title_font_size(title_size)
        .with_tick_size(tick_size)
        .with_title_padding(AXIS_TITLE_PADDING);

    div()
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_start()
                // Left Y-axis (SPL)
                .child(render_axis(
                    &spl_scale,
                    &left_axis_config,
                    chart_height,
                    &theme,
                ))
                // Chart area
                .child(
                    div()
                        .w(px(plot_width))
                        .h(px(chart_height))
                        .relative()
                        .bg(ui_theme.surface)
                        .child(render_grid(
                            &freq_scale,
                            &spl_scale,
                            &{
                                // Thin lines at every log tick (2..9 per
                                // decade, Python dtick="D1"), no dots at
                                // intersections.
                                let mut log_grid_values: Vec<f64> = (0..=3)
                                    .flat_map(|decade| {
                                        let base = 10f64.powi(decade + 1);
                                        (1..=9).map(move |m| f64::from(m) * base)
                                    })
                                    .filter(|f| {
                                        *f >= freq_domain.0 && *f <= freq_domain.1
                                    })
                                    .collect();
                                log_grid_values.sort_by(f64::total_cmp);
                                let mut config = GridConfig::with_lines()
                                    .with_dots(false)
                                    .with_vertical_values(log_grid_values);
                                if let Some((x_vals, y_vals)) = grid_tickvals {
                                    if !x_vals.is_empty() {
                                        config = config.with_vertical_values(
                                            x_vals
                                                .iter()
                                                .copied()
                                                .filter(|f| {
                                                    *f >= freq_domain.0 && *f <= freq_domain.1
                                                })
                                                .collect(),
                                        );
                                    }
                                    if !y_vals.is_empty() {
                                        config = config.with_horizontal_values(
                                            y_vals
                                                .iter()
                                                .copied()
                                                .filter(|v| {
                                                    *v >= spl_domain.0 && *v <= spl_domain.1
                                                })
                                                .collect(),
                                        );
                                    }
                                }
                                config
                            },
                            plot_width,
                            chart_height,
                            &theme,
                        ))
                        // 0 dB reference line: black, slightly thicker
                        // than the grid (Python layouts draw the eye to
                        // the 0 dB axis first).
                        .when(
                            spl_domain.0 <= 0.0 && 0.0 <= spl_domain.1,
                            |el| {
                                let zero_y = ((spl_domain.1 / (spl_domain.1 - spl_domain.0))
                                    as f32)
                                    * chart_height;
                                el.child(
                                    div()
                                        .absolute()
                                        .left_0()
                                        .right_0()
                                        .top(px(zero_y - 0.75))
                                        .h(px(1.5))
                                        .bg(gpui::black()),
                                )
                            },
                        )
                        // Filled curves (recommended zones / bands)
                        .children(primary_curves.iter().filter_map(|curve| {
                            let (color, opacity) = curve.fill?;
                            if curve.points.is_empty() {
                                return None;
                            }
                            let base = 0.0f64.clamp(spl_domain.0, spl_domain.1);
                            let mut poly: Vec<(f32, f32)> = curve
                                .points
                                .iter()
                                .map(|p| {
                                    (
                                        ((p.x.ln() - freq_domain.0.ln())
                                            / (freq_domain.1.ln() - freq_domain.0.ln()))
                                            as f32
                                            * plot_width,
                                        ((spl_domain.1 - p.y)
                                            / (spl_domain.1 - spl_domain.0))
                                            as f32
                                            * chart_height,
                                    )
                                })
                                .collect();
                            if let (Some(&(fx, _)), Some(&(lx, _))) =
                                (poly.first(), poly.last())
                            {
                                let by = ((spl_domain.1 - base)
                                    / (spl_domain.1 - spl_domain.0))
                                    as f32
                                    * chart_height;
                                poly.push((lx, by));
                                poly.push((fx, by));
                            }
                            let fill = color.to_rgba();
                            Some(
                                gpui::canvas(
                                    move |_b, _w, _c| (poly.clone(), fill, opacity),
                                    move |bounds, (poly, fill, opacity), window, _cx| {
                                        let ox: f32 = bounds.origin.x.into();
                                        let oy: f32 = bounds.origin.y.into();
                                        let mut b = gpui::PathBuilder::fill();
                                        for (i, &(x, y)) in poly.iter().enumerate() {
                                            if i == 0 {
                                                b.move_to(gpui::point(px(ox + x), px(oy + y)));
                                            } else {
                                                b.line_to(gpui::point(px(ox + x), px(oy + y)));
                                            }
                                        }
                                        b.close();
                                        if let Ok(path) = b.build() {
                                            let mut c = fill;
                                            c.a *= opacity;
                                            window.paint_path(path, c);
                                        }
                                    },
                                )
                                .absolute()
                                .inset_0()
                                .into_any_element(),
                            )
                        }))
                        // Render primary axis curves
                        .children(primary_curves.iter().filter_map(|curve| {
                            if curve.points.is_empty() {
                                return None;
                            }
                            let mut line_config = LineConfig::new()
                                .stroke_color(curve.color)
                                .stroke_width(curve.stroke_width)
                                .curve(CurveType::Linear);
                            if let Some(dash_array) = curve.dash_array.clone() {
                                line_config = line_config.dash_array(dash_array);
                            }
                            if let Some(symbol) = curve.marker_symbol {
                                line_config = line_config
                                    .show_points(true)
                                    .point_symbol(symbol)
                                    .point_radius((curve.marker_size / 2.0).max(1.5));
                            }
                            Some(render_marked_line(
                                &freq_scale,
                                &spl_scale,
                                &curve.points,
                                &line_config,
                            ))
                        }))
                        // Render secondary axis curves
                        .children(secondary_curves.iter().filter_map(|curve| {
                            let sec_scale = secondary_scale.as_ref()?;
                            if curve.points.is_empty() {
                                return None;
                            }
                            let mut line_config = LineConfig::new()
                                .stroke_color(curve.color)
                                .stroke_width(curve.stroke_width)
                                .curve(CurveType::Linear);
                            if let Some(dash_array) = curve.dash_array.clone() {
                                line_config = line_config.dash_array(dash_array);
                            }
                            if let Some(symbol) = curve.marker_symbol {
                                line_config = line_config
                                    .show_points(true)
                                    .point_symbol(symbol)
                                    .point_radius((curve.marker_size / 2.0).max(1.5));
                            }
                            Some(render_marked_line(
                                &freq_scale,
                                sec_scale,
                                &curve.points,
                                &line_config,
                            ))
                        }))
                        // Brush selection overlay (when dragging)
                        .when_some(brush_overlay, |el, overlay| {
                            let sel = overlay.selection;
                            el.child(
                                div()
                                    .absolute()
                                    .left(px(sel.x0 as f32))
                                    .top(px(sel.y0 as f32))
                                    .w(px(sel.width() as f32))
                                    .h(px(sel.height() as f32))
                                    .bg(ui_theme.accent_muted)
                                    .border_1()
                                    .border_color(ui_theme.accent),
                            )
                        }),
                )
                // Right Y-axis (optional, for DI curves)
                .when_some(secondary_axis, |el, cfg| {
                    let sec_scale = LinearScale::new()
                        .domain(cfg.domain.0, cfg.domain.1)
                        .range(f64::from(chart_height), 0.0);
                    // Note: with_formatter takes a fn pointer, so we can't capture max_label_value
                    // For DI axis, we use the tick values directly and filter with max_label_value
                    // by passing only tick values up to max_label_value that should have labels
                    let axis_config = AxisConfig::right()
                        .with_ticks_inside(true)
                        .with_tick_values(cfg.tick_values)
                        .with_formatter(|v| format!("{v:.0}"))
                        .with_title(cfg.title)
                        .with_label_font_size(label_size)
                        .with_title_font_size(title_size)
                        .with_tick_size(tick_size)
                        .with_title_padding(AXIS_TITLE_PADDING);
                    el.child(render_axis(&sec_scale, &axis_config, chart_height, &theme))
                }),
        )
        // Bottom axis
        .child(
            div()
                .flex()
                .child(div().flex_none().w(px(margins.left_axis_width)))
                .child(render_axis(
                    &freq_scale,
                    &AxisConfig::bottom()
                        .with_ticks_inside(true)
                        .with_tick_values(major_freq_ticks)
                        .with_minor_tick_values(minor_freq_ticks)
                        .with_minor_tick_size((3.0 * scale).max(2.0))
                        .with_formatter(|f| {
                            if f >= 1000.0 {
                                format!("{:.0}k", f / 1000.0)
                            } else {
                                format!("{f:.0}")
                            }
                        })
                        .with_title("Frequency (Hz)")
                        .with_label_font_size(label_size)
                        .with_title_font_size(title_size)
                        .with_tick_size(tick_size),
                    plot_width,
                    &theme,
                ))
                .when(margins.right_axis_width > 0.0, |el| {
                    el.child(div().flex_none().w(px(margins.right_axis_width)))
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freq_spl_plot_margins_track_axis_config() {
        let without_secondary = freq_spl_plot_margins(800.0, false);
        let with_secondary = freq_spl_plot_margins(800.0, true);

        assert!(without_secondary.left_axis_width > 0.0);
        // The DI axis width is reserved on every chart so plot widths
        // match with and without a secondary axis.
        assert!(without_secondary.right_axis_width > 0.0);
        assert_eq!(
            with_secondary.left_axis_width,
            without_secondary.left_axis_width
        );
        assert_eq!(
            with_secondary.right_axis_width,
            without_secondary.right_axis_width
        );
    }

    #[test]
    fn plot_area_width_subtracts_both_axes() {
        // The bottom axis, grid, and curves must share the plot-area
        // width; using the total width drifts the frequency labels
        // away from the grid (flex shrink scales the rows differently).
        let without_secondary = freq_spl_plot_margins(1200.0, false);
        assert_eq!(
            plot_area_width(1200.0, &without_secondary),
            1200.0 - without_secondary.left_axis_width - without_secondary.right_axis_width
        );
        let with_secondary = freq_spl_plot_margins(1200.0, true);
        assert_eq!(
            plot_area_width(1200.0, &with_secondary),
            1200.0 - with_secondary.left_axis_width - with_secondary.right_axis_width
        );
        // Same plot width either way: graphs align in comparisons.
        assert_eq!(
            plot_area_width(1200.0, &with_secondary),
            plot_area_width(1200.0, &without_secondary)
        );
        // Degenerate widths clamp to a positive plot area.
        assert_eq!(plot_area_width(10.0, &with_secondary), 1.0);
    }

    #[test]
    fn freq_spl_plot_margins_scale_with_chart_width() {
        let narrow = freq_spl_plot_margins(400.0, true);
        let wide = freq_spl_plot_margins(1200.0, true);

        assert!(wide.left_axis_width > narrow.left_axis_width);
        assert!(wide.right_axis_width > narrow.right_axis_width);
    }
}

#[cfg(test)]
mod marker_tests {
    use super::*;

    #[test]
    fn markers_use_screen_spacing_without_changing_curve_samples() {
        let xs = LogScale::new().domain(20.0, 20000.0).range(0.0, 960.0);
        for count in [301, 3001] {
            let points: Vec<_> = (0..count)
                .map(|i| {
                    LinePoint::new(
                        20.0 * 1000_f64.powf(f64::from(i) / f64::from(count - 1)),
                        f64::from(i),
                    )
                })
                .collect();
            let markers = marker_points(&xs, &points);
            assert!((23..=25).contains(&markers.len()));
            assert!(
                markers
                    .windows(2)
                    .all(|w| xs.scale(w[1].x) - xs.scale(w[0].x) >= MARKER_SPACING_PX)
            );
            assert_eq!(points.len(), count as usize);
            assert!(
                markers
                    .iter()
                    .all(|m| points.iter().any(|p| p.x == m.x && p.y == m.y))
            );
        }
    }

    #[test]
    fn markers_skip_offscreen_points_and_handle_reversed_axes() {
        let points: Vec<_> = (-1..=11)
            .map(|i| LinePoint::new(f64::from(i), 0.0))
            .collect();
        for range in [(0.0, 100.0), (100.0, 0.0)] {
            let xs = LinearScale::new().domain(0.0, 10.0).range(range.0, range.1);
            let markers = marker_points(&xs, &points);
            assert_eq!(
                markers.iter().map(|p| p.x).collect::<Vec<_>>(),
                [0.0, 4.0, 8.0]
            );
        }
        assert!(marker_points(&LinearScale::new(), &[]).is_empty());
    }

    #[test]
    fn normalized_marker_positions_clip_and_match_line_orientation() {
        let xs = LinearScale::new().domain(0.0, 10.0).range(0.0, 200.0);
        // Inverted Y (typical SPL axis: bottom=200, top=0): higher y value sits near top (y_rel -> 0).
        let ys_inv = LinearScale::new().domain(-40.0, 10.0).range(200.0, 0.0);
        let pts = vec![
            LinePoint::new(0.0, 10.0),
            LinePoint::new(5.0, -15.0),
            LinePoint::new(10.0, -40.0),
            LinePoint::new(5.0, 25.0), // outside y domain -> clipped
        ];
        let rel = normalized_marker_positions(&xs, &ys_inv, &pts);
        assert_eq!(rel.len(), 3);
        assert!((rel[0].0 - 0.0).abs() < 1e-6 && (rel[0].1 - 0.0).abs() < 1e-6);
        assert!((rel[1].0 - 0.5).abs() < 1e-6 && (rel[1].1 - 0.5).abs() < 1e-6);
        assert!((rel[2].0 - 1.0).abs() < 1e-6 && (rel[2].1 - 1.0).abs() < 1e-6);

        // Non-inverted Y: domain min sits at y_rel=0, max at y_rel=1.
        let ys_norm = LinearScale::new().domain(0.0, 100.0).range(0.0, 200.0);
        let rel_norm = normalized_marker_positions(
            &xs,
            &ys_norm,
            &[LinePoint::new(0.0, 0.0), LinePoint::new(10.0, 100.0)],
        );
        assert_eq!(rel_norm.len(), 2);
        assert!((rel_norm[0].1 - 0.0).abs() < 1e-6);
        assert!((rel_norm[1].1 - 1.0).abs() < 1e-6);
    }
}
