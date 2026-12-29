//! Acoustic, vibro-acoustic, and rotating-machine multi-panel charts on `gpui-px` (Layer C12–C13).
//!
//! Provides:
//! - [`BodePlot`]: stacked 3-row (`|H|` dB + Phase + Group Delay) with `1/f` audibility overlay and synced [`SimulationCursor`](crate::interaction::SimulationCursor) hairline.
//! - [`CsdWaterfallChart`] & [`WaveletDecayChart`]: Cumulative Spectral Decay waterfall slices and Morlet wavelet scalograms.
//! - [`CampbellDiagram`]: RPM vs frequency amplitude spectrogram with $f = k \cdot \text{RPM}/60$ order lines.
//! - [`MultiTierOverlay`]: `Tier S` / `Tier R` / `Tier C` + measured overlay paired with a $\Delta\text{dB}$ corridor subplot.

// Rust guideline compliant 2026-10-09

use crate::error::ChartError;
use crate::interaction::SimulationCursor;
#[cfg(feature = "gpui")]
use crate::{
    ChartAccessibilitySummary, ChartAnnotation, ColorScale, ScaleType, StaticSvgOptions, contour,
    extent_padded, finite_range, finite_range_owned, format_range, format_scale, heatmap, isoline,
    line, validate_data_array, validate_dimensions, validate_grid_dimensions,
    validate_scale_values,
};
#[cfg(feature = "gpui")]
use d3rs::contour::ContourGenerator;
#[cfg(feature = "gpui")]
use d3rs::shape::{ContourConfig, HeatmapData, render_contour_bands, render_heatmap};
#[cfg(feature = "gpui")]
use gpui::{
    AnyElement, Bounds, Div, IntoElement, MouseButton, Pixels, div, fill, point, prelude::*, px,
    rgb, size,
};
use std::cell::RefCell;
use std::f64::consts::PI;
use std::fmt;
#[cfg(feature = "gpui")]
use std::fmt::Write as _;
use std::rc::Rc;

#[cfg(feature = "gpui")]
fn non_empty_title(title: &str) -> Option<String> {
    (!title.trim().is_empty()).then(|| title.to_string())
}

#[cfg(feature = "gpui")]
fn strip_svg_wrapper(svg: &str) -> &str {
    let body = svg
        .strip_prefix("<svg ")
        .and_then(|rest| rest.split_once(">\n"))
        .map_or(svg, |(_, rest)| rest);
    body.strip_suffix("</svg>\n")
        .or_else(|| body.strip_suffix("</svg>"))
        .unwrap_or(body)
}

#[cfg(feature = "gpui")]
fn subchart_svg_options(
    options: StaticSvgOptions,
    row_height: f32,
    is_top: bool,
    is_bottom: bool,
) -> StaticSvgOptions {
    let mut sub = StaticSvgOptions {
        width: options.width,
        height: row_height,
        background: None,
        margin_top: if is_top {
            options.margin_top
        } else {
            options.margin_top.min(14.0)
        },
        margin_bottom: if is_bottom {
            options.margin_bottom
        } else {
            options.margin_bottom.min(20.0)
        },
        ..options
    };
    let vertical_budget = (row_height - 16.0).max(0.0);
    let sum = sub.margin_top + sub.margin_bottom;
    if sum > vertical_budget && sum > 0.0 {
        let scale = vertical_budget / sum;
        sub.margin_top *= scale;
        sub.margin_bottom *= scale;
    }
    sub
}

/// Unwrap wrapped phase (radians) and return degrees.
#[must_use]
pub fn unwrap_phase_deg(phase_rad: &[f64]) -> Vec<f64> {
    if phase_rad.is_empty() {
        return Vec::new();
    }
    let mut unwrapped = Vec::with_capacity(phase_rad.len());
    let mut prev = phase_rad[0];
    let mut offset = 0.0_f64;
    unwrapped.push(prev.to_degrees());
    for &p in &phase_rad[1..] {
        if !p.is_finite() {
            unwrapped.push(p.to_degrees());
            continue;
        }
        if prev.is_finite() {
            let mut diff = p - prev;
            if diff.is_finite() {
                if diff.abs() > 64.0 * PI {
                    let turns = (diff / (2.0 * PI)).trunc();
                    diff -= turns * 2.0 * PI;
                    offset -= turns * 2.0 * PI;
                }
                while diff > PI {
                    diff -= 2.0 * PI;
                    offset -= 2.0 * PI;
                }
                while diff < -PI {
                    diff += 2.0 * PI;
                    offset += 2.0 * PI;
                }
            }
        }
        prev = p;
        unwrapped.push((p + offset).to_degrees());
    }
    unwrapped
}

/// Compute group delay `tau_g(f) = -1/(2*pi) * d(phi)/df` in milliseconds from unwrapped phase (deg).
#[must_use]
pub fn compute_group_delay_ms(frequencies_hz: &[f64], unwrapped_phase_deg: &[f64]) -> Vec<f64> {
    let n = frequencies_hz.len().min(unwrapped_phase_deg.len());
    if n < 2 {
        return vec![0.0; n];
    }
    let mut gd = Vec::with_capacity(n);
    for i in 0..n {
        let (lo, hi) = if i == 0 {
            (0, 1)
        } else if i + 1 == n {
            (n - 2, n - 1)
        } else {
            (i - 1, i + 1)
        };
        let df = (frequencies_hz[hi] - frequencies_hz[lo]).max(1.0e-12);
        let dphi_rad = (unwrapped_phase_deg[hi] - unwrapped_phase_deg[lo]).to_radians();
        gd.push((-dphi_rad / (2.0 * PI * df)) * 1_000.0);
    }
    gd
}

/// Compute Blauert-Laws / 1/f group-delay audibility threshold curve in ms ($\approx \max(1.0, 500.0 / f)$).
#[must_use]
pub fn group_delay_audibility_threshold_ms(frequencies_hz: &[f64]) -> Vec<f64> {
    frequencies_hz
        .iter()
        .map(|&f| (500.0 / f.max(10.0)).max(1.0))
        .collect()
}

/// Stacked 3-row Bode chart specification (`|H|`, Phase, Group Delay) sharing a log frequency axis.
#[derive(Clone)]
pub struct BodePlot {
    /// Frequency axis in Hz (strictly positive).
    pub frequencies_hz: Vec<f64>,
    /// Magnitude response in dB (SPL or dB re 1 V).
    pub magnitude_db: Vec<f64>,
    /// Phase response in degrees (wrapped or unwrapped).
    pub phase_deg: Vec<f64>,
    /// Group delay in milliseconds (automatically computed if omitted).
    pub group_delay_ms: Vec<f64>,
    /// Optional chart title.
    pub title: String,
    /// Optional magnitude label (default `"Magnitude (dB)"`).
    pub mag_label: String,
    /// Whether to draw the `1/f` group-delay audibility threshold curve.
    pub show_audibility_threshold: bool,
    /// Shared cursor whose `frequency_hz` draws synced vertical hairlines across all 3 rows.
    pub cursor: Option<SimulationCursor>,
    /// Optional callback invoked when the user clicks or drags the frequency hairline.
    #[cfg(feature = "gpui")]
    #[allow(
        clippy::type_complexity,
        reason = "optional GPUI frequency cursor callback"
    )]
    pub on_cursor_change: Option<Rc<dyn Fn(f64, &mut gpui::Window, &mut gpui::App)>>,
}

impl fmt::Debug for BodePlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BodePlot")
            .field("title", &self.title)
            .field("frequencies_hz_len", &self.frequencies_hz.len())
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

/// Maps a horizontal pointer coordinate inside a log-frequency plot to Hz.
#[must_use]
pub fn map_bode_x_to_frequency_hz(
    x_px: f32,
    bounds_origin_x: f32,
    bounds_width: f32,
    f_min: f64,
    f_max: f64,
) -> Option<f64> {
    if !f_min.is_finite() || !f_max.is_finite() || f_min <= 0.0 || f_max <= f_min {
        return None;
    }
    let left_margin = 60.0_f32;
    let right_margin = 20.0_f32;
    let plot_w = (bounds_width - left_margin - right_margin).max(16.0);
    let t = f64::from(((x_px - bounds_origin_x - left_margin) / plot_w).clamp(0.0, 1.0));
    Some(f_min * (f_max / f_min).powf(t))
}

