//! Time scale implementation

use super::interval::TimeInterval;
use crate::array::tick_step;
use crate::scale::Scale;

/// Candidate `(interval, step, approx_seconds)` table matching D3's `tickIntervals`.
const TICK_INTERVALS: &[(TimeInterval, i64, f64)] = &[
    (TimeInterval::Second, 1, 1.0),
    (TimeInterval::Second, 5, 5.0),
    (TimeInterval::Second, 15, 15.0),
    (TimeInterval::Second, 30, 30.0),
    (TimeInterval::Minute, 1, 60.0),
    (TimeInterval::Minute, 5, 300.0),
    (TimeInterval::Minute, 15, 900.0),
    (TimeInterval::Minute, 30, 1_800.0),
    (TimeInterval::Hour, 1, 3_600.0),
    (TimeInterval::Hour, 3, 10_800.0),
    (TimeInterval::Hour, 6, 21_600.0),
    (TimeInterval::Hour, 12, 43_200.0),
    (TimeInterval::Day, 1, 86_400.0),
    (TimeInterval::Day, 2, 172_800.0),
    (TimeInterval::Week, 1, 604_800.0),
    (TimeInterval::Month, 1, 2_592_000.0),
    (TimeInterval::Month, 3, 7_776_000.0),
    (TimeInterval::Year, 1, 31_536_000.0),
];

/// A time scale maps temporal domain to continuous range
///
/// Unlike linear scales, time scales use appropriate time intervals
/// for tick generation (seconds, minutes, hours, days, etc.).
///
/// # Example
///
/// ```
/// use d3rs::time::TimeScale;
/// use d3rs::scale::Scale;
///
/// let scale = TimeScale::new()
///     .domain(0, 86400) // One day in seconds
///     .range(0.0, 800.0);
///
/// // Half a day maps to the middle of the range
/// assert!((scale.scale(43200) - 400.0).abs() < 1e-6);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeScale {
    domain_min: i64,
    domain_max: i64,
    range_min: f64,
    range_max: f64,
    clamped: bool,
}

impl Default for TimeScale {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeScale {
    /// Create a new time scale with default domain and range
    pub fn new() -> Self {
        Self {
            domain_min: 0,
            domain_max: 1,
            range_min: 0.0,
            range_max: 1.0,
            clamped: false,
        }
    }

    /// Set the domain (timestamps in seconds since epoch)
    pub fn domain(mut self, min: i64, max: i64) -> Self {
        self.domain_min = min;
        self.domain_max = max;
        self
    }

    /// Set the range (output values)
    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.range_min = min;
        self.range_max = max;
        self
    }

    /// Enable or disable clamping
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.clamped = enabled;
        self
    }

    /// Adjust the domain to nice UTC calendar boundaries (`d3.scaleUtc().nice`).
    ///
    /// Uses true stepped `TimeInterval` calendar boundaries (never raw epoch integer division),
    /// preserving exact midnight, month, quarter, and year alignment.
    pub fn nice(mut self, count: Option<usize>) -> Self {
        if self.domain_min == self.domain_max {
            return self;
        }
        let target_count = count.unwrap_or(10).max(1);
        let reverse = self.domain_min > self.domain_max;
        let (lo, hi) = if reverse {
            (self.domain_max, self.domain_min)
        } else {
            (self.domain_min, self.domain_max)
        };

        let (interval, step) = self.best_interval_step(lo, hi, target_count);
        let nice_lo = interval.floor_step(lo, step);
        let nice_hi = interval.ceil_step(hi, step);

        if reverse {
            self.domain_min = nice_hi;
            self.domain_max = nice_lo;
        } else {
            self.domain_min = nice_lo;
            self.domain_max = nice_hi;
        }

        self
    }

    /// Get the domain minimum
    pub fn domain_min(&self) -> i64 {
        self.domain_min
    }

    /// Get the domain maximum
    pub fn domain_max(&self) -> i64 {
        self.domain_max
    }

    /// Create a copy of this scale
    pub fn copy(&self) -> Self {
        *self
    }

    /// Get time-appropriate ticks using D3's multi-step interval ladder
    /// (`1s, 5s, 15s, 30s, 1m, 5m, 15m, 30m, 1h, 3h, 6h, 12h, 1d, 2d, 1w, 1mo, 3mo, 1y+`).
    pub fn time_ticks(&self, count: usize) -> Vec<i64> {
        if count == 0 {
            return Vec::new();
        }
        if self.domain_min == self.domain_max {
            return vec![self.domain_min];
        }
        let reverse = self.domain_min > self.domain_max;
        let (lo, hi) = if reverse {
            (self.domain_max, self.domain_min)
        } else {
            (self.domain_min, self.domain_max)
        };

        let (interval, step) = self.best_interval_step(lo, hi, count);
        let mut ticks = Vec::new();
        let mut current = interval.ceil_step(lo, step);
        while current <= hi {
            ticks.push(current);
            let next = crate::time::Interval::offset(&interval, current, step);
            if next <= current {
                break;
            }
            current = next;
        }
        if reverse {
            ticks.reverse();
        }
        ticks
    }

    /// Choose the `(TimeInterval, step)` pair closest to `(hi - lo) / target_count` (`d3.utcTickInterval`).
    fn best_interval_step(&self, lo: i64, hi: i64, target_count: usize) -> (TimeInterval, i64) {
        let span = (hi - lo).unsigned_abs() as f64;
        let target = span / (target_count.max(1) as f64);

        let idx = TICK_INTERVALS.partition_point(|(_, _, secs)| *secs < target);
        if idx == TICK_INTERVALS.len() {
            let y0 = lo as f64 / 31_536_000.0;
            let y1 = hi as f64 / 31_536_000.0;
            let step = tick_step(y0, y1, target_count).abs().round().max(1.0) as i64;
            return (TimeInterval::Year, step);
        }
        if idx == 0 {
            return (TimeInterval::Second, 1);
        }
        let (prev_i, prev_s, prev_dur) = TICK_INTERVALS[idx - 1];
        let (curr_i, curr_s, curr_dur) = TICK_INTERVALS[idx];
        if target / prev_dur < curr_dur / target {
            (prev_i, prev_s)
        } else {
            (curr_i, curr_s)
        }
    }

    /// Get the appropriate time interval for the current domain
    pub fn interval(&self) -> TimeInterval {
        TimeInterval::for_span(self.domain_max - self.domain_min)
    }
}

