//! Cutting-plane geometry.

// Rust guideline compliant 2026-02-21

use crate::TransformError;

/// An oriented plane: points with positive signed distance are kept by a
/// positive half-space clip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// A point on the plane.
    pub origin: [f64; 3],
    /// Unit normal.
    pub normal: [f64; 3],
}

impl Plane {
    /// Creates a plane, normalizing the normal.
    ///
    /// # Errors
    ///
    /// Returns [`TransformError::Degenerate`] for a zero or non-finite normal.
    pub fn new(origin: [f64; 3], normal: [f64; 3]) -> Result<Self, TransformError> {
        let len = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        if !len.is_finite() || len == 0.0 {
            return Err(TransformError::Degenerate("plane normal is zero".into()));
        }
        Ok(Self {
            origin,
            normal: [normal[0] / len, normal[1] / len, normal[2] / len],
        })
    }

    /// Axis-aligned plane through the origin, for example `Plane::axis(2, 0.5)`.
    ///
    /// # Errors
    ///
    /// Returns [`TransformError::Degenerate`] when `axis` exceeds 2.
    pub fn axis(axis: usize, offset: f64) -> Result<Self, TransformError> {
        let mut normal = [0.0; 3];
        let mut origin = [0.0; 3];
        match axis {
            0..=2 => {
                normal[axis] = 1.0;
                origin[axis] = offset;
            }
            _ => {
                return Err(TransformError::Degenerate(format!(
                    "axis {axis} out of range"
                )));
            }
        }
        Ok(Self { origin, normal })
    }

    /// Signed distance of a point; positive on the normal side.
    #[must_use]
    pub fn distance(&self, point: [f64; 3]) -> f64 {
        (point[0] - self.origin[0]) * self.normal[0]
            + (point[1] - self.origin[1]) * self.normal[1]
            + (point[2] - self.origin[2]) * self.normal[2]
    }

    /// Linear interpolation factor where segment `a`-`b` crosses the plane.
    ///
    /// The factor is `da / (da - db)`, computed so the result is total:
    /// `distance` overflows to ±inf for finite positions near ±1e308, and
    /// the bare quotient would then return NaN (`inf / inf`) or collapse to
    /// 0.0 (finite / inf), which `cross_edge` smears into vertex positions
    /// via `lerp`. Halving both operands avoids the denominator overflow
    /// while preserving the interpolation ratio, mirroring the isosurface
    /// interpolation guard; non-finite operands resolve to the segment
    /// limits (one infinite endpoint puts the crossing at the finite
    /// endpoint, two infinite endpoints or NaN are directionless and take
    /// the neutral midpoint).
    #[must_use]
    pub fn crossing(da: f64, db: f64) -> f64 {
        if !da.is_finite() || !db.is_finite() {
            return if da.is_nan() || db.is_nan() || (da.is_infinite() && db.is_infinite()) {
                0.5
            } else if da.is_infinite() {
                1.0
            } else {
                0.0
            };
        }
        let denom = da - db;
        if denom.is_finite() {
            if denom == 0.0 {
                // Equidistant endpoints: no unique crossing; midpoint.
                return 0.5;
            }
            return da / denom;
        }
        // Overflowed difference of finite operands: halving avoids the
        // overflow while preserving the ratio (denominator stays finite
        // because |da * 0.5| and |db * 0.5| are each at most f64::MAX / 2).
        (da * 0.5) / (da * 0.5 - db * 0.5)
    }

    /// Point at factor `t` along segment `a`-`b`, avoiding `(b - a)` overflow
    /// when opposite-sign finite coordinates sit near `±f64::MAX`.
    #[must_use]
    pub fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
        std::array::from_fn(|axis| {
            let (u, v) = (a[axis], b[axis]);
            if u.is_sign_negative() == v.is_sign_negative() {
                if t <= 0.5 {
                    u + (v - u) * t
                } else {
                    v + (u - v) * (1.0 - t)
                }
            } else {
                u * (1.0 - t) + v * t
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_measures_distance() {
        let plane = Plane::new([0.0, 0.0, 1.0], [0.0, 0.0, 2.0]).unwrap();
        assert_eq!(plane.distance([0.0, 0.0, 3.0]), 2.0);
        assert_eq!(plane.distance([5.0, 5.0, 1.0]), 0.0);
    }

    #[test]
    fn crossing_denominator_overflow_returns_midpoint() {
        // Symmetric straddle of +-f64::MAX: the distance zero sits at the
        // midpoint. The bare quotient overflows `da - db` to +inf and
        // collapses t to 0.0, putting the crossing on endpoint `a`.
        assert_eq!(Plane::crossing(f64::MAX, -f64::MAX), 0.5);
        assert_eq!(Plane::crossing(-f64::MAX, f64::MAX), 0.5);
    }

    #[test]
    fn crossing_infinite_endpoint_distances_stay_finite() {
        // `distance` overflows to +-inf for finite positions near +-1e308;
        // the bare quotient then yields inf/inf = NaN, which `lerp` smears
        // into vertex positions. Limits: one infinite endpoint puts the
        // crossing at the finite endpoint, two infinite endpoints are
        // directionless (neutral midpoint), NaN carries no direction.
        assert_eq!(Plane::crossing(f64::INFINITY, -5.0), 1.0);
        assert_eq!(Plane::crossing(-f64::INFINITY, 5.0), 1.0);
        assert_eq!(Plane::crossing(5.0, -f64::INFINITY), 0.0);
        assert_eq!(Plane::crossing(f64::INFINITY, -f64::INFINITY), 0.5);
        assert!(Plane::crossing(f64::NAN, -5.0).is_finite());
        // Ordinary quotients keep the bare-quotient values.
        assert_eq!(Plane::crossing(3.0, -1.0), 0.75);
        assert_eq!(Plane::crossing(5.0, -5.0), 0.5);
    }
}