impl BodePlot {
    /// Construct a stacked 3-row Bode plot from complex/unwrapped sweep data.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        frequencies_hz: Vec<f64>,
        magnitude_db: Vec<f64>,
        phase_rad: &[f64],
    ) -> Self {
        let phase_deg = unwrap_phase_deg(phase_rad);
        let group_delay_ms = compute_group_delay_ms(&frequencies_hz, &phase_deg);
        Self {
            frequencies_hz,
            magnitude_db,
            phase_deg,
            group_delay_ms,
            title: title.into(),
            mag_label: "Magnitude (dB)".into(),
            show_audibility_threshold: true,
            cursor: None,
            #[cfg(feature = "gpui")]
            on_cursor_change: None,
        }
    }

    /// Attach a synchronized [`SimulationCursor`] hairline.
    #[must_use]
    pub fn with_cursor(mut self, cursor: SimulationCursor) -> Self {
        self.cursor = Some(cursor);
        self
    }

    /// Attach an interactive pointer click/drag callback updating frequency in Hz.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn on_cursor_change(
        mut self,
        cb: impl Fn(f64, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.on_cursor_change = Some(Rc::new(cb));
        self
    }

    /// Render the 3 stacked synchronized plots (`|H|`, Phase, Group Delay).
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if data arrays are empty, mismatched, or contain invalid log frequencies.
    #[cfg(feature = "gpui")]
    pub fn build(&self, width: f32, total_height: f32) -> Result<AnyElement, ChartError> {
        let row_h = ((total_height - 24.0) / 3.0).max(90.0);
        let hairline: Vec<ChartAnnotation> = self
            .cursor
            .as_ref()
            .and_then(|c| c.frequency_hz)
            .filter(|&f| f > 0.0)
            .map_or_default(|f| vec![ChartAnnotation::vline("cursor-f", format!("{f:.0} Hz"), f)]);

        let mut mag_chart = line(&self.frequencies_hz, &self.magnitude_db)
            .title(self.title.clone())
            .label(&self.mag_label)
            .x_scale(ScaleType::Log)
            .y_label(self.mag_label.clone())
            .size(width, row_h);
        let mut phase_chart = line(&self.frequencies_hz, &self.phase_deg)
            .label("Phase")
            .color(0xe5a66b)
            .x_scale(ScaleType::Log)
            .y_label("Phase (deg)")
            .size(width, row_h);
        let mut gd_chart = line(&self.frequencies_hz, &self.group_delay_ms)
            .label("Group delay")
            .color(0x71b8e4)
            .x_scale(ScaleType::Log)
            .x_label("Frequency (Hz)")
            .y_label("Group delay (ms)")
            .size(width, row_h);

        if self.show_audibility_threshold {
            let thresh = group_delay_audibility_threshold_ms(&self.frequencies_hz);
            gd_chart = gd_chart.add_series(&thresh, Some("1/f threshold"), 0xf18d9e, 1.5, 0.75);
        }
        if !hairline.is_empty() {
            mag_chart = mag_chart.annotations(hairline.clone());
            phase_chart = phase_chart.annotations(hairline.clone());
            gd_chart = gd_chart.annotations(hairline);
        }

        let mag_el = mag_chart.build()?;
        let phase_el = phase_chart.build()?;
        let gd_el = gd_chart.build()?;
        let stack = div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(mag_el)
            .child(phase_el)
            .child(gd_el);

        if let Some(cb) = &self.on_cursor_change {
            let f_min = self
                .frequencies_hz
                .iter()
                .copied()
                .filter(|f| f.is_finite() && *f > 0.0)
                .fold(f64::INFINITY, f64::min);
            let f_max = self
                .frequencies_hz
                .iter()
                .copied()
                .filter(|f| f.is_finite() && *f > 0.0)
                .fold(0.0_f64, f64::max);
            let bounds_slot = Rc::new(RefCell::new(None::<Bounds<Pixels>>));
            let bounds_paint = Rc::clone(&bounds_slot);
            let bounds_down = Rc::clone(&bounds_slot);
            let bounds_move = Rc::clone(&bounds_slot);
            let cb_down = Rc::clone(cb);
            let cb_move = Rc::clone(cb);
            return Ok(div()
                .relative()
                .w(px(width))
                .child(stack)
                .child(
                    gpui::canvas(
                        move |bounds, _, _| {
                            *bounds_paint.borrow_mut() = Some(bounds);
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    if let Some(b) = *bounds_down.borrow()
                        && let Some(freq) = map_bode_x_to_frequency_hz(
                            f32::from(ev.position.x),
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f_min,
                            f_max,
                        )
                    {
                        cb_down(freq, window, cx);
                    }
                })
                .on_mouse_move(move |ev, window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left)
                        && let Some(b) = *bounds_move.borrow()
                        && let Some(freq) = map_bode_x_to_frequency_hz(
                            f32::from(ev.position.x),
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f_min,
                            f_max,
                        )
                    {
                        cb_move(freq, window, cx);
                    }
                })
                .into_any_element());
        }
        Ok(stack.into_any_element())
    }

    /// Export this 3-row Bode plot as deterministic SVG using default options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if data arrays are empty, mismatched, or contain invalid log frequencies.
    #[cfg(feature = "gpui")]
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(StaticSvgOptions::default())
    }

    /// Export this 3-row Bode plot as deterministic SVG with explicit export options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if data arrays or viewport dimensions are invalid.
    #[cfg(feature = "gpui")]
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        validate_dimensions(options.width, options.height)?;
        crate::static_export::validate_plot_area(options)?;
        let _ = crate::static_export::StaticLayout::new(options)?;

        let row_gap = if options.height > 48.0 { 6.0 } else { 0.0 };
        let row_h = ((options.height - 2.0 * row_gap) / 3.0).max(1.0);
        let hairline: Vec<ChartAnnotation> = self
            .cursor
            .as_ref()
            .and_then(|c| c.frequency_hz)
            .filter(|&f| f.is_finite() && f > 0.0)
            .map_or_default(|f| vec![ChartAnnotation::vline("cursor-f", format!("{f:.0} Hz"), f)]);

        let mut mag_chart = line(&self.frequencies_hz, &self.magnitude_db)
            .title(self.title.clone())
            .label(&self.mag_label)
            .x_scale(ScaleType::Log)
            .y_label(self.mag_label.clone())
            .size(options.width, row_h);
        let mut phase_chart = line(&self.frequencies_hz, &self.phase_deg)
            .label("Phase")
            .color(0xe5a66b)
            .x_scale(ScaleType::Log)
            .y_label("Phase (deg)")
            .size(options.width, row_h);
        let mut gd_chart = line(&self.frequencies_hz, &self.group_delay_ms)
            .label("Group delay")
            .color(0x71b8e4)
            .x_scale(ScaleType::Log)
            .x_label("Frequency (Hz)")
            .y_label("Group delay (ms)")
            .size(options.width, row_h);

        if self.show_audibility_threshold {
            let thresh = group_delay_audibility_threshold_ms(&self.frequencies_hz);
            gd_chart = gd_chart.add_series(&thresh, Some("1/f threshold"), 0xf18d9e, 1.5, 0.75);
        }
        if !hairline.is_empty() {
            mag_chart = mag_chart.annotations(hairline.clone());
            phase_chart = phase_chart.annotations(hairline.clone());
            gd_chart = gd_chart.annotations(hairline);
        }

        let mag_svg = mag_chart.to_svg_with_options(subchart_svg_options(
            options, row_h, true, false,
        ))?;
        let phase_svg = phase_chart.to_svg_with_options(subchart_svg_options(
            options, row_h, false, false,
        ))?;
        let gd_svg = gd_chart.to_svg_with_options(subchart_svg_options(
            options, row_h, false, true,
        ))?;

        let mut svg = crate::static_export::svg_header(options);
        for (row_idx, row_svg) in [&mag_svg, &phase_svg, &gd_svg].into_iter().enumerate() {
            let y_offset = row_idx as f32 * (row_h + row_gap);
            let _ = writeln!(
                svg,
                "<g class=\"gpui-px-bode-row\" data-row=\"{row_idx}\" transform=\"translate(0,{y_offset:.2})\">"
            );
            svg.push_str(strip_svg_wrapper(row_svg));
            svg.push_str("</g>\n");
        }
        svg.push_str("</svg>\n");
        Ok(svg)
    }

    /// Return a machine-readable and screen-reader-friendly accessibility summary.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let title = non_empty_title(&self.title);
        let name = title.as_deref().unwrap_or("Bode plot");
        let x_range = finite_range(&self.frequencies_hz);
        let y_range = finite_range(&self.magnitude_db);
        let value_range = finite_range_owned(
            self.magnitude_db
                .iter()
                .chain(&self.phase_deg)
                .chain(&self.group_delay_ms)
                .copied(),
        );
        let mut series_labels = vec![
            self.mag_label.clone(),
            "Phase (deg)".to_string(),
            "Group delay (ms)".to_string(),
        ];
        if self.show_audibility_threshold {
            series_labels.push("1/f threshold".to_string());
        }
        let series_count = series_labels.len();
        let datum_count = self.magnitude_db.len()
            + self.phase_deg.len()
            + self.group_delay_ms.len()
            + if self.show_audibility_threshold {
                self.frequencies_hz.len()
            } else {
                0
            };
        let description = format!(
            "{name}: 3-panel Bode plot (magnitude, phase, group delay) with {} frequency bins across {} series. {}, {}. X scale {}, Y scale {}.",
            self.frequencies_hz.len(),
            series_count,
            format_range("Frequency", x_range),
            format_range("Magnitude", y_range),
            format_scale(ScaleType::Log),
            format_scale(ScaleType::Linear),
        );

        ChartAccessibilitySummary {
            chart_type: "bode",
            title,
            series_count,
            datum_count,
            x_range,
            y_range,
            value_range,
            x_scale: Some(ScaleType::Log),
            y_scale: Some(ScaleType::Linear),
            series_labels,
            description,
        }
    }
}

/// Interactive Cumulative Spectral Decay (CSD) waterfall slices view (Layer C12).
#[derive(Debug, Clone)]
pub struct CsdWaterfallChart {
    /// Frequency bins in Hz.
    pub frequencies_hz: Vec<f64>,
    /// Decay slice timestamps in ms (`t_0, t_1, ...`).
    pub slice_times_ms: Vec<f64>,
    /// Magnitudes in dB (`slices[slice_idx][freq_idx]`).
    pub slices_db: Vec<Vec<f64>>,
    /// Chart title.
    pub title: String,
    /// Optional cursor scrubbing frequency / time slices.
    pub cursor: Option<SimulationCursor>,
}

