//! Logarithmic scale implementation

use super::{Scale, generate_log_ticks};

/// A logarithmic scale maps a continuous domain (all-positive or all-negative) to a
/// continuous range using logarithmic transformation (`d3.scaleLog()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LogScale {
    domain_min: f64,
    domain_max: f64,
    range_min: f64,
    range_max: f64,
    base: f64,
    clamped: bool,
    negative: bool,
    ln_min: f64,
    inv_ln_span: f64,
    ln_base: f64,
}

impl Default for LogScale {
    fn default() -> Self {
        Self::new()
    }
}

impl LogScale {
    /// Create a new logarithmic scale with default domain `[1, 10]` and range `[0, 1]`, base `10`.
    pub fn new() -> Self {
        let mut s = Self {
            domain_min: 1.0,
            domain_max: 10.0,
            range_min: 0.0,
            range_max: 1.0,
            base: 10.0,
            clamped: true,
            negative: false,
            ln_min: 0.0,
            inv_ln_span: 1.0 / 10.0_f64.ln(),
            ln_base: 10.0_f64.ln(),
        };
        s.recompute_cache();
        s
    }

    #[inline]
    fn signed_ln(x: f64, negative: bool) -> f64 {
        if negative {
            -((-x).max(f64::MIN_POSITIVE).ln())
        } else {
            x.max(f64::MIN_POSITIVE).ln()
        }
    }

    #[inline]
    fn recompute_cache(&mut self) {
        self.negative = self.domain_min < 0.0 && self.domain_max < 0.0;
        self.ln_base = self.base.ln();
        self.ln_min = Self::signed_ln(self.domain_min, self.negative);
        let ln_max = Self::signed_ln(self.domain_max, self.negative);
        let span = ln_max - self.ln_min;
        self.inv_ln_span = if span != 0.0 && span.is_finite() {
            1.0 / span
        } else {
            0.0
        };
    }

    /// Set the domain (input extent).
    ///
    /// Both bounds must be strictly positive (`min > 0 && max > 0`) or strictly negative
    /// (`min < 0 && max < 0`, matching `d3.scaleLog()`). Domains crossing or including zero
    /// panic in debug mode.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        let same_sign_nonzero = (min > 0.0 && max > 0.0) || (min < 0.0 && max < 0.0);
        debug_assert!(
            same_sign_nonzero,
            "Log scale domain minimum must be positive (or both bounds strictly negative), got ({min}, {max})"
        );
        self.domain_min = min;
        self.domain_max = max;
        self.recompute_cache();
        self
    }

    /// Set the range (output extent).
    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.range_min = min;
        self.range_max = max;
        self
    }

    /// Set the logarithmic base (default is 10).
    pub fn base(mut self, base: f64) -> Self {
        debug_assert!(
            base > 0.0 && base != 1.0,
            "Log scale base must be positive and not 1.0"
        );
        self.base = base;
        self.recompute_cache();
        self
    }

    /// Snap the domain outward to exact powers of `self.base` (`d3.scaleLog().nice()`).
    pub fn nice(mut self) -> Self {
        if self.ln_base == 0.0 || !self.ln_base.is_finite() {
            return self;
        }
        let reversed = self.domain_max < self.domain_min;
        let (lo, hi) = if reversed {
            (self.domain_max, self.domain_min)
        } else {
            (self.domain_min, self.domain_max)
        };

        let (nice_lo, nice_hi) = if self.negative {
            // `lo` has larger magnitude (`e.g. -85 -> -100`), `hi` has smaller magnitude (`e.g. -1.5 -> -1`).
            let p_lo = ((-lo).ln() / self.ln_base).ceil();
            let p_hi = ((-hi).ln() / self.ln_base).floor();
            (-self.base.powf(p_lo), -self.base.powf(p_hi))
        } else {
            let p_lo = (lo.ln() / self.ln_base).floor();
            let p_hi = (hi.ln() / self.ln_base).ceil();
            (self.base.powf(p_lo), self.base.powf(p_hi))
        };

        if reversed {
            self.domain_min = nice_hi;
            self.domain_max = nice_lo;
        } else {
            self.domain_min = nice_lo;
            self.domain_max = nice_hi;
        }
        self.recompute_cache();
        self
    }

    /// Convenience method to set range from `0.0` to `max`.
    pub fn range_normalized(self, max: f64) -> Self {
        self.range(0.0, max)
    }

    /// Enable or disable clamping.
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.clamped = enabled;
        self
    }

    /// Check if clamping is enabled.
    pub fn is_clamped(&self) -> bool {
        self.clamped
    }
}

