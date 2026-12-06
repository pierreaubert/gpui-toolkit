/// A group of level meters with smoothed animation.
#[derive(Clone)]
pub struct MeterData {
    pub levels: Vec<f32>,
    pub peaks: Vec<f32>,
    pub names: Vec<String>,
    floor_db: Option<f32>,
}

impl MeterData {
    pub fn new(channels: usize) -> Self {
        Self {
            levels: vec![0.0; channels],
            peaks: vec![0.0; channels],
            names: (0..channels).map(|i| format!("CH{}", i + 1)).collect(),
            floor_db: None,
        }
    }

    /// Construct a dBFS-domain meter group initialized at `floor_db` (e.g. `-100.0`).
    pub fn new_db(channels: usize, floor_db: f32) -> Self {
        let floor = if floor_db.is_finite() {
            floor_db
        } else {
            -100.0
        };
        Self {
            levels: vec![floor; channels],
            peaks: vec![floor; channels],
            names: (0..channels).map(|i| format!("CH{}", i + 1)).collect(),
            floor_db: Some(floor),
        }
    }

    /// Pull the latest [`super::MeterFifo`] frame into `scratch` and fold it
    /// into the smoothed levels. Returns `false` (leaving levels untouched)
    /// when no fresh frame arrived since the previous call.
    pub fn update_from_fifo(
        &mut self,
        fifo: &super::MeterFifo,
        scratch: &mut Vec<f32>,
        smoothing: f32,
    ) -> bool {
        if !fifo.snapshot(scratch) {
            return false;
        }
        self.update(scratch, smoothing);
        true
    }

    pub fn update(&mut self, new_levels: &[f32], smoothing: f32) {
        let smoothing = if smoothing.is_finite() {
            smoothing.clamp(0.0, 0.9999)
        } else {
            0.0
        };
        for (i, &raw_level) in new_levels.iter().take(self.levels.len()).enumerate() {
            let new_level = match self.floor_db {
                Some(floor) => {
                    if raw_level.is_finite() {
                        raw_level.max(floor)
                    } else {
                        floor
                    }
                }
                None => {
                    if raw_level.is_finite() {
                        raw_level
                    } else {
                        self.levels[i]
                    }
                }
            };
            self.levels[i] = self.levels[i] * smoothing + new_level * (1.0 - smoothing);
            if new_level >= self.peaks[i] {
                self.peaks[i] = new_level;
            } else if self.floor_db.is_some() || new_level < 0.0 || self.peaks[i] < 0.0 {
                // dBFS domain: decay linearly downward in dB (`-0.3 dB` per step)
                // instead of `*= 0.995`, which moves negative dB values upward toward 0 dB!
                let decayed = (self.peaks[i] - 0.3).max(new_level);
                self.peaks[i] = match self.floor_db {
                    Some(floor) => decayed.max(floor),
                    None => decayed,
                };
            } else {
                self.peaks[i] = (self.peaks[i] * 0.995).max(new_level);
            }
        }
    }