impl CsdWaterfallChart {
    /// Render overlaid time-decay waterfall ridges with optional synced cursor hairline.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if `frequencies_hz` or `slices_db` are empty or mismatched.
    #[cfg(feature = "gpui")]
    pub fn build(&self, width: f32, height: f32) -> Result<AnyElement, ChartError> {
        let Some(first) = self.slices_db.first() else {
            return Err(ChartError::EmptyData { field: "slices_db" });
        };
        let palette = [0x4fc3f7, 0x81c784, 0xffd54f, 0xff8a65, 0xe57373, 0xba68c8];
        let label0 = self
            .slice_times_ms
            .first()
            .map_or_else(|| "0 ms".into(), |t| format!("{t:.1} ms"));
        let mut chart = line(&self.frequencies_hz, first)
            .title(self.title.clone())
            .label(label0)
            .color(palette[0])
            .x_scale(ScaleType::Log)
            .x_label("Frequency (Hz)")
            .y_label("Decay Level (dB)")
            .size(width, height);
        for (i, slice) in self.slices_db.iter().enumerate().skip(1) {
            let label = self
                .slice_times_ms
                .get(i)
                .map_or_else(|| format!("Slice {i}"), |t| format!("{t:.1} ms"));
            chart = chart.add_series(slice, Some(&label), palette[i % palette.len()], 1.6, 0.85);
        }
        if let Some(f) = self.cursor.as_ref().and_then(|c| c.frequency_hz).filter(|&v| v > 0.0) {
            chart = chart.annotations(vec![ChartAnnotation::vline(
                "csd-cursor",
                format!("{f:.0} Hz"),
                f,
            )]);
        }
        Ok(chart.build()?.into_any_element())
    }

    /// Export this CSD waterfall chart as deterministic SVG using default options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if `frequencies_hz` or `slices_db` are empty, mismatched, or contain invalid log frequencies.
    #[cfg(feature = "gpui")]
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(StaticSvgOptions::default())
    }

    /// Export this CSD waterfall chart as deterministic SVG with explicit export options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if data arrays or viewport dimensions are invalid.
    #[cfg(feature = "gpui")]
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        let Some(first) = self.slices_db.first() else {
            return Err(ChartError::EmptyData { field: "slices_db" });
        };
        let palette = [0x4fc3f7, 0x81c784, 0xffd54f, 0xff8a65, 0xe57373, 0xba68c8];
        let label0 = self
            .slice_times_ms
            .first()
            .map_or_else(|| "0 ms".into(), |t| format!("{t:.1} ms"));
        let mut chart = line(&self.frequencies_hz, first)
            .title(self.title.clone())
            .label(label0)
            .color(palette[0])
            .x_scale(ScaleType::Log)
            .x_label("Frequency (Hz)")
            .y_label("Decay Level (dB)")
            .size(options.width, options.height);
        for (i, slice) in self.slices_db.iter().enumerate().skip(1) {
            let label = self
                .slice_times_ms
                .get(i)
                .map_or_else(|| format!("Slice {i}"), |t| format!("{t:.1} ms"));
            chart = chart.add_series(slice, Some(&label), palette[i % palette.len()], 1.6, 0.85);
        }
        if let Some(f) = self
            .cursor
            .as_ref()
            .and_then(|c| c.frequency_hz)
            .filter(|&v| v.is_finite() && v > 0.0)
        {
            chart = chart.annotations(vec![ChartAnnotation::vline(
                "csd-cursor",
                format!("{f:.0} Hz"),
                f,
            )]);
        }
        chart.to_svg_with_options(options)
    }

    /// Return a machine-readable and screen-reader-friendly accessibility summary.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let title = non_empty_title(&self.title);
        let name = title.as_deref().unwrap_or("CSD waterfall chart");
        let x_range = finite_range(&self.frequencies_hz);
        let y_range = finite_range_owned(self.slices_db.iter().flat_map(|s| s.iter().copied()));
        let series_labels: Vec<String> = (0..self.slices_db.len())
            .map(|i| {
                self.slice_times_ms
                    .get(i)
                    .map_or_else(|| format!("Slice {i}"), |t| format!("{t:.1} ms"))
            })
            .collect();
        let series_count = self.slices_db.len();
        let datum_count = self.slices_db.iter().map(Vec::len).sum();
        let description = format!(
            "{name}: cumulative spectral decay waterfall with {series_count} time slices and {datum_count} total points. {}, {}. X scale {}, Y scale {}.",
            format_range("Frequency", x_range),
            format_range("Decay level", y_range),
            format_scale(ScaleType::Log),
            format_scale(ScaleType::Linear),
        );

        ChartAccessibilitySummary {
            chart_type: "csd-waterfall",
            title,
            series_count,
            datum_count,
            x_range,
            y_range,
            value_range: y_range,
            x_scale: Some(ScaleType::Log),
            y_scale: Some(ScaleType::Linear),
            series_labels,
            description,
        }
    }
}

/// Interactive Morlet wavelet decay scalogram chart (`time_ms` x `freq_hz`) (Layer C12).
#[derive(Debug, Clone)]
pub struct WaveletDecayChart {
    /// Time bins in ms.
    pub times_ms: Vec<f64>,
    /// Center frequencies in Hz.
    pub frequencies_hz: Vec<f64>,
    /// Row-major grid `mags_db[freq_idx * times_ms.len() + time_idx]`.
    pub mags_db: Vec<f64>,
    /// Chart title.
    pub title: String,
}

impl WaveletDecayChart {
    /// Render the Morlet wavelet scalogram heatmap.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on mismatched grid dimensions.
    #[cfg(feature = "gpui")]
    pub fn build(&self, width: f32, height: f32) -> Result<AnyElement, ChartError> {
        heatmap(
            &self.mags_db,
            self.times_ms.len(),
            self.frequencies_hz.len(),
        )
        .x(&self.times_ms)
        .y(&self.frequencies_hz)
        .y_scale(ScaleType::Log)
        .color_scale(crate::ColorScale::Inferno)
        .show_colorbar(true)
        .title(self.title.clone())
        .x_label("Time (ms)")
        .y_label("Frequency (Hz)")
        .size(width, height)
        .build()
        .map(IntoElement::into_any_element)
    }

    /// Export this wavelet decay scalogram as deterministic SVG using default options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on empty or mismatched grid dimensions or invalid log frequencies.
    #[cfg(feature = "gpui")]
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(StaticSvgOptions::default())
    }

    /// Export this wavelet decay scalogram as deterministic SVG with explicit export options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on invalid data, grid dimensions, or viewport dimensions.
    #[cfg(feature = "gpui")]
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        heatmap(
            &self.mags_db,
            self.times_ms.len(),
            self.frequencies_hz.len(),
        )
        .x(&self.times_ms)
        .y(&self.frequencies_hz)
        .y_scale(ScaleType::Log)
        .color_scale(ColorScale::Inferno)
        .show_colorbar(true)
        .title(self.title.clone())
        .x_label("Time (ms)")
        .y_label("Frequency (Hz)")
        .size(options.width, options.height)
        .to_svg_with_options(options)
    }

    /// Return a machine-readable and screen-reader-friendly accessibility summary.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let title = non_empty_title(&self.title);
        let name = title.as_deref().unwrap_or("Wavelet decay scalogram");
        let x_range = finite_range(&self.times_ms);
        let y_range = finite_range(&self.frequencies_hz);
        let value_range = finite_range(&self.mags_db);
        let description = format!(
            "{name}: Morlet wavelet decay scalogram with {} time bins by {} frequency bins ({} cells). {}, {}, {}. X scale {}, Y scale {}.",
            self.times_ms.len(),
            self.frequencies_hz.len(),
            self.mags_db.len(),
            format_range("Time", x_range),
            format_range("Frequency", y_range),
            format_range("Magnitude", value_range),
            format_scale(ScaleType::Linear),
            format_scale(ScaleType::Log),
        );

        ChartAccessibilitySummary {
            chart_type: "wavelet-decay",
            title,
            series_count: 1,
            datum_count: self.mags_db.len(),
            x_range,
            y_range,
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Log),
            series_labels: vec!["Wavelet magnitude (dB)".to_string()],
            description,
        }
    }
}

/// Campbell / order-tracking spectrogram (`RPM` vs `Frequency`) with $f = k \cdot \text{RPM}/60$ rays (Layer C13).
#[derive(Debug, Clone)]
pub struct CampbellDiagram {
    /// Rotational speeds in RPM (ascending).
    pub rpms: Vec<f64>,
    /// Acoustic/vibration frequency bins in Hz (ascending).
    pub frequencies_hz: Vec<f64>,
    /// Row-major response amplitudes (`mags_db[freq_idx * rpms.len() + rpm_idx]`).
    pub mags_db: Vec<f64>,
    /// Harmonic orders $k$ to highlight in the legend/metadata (e.g., `[1.0, 6.0, 12.0, 24.0]`).
    pub order_lines: Vec<f64>,
    /// Optional chart title.
    pub title: String,
    /// Active cursor RPM/frequency metadata.
    pub cursor: Option<SimulationCursor>,
}