impl Scale<f64, f64> for LogScale {
    fn scale(&self, value: f64) -> f64 {
        if self.inv_ln_span == 0.0 {
            return f64::midpoint(self.range_min, self.range_max);
        }

        let value = if self.clamped {
            value.clamp(
                self.domain_min.min(self.domain_max),
                self.domain_min.max(self.domain_max),
            )
        } else {
            value
        };

        if (self.negative && value >= 0.0) || (!self.negative && value <= 0.0) {
            return f64::NAN;
        }

        let ln_val = Self::signed_ln(value, self.negative);
        let t = (ln_val - self.ln_min) * self.inv_ln_span;
        self.range_min + t * (self.range_max - self.range_min)
    }

    fn invert(&self, value: f64) -> Option<f64> {
        if self.inv_ln_span == 0.0 || self.range_max == self.range_min {
            return Some(self.domain_min);
        }

        let value = if self.clamped {
            value.clamp(
                self.range_min.min(self.range_max),
                self.range_min.max(self.range_max),
            )
        } else {
            value
        };

        let t = (value - self.range_min) / (self.range_max - self.range_min);
        let signed_ln = self.ln_min + t / self.inv_ln_span;
        if self.negative {
            Some(-((-signed_ln).exp()))
        } else {
            Some(signed_ln.exp())
        }
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        let subdivisions = count > 10;
        if self.negative {
            let mut pos_ticks =
                generate_log_ticks(-self.domain_max, -self.domain_min, self.base, subdivisions);
            for t in &mut pos_ticks {
                *t = -*t;
            }
            pos_ticks.reverse();
            pos_ticks
        } else {
            generate_log_ticks(self.domain_min, self.domain_max, self.base, subdivisions)
        }
    }

    fn domain(&self) -> (f64, f64) {
        (self.domain_min, self.domain_max)
    }

