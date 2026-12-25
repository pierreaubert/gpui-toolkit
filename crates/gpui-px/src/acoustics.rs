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
use crate::{ChartAnnotation, ScaleType, heatmap, line};
#[cfg(feature = "gpui")]
use gpui::{AnyElement, Bounds, IntoElement, MouseButton, Pixels, div, prelude::*, px, rgb};
use std::cell::RefCell;
use std::f64::consts::PI;
use std::fmt;
use std::rc::Rc;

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
        let mut diff = p - prev;
        while diff > PI {
            diff -= 2.0 * PI;
            offset -= 2.0 * PI;
        }
        while diff < -PI {
            diff += 2.0 * PI;
            offset += 2.0 * PI;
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
}