impl CampbellDiagram {
    /// Compute expected frequency `k * rpm / 60.0` for order `k` at `rpm`.
    #[must_use]
    pub fn order_frequency_hz(order: f64, rpm: f64) -> f64 {
        order * rpm / 60.0
    }

    /// Render the Campbell RPM-frequency spectrogram with order readout summary.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on mismatched RPM/frequency grid dimensions.
    #[cfg(feature = "gpui")]
    pub fn build(&self, width: f32, height: f32) -> Result<AnyElement, ChartError> {
        let map = heatmap(&self.mags_db, self.rpms.len(), self.frequencies_hz.len())
            .x(&self.rpms)
            .y(&self.frequencies_hz)
            .color_scale(crate::ColorScale::Turbo)
            .show_colorbar(true)
            .title(self.title.clone())
            .x_label("Rotor speed (RPM)")
            .y_label("Frequency (Hz)")
            .size(width, (height - 20.0).max(120.0))
            .build()?;

        let order_summary = self.cursor.as_ref().and_then(|c| c.rpm).map_or_else(
            || {
                let tags: Vec<String> = self
                    .order_lines
                    .iter()
                    .map(|k| format!("{k}x"))
                    .collect();
                format!("Tracked orders: {}", tags.join(", "))
            },
            |rpm| {
                let tags: Vec<String> = self
                    .order_lines
                    .iter()
                    .map(|&k| format!("{k}x: {:.1} Hz", Self::order_frequency_hz(k, rpm)))
                    .collect();
                format!("Orders @ {rpm:.0} RPM -> {}", tags.join(" · "))
            },
        );

        Ok(div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(map)
            .child(div().text_xs().text_color(rgb(0x9fb0c0)).child(order_summary))
            .into_any_element())
    }

    /// Export this Campbell diagram as deterministic SVG using default options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on empty or mismatched RPM/frequency grid dimensions.
    #[cfg(feature = "gpui")]
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(StaticSvgOptions::default())
    }

    /// Export this Campbell diagram as deterministic SVG with explicit export options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on invalid data, grid dimensions, or viewport dimensions.
    #[cfg(feature = "gpui")]
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        let mut svg = heatmap(&self.mags_db, self.rpms.len(), self.frequencies_hz.len())
            .x(&self.rpms)
            .y(&self.frequencies_hz)
            .color_scale(ColorScale::Turbo)
            .show_colorbar(true)
            .title(self.title.clone())
            .x_label("Rotor speed (RPM)")
            .y_label("Frequency (Hz)")
            .size(options.width, options.height)
            .to_svg_with_options(options)?;

        let mut layout_options = options;
        layout_options.margin_right +=
            crate::static_export::colorbar_margin_right(extent_padded(&self.mags_db, 0.0));
        let layout = crate::static_export::StaticLayout::new(layout_options)?;
        let x_domain = extent_padded(&self.rpms, 0.0);
        let y_domain = extent_padded(&self.frequencies_hz, 0.0);
        let x_span = (x_domain.1 - x_domain.0).max(f64::EPSILON);
        let y_span = (y_domain.1 - y_domain.0).max(f64::EPSILON);

        let mut overlay = String::from("<g class=\"gpui-px-campbell-orders\">\n");
        for &order in &self.order_lines {
            if !order.is_finite() || order <= 0.0 {
                continue;
            }
            let r_start = (y_domain.0 * 60.0 / order).max(x_domain.0);
            let r_end = (y_domain.1 * 60.0 / order).min(x_domain.1);
            if r_end <= r_start {
                continue;
            }
            let f_start = Self::order_frequency_hz(order, r_start);
            let f_end = Self::order_frequency_hz(order, r_end);
            let x1 = layout.left + ((r_start - x_domain.0) / x_span) as f32 * layout.width;
            let x2 = layout.left + ((r_end - x_domain.0) / x_span) as f32 * layout.width;
            let plot_height = layout.bottom - layout.top;
            let y1 = layout.bottom - ((f_start - y_domain.0) / y_span) as f32 * plot_height;
            let y2 = layout.bottom - ((f_end - y_domain.0) / y_span) as f32 * plot_height;
            let _ = writeln!(
                overlay,
                "<line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\" stroke=\"#f5f5f5\" stroke-width=\"1.5\" stroke-dasharray=\"4 3\" opacity=\"0.85\"><title>{order}x order</title></line>"
            );
        }
        overlay.push_str("</g>\n</svg>\n");

        if let Some(pos) = svg.rfind("</svg>") {
            svg.replace_range(pos.., &overlay);
        }
        Ok(svg)
    }

    /// Return a machine-readable and screen-reader-friendly accessibility summary.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let title = non_empty_title(&self.title);
        let name = title.as_deref().unwrap_or("Campbell diagram");
        let x_range = finite_range(&self.rpms);
        let y_range = finite_range(&self.frequencies_hz);
        let value_range = finite_range(&self.mags_db);
        let mut series_labels = vec!["Amplitude (dB)".to_string()];
        series_labels.extend(self.order_lines.iter().map(|k| format!("{k}x order")));
        let series_count = series_labels.len();
        let description = format!(
            "{name}: Campbell spectrogram with {} RPM bins by {} frequency bins and {} tracked harmonic orders. {}, {}, {}. X scale {}, Y scale {}.",
            self.rpms.len(),
            self.frequencies_hz.len(),
            self.order_lines.len(),
            format_range("RPM", x_range),
            format_range("Frequency", y_range),
            format_range("Amplitude", value_range),
            format_scale(ScaleType::Linear),
            format_scale(ScaleType::Linear),
        );

        ChartAccessibilitySummary {
            chart_type: "campbell",
            title,
            series_count,
            datum_count: self.mags_db.len(),
            x_range,
            y_range,
            value_range,
            x_scale: Some(ScaleType::Linear),
            y_scale: Some(ScaleType::Linear),
            series_labels,
            description,
        }
    }
}

/// Multi-tier solver validation overlay (`Tier S`, `Tier R`, `Tier C`, `Measured`) with $\Delta\text{dB}$ corridor (Layer C13).
#[derive(Debug, Clone)]
pub struct MultiTierOverlay {
    /// Common frequency axis in Hz.
    pub frequencies_hz: Vec<f64>,
    /// Named tier response curves `(label, color_hex, spl_db)`.
    pub tiers: Vec<(String, u32, Vec<f64>)>,
    /// Reference / Measured SPL curve in dB (`Delta dB = tier - reference`).
    pub reference_spl_db: Vec<f64>,
    /// Reference curve label (default `"Measured / Tier S"`).
    pub reference_label: String,
    /// Acceptable tolerance corridor half-width in dB (e.g. `1.5`).
    pub tolerance_db: f64,
    /// Chart title.
    pub title: String,
    /// Synced cursor hairline.
    pub cursor: Option<SimulationCursor>,
}

impl MultiTierOverlay {
    /// Compute $\Delta\text{dB}$ residuals for each tier relative to `reference_spl_db`.
    #[must_use]
    pub fn delta_db_series(&self) -> Vec<(&str, u32, Vec<f64>)> {
        self.tiers
            .iter()
            .map(|(name, color, vals)| {
                let delta = vals
                    .iter()
                    .zip(&self.reference_spl_db)
                    .map(|(v, r)| v - r)
                    .collect();
                (name.as_str(), *color, delta)
            })
            .collect()
    }

    /// Render the upper overlay response and lower $\Delta\text{dB}$ tolerance-corridor subplot.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if `frequencies_hz` or `reference_spl_db` are empty or mismatched.
    #[cfg(feature = "gpui")]
    pub fn build(&self, width: f32, total_height: f32) -> Result<AnyElement, ChartError> {
        let upper_h = (total_height * 0.62).max(120.0);
        let lower_h = (total_height * 0.35).max(80.0);

        let hairline: Vec<ChartAnnotation> = self
            .cursor
            .as_ref()
            .and_then(|c| c.frequency_hz)
            .filter(|&f| f > 0.0)
            .map_or_default(|f| vec![ChartAnnotation::vline("tier-cursor", format!("{f:.0} Hz"), f)]);

        let mut upper = line(&self.frequencies_hz, &self.reference_spl_db)
            .title(self.title.clone())
            .label(&self.reference_label)
            .color(0xffffff)
            .x_scale(ScaleType::Log)
            .y_label("SPL (dB)")
            .size(width, upper_h);
        for (name, color, vals) in &self.tiers {
            upper = upper.add_series(vals, Some(name), *color, 2.0, 0.9);
        }
        if !hairline.is_empty() {
            upper = upper.annotations(hairline.clone());
        }

        let deltas = self.delta_db_series();
        let pos_tol = vec![self.tolerance_db; self.frequencies_hz.len()];
        let neg_tol = vec![-self.tolerance_db; self.frequencies_hz.len()];
        let mut lower = line(&self.frequencies_hz, &pos_tol)
            .label(format!("+{:.1} dB limit", self.tolerance_db))
            .color(0x5c7288)
            .x_scale(ScaleType::Log)
            .x_label("Frequency (Hz)")
            .y_label("Delta (dB)")
            .size(width, lower_h)
            .add_series(
                &neg_tol,
                Some(&format!("-{:.1} dB limit", self.tolerance_db)),
                0x5c7288,
                1.2,
                0.7,
            );
        for (name, color, vals) in deltas {
            lower = lower.add_series(&vals, Some(name), color, 1.8, 0.95);
        }
        if !hairline.is_empty() {
            lower = lower.annotations(hairline);
        }

        let u_el = upper.build()?;
        let l_el = lower.build()?;
        Ok(div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(u_el)
            .child(l_el)
            .into_any_element())
    }

