use super::super::path::Point;
use super::misc::basis_point;
use super::misc::cardinal_point;
use super::misc::catmull_rom_point;
use super::misc::natural_spline_derivs;

/// Interpolate using step function.
pub(super) fn interpolate_step(points: &[Point], position: f64) -> Vec<Point> {
    let mut result = Vec::with_capacity(points.len() * 2);

    for i in 0..points.len() {
        result.push(points[i]);

        if i < points.len() - 1 {
            let mid_x = points[i].x + (points[i + 1].x - points[i].x) * position;
            result.push(Point::new(mid_x, points[i].y));
            result.push(Point::new(mid_x, points[i + 1].y));
        }
    }

    result
}

/// Interpolate using basis spline.
pub(super) fn interpolate_basis(points: &[Point]) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let n = points.len();
    let subdivisions = 16;
    let mut result = Vec::with_capacity((n - 1) * subdivisions + 1);

    // Add reflected points for endpoints
    let p0 = Point::new(
        2.0 * points[0].x - points[1].x,
        2.0 * points[0].y - points[1].y,
    );
    let pn = Point::new(
        2.0 * points[n - 1].x - points[n - 2].x,
        2.0 * points[n - 1].y - points[n - 2].y,
    );

    for i in 0..n - 1 {
        let v0 = if i == 0 { p0 } else { points[i - 1] };
        let v1 = points[i];
        let v2 = points[i + 1];
        let v3 = if i == n - 2 { pn } else { points[i + 2] };

        for j in 0..subdivisions {
            let t = j as f64 / subdivisions as f64;
            result.push(basis_point(&v0, &v1, &v2, &v3, t));
        }
    }

    // Add final point
    result.push(*points.last().unwrap());

    result
}

/// Interpolate using bundle curve.
pub(super) fn interpolate_bundle(points: &[Point], beta: f64) -> Vec<Point> {
    // Bundle is a blend between straight line and basis curve
    let basis_points = interpolate_basis(points);

    if (beta - 1.0).abs() < 0.001 {
        return basis_points;
    }

    if beta.abs() < 0.001 {
        // Straight line from first to last
        return vec![points[0], *points.last().unwrap()];
    }

    // Blend between straight line and basis
    let first = points[0];
    let last = *points.last().unwrap();

    basis_points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let t = i as f64 / (basis_points.len() - 1) as f64;
            let straight = Point::new(
                first.x + (last.x - first.x) * t,
                first.y + (last.y - first.y) * t,
            );
            Point::new(
                straight.x + (p.x - straight.x) * beta,
                straight.y + (p.y - straight.y) * beta,
            )
        })
        .collect()
}

/// Interpolate using cardinal spline.
pub(super) fn interpolate_cardinal(points: &[Point], tension: f64) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let n = points.len();
    let subdivisions = 16;
    let k = (1.0 - tension) / 2.0;
    let mut result = Vec::with_capacity((n - 1) * subdivisions + 1);

    result.push(points[0]);

    for i in 0..n - 1 {
        let p0 = if i > 0 { points[i - 1] } else { points[i] };
        let p1 = points[i];
        let p2 = points[i + 1];
        let p3 = if i + 2 < n {
            points[i + 2]
        } else {
            points[i + 1]
        };

        for j in 1..=subdivisions {
            let t = j as f64 / subdivisions as f64;
            result.push(cardinal_point(&p0, &p1, &p2, &p3, t, k));
        }
    }

    result
}

/// Interpolate using Catmull-Rom spline.
pub(super) fn interpolate_catmull_rom(points: &[Point], alpha: f64) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let n = points.len();
    let subdivisions = 16;
    let mut result = Vec::with_capacity((n - 1) * subdivisions + 1);

    result.push(points[0]);

    for i in 0..n - 1 {
        let p0 = if i > 0 { points[i - 1] } else { points[i] };
        let p1 = points[i];
        let p2 = points[i + 1];
        let p3 = if i + 2 < n {
            points[i + 2]
        } else {
            points[i + 1]
        };

        for j in 1..=subdivisions {
            let t = j as f64 / subdivisions as f64;
            result.push(catmull_rom_point(&p0, &p1, &p2, &p3, t, alpha));
        }
    }

    result
}

