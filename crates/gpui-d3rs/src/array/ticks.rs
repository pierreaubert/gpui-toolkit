//! Tick generation utilities
//!
//! Provides functions for generating nice tick values for axes and scales.
//! This is the single tick implementation; `scale::ticks` delegates here.

/// Hard cap on generated ticks: `count`/interval arguments are
/// caller-controlled, so generation never allocates past this.
pub const MAX_TICKS: usize = 10_000;

/// Generate nice linear ticks for a given domain.
///
/// Uses Wilkinson's algorithm to generate approximately `count` tick values
/// that are "nice" (round numbers).
///
/// # Example
///
/// ```
/// use d3rs::array::ticks;
///
/// let t = ticks(0.0, 100.0, 5);
/// assert!(t.len() >= 5);
/// assert!(t[0] <= 0.0);
/// assert!(*t.last().unwrap() >= 100.0);
/// ```
pub fn ticks(start: f64, stop: f64, count: usize) -> Vec<f64> {
    if !start.is_finite() || !stop.is_finite() {
        return Vec::new();
    }
    if count == 0 || start == stop {
        return vec![start];
    }
    let count = count.min(MAX_TICKS);

    let (start, stop, reverse) = if start > stop {
        (stop, start, true)
    } else {
        (start, stop, false)
    };

    let step = tick_step(start, stop, count);
    if step == 0.0 || !step.is_finite() {
        return vec![start];
    }

    let mut result = stepped_ticks(start, stop, step);
    if result.is_empty() {
        return vec![start];
    }

    if reverse {
        result.reverse();
    }

    result
}

/// Ticks at multiples of `step` inside `[start, stop]` (`start <= stop`,
/// `step > 0`), capped at [`MAX_TICKS`]. Empty when no multiple lies inside.
///
/// Fractional steps divide integers (`i / (1 / step)`) instead of
/// multiplying (`i * step`), matching d3-array's tick generation: `3 * 0.1`
/// is `0.30000000000000004` in binary64, while `3 / 10` rounds to the same
/// value as the `0.3` literal, so fractional ticks stay clean decimals.
fn stepped_ticks(start: f64, stop: f64, step: f64) -> Vec<f64> {
    if step >= 1.0 {
        let r0 = (start / step).ceil();
        let r1 = (stop / step).floor();
        if !r0.is_finite() || !r1.is_finite() || r1 < r0 {
            return Vec::new();
        }
        let n = ((r1 - r0) as usize).saturating_add(1).min(MAX_TICKS);
        (0..n).map(|i| (r0 + i as f64) * step).collect()
    } else {
        let inv = 1.0 / step;
        if !inv.is_finite() {
            return Vec::new();
        }
        let r0 = (start * inv).ceil();
        let r1 = (stop * inv).floor();
        if !r0.is_finite() || !r1.is_finite() || r1 < r0 {
            return Vec::new();
        }
        let n = ((r1 - r0) as usize).saturating_add(1).min(MAX_TICKS);
        (0..n).map(|i| (r0 + i as f64) / inv).collect()
    }
}

/// Compute the step size for generating approximately `count` ticks.
///
/// # Example
///
/// ```
/// use d3rs::array::tick_step;
///
/// let step = tick_step(0.0, 100.0, 10);
/// assert_eq!(step, 10.0);
/// ```
pub fn tick_step(start: f64, stop: f64, count: usize) -> f64 {
    if count == 0 || !start.is_finite() || !stop.is_finite() {
        return 0.0;
    }

    let step0 = (stop - start).abs() / count as f64;
    let step1 = 10_f64.powf(step0.log10().floor());

    let error = step0 / step1;

    // d3-array tickStep thresholds: e10 = sqrt(50), e5 = sqrt(10), e2 = sqrt(2).
    if error >= 50.0_f64.sqrt() {
        step1 * 10.0
    } else if error >= 10.0_f64.sqrt() {
        step1 * 5.0
    } else if error >= 2.0_f64.sqrt() {
        step1 * 2.0
    } else {
        step1
    }
}

/// Increment a nice step size to the next larger nice value.
///
/// Nice values are powers of 10, times 2 or 5.
pub fn tick_increment(start: f64, stop: f64, count: usize) -> f64 {
    if !start.is_finite() || !stop.is_finite() {
        return 0.0;
    }
    let step = (stop - start) / count.max(1) as f64;
    let power = step.log10().floor();
    let error = step / 10_f64.powf(power);

    // Same d3 thresholds as tick_step (d3-scale's tickIncrement).
    if error >= 50.0_f64.sqrt() {
        10_f64.powf(power + 1.0)
    } else if error >= 10.0_f64.sqrt() {
        5.0 * 10_f64.powf(power)
    } else if error >= 2.0_f64.sqrt() {
        2.0 * 10_f64.powf(power)
    } else {
        10_f64.powf(power)
    }
}