    /// Export this multi-tier overlay and delta-dB corridor as deterministic SVG using default options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if data arrays are empty, mismatched, or contain invalid log frequencies.
    #[cfg(feature = "gpui")]
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(StaticSvgOptions::default())
    }

    /// Export this multi-tier overlay and delta-dB corridor as deterministic SVG with explicit options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] if data arrays or viewport dimensions are invalid.
    #[cfg(feature = "gpui")]
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        validate_dimensions(options.width, options.height)?;
        crate::static_export::validate_plot_area(options)?;
        let _ = crate::static_export::StaticLayout::new(options)?;

        let row_gap = if options.height > 32.0 { 6.0 } else { 0.0 };
        let avail_h = (options.height - row_gap).max(2.0);
        let upper_h = (avail_h * 0.62).max(1.0);
        let lower_h = (avail_h - upper_h).max(1.0);

        let hairline: Vec<ChartAnnotation> = self
            .cursor
            .as_ref()
            .and_then(|c| c.frequency_hz)
            .filter(|&f| f.is_finite() && f > 0.0)
            .map_or_default(|f| vec![ChartAnnotation::vline("tier-cursor", format!("{f:.0} Hz"), f)]);

        let mut upper = line(&self.frequencies_hz, &self.reference_spl_db)
            .title(self.title.clone())
            .label(&self.reference_label)
            .color(0xffffff)
            .x_scale(ScaleType::Log)
            .y_label("SPL (dB)")
            .size(options.width, upper_h);
        for (name, color, vals) in &self.tiers {
            upper = upper.add_series(vals, Some(name), *color, 2.0, 0.9);
        }
        if !hairline.is_empty() {
            upper = upper.annotations(hairline.clone());
        }

        let deltas = self.delta_db_series();
        let pos_tol = vec![self.tolerance_db; self.frequencies_hz.len()];
        let neg_tol = vec![-self.tolerance_db; self.frequencies_hz.len()];
        let mut lower = line(&self.frequencies_hz, &pos_tol)
            .label(format!("+{:.1} dB limit", self.tolerance_db))
            .color(0x5c7288)
            .x_scale(ScaleType::Log)
            .x_label("Frequency (Hz)")
            .y_label("Delta (dB)")
            .size(options.width, lower_h)
            .add_series(
                &neg_tol,
                Some(&format!("-{:.1} dB limit", self.tolerance_db)),
                0x5c7288,
                1.2,
                0.7,
            );
        for (name, color, vals) in deltas {
            lower = lower.add_series(&vals, Some(name), color, 1.8, 0.95);
        }
        if !hairline.is_empty() {
            lower = lower.annotations(hairline);
        }

        let upper_svg =
            upper.to_svg_with_options(subchart_svg_options(options, upper_h, true, false))?;
        let lower_svg =
            lower.to_svg_with_options(subchart_svg_options(options, lower_h, false, true))?;

        let mut svg = crate::static_export::svg_header(options);
        for (panel_idx, (y_offset, panel_svg)) in
            [(0.0_f32, &upper_svg), (upper_h + row_gap, &lower_svg)]
                .into_iter()
                .enumerate()
        {
            let _ = writeln!(
                svg,
                "<g class=\"gpui-px-multi-tier-panel\" data-panel=\"{panel_idx}\" transform=\"translate(0,{y_offset:.2})\">"
            );
            svg.push_str(strip_svg_wrapper(panel_svg));
            svg.push_str("</g>\n");
        }
        svg.push_str("</svg>\n");
        Ok(svg)
    }

    /// Return a machine-readable and screen-reader-friendly accessibility summary.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let title = non_empty_title(&self.title);
        let name = title.as_deref().unwrap_or("Multi-tier overlay");
        let x_range = finite_range(&self.frequencies_hz);
        let y_range = finite_range_owned(
            self.reference_spl_db
                .iter()
                .copied()
                .chain(self.tiers.iter().flat_map(|(_, _, vals)| vals.iter().copied())),
        );
        let value_range = finite_range_owned(
            self.delta_db_series()
                .into_iter()
                .flat_map(|(_, _, delta)| delta.into_iter()),
        );
        let mut series_labels = vec![self.reference_label.clone()];
        series_labels.extend(self.tiers.iter().map(|(label, _, _)| label.clone()));
        let series_count = series_labels.len();
        let datum_count = self.reference_spl_db.len()
            + self.tiers.iter().map(|(_, _, v)| v.len()).sum::<usize>();
        let description = format!(
            "{name}: 2-panel multi-tier SPL overlay and delta-dB corridor (+/-{:.1} dB) across {series_count} series and {} frequency bins. {}, {}, {}. X scale {}, Y scale {}.",
            self.tolerance_db,
            self.frequencies_hz.len(),
            format_range("Frequency", x_range),
            format_range("SPL", y_range),
            format_range("Delta", value_range),
            format_scale(ScaleType::Log),
            format_scale(ScaleType::Linear),
        );

        ChartAccessibilitySummary {
            chart_type: "multi-tier-overlay",
            title,
            series_count,
            datum_count,
            x_range,
            y_range,
            value_range,
            x_scale: Some(ScaleType::Log),
            y_scale: Some(ScaleType::Linear),
            series_labels,
            description,
        }
    }
}

/// Gridded angle-frequency SPL contour payload (`spl` indexed `[angle_idx * freq_count + freq_idx]`).
#[derive(Debug, Clone, PartialEq)]
pub struct ContourPlotData {
    /// Frequency bins in Hz (`len == freq_count`).
    pub freq: Vec<f64>,
    /// Polar angles in degrees (`len == angle_count`).
    pub angles: Vec<f64>,
    /// Row-major SPL values `[angle_idx * freq_count + freq_idx]` in dB.
    pub spl: Vec<f64>,
    /// Number of frequency columns.
    pub freq_count: usize,
    /// Number of angle rows.
    pub angle_count: usize,
}

/// Extracted beamwidth contour curve (`-3 dB` or `-6 dB`) across frequency.
#[derive(Debug, Clone, PartialEq)]
pub struct BeamwidthContour {
    /// Attenuation threshold in dB relative to on-axis (e.g. `-3.0` or `-6.0`).
    pub level_db: f64,
    /// Frequency axis in Hz.
    pub frequencies_hz: Vec<f64>,
    /// Upper half-beamwidth angle in degrees (`>= 0`).
    pub positive_angle_deg: Vec<f64>,
    /// Lower half-beamwidth angle in degrees (`<= 0`).
    pub negative_angle_deg: Vec<f64>,
}

/// Extracts normalized beamwidth contours (e.g. `-3 dB`, `-6 dB`) from an angle-frequency SPL grid.
#[must_use]
pub fn extract_beamwidth_contours(
    data: &ContourPlotData,
    levels_db: &[f64],
    normalize_on_axis: bool,
) -> Vec<BeamwidthContour> {
    let Some(expected_spl_len) = data.freq_count.checked_mul(data.angle_count) else {
        return Vec::new();
    };
    if data.freq.is_empty()
        || data.angles.is_empty()
        || data.freq.len() != data.freq_count
        || data.angles.len() != data.angle_count
        || data.spl.len() != expected_spl_len
    {
        return Vec::new();
    }

    let on_axis_idx = data
        .angles
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
        .map_or(0, |(idx, _)| idx);

    let mut angle_order: Vec<usize> = (0..data.angle_count).collect();
    angle_order.sort_by(|&a, &b| data.angles[a].total_cmp(&data.angles[b]));

    let mut out = Vec::with_capacity(levels_db.len());
    for &level_db in levels_db {
        let mut frequencies_hz = Vec::with_capacity(data.freq_count);
        let mut positive_angle_deg = Vec::with_capacity(data.freq_count);
        let mut negative_angle_deg = Vec::with_capacity(data.freq_count);

        for (fi, &freq) in data.freq.iter().enumerate() {
            let ref_spl = if normalize_on_axis {
                data.spl[on_axis_idx * data.freq_count + fi]
            } else {
                0.0
            };
            frequencies_hz.push(freq);
            positive_angle_deg.push(find_crossing_angle(
                data,
                &angle_order,
                fi,
                ref_spl,
                level_db,
                true,
            ));
            negative_angle_deg.push(find_crossing_angle(
                data,
                &angle_order,
                fi,
                ref_spl,
                level_db,
                false,
            ));
        }
        out.push(BeamwidthContour {
            level_db,
            frequencies_hz,
            positive_angle_deg,
            negative_angle_deg,
        });
    }
    out
}