/// Interpolate using monotone X spline (Steffen 1990 + Fritsch–Carlson $\alpha^2 + \beta^2 \le 9$
/// monotonicity safeguard, matching `d3.curveMonotoneX` on unequal intervals).
pub(super) fn interpolate_monotone_x(points: &[Point]) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let n = points.len();
    let subdivisions = 16;

    let mut h = Vec::with_capacity(n - 1);
    let mut s = Vec::with_capacity(n - 1);
    for i in 0..(n - 1) {
        let dx = points[i + 1].x - points[i].x;
        let dy = points[i + 1].y - points[i].y;
        h.push(dx);
        s.push(if dx != 0.0 && dx.is_finite() {
            dy / dx
        } else {
            0.0
        });
    }

    let mut slopes = vec![0.0_f64; n];
    if n == 2 {
        slopes[0] = s[0];
        slopes[1] = s[0];
    } else {
        // Steffen (1990) interior tangents (`d3.slope3`).
        for i in 1..(n - 1) {
            let h0 = h[i - 1];
            let h1 = h[i];
            let s0 = s[i - 1];
            let s1 = s[i];
            if h0 == 0.0 || h1 == 0.0 || (h0 + h1) == 0.0 || s0 * s1 <= 0.0 {
                slopes[i] = 0.0;
            } else {
                let p = (s0 * h1 + s1 * h0) / (h0 + h1);
                slopes[i] = (s0.signum() + s1.signum())
                    * s0.abs().min(s1.abs()).min(0.5 * p.abs());
            }
        }

        // One-sided 3-point endpoint tangents (`d3.slope2`).
        let slope_end = |s_edge: f64, m_adj: f64| -> f64 {
            if s_edge == 0.0 {
                return 0.0;
            }
            let t = (3.0 * s_edge - m_adj) * 0.5;
            if t * s_edge <= 0.0 {
                0.0
            } else if t.abs() > 3.0 * s_edge.abs() {
                3.0 * s_edge
            } else {
                t
            }
        };
        slopes[0] = slope_end(s[0], slopes[1]);
        slopes[n - 1] = slope_end(s[n - 2], slopes[n - 2]);

        // Fritsch–Carlson circle condition ($\alpha^2 + \beta^2 \le 9$) on every interval.
        for i in 0..(n - 1) {
            let si = s[i];
            if si == 0.0 {
                slopes[i] = 0.0;
                slopes[i + 1] = 0.0;
            } else {
                let alpha = slopes[i] / si;
                let beta = slopes[i + 1] / si;
                if alpha < 0.0 {
                    slopes[i] = 0.0;
                }
                if beta < 0.0 {
                    slopes[i + 1] = 0.0;
                }
                let a = slopes[i] / si;
                let b = slopes[i + 1] / si;
                let hypot2 = a * a + b * b;
                if hypot2 > 9.0 {
                    let tau = 3.0 / hypot2.sqrt();
                    slopes[i] = tau * a * si;
                    slopes[i + 1] = tau * b * si;
                }
            }
        }
    }

    let mut result = Vec::with_capacity((n - 1) * subdivisions + 1);
    result.push(points[0]);

    for i in 0..n - 1 {
        let dx = points[i + 1].x - points[i].x;

        for j in 1..=subdivisions {
            let t = j as f64 / subdivisions as f64;
            let t2 = t * t;
            let t3 = t2 * t;

            let h00 = 2.0 * t3 - 3.0 * t2 + 1.0;
            let h10 = t3 - 2.0 * t2 + t;
            let h01 = -2.0 * t3 + 3.0 * t2;
            let h11 = t3 - t2;

            result.push(Point::new(
                points[i].x + dx * t,
                h00 * points[i].y
                    + h10 * dx * slopes[i]
                    + h01 * points[i + 1].y
                    + h11 * dx * slopes[i + 1],
            ));
        }
    }

    result
}

/// Interpolate using monotone Y spline.
pub(super) fn interpolate_monotone_y(points: &[Point]) -> Vec<Point> {
    // Swap x and y, interpolate, then swap back
    let swapped: Vec<Point> = points.iter().map(|p| Point::new(p.y, p.x)).collect();
    let result = interpolate_monotone_x(&swapped);
    result.iter().map(|p| Point::new(p.y, p.x)).collect()
}