    /// Frame-rate-independent meter ballistics using elapsed `dt_secs`.
    ///
    /// `attack_tau_secs` and `release_tau_secs` are exponential first-order time
    /// constants in seconds; `peak_fall_per_sec` is the linear peak decay rate
    /// (e.g. `20.0` dB/s in dBFS mode or `0.3` units/s in normalized linear mode).
    pub fn update_with_dt(
        &mut self,
        new_levels: &[f32],
        dt_secs: f32,
        attack_tau_secs: f32,
        release_tau_secs: f32,
        peak_fall_per_sec: f32,
    ) {
        let dt = if dt_secs.is_finite() {
            dt_secs.max(0.0)
        } else {
            0.0
        };
        let fall = if peak_fall_per_sec.is_finite() {
            peak_fall_per_sec.max(0.0) * dt
        } else {
            0.0
        };

        for (i, &raw_level) in new_levels.iter().take(self.levels.len()).enumerate() {
            let new_level = match self.floor_db {
                Some(floor) => {
                    if raw_level.is_finite() {
                        raw_level.max(floor)
                    } else {
                        floor
                    }
                }
                None => {
                    if raw_level.is_finite() {
                        raw_level
                    } else {
                        self.levels[i]
                    }
                }
            };
            let tau = if new_level > self.levels[i] {
                attack_tau_secs
            } else {
                release_tau_secs
            };
            let alpha = if !tau.is_finite() || tau <= 0.0 {
                1.0
            } else {
                (1.0 - (-dt / tau).exp()).clamp(0.0, 1.0)
            };
            self.levels[i] += alpha * (new_level - self.levels[i]);

            if new_level >= self.peaks[i] {
                self.peaks[i] = new_level;
            } else {
                let decayed = (self.peaks[i] - fall).max(new_level);
                self.peaks[i] = match self.floor_db {
                    Some(floor) => decayed.max(floor),
                    None => decayed,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::MeterFifo;
    use super::MeterData;

    #[test]
    fn new_initializes_channels() {
        let data = MeterData::new(4);
        assert_eq!(data.levels.len(), 4);
        assert_eq!(data.peaks.len(), 4);
        assert_eq!(data.names.len(), 4);
        assert!(data.levels.iter().all(|&v| v == 0.0));
        assert!(data.peaks.iter().all(|&v| v == 0.0));
        assert_eq!(data.names[0], "CH1");
        assert_eq!(data.names[3], "CH4");
    }

    #[test]
    fn update_applies_smoothing_and_tracks_peaks() {
        let mut data = MeterData::new(2);
        data.update(&[1.0, 0.5], 0.5);
        assert!((data.levels[0] - 0.5).abs() < 1e-6);
        assert_eq!(data.peaks[0], 1.0);

        data.update(&[0.8, 0.6], 0.5);
        assert!(data.peaks[0] > 0.99 && data.peaks[0] <= 1.0);
        assert!(data.peaks[1] > 0.5);
    }

    #[test]
    fn negative_dbfs_peaks_decay_downward_not_upward() {
        let mut data = MeterData::new_db(2, -100.0);
        data.update(&[-20.0, -6.0], 0.0);
        assert_eq!(data.peaks[0], -20.0);
        assert_eq!(data.peaks[1], -6.0);

        // Drop signal to -60 dB: peaks must fall strictly below -20 / -6 dB,
        // never creep upward toward 0 dB!
        data.update(&[-60.0, -60.0], 0.5);
        assert!(data.peaks[0] < -20.0 && data.peaks[0] >= -60.0);
        assert!(data.peaks[1] < -6.0 && data.peaks[1] >= -60.0);

        // Also verify MeterData::new handles negative dBFS inputs decaying downward.
        let mut generic = MeterData::new(1);
        generic.peaks[0] = -20.0;
        generic.update(&[-50.0], 0.5);
        assert!((generic.peaks[0] - (-20.3)).abs() < 1e-5);
    }

    #[test]
    fn update_with_dt_applies_time_constant_ballistics() {
        let mut data = MeterData::new_db(1, -90.0);
        // Fast attack (tau = 5ms) over 50ms reaches target closely.
        data.update_with_dt(&[-12.0], 0.050, 0.005, 0.300, 20.0);
        assert!(data.levels[0] > -12.1);
        assert_eq!(data.peaks[0], -12.0);

        // Silence (-90 dB) for 100ms decays peak by 20 dB/s * 0.1s = 2.0 dB.
        data.update_with_dt(&[-90.0], 0.100, 0.005, 0.300, 20.0);
        assert!((data.peaks[0] - (-14.0)).abs() < 1e-4);
        assert!(data.levels[0] < -12.0 && data.levels[0] > -90.0);
    }

    #[test]
    fn update_from_fifo_applies_fresh_frames_only() {
        let fifo = MeterFifo::new(2);
        let mut data = MeterData::new(2);
        let mut scratch = Vec::new();

        assert!(!data.update_from_fifo(&fifo, &mut scratch, 0.0));
        assert!(data.levels.iter().all(|&v| v == 0.0));

        fifo.push_frame(&[1.0, 0.5]);
        assert!(data.update_from_fifo(&fifo, &mut scratch, 0.0));
        assert!((data.levels[0] - 1.0).abs() < 1e-6);
        assert!((data.levels[1] - 0.5).abs() < 1e-6);

        assert!(!data.update_from_fifo(&fifo, &mut scratch, 0.0));
    }

    #[test]
    fn update_ignores_extra_channels() {
        let mut data = MeterData::new(1);
        data.update(&[1.0, 2.0, 3.0], 0.0);
        assert_eq!(data.levels.len(), 1);
        assert_eq!(data.levels[0], 1.0);
    }
}
