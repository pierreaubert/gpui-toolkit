/// Maximum axis ticks generated here; bounds label layout work.
const MAX_LINEAR_TICKS: usize = 10_000;

pub(super) fn linear_step_ticks(min: f64, max: f64, step: f64) -> Vec<f64> {
    if !min.is_finite() || !max.is_finite() || !step.is_finite() || step <= 0.0 {
        return Vec::new();
    }
    let start = (min / step).ceil() * step;
    if !start.is_finite() {
        return Vec::new();
    }
    // Generate by index (`start + i * step`) instead of accumulating
    // `value += step`: a step below one ulp of the values is absorbed by
    // the addition, so the accumulated loop would never terminate.
    let count = ((max - start) / step + 1e-3).floor();
    let count = if count.is_finite() && count >= 0.0 {
        (count as usize).min(MAX_LINEAR_TICKS - 1)
    } else {
        0
    };
    let mut ticks: Vec<f64> = Vec::new();
    for i in 0..=count {
        let value = start + step * i as f64;
        if value > max + step * 1e-3 {
            break;
        }
        if ticks.last() != Some(&value) {
            ticks.push(value);
        }
    }
    ticks
}

/// d3-style "nice" step for `target` ticks across `[min, max]`: a
/// 1/2/5/10 power-of-ten multiple just under `range / target`.
pub(super) fn linear_nice_step(min: f64, max: f64, target: usize) -> f64 {
    let range = max - min;
    if !range.is_finite() || range <= 0.0 {
        return 1.0;
    }
    let raw = range / target.max(1) as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let error = raw / magnitude;
    let factor = if error >= 50f64.sqrt() {
        10.0
    } else if error >= 10f64.sqrt() {
        5.0
    } else if error >= 2f64.sqrt() {
        2.0
    } else {
        1.0
    };
    magnitude * factor
}

/// d3-style tick values across `[min, max]` aiming at `target` ticks.
/// Degenerate ranges yield the single endpoint; non-finite input yields
/// nothing.
pub(super) fn linear_nice_ticks(min: f64, max: f64, target: usize) -> Vec<f64> {
    if !min.is_finite() || !max.is_finite() {
        return Vec::new();
    }
    if min >= max {
        return vec![min];
    }
    linear_step_ticks(min, max, linear_nice_step(min, max, target))
}

/// Plain tick label: integers without decimals, fractions trimmed to four
/// decimals, `-0` normalized to `0`. Never scientific: values too small for
/// four decimals fall back to Rust's shortest representation.
pub(super) fn format_plain_tick(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{}", value as i64);
    }
    let trimmed = format!("{value:.4}");
    let trimmed = trimmed.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "0" || trimmed == "-0" {
        format!("{value}")
    } else {
        trimmed.to_string()
    }
}

pub(super) fn linear_subdivision_ticks(min: f64, max: f64, divisions: usize) -> Vec<f64> {
    if divisions == 0 || !min.is_finite() || !max.is_finite() || min >= max {
        return Vec::new();
    }
    (0..=divisions)
        .map(|i| min + (max - min) * i as f64 / divisions as f64)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_ticks_terminate_when_step_is_below_one_ulp() {
        // ulp(1e16) is 2 in binary64, so `value += 0.5` never advances;
        // index-based generation must still terminate
        // (qa/numeric/wolfram_cross_checks.wls: wolfram_ulp_absorption).
        assert_eq!(
            linear_step_ticks(1e16, 1e16 + 2.0, 0.5),
            vec![1e16, 1e16 + 2.0]
        );
        assert_eq!(
            linear_nice_ticks(1e16, 1e16 + 2.0, 5),
            vec![1e16, 1e16 + 2.0]
        );
        // Ordinary ranges keep their historical ticks.
        assert_eq!(
            linear_step_ticks(0.0, 100.0, 20.0),
            vec![0.0, 20.0, 40.0, 60.0, 80.0, 100.0]
        );
    }
}
