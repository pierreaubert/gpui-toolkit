use super::line_chart::LineChart;
use super::misc::rgba;
use super::types::LegendPosition;
use crate::{ChartSize, DEFAULT_COLOR, DEFAULT_HEIGHT, DEFAULT_WIDTH, ScaleType};
use d3rs::shape::CurveType;
use gpui::{Rgba, rgb};
use std::collections::HashSet;
use std::sync::Arc;

/// Theme for chart styling
#[derive(Debug, Clone)]
pub struct ChartTheme {
    /// Background color for plot area
    pub plot_background: Rgba,
    /// Grid line color
    pub grid_color: Rgba,
    /// Axis line color
    pub axis_line_color: Rgba,
    /// Axis label color
    pub axis_label_color: Rgba,
    /// Title text color
    pub title_color: Rgba,
    /// Legend text color
    pub legend_text_color: Rgba,
}

impl Default for ChartTheme {
    fn default() -> Self {
        Self {
            plot_background: rgb(0xf8f8f8),
            grid_color: rgba(0x000000, 0.1),
            axis_line_color: rgba(0x000000, 0.2),
            axis_label_color: rgba(0x000000, 0.6),
            title_color: rgba(0x000000, 0.8),
            legend_text_color: rgba(0x000000, 0.6),
        }
    }
}