/// Extend the domain to nice round values.
///
/// Returns (`nice_start`, `nice_stop`) that encompass the original domain
/// and align with the tick step.
///
/// # Example
///
/// ```
/// use d3rs::array::nice;
///
/// let (start, stop) = nice(0.134, 0.867, 5);
/// assert!(start <= 0.134);
/// assert!(stop >= 0.867);
/// ```
pub fn nice(start: f64, stop: f64, count: usize) -> (f64, f64) {
    if start == stop {
        return (start, stop);
    }

    let (start, stop, reverse) = if start > stop {
        (stop, start, true)
    } else {
        (start, stop, false)
    };

    let step = tick_increment(start, stop, count);
    if step == 0.0 || !step.is_finite() {
        return if reverse {
            (stop, start)
        } else {
            (start, stop)
        };
    }

    let nice_start = (start / step).floor() * step;
    let nice_stop = (stop / step).ceil() * step;

    if reverse {
        (nice_stop, nice_start)
    } else {
        (nice_start, nice_stop)
    }
}

/// Find a "nice" number approximately equal to the range.
///
/// Nice numbers are 1, 2, or 5 times a power of 10.
/// If `round` is true, rounds the number, otherwise takes the ceiling.
///
/// # Example
///
/// ```
/// use d3rs::array::nice_number;
///
/// assert_eq!(nice_number(10.0, false), 10.0);
/// assert_eq!(nice_number(15.0, false), 20.0);
/// assert_eq!(nice_number(25.0, false), 50.0);
/// ```
pub fn nice_number(range: f64, round: bool) -> f64 {
    if range == 0.0 {
        return 0.0;
    }

    let exponent = range.abs().log10().floor();
    let fraction = range.abs() / 10_f64.powf(exponent);

    let nice_fraction = if round {
        if fraction < 1.5 {
            1.0
        } else if fraction < 3.0 {
            2.0
        } else if fraction < 7.0 {
            5.0
        } else {
            10.0
        }
    } else if fraction <= 1.0 {
        1.0
    } else if fraction <= 2.0 {
        2.0
    } else if fraction <= 5.0 {
        5.0
    } else {
        10.0
    };

    nice_fraction * 10_f64.powf(exponent) * range.signum()
}

/// Generate nice logarithmic ticks for a given domain.
///
/// Generates ticks at powers of the base, with optional subdivisions.
///
/// # Example
///
/// ```
/// use d3rs::array::log_ticks;
///
/// let t = log_ticks(1.0, 1000.0, 10.0, false);
/// assert_eq!(t, vec![1.0, 10.0, 100.0, 1000.0]);
/// ```
pub fn log_ticks(min: f64, max: f64, base: f64, subdivisions: bool) -> Vec<f64> {
    if !min.is_finite()
        || !max.is_finite()
        || !base.is_finite()
        || min <= 0.0
        || max <= 0.0
        || base <= 1.0
    {
        return vec![];
    }
    // Reversed domains (e.g. a log scale from 1000 down to 1) get the same
    // ticks in descending order instead of none.
    if min > max {
        let mut ticks = log_ticks(max, min, base, subdivisions);
        ticks.reverse();
        return ticks;
    }

    let log_min = min.log(base).floor();
    let log_max = max.log(base).ceil();

    let mut ticks = Vec::new();

    let mut exp = log_min;
    while exp <= log_max && ticks.len() < MAX_TICKS {
        let tick = base.powf(exp);

        if tick >= min && tick <= max {
            ticks.push(tick);
        }

        // Add subdivisions (e.g., 20, 30, ..., 90 for base 10).
        // Subticks increase with `i`, so stop once past `max` (and at
        // the global cap) instead of iterating up to a huge base.
        if subdivisions && exp < log_max {
            for i in 2..base.ceil() as i32 {
                if ticks.len() >= MAX_TICKS {
                    break;
                }
                let sub_tick = tick * f64::from(i);
                if sub_tick > max {
                    break;
                }
                if sub_tick >= min {
                    ticks.push(sub_tick);
                }
            }
        }

        exp += 1.0;
    }

    ticks.sort_by(f64::total_cmp);
    ticks
}

