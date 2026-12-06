//! Identity, Radial, and Piecewise continuous scales (`d3.scaleIdentity`, `d3.scaleRadial`,
//! and polylinear `d3.scaleLinear().domain([...]).range([...])`).

use super::{Scale, generate_linear_ticks};
use crate::array::tick_step;

/// Identity scale mapping `x -> x` directly (`d3.scaleIdentity()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IdentityScale {
    domain_min: f64,
    domain_max: f64,
}

impl Default for IdentityScale {
    fn default() -> Self {
        Self::new()
    }
}

impl IdentityScale {
    pub fn new() -> Self {
        Self {
            domain_min: 0.0,
            domain_max: 1.0,
        }
    }

    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.domain_min = min;
        self.domain_max = max;
        self
    }

    pub fn range(self, min: f64, max: f64) -> Self {
        self.domain(min, max)
    }

    pub fn nice(mut self, count: usize) -> Self {
        let step = tick_step(self.domain_min, self.domain_max, count.max(1));
        if step.is_finite() && step != 0.0 {
            if step > 0.0 {
                self.domain_min = (self.domain_min / step).floor() * step;
                self.domain_max = (self.domain_max / step).ceil() * step;
            } else {
                self.domain_min = (self.domain_min / step).ceil() * step;
                self.domain_max = (self.domain_max / step).floor() * step;
            }
        }
        self
    }
}

impl Scale<f64, f64> for IdentityScale {
    fn scale(&self, value: f64) -> f64 {
        value
    }

    fn invert(&self, value: f64) -> Option<f64> {
        Some(value)
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        generate_linear_ticks(self.domain_min, self.domain_max, count)
    }

    fn domain(&self) -> (f64, f64) {
        (self.domain_min, self.domain_max)
    }

    fn range(&self) -> (f64, f64) {
        (self.domain_min, self.domain_max)
    }
}

/// Radial scale where squared output radius varies linearly with input (`d3.scaleRadial()`),
/// so circular area scales proportionally to input magnitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadialScale {
    domain_min: f64,
    domain_max: f64,
    range_min: f64,
    range_max: f64,
    clamped: bool,
    round: bool,
}

impl Default for RadialScale {
    fn default() -> Self {
        Self::new()
    }
}

impl RadialScale {
    pub fn new() -> Self {
        Self {
            domain_min: 0.0,
            domain_max: 1.0,
            range_min: 0.0,
            range_max: 1.0,
            clamped: false,
            round: false,
        }
    }

    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.domain_min = min;
        self.domain_max = max;
        self
    }

    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.range_min = min;
        self.range_max = max;
        self
    }

    pub fn clamp(mut self, clamped: bool) -> Self {
        self.clamped = clamped;
        self
    }

    pub fn round(mut self, round: bool) -> Self {
        self.round = round;
        self
    }

    pub fn nice(mut self, count: usize) -> Self {
        let step = tick_step(self.domain_min, self.domain_max, count.max(1));
        if step.is_finite() && step != 0.0 {
            if step > 0.0 {
                self.domain_min = (self.domain_min / step).floor() * step;
                self.domain_max = (self.domain_max / step).ceil() * step;
            } else {
                self.domain_min = (self.domain_min / step).ceil() * step;
                self.domain_max = (self.domain_max / step).floor() * step;
            }
        }
        self
    }

    #[inline]
    fn signed_square(r: f64) -> f64 {
        r.signum() * r * r
    }

    #[inline]
    fn signed_sqrt(v: f64) -> f64 {
        v.signum() * v.abs().sqrt()
    }
}

impl Scale<f64, f64> for RadialScale {
    fn scale(&self, mut value: f64) -> f64 {
        if self.clamped {
            value = value.clamp(
                self.domain_min.min(self.domain_max),
                self.domain_min.max(self.domain_max),
            );
        }
        let span = self.domain_max - self.domain_min;
        let sq0 = Self::signed_square(self.range_min);
        let sq1 = Self::signed_square(self.range_max);
        let sq = if span == 0.0 {
            f64::midpoint(sq0, sq1)
        } else {
            let t = (value - self.domain_min) / span;
            sq0 + t * (sq1 - sq0)
        };
        let out = Self::signed_sqrt(sq);
        if self.round { out.round() } else { out }
    }

    fn invert(&self, value: f64) -> Option<f64> {
        let sq0 = Self::signed_square(self.range_min);
        let sq1 = Self::signed_square(self.range_max);
        let sq_span = sq1 - sq0;
        if sq_span == 0.0 {
            return Some(self.domain_min);
        }
        let sq = Self::signed_square(value);
        let mut t = (sq - sq0) / sq_span;
        if self.clamped {
            t = t.clamp(0.0, 1.0);
        }
        Some(self.domain_min + t * (self.domain_max - self.domain_min))
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        generate_linear_ticks(self.domain_min, self.domain_max, count)
    }

    fn domain(&self) -> (f64, f64) {
        (self.domain_min, self.domain_max)
    }