/// Create a line chart from x and y data.
///
/// # Example
///
/// ```rust,no_run
/// use gpui_px::{line, CurveType};
///
/// let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
/// let y = vec![2.0, 4.0, 3.0, 5.0, 4.5];
///
/// let chart = line(&x, &y)
///     .title("My Line Chart")
///     .color(0xff7f0e)
///     .curve(CurveType::Linear)
///     .show_points(true)
///     .build()?;
/// # Ok::<(), gpui_px::ChartError>(())
/// ```
pub fn line(x: &[f64], y: &[f64]) -> LineChart {
    LineChart {
        x: Arc::from(x),
        y: Arc::from(y),
        title: None,
        x_label: None,
        y_label: None,
        label: None,
        color: DEFAULT_COLOR,
        stroke_width: 2.0,
        opacity: 1.0,
        renderer_2d: d3rs::render2d::Renderer2D::default(),
        vello_backend: d3rs::render2d::VelloBackend::default(),
        series: Vec::new(),
        curve: CurveType::Linear,
        show_points: false,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        right_margin: None,
        x_scale_type: ScaleType::Linear,
        y_scale_type: ScaleType::Linear,
        x_range: None,
        y_range: None,
        show_legend: false,
        legend_position: LegendPosition::default(),
        legend_position_explicit: false,
        graph_ratio: 1.414, // √2 ≈ A4 paper aspect ratio
        theme: ChartTheme::default(),
        design: None,
        y2_label: None,
        y2_range: None,
        hidden_series: HashSet::new(),
        on_legend_click: None,
        dash_array: None,
        error_y: None,
        x_tick_format: None,
        y_tick_format: None,
        tick_count: None,
        annotations: Vec::new(),
        chart_id: None,
        primary_data_cache: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::ChartError;

    #[test]
    fn test_line_empty_x_data() {
        let result = line(&[], &[1.0, 2.0, 3.0]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "x" })));
    }

    #[test]
    fn test_line_empty_y_data() {
        let result = line(&[1.0, 2.0, 3.0], &[]).build();
        assert!(matches!(result, Err(ChartError::EmptyData { field: "y" })));
    }

    #[test]
    fn test_line_data_length_mismatch() {
        let result = line(&[1.0, 2.0, 3.0, 4.0], &[1.0, 2.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::DataLengthMismatch {
                x_field: "x",
                y_field: "y",
                x_len: 4,
                y_len: 2,
            })
        ));
    }

    #[test]
    fn test_line_infinity_in_x() {
        let result = line(&[1.0, 2.0, f64::NEG_INFINITY], &[1.0, 2.0, 3.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_line_nan_in_y() {
        let result = line(&[1.0, 2.0, 3.0], &[1.0, f64::NAN, 3.0]).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains NaN or Infinity"
            })
        ));
    }

    #[test]
    fn test_line_successful_build() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![2.0, 4.0, 3.0, 5.0, 4.5];
        let result = line(&x, &y).title("Test Line").color(0xff7f0e).build();
        result.unwrap();
    }

    #[test]
    fn test_line_builder_chain() {
        let result = line(&[1.0, 2.0, 3.0], &[4.0, 5.0, 6.0])
            .title("My Line")
            .color(0x00ff00)
            .stroke_width(3.0)
            .opacity(0.8)
            .curve(CurveType::Linear)
            .show_points(true)
            .size(800.0, 600.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_log_x_scale() {
        let x = vec![10.0, 100.0, 1000.0, 10000.0];
        let y = vec![1.0, 2.0, 3.0, 4.0];
        let result = line(&x, &y).x_scale(ScaleType::Log).build();
        result.unwrap();
    }

    #[test]
    fn test_line_log_y_scale() {
        let x = vec![1.0, 2.0, 3.0, 4.0];
        let y = vec![10.0, 100.0, 1000.0, 10000.0];
        let result = line(&x, &y).y_scale(ScaleType::Log).build();
        result.unwrap();
    }

    #[test]
    fn test_line_log_xy_scale() {
        let x = vec![10.0, 100.0, 1000.0];
        let y = vec![20.0, 200.0, 2000.0];
        let result = line(&x, &y)
            .x_scale(ScaleType::Log)
            .y_scale(ScaleType::Log)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_log_x_negative_values() {
        let x = vec![-10.0, -5.0, 5.0, 10.0];
        let y = vec![1.0, 2.0, 3.0, 4.0];
        let result = line(&x, &y).x_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "x",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_line_log_y_zero_value() {
        let x = vec![1.0, 2.0, 3.0, 4.0];
        let y = vec![0.0, 1.0, 2.0, 3.0];
        let result = line(&x, &y).y_scale(ScaleType::Log).build();
        assert!(matches!(
            result,
            Err(ChartError::InvalidData {
                field: "y",
                reason: "contains non-positive values for log scale"
            })
        ));
    }

    #[test]
    fn test_line_log_scale_with_curve() {
        let x = vec![10.0, 100.0, 1000.0];
        let y = vec![1.0, 2.0, 3.0];
        let result = line(&x, &y)
            .title("Log Scale Line")
            .x_scale(ScaleType::Log)
            .curve(CurveType::Linear)
            .show_points(true)
            .build();
        result.unwrap();
    }

    // ============================================================================
    // Range Clipping Tests
    // ============================================================================

    #[test]
    fn test_line_x_range() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let result = line(&x, &y).x_range(2.0, 4.0).build();
        result.unwrap();
    }

    #[test]
    fn test_line_y_range() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let result = line(&x, &y).y_range(15.0, 45.0).build();
        result.unwrap();
    }

    #[test]
    fn test_line_both_ranges() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let result = line(&x, &y).x_range(1.5, 4.5).y_range(15.0, 45.0).build();
        result.unwrap();
    }

    #[test]
    fn test_line_x_range_with_log_scale() {
        let x = vec![10.0, 100.0, 1000.0, 10000.0];
        let y = vec![1.0, 2.0, 3.0, 4.0];
        let result = line(&x, &y)
            .x_scale(ScaleType::Log)
            .x_range(50.0, 5000.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_y_range_with_log_scale() {
        let x = vec![1.0, 2.0, 3.0, 4.0];
        let y = vec![10.0, 100.0, 1000.0, 10000.0];
        let result = line(&x, &y)
            .y_scale(ScaleType::Log)
            .y_range(50.0, 5000.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_with_title_and_labels() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let result = line(&x, &y)
            .title("Range Test")
            .x_label("X Axis")
            .y_label("Y Axis")
            .x_range(1.0, 5.0)
            .y_range(10.0, 50.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_outside_data() {
        // Range extends beyond data - should still work (shows empty space)
        let x = vec![2.0, 3.0, 4.0];
        let y = vec![20.0, 30.0, 40.0];
        let result = line(&x, &y).x_range(0.0, 10.0).y_range(0.0, 100.0).build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_narrower_than_data() {
        // Range is narrower than data - clips some data points visually
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        let y = vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        let result = line(&x, &y).x_range(3.0, 7.0).y_range(3.0, 7.0).build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_with_multiple_series() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y1 = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let y2 = vec![5.0, 15.0, 25.0, 35.0, 45.0];
        let result = line(&x, &y1)
            .label("Series 1")
            .add_series(&y2, Some("Series 2"), 0xff7f0e, 2.0, 1.0)
            .x_range(1.5, 4.5)
            .y_range(10.0, 45.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_multiple_series_auto_domain() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y1 = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let y2 = vec![5.0, 15.0, 25.0, 35.0, 45.0];
        let result = line(&x, &y1)
            .label("Series 1")
            .add_series(&y2, Some("Series 2"), 0xff7f0e, 2.0, 1.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_secondary_axis_auto_domain() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y1 = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let y2 = vec![500.0, 600.0, 700.0, 800.0, 900.0];
        let result = line(&x, &y1)
            .label("Primary")
            .add_series_y2(&y2, Some("Secondary"), 0xff7f0e, 2.0, 1.0)
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_negative_values() {
        let x = vec![-5.0, -2.0, 0.0, 2.0, 5.0];
        let y = vec![-10.0, -5.0, 0.0, 5.0, 10.0];
        let result = line(&x, &y).x_range(-3.0, 3.0).y_range(-8.0, 8.0).build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_frequency_response_use_case() {
        // Typical audio frequency response display: 20 Hz to 20 kHz on log scale
        let x: Vec<f64> = (1..=100)
            .map(|i| 20.0 * (1000.0_f64).powf(f64::from(i) / 100.0))
            .collect();
        let y: Vec<f64> = x.iter().map(|_| 0.0).collect(); // flat response
        let result = line(&x, &y)
            .x_scale(ScaleType::Log)
            .x_range(20.0, 20000.0)
            .y_range(-20.0, 20.0)
            .title("Frequency Response")
            .x_label("Frequency (Hz)")
            .y_label("dB")
            .build();
        result.unwrap();
    }

    #[test]
    fn test_line_range_reversal_rejected() {
        let x = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let y = vec![10.0, 20.0, 30.0, 40.0, 50.0];
        let result = line(&x, &y).x_range(100.0, 10.0).build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_line_log_scale_negative_range_rejected() {
        let x = vec![10.0, 100.0, 1000.0];
        let y = vec![1.0, 2.0, 3.0];
        let result = line(&x, &y)
            .x_scale(ScaleType::Log)
            .x_range(-10.0, 100.0)
            .build();
        assert!(matches!(result, Err(ChartError::InvalidData { .. })));
    }

    #[test]
    fn test_line_responsive_size_defaults_and_fixed_opt_in() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 5.0];

        crate::assert_default_chart_size(line(&x, &y).chart_size);
        crate::assert_fixed_chart_size(line(&x, &y).size(420.0, 240.0).chart_size, 420.0, 240.0);
        crate::assert_fill_chart_size(
            line(&x, &y)
                .size(420.0, 240.0)
                .fill()
                .min_size(300.0, 180.0)
                .aspect_ratio(1.75)
                .chart_size,
            300.0,
            180.0,
            Some(1.75),
        );
    }

    #[test]
    fn test_line_data_shared_via_arc_on_clone() {
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![2.0, 3.0, 5.0];
        let y2 = vec![5.0, 4.0, 3.0];
        let chart = line(&x, &y)
            .add_series(&y2, Some("Series 2"), 0xff7f0e, 2.0, 1.0)
            .add_series_with_x(
                &[0.0, 1.0, 2.0],
                &[1.0, 1.0, 1.0],
                Some("Custom X"),
                0x00ff00,
                1.0,
                1.0,
            );
        let cloned = chart.clone();

        assert!(Arc::ptr_eq(&chart.x, &cloned.x));
        assert!(Arc::ptr_eq(&chart.y, &cloned.y));
        assert!(Arc::ptr_eq(&chart.series[0].y, &cloned.series[0].y));
        assert!(Arc::ptr_eq(
            chart.series[1].x.as_ref().unwrap(),
            cloned.series[1].x.as_ref().unwrap()
        ));
    }
}