fn find_crossing_angle(
    data: &ContourPlotData,
    angle_order: &[usize],
    freq_idx: usize,
    ref_spl: f64,
    level_db: f64,
    positive_side: bool,
) -> f64 {
    let mut prev: Option<(f64, f64)> = None;
    let iter_indices: Box<dyn Iterator<Item = usize>> = if positive_side {
        Box::new(
            angle_order
                .iter()
                .copied()
                .filter(|&idx| data.angles[idx] >= 0.0),
        )
    } else {
        Box::new(
            angle_order
                .iter()
                .copied()
                .rev()
                .filter(|&idx| data.angles[idx] <= 0.0),
        )
    };

    for idx in iter_indices {
        let angle = data.angles[idx];
        let rel = data.spl[idx * data.freq_count + freq_idx] - ref_spl;
        if let Some((prev_a, prev_rel)) = prev
            && prev_rel >= level_db
            && rel < level_db
        {
            let denom = prev_rel - rel;
            let frac = if denom.abs() > 1e-12 {
                ((prev_rel - level_db) / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            return prev_a + (angle - prev_a) * frac;
        }
        prev = Some((angle, rel));
    }
    prev.map_or(0.0, |(angle, _)| angle)
}

/// Maps a horizontal pointer coordinate on a log-frequency sonogram to Hz.
#[must_use]
pub fn map_sonogram_x_to_frequency_hz(
    x_px: f32,
    bounds_origin_x: f32,
    bounds_width: f32,
    f_min: f64,
    f_max: f64,
) -> Option<f64> {
    if !f_min.is_finite() || !f_max.is_finite() || f_min <= 0.0 || f_max <= f_min {
        return None;
    }
    let t = f64::from(((x_px - bounds_origin_x) / bounds_width.max(1.0)).clamp(0.0, 1.0));
    Some(f_min * (f_max / f_min).powf(t))
}

/// Rendering style for [`DirectivitySonogram`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SonogramRenderMode {
    /// Continuous cell heatmap.
    #[default]
    Heatmap,
    /// Filled contour bands.
    Surface,
    /// Filled isoline bands.
    Isoline,
}

/// Reusable directivity contour sonogram with `-3 dB` / `-6 dB` beamwidth contours.
#[derive(Clone)]
pub struct DirectivitySonogram {
    /// Gridded angle-frequency SPL contour payload.
    pub data: ContourPlotData,
    /// Render mode (`Heatmap`, `Surface`, `Isoline`).
    pub mode: SonogramRenderMode,
    /// Color scale for contour bands or heatmap.
    pub color_scale: ColorScale,
    /// SPL range in dB relative to on-axis.
    pub spl_range: (f64, f64),
    /// Whether `-3 dB` and `-6 dB` beamwidth contours are computed and exposed.
    pub show_beamwidth_contours: bool,
    /// Optional frequency hairline in Hz.
    pub cursor_hz: Option<f64>,
    /// Optional pointer click/drag callback updating frequency in Hz.
    #[cfg(feature = "gpui")]
    #[allow(
        clippy::type_complexity,
        reason = "optional GPUI frequency cursor callback"
    )]
    pub on_cursor_change: Option<Rc<dyn Fn(f64, &mut gpui::Window, &mut gpui::App)>>,
    /// Plot width in pixels.
    pub width: f32,
    /// Plot height in pixels.
    pub height: f32,
}