    fn range(&self) -> (f64, f64) {
        (self.range_min, self.range_max)
    }
}

/// Multi-segment piecewise linear scale (`d3.scaleLinear().domain([d0, d1, ...]).range([r0, r1, ...])`).
#[derive(Debug, Clone, PartialEq)]
pub struct PiecewiseScale {
    domain_stops: Vec<f64>,
    range_stops: Vec<f64>,
    clamped: bool,
}

impl Default for PiecewiseScale {
    fn default() -> Self {
        Self::new()
    }
}

impl PiecewiseScale {
    pub fn new() -> Self {
        Self {
            domain_stops: vec![0.0, 1.0],
            range_stops: vec![0.0, 1.0],
            clamped: false,
        }
    }

    pub fn domain(mut self, stops: impl Into<Vec<f64>>) -> Self {
        self.domain_stops = stops.into();
        self
    }

    pub fn range(mut self, stops: impl Into<Vec<f64>>) -> Self {
        self.range_stops = stops.into();
        self
    }

    pub fn clamp(mut self, clamped: bool) -> Self {
        self.clamped = clamped;
        self
    }

    pub fn domain_stops(&self) -> &[f64] {
        &self.domain_stops
    }

    pub fn range_stops(&self) -> &[f64] {
        &self.range_stops
    }
}

impl Scale<f64, f64> for PiecewiseScale {
    fn scale(&self, mut value: f64) -> f64 {
        let k = self.domain_stops.len().min(self.range_stops.len());
        if k == 0 {
            return 0.0;
        }
        if k == 1 {
            return self.range_stops[0];
        }

        let d = &self.domain_stops[..k];
        let r = &self.range_stops[..k];
        let descending = d[k - 1] < d[0];

        if self.clamped {
            let lo = d[0].min(d[k - 1]);
            let hi = d[0].max(d[k - 1]);
            value = value.clamp(lo, hi);
        }

        let seg = if descending {
            d[1..k - 1].partition_point(|&stop| stop >= value)
        } else {
            d[1..k - 1].partition_point(|&stop| stop <= value)
        };

        let d0 = d[seg];
        let d1 = d[seg + 1];
        let r0 = r[seg];
        let r1 = r[seg + 1];
        let span = d1 - d0;
        if span == 0.0 {
            f64::midpoint(r0, r1)
        } else {
            r0 + ((value - d0) / span) * (r1 - r0)
        }
    }

    fn invert(&self, value: f64) -> Option<f64> {
        let k = self.domain_stops.len().min(self.range_stops.len());
        if k == 0 {
            return None;
        }
        if k == 1 {
            return Some(self.domain_stops[0]);
        }

        let d = &self.domain_stops[..k];
        let r = &self.range_stops[..k];
        let descending = r[k - 1] < r[0];
        let mut v = value;
        if self.clamped {
            let lo = r[0].min(r[k - 1]);
            let hi = r[0].max(r[k - 1]);
            v = v.clamp(lo, hi);
        }

        let seg = if descending {
            r[1..k - 1].partition_point(|&stop| stop >= v)
        } else {
            r[1..k - 1].partition_point(|&stop| stop <= v)
        };

        let r0 = r[seg];
        let r1 = r[seg + 1];
        let span = r1 - r0;
        if span == 0.0 {
            Some(f64::midpoint(d[seg], d[seg + 1]))
        } else {
            Some(d[seg] + ((v - r0) / span) * (d[seg + 1] - d[seg]))
        }
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        let (lo, hi) = self.domain();
        generate_linear_ticks(lo, hi, count)
    }

    fn domain(&self) -> (f64, f64) {
        let k = self.domain_stops.len();
        if k == 0 {
            (0.0, 1.0)
        } else {
            (self.domain_stops[0], self.domain_stops[k - 1])
        }
    }

    fn range(&self) -> (f64, f64) {
        let k = self.range_stops.len();
        if k == 0 {
            (0.0, 1.0)
        } else {
            (self.range_stops[0], self.range_stops[k - 1])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_radial_and_piecewise_scales_work() {
        let id = IdentityScale::new().domain(0.0, 100.0);
        assert_eq!(id.scale(42.5), 42.5);
        assert_eq!(id.invert(42.5), Some(42.5));

        let radial = RadialScale::new().domain(0.0, 100.0).range(0.0, 10.0);
        // At 25% of domain, area is 25% so radius is `sqrt(0.25) * 10 = 5.0`.
        assert!((radial.scale(25.0) - 5.0).abs() < 1e-10);
        assert!((radial.invert(5.0).unwrap() - 25.0).abs() < 1e-10);

        let poly = PiecewiseScale::new()
            .domain(vec![-1.0, 0.0, 1.0])
            .range(vec![0.0, 50.0, 200.0]);
        assert!((poly.scale(-0.5) - 25.0).abs() < 1e-10);
        assert!((poly.scale(0.5) - 125.0).abs() < 1e-10);
        assert!((poly.invert(125.0).unwrap() - 0.5).abs() < 1e-10);
    }
}