/// Generate ticks at specific intervals (e.g., every 5, 10, etc.).
///
/// # Example
///
/// ```
/// use d3rs::array::ticks_interval;
///
/// let t = ticks_interval(0.0, 100.0, 20.0);
/// assert_eq!(t, vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
/// ```
pub fn ticks_interval(start: f64, stop: f64, interval: f64) -> Vec<f64> {
    if !start.is_finite() || !stop.is_finite() {
        return Vec::new();
    }
    if !interval.is_finite() || interval <= 0.0 || start == stop {
        return vec![start];
    }

    let (lo, hi, reverse) = if start > stop {
        (stop, start, true)
    } else {
        (start, stop, false)
    };
    let mut result = stepped_ticks(lo, hi, interval);
    if result.is_empty() {
        return vec![start];
    }
    if reverse {
        result.reverse();
    }
    result
}

/// Generate calendar-aware date/time ticks for Unix timestamps in seconds.
///
/// The selected interval is the closest common calendar interval to the
/// requested density. Month and year ticks are generated from Gregorian
/// boundaries rather than fixed-duration approximations.
pub fn time_ticks(start: f64, stop: f64, count: usize) -> Vec<f64> {
    use crate::time::{Interval, TimeInterval, duration};

    if count == 0 || start == stop || !start.is_finite() || !stop.is_finite() {
        return vec![start];
    }

    let (start, stop, reverse) = if start > stop {
        (stop, start, true)
    } else {
        (start, stop, false)
    };
    let count = count.min(MAX_TICKS);
    let target = (stop - start) / count as f64;
    let candidates = [
        (TimeInterval::Second, 1, duration::SECOND),
        (TimeInterval::Second, 5, 5 * duration::SECOND),
        (TimeInterval::Second, 15, 15 * duration::SECOND),
        (TimeInterval::Second, 30, 30 * duration::SECOND),
        (TimeInterval::Minute, 1, duration::MINUTE),
        (TimeInterval::Minute, 5, 5 * duration::MINUTE),
        (TimeInterval::Minute, 15, 15 * duration::MINUTE),
        (TimeInterval::Minute, 30, 30 * duration::MINUTE),
        (TimeInterval::Hour, 1, duration::HOUR),
        (TimeInterval::Hour, 3, 3 * duration::HOUR),
        (TimeInterval::Hour, 6, 6 * duration::HOUR),
        (TimeInterval::Hour, 12, 12 * duration::HOUR),
        (TimeInterval::Day, 1, duration::DAY),
        (TimeInterval::Day, 2, 2 * duration::DAY),
        (TimeInterval::Week, 1, duration::WEEK),
        (TimeInterval::Month, 1, 30 * duration::DAY),
        (TimeInterval::Month, 3, 90 * duration::DAY),
        (TimeInterval::Year, 1, 365 * duration::DAY),
        (TimeInterval::Year, 5, 5 * 365 * duration::DAY),
        (TimeInterval::Year, 10, 10 * 365 * duration::DAY),
    ];
    let &(interval, step, _) = candidates
        .iter()
        .min_by(|(_, _, left), (_, _, right)| {
            ((*left as f64 / target).ln().abs()).total_cmp(&((*right as f64 / target).ln().abs()))
        })
        .expect("time interval candidates are non-empty");

    let start = start.ceil().clamp(i64::MIN as f64, i64::MAX as f64) as i64;
    let stop = stop.floor().clamp(i64::MIN as f64, i64::MAX as f64) as i64;
    let mut result: Vec<f64> = interval
        .range(start, stop.saturating_add(1), step)
        .into_iter()
        .take(MAX_TICKS)
        .map(|timestamp| timestamp as f64)
        .collect();
    if reverse {
        result.reverse();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ticks() {
        let t = ticks(0.0, 100.0, 5);
        assert!(t.len() >= 5);
        assert!(t[0] <= 0.0);
        assert!(*t.last().unwrap() >= 100.0);
    }

    #[test]
    fn test_tick_step() {
        assert_eq!(tick_step(0.0, 100.0, 10), 10.0);
        assert_eq!(tick_step(0.0, 1.0, 10), 0.1);
    }

    #[test]
    fn test_nice() {
        let (start, stop) = nice(0.134, 0.867, 5);
        assert!(start <= 0.134);
        assert!(stop >= 0.867);
    }

    #[test]
    fn test_nice_number() {
        assert_eq!(nice_number(10.0, false), 10.0);
        assert_eq!(nice_number(15.0, false), 20.0);
        assert_eq!(nice_number(25.0, false), 50.0);
        assert_eq!(nice_number(75.0, false), 100.0);
    }

    #[test]
    fn test_log_ticks() {
        let t = log_ticks(1.0, 1000.0, 10.0, false);
        assert_eq!(t, vec![1.0, 10.0, 100.0, 1000.0]);
    }

    #[test]
    fn test_log_ticks_subdivisions() {
        let t = log_ticks(10.0, 100.0, 10.0, true);
        assert!(t.contains(&10.0));
        assert!(t.contains(&20.0));
        assert!(t.contains(&50.0));
        assert!(t.contains(&100.0));
    }

    #[test]
    fn test_ticks_interval() {
        let t = ticks_interval(0.0, 100.0, 20.0);
        assert_eq!(t, vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
    }

    #[test]
    fn time_ticks_use_calendar_month_boundaries() {
        const JAN_15_2024: f64 = 1_705_276_800.0;
        const MAY_15_2024: f64 = 1_715_731_200.0;
        const FEB_1_2024: f64 = 1_706_745_600.0;
        const MAR_1_2024: f64 = 1_709_251_200.0;
        const APR_1_2024: f64 = 1_711_929_600.0;
        const MAY_1_2024: f64 = 1_714_521_600.0;

        assert_eq!(
            time_ticks(JAN_15_2024, MAY_15_2024, 4),
            vec![FEB_1_2024, MAR_1_2024, APR_1_2024, MAY_1_2024]
        );
    }

    #[test]
    fn time_ticks_preserve_reverse_domains() {
        const JAN_15_2024: f64 = 1_705_276_800.0;
        const MAY_15_2024: f64 = 1_715_731_200.0;
        let forward = time_ticks(JAN_15_2024, MAY_15_2024, 4);
        let mut reverse = time_ticks(MAY_15_2024, JAN_15_2024, 4);
        reverse.reverse();
        assert_eq!(reverse, forward);
    }

    #[test]
    fn test_ticks_reverse() {
        let t = ticks(100.0, 0.0, 5);
        assert!(t[0] >= t[1]); // Descending order
    }

    #[test]
    fn hostile_inputs_stay_bounded() {
        assert!(ticks(f64::NAN, 1.0, 10).is_empty());
        assert!(ticks(0.0, f64::INFINITY, 10).is_empty());
        assert!(ticks_interval(f64::NAN, 1.0, 0.5).is_empty());
        assert_eq!(ticks_interval(0.0, 1.0, f64::NAN), vec![0.0]);
        // Tiny interval over a huge range truncates at the cap.
        assert_eq!(ticks_interval(0.0, 1e12, 1.0).len(), MAX_TICKS);
        assert_eq!(ticks(0.0, 100.0, usize::MAX).len(), MAX_TICKS);
        assert!(log_ticks(1.0, 10.0, f64::INFINITY, true).is_empty());
        assert!(log_ticks(1.0, 10.0, f64::NAN, true).is_empty());
        // Huge base with subdivisions must not iterate ~base times.
        assert!(log_ticks(1.0, 100.0, 1e9, true).len() <= MAX_TICKS);
        assert!(time_ticks(0.0, 1e12, usize::MAX).len() <= MAX_TICKS);
    }

    #[test]
    fn fractional_ticks_are_clean_decimals() {
        // d3-array divides integers for fractional steps, so ticks equal the
        // decimal literals bit-for-bit; `i * 0.1` would give
        // 0.30000000000000004 at i = 3.
        assert_eq!(
            ticks(0.0, 1.0, 10),
            vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0]
        );
        assert_eq!(ticks(0.11, 0.89, 5), vec![0.2, 0.4, 0.6, 0.8]);
        assert_eq!(
            ticks_interval(0.0, 0.5, 0.1),
            vec![0.0, 0.1, 0.2, 0.3, 0.4, 0.5]
        );
        // Integer-step ticks are unchanged.
        assert_eq!(
            ticks(0.0, 100.0, 5),
            vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]
        );
        assert_eq!(
            ticks_interval(1.0, 0.0, 0.25),
            vec![1.0, 0.75, 0.5, 0.25, 0.0]
        );
    }

    #[test]
    fn log_ticks_reverse_with_domain() {
        assert_eq!(
            log_ticks(1000.0, 1.0, 10.0, false),
            vec![1000.0, 100.0, 10.0, 1.0]
        );
    }

    #[test]
    fn test_log_ticks_non_integer_base() {
        // Base 3.5 should use ceil(3.5) = 4 for subdivision count
        let t = log_ticks(1.0, 50.0, 3.5, true);
        assert!(t.contains(&1.0));
        assert!(t.contains(&3.5));
        // Should include subdivisions: 1*2=2, 1*3=3, 3.5*2=7, 3.5*3=10.5
        assert!(t.contains(&2.0));
        assert!(t.contains(&3.0));
        assert!(t.contains(&7.0));
        assert!(t.contains(&10.5));
    }
}