impl fmt::Debug for DirectivitySonogram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectivitySonogram")
            .field("cursor_hz", &self.cursor_hz)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl DirectivitySonogram {
    /// Creates a sonogram from gridded contour data.
    #[must_use]
    pub fn new(data: ContourPlotData, width: f32, height: f32) -> Self {
        Self {
            data,
            mode: SonogramRenderMode::Heatmap,
            color_scale: ColorScale::Viridis,
            spl_range: (-30.0, 3.0),
            show_beamwidth_contours: true,
            cursor_hz: None,
            #[cfg(feature = "gpui")]
            on_cursor_change: None,
            width,
            height,
        }
    }

    /// Sets the render mode (`Heatmap`, `Surface`, or `Isoline`).
    #[must_use]
    pub fn mode(mut self, mode: SonogramRenderMode) -> Self {
        self.mode = mode;
        self
    }

    /// Sets the active frequency hairline in Hz.
    #[must_use]
    pub fn cursor_hz(mut self, freq_hz: Option<f64>) -> Self {
        self.cursor_hz = freq_hz;
        self
    }

    /// Registers an interactive click/drag callback updating frequency in Hz.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn on_cursor_change(
        mut self,
        cb: impl Fn(f64, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.on_cursor_change = Some(Rc::new(cb));
        self
    }

    /// Computes the `-3 dB` and `-6 dB` beamwidth contours for this sonogram.
    #[must_use]
    pub fn beamwidth_contours(&self) -> Vec<BeamwidthContour> {
        if self.show_beamwidth_contours {
            extract_beamwidth_contours(&self.data, &[-3.0, -6.0], true)
        } else {
            Vec::new()
        }
    }

    /// Renders the sonogram using `d3rs` contour bands or heatmap primitives.
    #[cfg(feature = "gpui")]
    pub fn render(&self) -> Div {
        if self.data.freq.is_empty() || self.data.angles.is_empty() {
            return div().w(px(self.width)).h(px(self.height));
        }
        let log_freqs: Vec<f64> = self
            .data
            .freq
            .iter()
            .map(|&f| f.max(1.0).log10())
            .collect();
        let x_scale = d3rs::scale::LinearScale::new()
            .domain(
                *log_freqs.first().unwrap_or(&1.3),
                *log_freqs.last().unwrap_or(&4.3),
            )
            .range(0.0, f64::from(self.width));
        let y_min = self
            .data
            .angles
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let y_max = self
            .data
            .angles
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let y_scale = d3rs::scale::LinearScale::new()
            .domain(y_min, y_max)
            .range(f64::from(self.height), 0.0);
        let d3_scale = self.color_scale.to_fn();

        let content: AnyElement = match self.mode {
            SonogramRenderMode::Heatmap => {
                let heatmap_data = HeatmapData::new(
                    log_freqs,
                    self.data.angles.clone(),
                    self.data.spl.clone(),
                );
                let config = ContourConfig::new()
                    .color_scale(d3_scale)
                    .fill(true)
                    .fill_opacity(1.0)
                    .value_range(self.spl_range.0, self.spl_range.1);
                render_heatmap(heatmap_data, &x_scale, &y_scale, &config).into_any_element()
            }
            SonogramRenderMode::Surface | SonogramRenderMode::Isoline => {
                let thresholds: Vec<f64> = (0..=11)
                    .map(|i| {
                        self.spl_range.0
                            + (self.spl_range.1 - self.spl_range.0) * (f64::from(i) / 11.0)
                    })
                    .collect();
                let generator = ContourGenerator::new(self.data.freq_count, self.data.angle_count)
                    .x_values(log_freqs)
                    .y_values(self.data.angles.clone());
                let bands = generator.contour_bands(&self.data.spl, &thresholds);
                let config = ContourConfig::new()
                    .color_scale(d3_scale)
                    .fill(true)
                    .fill_opacity(1.0)
                    .value_range(self.spl_range.0, self.spl_range.1);
                render_contour_bands(bands, &x_scale, &y_scale, &config).into_any_element()
            }
        };

        let f_min = self
            .data
            .freq
            .iter()
            .copied()
            .filter(|f| f.is_finite() && *f > 0.0)
            .fold(f64::INFINITY, f64::min);
        let f_max = self
            .data
            .freq
            .iter()
            .copied()
            .filter(|f| f.is_finite() && *f > 0.0)
            .fold(0.0_f64, f64::max);
        let bounds_slot = Rc::new(RefCell::new(None::<Bounds<Pixels>>));
        let bounds_paint = Rc::clone(&bounds_slot);
        let cursor_hz = self.cursor_hz;
        let width_f = self.width;
        let height_f = self.height;
        let hairline_overlay = gpui::canvas(
            move |bounds, _, _| {
                *bounds_paint.borrow_mut() = Some(bounds);
            },
            move |bounds, (), window, _| {
                if let Some(hz) = cursor_hz
                    && hz.is_finite()
                    && hz > 0.0
                    && f_min.is_finite()
                    && f_max > f_min
                {
                    let t = ((hz.clamp(f_min, f_max).log10() - f_min.log10())
                        / (f_max.log10() - f_min.log10()))
                    .clamp(0.0, 1.0) as f32;
                    let rect = Bounds {
                        origin: point(bounds.origin.x + px(t * width_f - 1.0), bounds.origin.y),
                        size: size(px(2.0), px(height_f)),
                    };
                    window.paint_quad(fill(
                        rect,
                        gpui::Rgba {
                            r: 0.33,
                            g: 0.84,
                            b: 0.74,
                            a: 0.9,
                        },
                    ));
                }
            },
        )
        .absolute()
        .inset_0();

        let mut container = div()
            .relative()
            .w(px(self.width))
            .h(px(self.height))
            .child(content)
            .child(hairline_overlay);
        if let Some(cb) = &self.on_cursor_change {
            let bounds_down = Rc::clone(&bounds_slot);
            let bounds_move = Rc::clone(&bounds_slot);
            let cb_down = Rc::clone(cb);
            let cb_move = Rc::clone(cb);
            container = container
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    if let Some(b) = *bounds_down.borrow()
                        && let Some(freq) = map_sonogram_x_to_frequency_hz(
                            f32::from(ev.position.x),
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f_min,
                            f_max,
                        )
                    {
                        cb_down(freq, window, cx);
                    }
                })
                .on_mouse_move(move |ev, window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left)
                        && let Some(b) = *bounds_move.borrow()
                        && let Some(freq) = map_sonogram_x_to_frequency_hz(
                            f32::from(ev.position.x),
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f_min,
                            f_max,
                        )
                    {
                        cb_move(freq, window, cx);
                    }
                });
        }
        container
    }

    /// Export this directivity sonogram as deterministic SVG using its configured `(width, height)`.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on invalid data, grid dimensions, log frequencies, or dimensions.
    #[cfg(feature = "gpui")]
    pub fn to_svg(&self) -> Result<String, ChartError> {
        self.to_svg_with_options(StaticSvgOptions::new(self.width, self.height))
    }

    /// Export this directivity sonogram as deterministic SVG with explicit export options.
    ///
    /// # Errors
    ///
    /// Returns [`ChartError`] on invalid data, grid dimensions, log frequencies, or viewport dimensions.
    #[cfg(feature = "gpui")]
    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        validate_dimensions(options.width, options.height)?;
        crate::static_export::validate_plot_area(options)?;
        validate_data_array(&self.data.freq, "freq")?;
        validate_data_array(&self.data.angles, "angles")?;
        validate_data_array(&self.data.spl, "spl")?;
        if self.data.freq.len() != self.data.freq_count {
            return Err(ChartError::DataLengthMismatch {
                x_field: "freq",
                y_field: "freq_count",
                x_len: self.data.freq.len(),
                y_len: self.data.freq_count,
            });
        }
        if self.data.angles.len() != self.data.angle_count {
            return Err(ChartError::DataLengthMismatch {
                x_field: "angles",
                y_field: "angle_count",
                x_len: self.data.angles.len(),
                y_len: self.data.angle_count,
            });
        }
        validate_grid_dimensions(&self.data.spl, self.data.freq_count, self.data.angle_count)?;
        validate_scale_values(&self.data.freq, ScaleType::Log, "freq")?;
        if !self.spl_range.0.is_finite()
            || !self.spl_range.1.is_finite()
            || self.spl_range.0 >= self.spl_range.1
        {
            return Err(ChartError::InvalidData {
                field: "spl_range",
                reason: "spl_range must be finite with min < max",
            });
        }

        let thresholds: Vec<f64> = (0..=11)
            .map(|i| {
                self.spl_range.0 + (self.spl_range.1 - self.spl_range.0) * (f64::from(i) / 11.0)
            })
            .collect();

        match self.mode {
            SonogramRenderMode::Heatmap => heatmap(
                &self.data.spl,
                self.data.freq_count,
                self.data.angle_count,
            )
            .x(&self.data.freq)
            .y(&self.data.angles)
            .x_scale(ScaleType::Log)
            .color_scale(self.color_scale.clone())
            .show_colorbar(true)
            .x_label("Frequency (Hz)")
            .y_label("Angle (deg)")
            .size(options.width, options.height)
            .to_svg_with_options(options),
            SonogramRenderMode::Surface => contour(
                &self.data.spl,
                self.data.freq_count,
                self.data.angle_count,
            )
            .x(&self.data.freq)
            .y(&self.data.angles)
            .x_scale(ScaleType::Log)
            .thresholds(thresholds)
            .color_scale(self.color_scale.clone())
            .show_colorbar(true)
            .x_label("Frequency (Hz)")
            .y_label("Angle (deg)")
            .size(options.width, options.height)
            .to_svg_with_options(options),
            SonogramRenderMode::Isoline => isoline(
                &self.data.spl,
                self.data.freq_count,
                self.data.angle_count,
            )
            .x(&self.data.freq)
            .y(&self.data.angles)
            .x_scale(ScaleType::Log)
            .levels(thresholds)
            .color_scale(self.color_scale.clone())
            .show_colorbar(true)
            .x_label("Frequency (Hz)")
            .y_label("Angle (deg)")
            .size(options.width, options.height)
            .to_svg_with_options(options),
        }
    }

    /// Return a machine-readable and screen-reader-friendly accessibility summary.
    #[cfg(feature = "gpui")]
    #[must_use]
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        let x_range = finite_range(&self.data.freq);
        let y_range = finite_range(&self.data.angles);
        let value_range = finite_range(&self.data.spl);
        let mode_str = match self.mode {
            SonogramRenderMode::Heatmap => "heatmap",
            SonogramRenderMode::Surface => "contour surface",
            SonogramRenderMode::Isoline => "isoline",
        };
        let description = format!(
            "Directivity sonogram ({mode_str}): {} frequency bins by {} angles ({} SPL values){}. {}, {}, {}. X scale {}, Y scale {}.",
            self.data.freq_count,
            self.data.angle_count,
            self.data.spl.len(),
            if self.show_beamwidth_contours {
                " with -3 dB / -6 dB beamwidth contours"
            } else {
                ""
            },
            format_range("Frequency", x_range),
            format_range("Angle", y_range),
            format_range("SPL", value_range),
            format_scale(ScaleType::Log),
            format_scale(ScaleType::Linear),
        );

        ChartAccessibilitySummary {
            chart_type: "directivity-sonogram",
            title: None,
            series_count: 1,
            datum_count: self.data.spl.len(),
            x_range,
            y_range,
            value_range,
            x_scale: Some(ScaleType::Log),
            y_scale: Some(ScaleType::Linear),
            series_labels: vec!["SPL (dB)".to_string()],
            description,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phase_unwrapping_and_group_delay_recover_pure_delay() {
        // Pure 2 ms delay: phi(f) = -2 * pi * f * 0.002
        let freqs: Vec<f64> = (1..=50).map(|i| f64::from(i) * 50.0).collect();
        let phase_rad: Vec<f64> = freqs
            .iter()
            .map(|&f| {
                let p = -2.0 * PI * f * 0.002;
                p.sin().atan2(p.cos())
            })
            .collect();
        let unwrapped = unwrap_phase_deg(&phase_rad);
        let gd = compute_group_delay_ms(&freqs, &unwrapped);
        for &val in &gd {
            assert!((val - 2.0).abs() < 1e-6, "group delay {val} != 2.0 ms");
        }
    }

    #[test]
    fn campbell_orders_and_multi_tier_delta_corridor_compute_exact_values() {
        assert!((CampbellDiagram::order_frequency_hz(12.0, 1500.0) - 300.0).abs() < 1e-12);
        let overlay = MultiTierOverlay {
            frequencies_hz: vec![100.0, 1000.0],
            tiers: vec![("Tier R".into(), 0x4fc3f7, vec![88.5, 91.0])],
            reference_spl_db: vec![88.0, 90.0],
            reference_label: "Measured".into(),
            tolerance_db: 1.5,
            title: "Validation".into(),
            cursor: None,
        };
        let deltas = overlay.delta_db_series();
        assert_eq!(deltas[0].2, vec![0.5, 1.0]);
    }

    #[test]
    fn bode_x_mapping_recovers_log_frequency_endpoints_and_midpoint() {
        let f_lo = map_bode_x_to_frequency_hz(60.0, 0.0, 480.0, 20.0, 20_000.0).unwrap();
        let f_mid = map_bode_x_to_frequency_hz(260.0, 0.0, 480.0, 20.0, 20_000.0).unwrap();
        let f_hi = map_bode_x_to_frequency_hz(460.0, 0.0, 480.0, 20.0, 20_000.0).unwrap();
        assert!((f_lo - 20.0).abs() < 1e-9);
        assert!((f_mid - (20.0_f64 * 20_000.0).sqrt()).abs() < 1e-6);
        assert!((f_hi - 20_000.0).abs() < 1e-6);
    }

    #[test]
    fn beamwidth_contour_extracts_minus_3_and_6_db_crossings() {
        let angles = vec![-60.0, -30.0, 0.0, 30.0, 60.0];
        let freq = vec![500.0, 2000.0];
        let spl = vec![
            -6.0, -12.0, // -60
            -3.0, -6.0, // -30
            0.0, 0.0, // 0
            -3.0, -6.0, // +30
            -6.0, -12.0, // +60
        ];
        let contour = ContourPlotData {
            freq,
            angles,
            spl,
            freq_count: 2,
            angle_count: 5,
        };
        let bw = extract_beamwidth_contours(&contour, &[-3.0, -6.0], true);
        assert_eq!(bw.len(), 2);
        assert!((bw[0].positive_angle_deg[1] - 15.0).abs() < 1e-6);
        assert!((bw[0].negative_angle_deg[1] + 15.0).abs() < 1e-6);
    }

    #[cfg(feature = "gpui")]
    fn sample_bode() -> BodePlot {
        let freqs = vec![50.0, 200.0, 1000.0, 5000.0];
        let mags = vec![-2.0, 0.0, -1.5, -6.0];
        let phases = vec![-0.2, -0.6, -1.4, -2.5];
        BodePlot::new("Speaker Transfer", freqs, mags, &phases)
            .with_cursor(SimulationCursor {
                frequency_hz: Some(1000.0),
                ..SimulationCursor::default()
            })
    }

    #[cfg(feature = "gpui")]
    fn sample_csd() -> CsdWaterfallChart {
        CsdWaterfallChart {
            frequencies_hz: vec![100.0, 500.0, 2000.0, 8000.0],
            slice_times_ms: vec![0.0, 2.5, 5.0],
            slices_db: vec![
                vec![0.0, -2.0, -4.0, -8.0],
                vec![-10.0, -12.0, -16.0, -22.0],
                vec![-20.0, -24.0, -30.0, -38.0],
            ],
            title: "CSD Decay".into(),
            cursor: Some(SimulationCursor {
                frequency_hz: Some(500.0),
                ..SimulationCursor::default()
            }),
        }
    }

    #[cfg(feature = "gpui")]
    fn sample_wavelet() -> WaveletDecayChart {
        WaveletDecayChart {
            times_ms: vec![0.0, 5.0, 10.0],
            frequencies_hz: vec![100.0, 1000.0],
            mags_db: vec![-2.0, -8.0, -14.0, -1.0, -10.0, -20.0],
            title: "Wavelet Scalogram".into(),
        }
    }

    #[cfg(feature = "gpui")]
    fn sample_campbell() -> CampbellDiagram {
        CampbellDiagram {
            rpms: vec![600.0, 1800.0, 3000.0],
            frequencies_hz: vec![20.0, 100.0, 200.0],
            mags_db: vec![
                -30.0, -20.0, -15.0, -25.0, -10.0, -5.0, -40.0, -18.0, -8.0,
            ],
            order_lines: vec![1.0, 2.0, 6.0],
            title: "Motor Orders".into(),
            cursor: None,
        }
    }

    #[cfg(feature = "gpui")]
    fn sample_multi_tier() -> MultiTierOverlay {
        MultiTierOverlay {
            frequencies_hz: vec![50.0, 250.0, 1000.0, 4000.0],
            tiers: vec![
                ("Tier S".into(), 0x4fc3f7, vec![85.0, 88.0, 87.5, 84.0]),
                ("Tier R".into(), 0x81c784, vec![85.4, 87.8, 88.0, 83.5]),
            ],
            reference_spl_db: vec![85.2, 88.1, 87.7, 83.8],
            reference_label: "Measured".into(),
            tolerance_db: 1.5,
            title: "Solver Validation".into(),
            cursor: None,
        }
    }

    #[cfg(feature = "gpui")]
    fn sample_sonogram(mode: SonogramRenderMode) -> DirectivitySonogram {
        let data = ContourPlotData {
            freq: vec![100.0, 500.0, 2000.0, 8000.0],
            angles: vec![-60.0, -30.0, 0.0, 30.0, 60.0],
            spl: vec![
                -8.0, -10.0, -14.0, -20.0, // -60
                -3.0, -4.0, -6.0, -9.0, // -30
                0.0, 0.0, 0.0, 0.0, // 0
                -3.0, -4.0, -6.0, -9.0, // +30
                -8.0, -10.0, -14.0, -20.0, // +60
            ],
            freq_count: 4,
            angle_count: 5,
        };
        DirectivitySonogram::new(data, 640.0, 360.0).mode(mode)
    }

    #[cfg(feature = "gpui")]
    #[test]
    fn acoustics_builders_export_deterministic_well_formed_svg() {
        let bode = sample_bode();
        let bode_svg = bode.to_svg().expect("bode svg");
        assert_eq!(bode_svg, bode.to_svg().unwrap());
        assert!(bode_svg.starts_with("<svg "));
        assert!(bode_svg.ends_with("</svg>\n"));
        assert_eq!(bode_svg.matches("class=\"gpui-px-bode-row\"").count(), 3);
        assert!(bode_svg.contains("Speaker Transfer"));

        let csd = sample_csd();
        let csd_svg = csd.to_svg().expect("csd svg");
        assert_eq!(csd_svg, csd.to_svg().unwrap());
        assert!(csd_svg.contains("<polyline "));
        assert!(csd_svg.contains("CSD Decay"));

        let wavelet = sample_wavelet();
        let wavelet_svg = wavelet.to_svg().expect("wavelet svg");
        assert_eq!(wavelet_svg, wavelet.to_svg().unwrap());
        assert!(wavelet_svg.contains("class=\"gpui-px-heatmap\""));
        assert!(wavelet_svg.contains("Wavelet Scalogram"));

        let campbell = sample_campbell();
        let campbell_svg = campbell.to_svg().expect("campbell svg");
        assert_eq!(campbell_svg, campbell.to_svg().unwrap());
        assert!(campbell_svg.contains("class=\"gpui-px-heatmap\""));
        assert!(campbell_svg.contains("class=\"gpui-px-campbell-orders\""));
        assert!(campbell_svg.contains("Motor Orders"));

        let overlay = sample_multi_tier();
        let overlay_svg = overlay.to_svg().expect("multi-tier svg");
        assert_eq!(overlay_svg, overlay.to_svg().unwrap());
        assert_eq!(
            overlay_svg
                .matches("class=\"gpui-px-multi-tier-panel\"")
                .count(),
            2
        );
        assert!(overlay_svg.contains("Solver Validation"));

        for mode in [
            SonogramRenderMode::Heatmap,
            SonogramRenderMode::Surface,
            SonogramRenderMode::Isoline,
        ] {
            let sonogram = sample_sonogram(mode);
            let sono_svg = sonogram.to_svg().expect("sonogram svg");
            assert_eq!(sono_svg, sonogram.to_svg().unwrap());
            assert!(sono_svg.contains("width=\"640\" height=\"360\""));
        }

        let custom = StaticSvgOptions::new(480.0, 320.0);
        let bode_custom = bode.to_svg_with_options(custom).expect("bode custom svg");
        assert!(bode_custom.contains("width=\"480\" height=\"320\""));
    }

    #[cfg(feature = "gpui")]
    #[test]
    fn acoustics_builders_validate_invalid_inputs_and_dimensions() {
        let bad_dims = StaticSvgOptions::new(0.0, 200.0);

        let mut bad_bode = sample_bode();
        bad_bode.frequencies_hz[0] = 0.0;
        assert!(matches!(bad_bode.to_svg(), Err(ChartError::InvalidData { .. })));
        assert!(matches!(
            sample_bode().to_svg_with_options(bad_dims),
            Err(ChartError::InvalidDimension { .. })
        ));

        let mut bad_csd = sample_csd();
        bad_csd.slices_db.clear();
        assert!(matches!(bad_csd.to_svg(), Err(ChartError::EmptyData { .. })));
        assert!(matches!(
            sample_csd().to_svg_with_options(bad_dims),
            Err(ChartError::InvalidDimension { .. })
        ));

        let mut bad_wavelet = sample_wavelet();
        bad_wavelet.mags_db.pop();
        assert!(matches!(
            bad_wavelet.to_svg(),
            Err(ChartError::GridDimensionMismatch { .. })
        ));

        let mut bad_campbell = sample_campbell();
        bad_campbell.mags_db.pop();
        assert!(matches!(
            bad_campbell.to_svg(),
            Err(ChartError::GridDimensionMismatch { .. })
        ));

        let mut bad_overlay = sample_multi_tier();
        bad_overlay.tiers[0].2.pop();
        assert!(matches!(
            bad_overlay.to_svg(),
            Err(ChartError::DataLengthMismatch { .. })
        ));

        let mut bad_sono = sample_sonogram(SonogramRenderMode::Heatmap);
        bad_sono.data.freq[0] = -10.0;
        assert!(matches!(
            bad_sono.to_svg(),
            Err(ChartError::InvalidData { .. })
        ));
    }

    #[cfg(feature = "gpui")]
    #[test]
    fn acoustics_builders_emit_valid_accessibility_summaries_and_bridge_snapshots() {
        use gpui_ui_kit::AriaRole;

        let cases = [
            ("bode", sample_bode().accessibility_summary()),
            ("csd-waterfall", sample_csd().accessibility_summary()),
            ("wavelet-decay", sample_wavelet().accessibility_summary()),
            ("campbell", sample_campbell().accessibility_summary()),
            ("multi-tier-overlay", sample_multi_tier().accessibility_summary()),
            (
                "directivity-sonogram",
                sample_sonogram(SonogramRenderMode::Surface).accessibility_summary(),
            ),
        ];

        for (expected_type, summary) in cases {
            assert_eq!(summary.chart_type, expected_type);
            assert!(summary.series_count >= 1);
            assert!(summary.datum_count > 0);
            assert!(summary.x_range.is_some());
            assert!(summary.y_range.is_some());
            assert!(!summary.series_labels.is_empty());
            assert!(!summary.description.is_empty());
            let snap = summary.to_bridge_snapshot(expected_type);
            assert_eq!(snap.nodes.len(), 1);
            assert_eq!(snap.nodes[0].role, AriaRole::Img);
        }

        // Empty / NaN inputs must summarize without panicking.
        let empty_bode = BodePlot::new("Empty", Vec::new(), Vec::new(), &[]);
        let summary = empty_bode.accessibility_summary();
        assert_eq!(summary.x_range, None);
        assert_eq!(summary.datum_count, 0);
        assert!(!summary.description.is_empty());
    }

    #[test]
    fn unwrap_phase_deg_handles_non_finite_and_extreme_values() {
        let out = unwrap_phase_deg(&[
            0.0,
            f64::INFINITY,
            0.5,
            f64::NEG_INFINITY,
            f64::NAN,
            1e12,
            0.5,
        ]);
        assert_eq!(out.len(), 7);
        assert!(out[1].is_infinite() && out[1].is_sign_positive());
        assert!(out[3].is_infinite() && out[3].is_sign_negative());
        assert!(out[4].is_nan());
        assert!(out[5].is_finite());
        assert!(out[6].is_finite());

        let leading_inf = unwrap_phase_deg(&[f64::INFINITY, 0.0, PI]);
        assert!(leading_inf[0].is_infinite());
        assert!((leading_inf[1] - 0.0).abs() < 1e-12);
        assert!((leading_inf[2] - 180.0).abs() < 1e-12);
    }
}
