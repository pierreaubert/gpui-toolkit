//! Shared `SimulationCursor` cross-filtering bus synchronizing 2D charts and 3D views (Layer C11).

// Rust guideline compliant 2026-10-09

use std::f64::consts::TAU;

/// Synchronized post-processing cursor scrubbed across 2D frequency/time charts and 3D actors.
///
/// Hosts wrap this in `gpui::Entity<SimulationCursor>` (`cx.new(|_| SimulationCursor::default())`)
/// and observe it so scrubbing a Bode plot, waterfall slice, Campbell order chart, or 3D phase
/// slider immediately updates 2D hairlines, 3D harmonic warp, and radiation balloons in lockstep.
#[derive(Debug, Clone, PartialEq)]
pub struct SimulationCursor {
    /// Active frequency selection in Hz (`None` before first hover/selection).
    pub frequency_hz: Option<f64>,
    /// Active discrete sweep frame index.
    pub frame_index: usize,
    /// Active time selection in milliseconds (CSD / wavelet / RIR views).
    pub time_ms: Option<f64>,
    /// Harmonic animation phase angle in `[0, 2*pi)` radians.
    pub phase_rad: f64,
    /// Whether continuous 60 FPS phase playback is running.
    pub playing: bool,
    /// Active rotational speed cursor in RPM (Campbell / motor diagnostics).
    pub rpm: Option<f64>,
    /// Active volume slice plane axis `(0 = X, 1 = Y, 2 = Z)`.
    pub slice_axis: usize,
    /// Normalized slice position fraction in `[0.0, 1.0]`.
    pub slice_fraction: f64,
    /// Selected probe or `LeafFaceId` label, if picked.
    pub selected_probe: Option<String>,
    /// Monotonically bumped revision counter for lightweight dirty tracking.
    pub revision: u64,
}

impl Default for SimulationCursor {
    fn default() -> Self {
        Self {
            frequency_hz: Some(1_000.0),
            frame_index: 0,
            time_ms: Some(0.0),
            phase_rad: 0.0,
            playing: false,
            rpm: None,
            slice_axis: 2,
            slice_fraction: 0.5,
            selected_probe: None,
            revision: 0,
        }
    }
}

impl SimulationCursor {
    /// Construct a cursor seeded at `frequency_hz`.
    #[must_use]
    pub fn with_frequency(frequency_hz: f64) -> Self {
        Self {
            frequency_hz: Some(frequency_hz),
            ..Self::default()
        }
    }

    /// Scrub to the nearest frequency on `axis_hz` and synchronize `frame_index`.
    pub fn scrub_frequency(&mut self, freq_hz: f64, axis_hz: &[f64]) {
        if !freq_hz.is_finite() {
            return;
        }
        self.frequency_hz = Some(freq_hz);
        if let Some((idx, _)) = axis_hz
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - freq_hz).abs().total_cmp(&(b.1 - freq_hz).abs()))
        {
            self.frame_index = idx;
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// Scrub frame index and update `frequency_hz` from `axis_hz`.
    pub fn set_frame(&mut self, frame_index: usize, axis_hz: &[f64]) {
        if axis_hz.is_empty() {
            self.frame_index = frame_index;
        } else {
            let clamped = frame_index.min(axis_hz.len() - 1);
            self.frame_index = clamped;
            self.frequency_hz = Some(axis_hz[clamped]);
        }
        self.revision = self.revision.saturating_add(1);
    }

    /// Advance harmonic animation phase modulo `2*pi`.
    pub fn advance_phase(&mut self, delta_rad: f64) {
        if !delta_rad.is_finite() {
            return;
        }
        self.phase_rad = (self.phase_rad + delta_rad).rem_euclid(TAU);
        self.revision = self.revision.saturating_add(1);
    }

    /// Scrub time cursor in milliseconds for CSD / wavelet charts.
    pub fn scrub_time_ms(&mut self, time_ms: f64) {
        if time_ms.is_finite() {
            self.time_ms = Some(time_ms);
            self.revision = self.revision.saturating_add(1);
        }
    }

    /// Scrub rotational speed cursor in RPM for Campbell / order charts.
    pub fn scrub_rpm(&mut self, rpm: f64) {
        if rpm.is_finite() && rpm >= 0.0 {
            self.rpm = Some(rpm);
            self.revision = self.revision.saturating_add(1);
        }
    }

    /// Update 3D volume slice plane axis and fraction in `[0, 1]`.
    pub fn set_slice(&mut self, axis: usize, fraction: f64) {
        self.slice_axis = axis.min(2);
        if fraction.is_finite() {
            self.slice_fraction = fraction.clamp(0.0, 1.0);
        }
        self.revision = self.revision.saturating_add(1);
    }
}

/// Allocate a shared `gpui::Entity<SimulationCursor>` on a GPUI app context.
#[cfg(feature = "gpui")]
pub fn shared_simulation_cursor<C: gpui::AppContext>(cx: &mut C) -> gpui::Entity<SimulationCursor> {
    cx.new(|_| SimulationCursor::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_scrubs_frequency_and_wraps_phase() {
        let mut cursor = SimulationCursor::default();
        let freqs = [100.0, 200.0, 500.0, 1000.0, 2000.0];
        cursor.scrub_frequency(480.0, &freqs);
        assert_eq!(cursor.frame_index, 2);
        cursor.advance_phase(TAU + 0.5);
        assert!((cursor.phase_rad - 0.5).abs() < 1e-12);
    }
}