impl Scale<i64, f64> for TimeScale {
    fn scale(&self, value: i64) -> f64 {
        let value = if self.clamped {
            value.clamp(
                self.domain_min.min(self.domain_max),
                self.domain_min.max(self.domain_max),
            )
        } else {
            value
        };

        let span = (self.domain_max - self.domain_min) as f64;
        if span == 0.0 {
            return f64::midpoint(self.range_min, self.range_max);
        }
        let t = (value - self.domain_min) as f64 / span;
        self.range_min + t * (self.range_max - self.range_min)
    }

    fn invert(&self, value: f64) -> Option<i64> {
        let value = if self.clamped {
            value.clamp(
                self.range_min.min(self.range_max),
                self.range_min.max(self.range_max),
            )
        } else {
            value
        };

        let t = (value - self.range_min) / (self.range_max - self.range_min);
        Some(self.domain_min + ((self.domain_max - self.domain_min) as f64 * t) as i64)
    }

    fn ticks(&self, count: usize) -> Vec<i64> {
        self.time_ticks(count)
    }

    fn domain(&self) -> (i64, i64) {
        (self.domain_min, self.domain_max)
    }

    fn range(&self) -> (f64, f64) {
        (self.range_min, self.range_max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_time_scale_basic() {
        let scale = TimeScale::new()
            .domain(0, 86400) // One day
            .range(0.0, 100.0);

        assert!((scale.scale(0) - 0.0).abs() < 1e-6);
        assert!((scale.scale(43200) - 50.0).abs() < 1e-6);
        assert!((scale.scale(86400) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn test_time_scale_invert() {
        let scale = TimeScale::new().domain(0, 86400).range(0.0, 100.0);

        assert_eq!(scale.invert(0.0).unwrap(), 0);
        assert_eq!(scale.invert(50.0).unwrap(), 43200);
        assert_eq!(scale.invert(100.0).unwrap(), 86400);
    }

    #[test]
    fn test_time_scale_clamped() {
        let scale = TimeScale::new()
            .domain(0, 86400)
            .range(0.0, 100.0)
            .clamp(true);

        assert!((scale.scale(-1000) - 0.0).abs() < 1e-6);
        assert!((scale.scale(100000) - 100.0).abs() < 1e-6);
    }

    #[test]
    fn test_time_scale_ticks() {
        let scale = TimeScale::new()
            .domain(0, 86400 * 7) // One week
            .range(0.0, 700.0);

        let ticks = scale.time_ticks(7);
        assert!(!ticks.is_empty());
        assert!(ticks.len() <= 14); // Reasonable number of ticks
    }

    #[test]
    fn test_time_scale_interval() {
        // 86400 seconds = 1 day, for_span returns Day for spans >= 1 day
        let day_scale = TimeScale::new().domain(0, 86400);
        assert_eq!(day_scale.interval(), TimeInterval::Day);

        // 7 days returns Week
        let week_scale = TimeScale::new().domain(0, 86400 * 7);
        assert_eq!(week_scale.interval(), TimeInterval::Week);
    }

    #[test]
    fn test_time_scale_multi_step_ticks_and_calendar_nice() {
        // 2 minutes with ~8 ticks -> 15-second steps (0, 15, ..., 120)
        let s = TimeScale::new().domain(0, 120);
        let ticks = s.time_ticks(8);
        assert_eq!(ticks, vec![0, 15, 30, 45, 60, 75, 90, 105, 120]);

        // Calendar year nice(): mid-February 2024 to November 2026 with ~3 ticks -> snaps to Jan 1!
        let feb_15_2024 = 1_707_955_200; // 2024-02-15 00:00:00 UTC
        let nov_10_2026 = 1_794_268_800; // 2026-11-10 00:00:00 UTC
        let niced = TimeScale::new().domain(feb_15_2024, nov_10_2026).nice(Some(3));
        assert_eq!(niced.domain_min(), 1_704_067_200); // 2024-01-01 00:00:00 UTC
        assert_eq!(niced.domain_max(), 1_798_761_600); // 2027-01-01 00:00:00 UTC
    }
}