/// Interpolate using natural cubic spline.
pub(super) fn interpolate_natural(points: &[Point]) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let n = points.len();
    let subdivisions = 16;

    // Solve tridiagonal system for second derivatives
    let second_derivs_x = natural_spline_derivs(|i| points[i].x, points.len());
    let second_derivs_y = natural_spline_derivs(|i| points[i].y, points.len());

    let mut result = Vec::with_capacity((n - 1) * subdivisions + 1);
    result.push(points[0]);

    for i in 0..n - 1 {
        let h = 1.0; // Assuming uniform parameterization

        for j in 1..=subdivisions {
            let t = j as f64 / subdivisions as f64;

            let a = 1.0 - t;
            let b = t;

            let x = a * points[i].x
                + b * points[i + 1].x
                + (a * a * a - a) * second_derivs_x[i] * h * h / 6.0
                + (b * b * b - b) * second_derivs_x[i + 1] * h * h / 6.0;

            let y = a * points[i].y
                + b * points[i + 1].y
                + (a * a * a - a) * second_derivs_y[i] * h * h / 6.0
                + (b * b * b - b) * second_derivs_y[i + 1] * h * h / 6.0;

            result.push(Point::new(x, y));
        }
    }

    result
}

/// Evaluate one cubic Bézier segment.
fn cubic_point(p0: &Point, p1: &Point, p2: &Point, p3: &Point, t: f64) -> Point {
    let u = 1.0 - t;
    Point::new(
        u * u * u * p0.x + 3.0 * u * u * t * p1.x + 3.0 * u * t * t * p2.x + t * t * t * p3.x,
        u * u * u * p0.y + 3.0 * u * u * t * p1.y + 3.0 * u * t * t * p2.y + t * t * t * p3.y,
    )
}

/// Interpolate with bump curves (`d3.curveBumpX` / `d3.curveBumpY`).
///
/// Each segment is a cubic with both control points pinned to the segment
/// midpoint along the dominant axis, giving the characteristic S-shape.
pub(super) fn interpolate_bump(points: &[Point], horizontal: bool) -> Vec<Point> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let subdivisions = 16;
    let mut result = Vec::with_capacity((points.len() - 1) * subdivisions + 1);
    result.push(points[0]);

    for pair in points.windows(2) {
        let (p0, p1) = (pair[0], pair[1]);
        let (c0, c1) = if horizontal {
            let mx = f64::midpoint(p0.x, p1.x);
            (Point::new(mx, p0.y), Point::new(mx, p1.y))
        } else {
            let my = f64::midpoint(p0.y, p1.y);
            (Point::new(p0.x, my), Point::new(p1.x, my))
        };
        for j in 1..=subdivisions {
            result.push(cubic_point(
                &p0,
                &c0,
                &c1,
                &p1,
                j as f64 / subdivisions as f64,
            ));
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::path::Point;

    #[test]
    fn test_interpolate_natural_preserves_endpoints() {
        let points = vec![
            Point::new(0.0, 0.0),
            Point::new(1.0, 2.0),
            Point::new(2.0, 1.0),
            Point::new(3.0, 3.0),
        ];
        let result = interpolate_natural(&points);
        assert!(!result.is_empty());
        assert!((result[0].x - points[0].x).abs() < 1e-10);
        assert!((result[0].y - points[0].y).abs() < 1e-10);
        let last = result.last().unwrap();
        assert!((last.x - points.last().unwrap().x).abs() < 1e-10);
        assert!((last.y - points.last().unwrap().y).abs() < 1e-10);
    }

    #[test]
    fn test_interpolate_natural_short_input() {
        let points = vec![Point::new(0.0, 0.0), Point::new(1.0, 1.0)];
        let result = interpolate_natural(&points);
        // With two points the spline degenerates to a straight line but still
        // emits the standard number of subdivisions.
        assert_eq!(result.len(), 17);
        assert!((result[0].x - points[0].x).abs() < 1e-10);
        assert!((result.last().unwrap().x - points[1].x).abs() < 1e-10);
    }
}