    fn range(&self) -> (f64, f64) {
        (self.range_min, self.range_max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_relative_eq;

    #[test]
    fn test_log_scale_basic() {
        let scale = LogScale::new().domain(1.0, 1000.0).range(0.0, 1.0);

        assert_relative_eq!(scale.scale(1.0), 0.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(10.0), 1.0 / 3.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(100.0), 2.0 / 3.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(1000.0), 1.0, epsilon = 1e-10);
    }

    #[test]
    fn test_log_scale_negative_domain_and_nice_and_degenerate() {
        let neg = LogScale::new().domain(-85.0, -1.5).range(0.0, 200.0).nice();
        assert_relative_eq!(Scale::domain(&neg).0, -100.0, epsilon = 1e-9);
        assert_relative_eq!(Scale::domain(&neg).1, -1.0, epsilon = 1e-9);
        assert_relative_eq!(neg.scale(-100.0), 0.0, epsilon = 1e-9);
        assert_relative_eq!(neg.scale(-10.0), 100.0, epsilon = 1e-9);
        assert_relative_eq!(neg.scale(-1.0), 200.0, epsilon = 1e-9);
        assert_relative_eq!(neg.invert(100.0).unwrap(), -10.0, epsilon = 1e-6);

        let degen = LogScale::new().domain(10.0, 10.0).range(20.0, 80.0);
        assert_relative_eq!(degen.scale(10.0), 50.0, epsilon = 1e-10);
    }

    #[test]
    fn test_log_scale_frequency() {
        let scale = LogScale::new().domain(20.0, 20000.0).range(0.0, 1.0);

        assert_relative_eq!(scale.scale(20.0), 0.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(20000.0), 1.0, epsilon = 1e-10);

        let geometric_mean = (20.0_f64 * 20000.0_f64).sqrt();
        assert_relative_eq!(scale.scale(geometric_mean), 0.5, epsilon = 1e-6);
    }

    #[test]
    fn test_log_scale_invert() {
        let scale = LogScale::new().domain(1.0, 1000.0).range(0.0, 500.0);

        assert_relative_eq!(scale.invert(0.0).unwrap(), 1.0, epsilon = 1e-6);
        assert_relative_eq!(scale.invert(500.0).unwrap(), 1000.0, epsilon = 1e-6);

        let mid_val = scale.invert(250.0).unwrap();
        assert_relative_eq!(mid_val, (1.0_f64 * 1000.0_f64).sqrt(), epsilon = 1e-6);
    }

    #[test]
    fn test_log_scale_base_2() {
        let scale = LogScale::new().domain(1.0, 16.0).range(0.0, 1.0).base(2.0);

        assert_relative_eq!(scale.scale(1.0), 0.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(2.0), 0.25, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(4.0), 0.5, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(8.0), 0.75, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(16.0), 1.0, epsilon = 1e-10);
    }

    #[test]
    fn test_log_scale_roundtrip() {
        let scale = LogScale::new().domain(1.0, 1000.0).range(0.0, 500.0);

        for value in [1.0, 10.0, 100.0, 1000.0] {
            let scaled = scale.scale(value);
            let inverted = scale.invert(scaled).unwrap();
            assert_relative_eq!(inverted, value, epsilon = 1e-6);
        }
    }

    #[test]
    fn test_log_scale_inverted_range() {
        let scale = LogScale::new().domain(1.0, 1000.0).range(500.0, 0.0);

        assert_relative_eq!(scale.scale(1.0), 500.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(1000.0), 0.0, epsilon = 1e-10);
    }

    #[test]
    fn test_log_scale_clamping() {
        let scale = LogScale::new().domain(10.0, 100.0).range(0.0, 1.0);

        assert_relative_eq!(scale.scale(5.0), 0.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(200.0), 1.0, epsilon = 1e-10);
    }

    #[test]
    fn test_log_scale_ticks() {
        let scale = LogScale::new().domain(1.0, 1000.0).range(0.0, 1.0);

        let ticks = scale.ticks(5);

        assert!(ticks.contains(&1.0));
        assert!(ticks.contains(&10.0));
        assert!(ticks.contains(&100.0));
        assert!(ticks.contains(&1000.0));
    }

    #[test]
    #[should_panic(expected = "Log scale domain minimum must be positive")]
    #[cfg(debug_assertions)]
    fn test_log_scale_negative_domain() {
        LogScale::new().domain(-10.0, 10.0);
    }

    #[test]
    fn test_log_scale_clamp_disabled() {
        let scale = LogScale::new()
            .domain(10.0, 100.0)
            .range(0.0, 1.0)
            .clamp(false);

        let clamped_scale = LogScale::new().domain(10.0, 100.0).range(0.0, 1.0);
        assert!(clamped_scale.is_clamped());

        assert!(!scale.is_clamped());
        assert!(scale.scale(1.0) < 0.0);
        assert!(scale.scale(1000.0) > 1.0);
    }

    #[test]
    fn test_log_scale_clamp_explicit() {
        let scale = LogScale::new()
            .domain(10.0, 100.0)
            .range(0.0, 1.0)
            .clamp(true);

        assert!(scale.is_clamped());
        assert_relative_eq!(scale.scale(5.0), 0.0, epsilon = 1e-10);
        assert_relative_eq!(scale.scale(200.0), 1.0, epsilon = 1e-10);
    }
}
