//! Arc generator
//!
//! Generates arc shapes for pie and donut charts, including tangent-circle
//! `corner_radius` rounding and linear `pad_radius` parallel-edge padding.

use std::f64::consts::{PI, TAU};
use std::fmt;

use super::path::{Path, PathBuilder, Point};
use crate::util::scratch::path_to_string;

/// Recoverable errors for checked arc path input validation.
#[derive(Debug, Clone, PartialEq)]
pub enum ArcGenerationError {
    /// Arc parameters and center coordinates must be finite.
    NonFiniteParameter { parameter: &'static str, value: f64 },
    /// Checked radii and padding must be zero or positive.
    NegativeParameter { parameter: &'static str, value: f64 },
    /// Checked arcs require `inner_radius <= outer_radius`.
    InnerRadiusExceedsOuterRadius {
        inner_radius: f64,
        outer_radius: f64,
    },
    /// Checked point sampling requires at least one segment.
    ZeroSegments,
}

impl fmt::Display for ArcGenerationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteParameter { parameter, value } => {
                write!(f, "arc parameter {parameter} is not finite: {value}")
            }
            Self::NegativeParameter { parameter, value } => {
                write!(f, "arc parameter {parameter} is negative: {value}")
            }
            Self::InnerRadiusExceedsOuterRadius {
                inner_radius,
                outer_radius,
            } => write!(
                f,
                "arc inner_radius {inner_radius} exceeds outer_radius {outer_radius}"
            ),
            Self::ZeroSegments => write!(f, "arc point sampling requires at least one segment"),
        }
    }
}

impl std::error::Error for ArcGenerationError {}

/// d3-shape's `math.js` asin: clamps `|x| >= 1` to ±pi/2 instead of
/// returning NaN. This is what keeps oversized pads collapsing a ring to
/// its midpoint instead of poisoning the sector angles.
fn d3_asin(x: f64) -> f64 {
    if x >= 1.0 {
        PI / 2.0
    } else if x <= -1.0 {
        -PI / 2.0
    } else {
        x.asin()
    }
}

/// Arc datum containing the angles and radii for an arc.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArcDatum {
    /// Inner radius of the arc
    pub inner_radius: f64,
    /// Outer radius of the arc
    pub outer_radius: f64,
    /// Start angle in radians (0 = 12 o'clock, clockwise)
    pub start_angle: f64,
    /// End angle in radians
    pub end_angle: f64,
    /// Corner radius for rounded corners
    pub corner_radius: f64,
    /// Padding angle in radians
    pub pad_angle: f64,
}

impl Default for ArcDatum {
    fn default() -> Self {
        Self {
            inner_radius: 0.0,
            outer_radius: 100.0,
            start_angle: 0.0,
            end_angle: PI * 2.0,
            corner_radius: 0.0,
            pad_angle: 0.0,
        }
    }
}

impl ArcDatum {
    /// Create a new arc datum.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the inner radius.
    pub fn inner_radius(mut self, r: f64) -> Self {
        self.inner_radius = r;
        self
    }

    /// Set the outer radius.
    pub fn outer_radius(mut self, r: f64) -> Self {
        self.outer_radius = r;
        self
    }

    /// Set the start angle (in radians).
    pub fn start_angle(mut self, a: f64) -> Self {
        self.start_angle = a;
        self
    }

    /// Set the end angle (in radians).
    pub fn end_angle(mut self, a: f64) -> Self {
        self.end_angle = a;
        self
    }

    /// Set the corner radius.
    pub fn corner_radius(mut self, r: f64) -> Self {
        self.corner_radius = r;
        self
    }

    /// Set the padding angle.
    pub fn pad_angle(mut self, a: f64) -> Self {
        self.pad_angle = a;
        self
    }

    /// Get the centroid of the arc.
    ///
    /// Returns the point at the center of the arc, useful for label positioning.
    pub fn centroid(&self) -> Point {
        let r = f64::midpoint(self.inner_radius, self.outer_radius);
        let a = f64::midpoint(self.start_angle, self.end_angle) - PI / 2.0;
        Point::new(r * a.cos(), r * a.sin())
    }
}

/// Arc generator for creating arc paths (`d3.arc()`).
#[derive(Debug, Clone)]
pub struct Arc {
    /// Center X offset
    center_x: f64,
    /// Center Y offset
    center_y: f64,
    /// Optional pad radius for parallel linear edge padding (`d3.arc().padRadius(...)`)
    pad_radius: Option<f64>,
}

impl Default for Arc {
    fn default() -> Self {
        Self::new()
    }
}

impl Arc {
    /// Create a new arc generator.
    pub fn new() -> Self {
        Self {
            center_x: 0.0,
            center_y: 0.0,
            pad_radius: None,
        }
    }

    /// Set the center offset.
    pub fn center(mut self, x: f64, y: f64) -> Self {
        self.center_x = x;
        self.center_y = y;
        self
    }

    /// Set the pad radius used to compute parallel linear padding from `datum.pad_angle` (`d3.arc().padRadius()`).
    pub fn pad_radius(mut self, r: f64) -> Self {
        self.pad_radius = Some(r);
        self
    }

    /// Generate an arc path from the given datum.
    pub fn generate(&self, datum: &ArcDatum) -> Path {
        let mut builder = PathBuilder::new();

        let mut r0 = datum.inner_radius.max(0.0);
        let mut r1 = datum.outer_radius.max(0.0);
        if r0 > r1 {
            std::mem::swap(&mut r0, &mut r1);
        }

        let cx = self.center_x;
        let cy = self.center_y;

        if r1 <= 1e-12 {
            return builder.move_to(cx, cy).close_path().build();
        }

        let mut a0_raw = datum.start_angle - PI / 2.0;
        let mut a1_raw = datum.end_angle - PI / 2.0;
        if a1_raw < a0_raw {
            std::mem::swap(&mut a0_raw, &mut a1_raw);
        }
        let da = a1_raw - a0_raw;
        let full_circle = da >= 2.0 * PI - 1e-6;

        if full_circle {
            if r0 > 1e-12 {
                builder = builder
                    .move_to(cx + r1, cy)
                    .arc(cx, cy, r1, 0.0, PI, false)
                    .arc(cx, cy, r1, PI, 2.0 * PI, false)
                    .move_to(cx + r0, cy)
                    .arc(cx, cy, r0, 0.0, PI, true)
                    .arc(cx, cy, r0, PI, 2.0 * PI, true)
                    .close_path();
            } else {
                builder = builder
                    .move_to(cx + r1, cy)
                    .arc(cx, cy, r1, 0.0, PI, false)
                    .arc(cx, cy, r1, PI, 2.0 * PI, false)
                    .close_path();
            }
            return builder.build();
        }

        if da <= 1e-12 {
            return builder
                .move_to(cx + r1 * a0_raw.cos(), cy + r1 * a0_raw.sin())
                .line_to(cx + r0 * a0_raw.cos(), cy + r0 * a0_raw.sin())
                .close_path()
                .build();
        }

        // Padding model mirrors d3-shape 3.2.0 arc.js: the pad radius
        // defaults to sqrt(r0^2 + r1^2) when unset, and each ring receives
        // its own angular pad p = asin(rp / r * sin(pad_angle / 2)) using
        // d3's guarded asin (math.js clamps |x| >= 1 to ±pi/2). Inner and
        // outer pads therefore differ, giving parallel gaps between
        // adjacent slices (D3). A ring whose padded span collapses keeps
        // its own radius: the apex stays on the inner circle and the pie
        // still closes at the centre — r0 is never relocated (D4).
        let (mut a01, mut a11, mut a00, mut a10) = (a0_raw, a1_raw, a0_raw, a1_raw);
        let ap = if datum.pad_angle.is_finite() {
            (datum.pad_angle * 0.5).clamp(0.0, PI * 0.5)
        } else {
            0.0
        };
        let rp = if ap > 1e-12 {
            self.pad_radius
                .filter(|rp| rp.is_finite() && *rp > 0.0)
                .unwrap_or_else(|| (r0 * r0 + r1 * r1).sqrt())
        } else {
            0.0
        };
        if rp > 1e-12 {
            let mid = f64::midpoint(a0_raw, a1_raw);
            let sin_ap = ap.sin();
            // Outer ring: d3 keeps the ring while `da - 2p > epsilon`.
            let pad_out = d3_asin(rp / r1 * sin_ap);
            if da - 2.0 * pad_out > 1e-12 {
                a01 += pad_out;
                a11 -= pad_out;
            } else {
                a01 = mid;
                a11 = mid;
            }
            // Inner ring. For the degenerate pie (r0 ≈ 0) the inner
            // angles only feed the rounded-corner ray gate below, so
            // track the outer ring exactly like the old equal-angle
            // branch did.
            if r0 > 1e-12 {
                let pad_in = d3_asin(rp / r0 * sin_ap);
                if da - 2.0 * pad_in > 1e-12 {
                    a00 += pad_in;
                    a10 -= pad_in;
                } else {
                    a00 = mid;
                    a10 = mid;
                }
            } else {
                a00 = a01;
                a10 = a11;
            }
        }

        let da_outer = (a11 - a01).max(0.0);
        let da_inner = (a10 - a00).max(0.0);
        let rc_max_radial = (r1 - r0) * 0.5;
        let rc = if datum.corner_radius.is_finite() && datum.corner_radius > 0.0 {
            datum.corner_radius.min(rc_max_radial)
        } else {
            0.0
        };

        // Standard sharp-cornered arc when `corner_radius <= 0` or the outer arc collapsed.
        if rc <= 1e-9 || da_outer <= 1e-9 {
            let outer_start = Point::new(cx + r1 * a01.cos(), cy + r1 * a01.sin());
            if r0 > 1e-12 && da_inner > 1e-9 {
                let inner_end = Point::new(cx + r0 * a10.cos(), cy + r0 * a10.sin());
                builder = builder
                    .move_to(outer_start.x, outer_start.y)
                    .arc(cx, cy, r1, a01, a11, false)
                    .line_to(inner_end.x, inner_end.y)
                    .arc(cx, cy, r0, a10, a00, true)
                    .close_path();
            } else if r0 > 1e-12 {
                let apex = Point::new(cx + r0 * a00.cos(), cy + r0 * a00.sin());
                builder = builder
                    .move_to(apex.x, apex.y)
                    .line_to(outer_start.x, outer_start.y)
                    .arc(cx, cy, r1, a01, a11, false)
                    .close_path();
            } else {
                builder = builder
                    .move_to(cx, cy)
                    .line_to(outer_start.x, outer_start.y)
                    .arc(cx, cy, r1, a01, a11, false)
                    .close_path();
            }
            return builder.build();
        }

        // Rounded corners via exact tangent circles on the start and end edges.
        // For parallel-padded annular arcs (`r0 > 0 && da_inner > 0`), the start/end
        // edges are parallel to `a0_raw`/`a1_raw` at perpendicular offset `p = rp * sin(ap)`.
        // For radial edges (unpadded or pie slice `r0 == 0`), `p = 0` and edges follow `a01`/`a11`.
        let parallel_edges = r0 > 1e-12 && da_inner > 1e-9;
        let p = if parallel_edges && rp > 1e-12 {
            rp * ap.sin()
        } else {
            0.0
        };
        let edge_a0 = if parallel_edges { a0_raw } else { a01 };
        let edge_a1 = if parallel_edges { a1_raw } else { a11 };
        let edge_da = (edge_a1 - edge_a0).max(0.0);

        // Unit direction vectors (outward along edges) and inward normals (pointing into sector).
        let u0 = (edge_a0.cos(), edge_a0.sin());
        let n0 = (-u0.1, u0.0);
        let u1 = (edge_a1.cos(), edge_a1.sin());
        let n1 = (u1.1, -u1.0);

        // Outer corner tangent radius clamped to sector wedge capacity (d3-shape arc.js).
        let half = (edge_da * 0.5).min(PI * 0.5);
        let sin_half = half.sin();
        let rc_out_limit = if edge_da < PI && sin_half > 1e-12 {
            ((r1 * sin_half - p) / (1.0 + sin_half)).max(0.0)
        } else {
            ((r1 - p) * 0.5).max(0.0)
        };
        let rc_out = rc.min(rc_out_limit);

        let outer_corner = |u: (f64, f64), n: (f64, f64), rad: f64| -> (Point, Point) {
            let d_n = p + rad;
            let big_r = (r1 - rad).max(0.0);
            let s = (big_r * big_r - d_n * d_n).max(0.0).sqrt();
            let c_x = d_n * n.0 + s * u.0;
            let c_y = d_n * n.1 + s * u.1;
            let edge_pt = Point::new(cx + c_x - rad * n.0, cy + c_y - rad * n.1);
            let scale = if big_r > 1e-12 { r1 / big_r } else { 0.0 };
            let arc_pt = Point::new(cx + c_x * scale, cy + c_y * scale);
            (edge_pt, arc_pt)
        };

        let (p_out_ray0, p_arc0) = outer_corner(u0, n0, rc_out);
        let (p_out_ray1, p_arc1) = outer_corner(u1, n1, rc_out);

        builder = builder.move_to(p_out_ray0.x, p_out_ray0.y);

        if rc_out <= 1e-9 {
            let outer_start = Point::new(cx + r1 * a01.cos(), cy + r1 * a01.sin());
            builder = builder
                .line_to(outer_start.x, outer_start.y)
                .arc(cx, cy, r1, a01, a11, false);
        } else if edge_da < PI && rc_out >= rc_out_limit - 1e-9 {
            // Single outer cap tangent to both edges and outer arc.
            builder = builder.elliptical_arc(
                rc_out,
                rc_out,
                0.0,
                false,
                true,
                p_out_ray1.x,
                p_out_ray1.y,
            );
        } else {
            let t0 = (p_arc0.y - cy).atan2(p_arc0.x - cx);
            let t1 = (p_arc1.y - cy).atan2(p_arc1.x - cx);
            let mut span = t1 - t0;
            if span < 0.0 {
                span += TAU;
            }
            builder = builder.elliptical_arc(rc_out, rc_out, 0.0, false, true, p_arc0.x, p_arc0.y);
            if span > 1e-9 && span < TAU - 1e-9 {
                let large = span > PI;
                builder = builder.elliptical_arc(r1, r1, 0.0, large, true, p_arc1.x, p_arc1.y);
            }
            builder = builder.elliptical_arc(
                rc_out,
                rc_out,
                0.0,
                false,
                true,
                p_out_ray1.x,
                p_out_ray1.y,
            );
        }

        if r0 > 1e-12 && da_inner > 1e-9 {
            // Inner corner tangent radius clamped to sector wedge capacity (d3-shape arc.js).
            let rc_in_limit = if edge_da < PI && sin_half < 1.0 - 1e-9 {
                ((r0 * sin_half - p) / (1.0 - sin_half)).max(0.0)
            } else {
                f64::INFINITY
            };
            let rc_in = rc.min(rc_in_limit);

            if rc_in <= 1e-9 {
                let inner_end = Point::new(cx + r0 * a10.cos(), cy + r0 * a10.sin());
                builder = builder
                    .line_to(inner_end.x, inner_end.y)
                    .arc(cx, cy, r0, a10, a00, true);
            } else {
                let inner_corner = |u: (f64, f64), n: (f64, f64), rad: f64| -> (Point, Point) {
                    let d_n = p + rad;
                    let big_r = r0 + rad;
                    let s = (big_r * big_r - d_n * d_n).max(0.0).sqrt();
                    let c_x = d_n * n.0 + s * u.0;
                    let c_y = d_n * n.1 + s * u.1;
                    let edge_pt = Point::new(cx + c_x - rad * n.0, cy + c_y - rad * n.1);
                    let scale = r0 / big_r;
                    let arc_pt = Point::new(cx + c_x * scale, cy + c_y * scale);
                    (edge_pt, arc_pt)
                };

                let (p_in_ray1, p_in_arc1) = inner_corner(u1, n1, rc_in);
                let (p_in_ray0, p_in_arc0) = inner_corner(u0, n0, rc_in);

                builder = builder.line_to(p_in_ray1.x, p_in_ray1.y);
                if edge_da < PI && rc_in >= rc_in_limit - 1e-9 {
                    builder = builder.elliptical_arc(
                        rc_in,
                        rc_in,
                        0.0,
                        false,
                        true,
                        p_in_ray0.x,
                        p_in_ray0.y,
                    );
                } else {
                    let u_a0 = (p_in_arc0.y - cy).atan2(p_in_arc0.x - cx);
                    let u_a1 = (p_in_arc1.y - cy).atan2(p_in_arc1.x - cx);
                    let mut span = u_a1 - u_a0;
                    if span < 0.0 {
                        span += TAU;
                    }
                    builder = builder.elliptical_arc(
                        rc_in,
                        rc_in,
                        0.0,
                        false,
                        true,
                        p_in_arc1.x,
                        p_in_arc1.y,
                    );
                    if span > 1e-9 && span < TAU - 1e-9 {
                        let large = span > PI;
                        builder = builder.elliptical_arc(
                            r0,
                            r0,
                            0.0,
                            large,
                            false,
                            p_in_arc0.x,
                            p_in_arc0.y,
                        );
                    }
                    builder = builder.elliptical_arc(
                        rc_in,
                        rc_in,
                        0.0,
                        false,
                        true,
                        p_in_ray0.x,
                        p_in_ray0.y,
                    );
                }
            }
            builder = builder.close_path();
        } else if r0 > 1e-12 {
            let apex = Point::new(cx + r0 * a00.cos(), cy + r0 * a00.sin());
            builder = builder.line_to(apex.x, apex.y).close_path();
        } else {
            // Pie slice apex: sharp center.
            builder = builder.line_to(cx, cy).close_path();
        }

        builder.build()
    }

    /// Generate an arc path from the given datum after validating geometry.
    pub fn try_generate(&self, datum: &ArcDatum) -> Result<Path, ArcGenerationError> {
        validate_arc_geometry(datum, self.center_x, self.center_y)?;
        if let Some(rp) = self.pad_radius {
            validate_arc_parameter("pad_radius", rp, true)?;
        }
        Ok(self.generate(datum))
    }

    /// Generate an arc and return the SVG path string.
    pub fn path_string(&self, datum: &ArcDatum) -> String {
        path_to_string(&self.generate(datum))
    }

    /// Generate a checked arc and return the SVG path string.
    pub fn try_path_string(&self, datum: &ArcDatum) -> Result<String, ArcGenerationError> {
        Ok(path_to_string(&self.try_generate(datum)?))
    }
}

/// Generate points along an arc for rendering.
pub fn arc_points(datum: &ArcDatum, segments: usize, cx: f64, cy: f64) -> Vec<Point> {
    if datum.corner_radius > 0.0 && segments > 0 {
        let path = Arc::new().center(cx, cy).generate(datum);
        let tol = (datum.outer_radius / (segments.max(4) as f64 * 4.0)).max(0.1);
        return path.flatten(tol);
    }

    let mut points = Vec::with_capacity(segments * 2 + 4);

    let inner = datum.inner_radius;
    let outer = datum.outer_radius;
    let start = datum.start_angle - PI / 2.0;
    let end = datum.end_angle - PI / 2.0;
    let delta = end - start;

    for i in 0..=segments {
        let t = i as f64 / segments as f64;
        let angle = start + delta * t;
        points.push(Point::new(
            cx + outer * angle.cos(),
            cy + outer * angle.sin(),
        ));
    }

    if inner > 0.0 {
        for i in (0..=segments).rev() {
            let t = i as f64 / segments as f64;
            let angle = start + delta * t;
            points.push(Point::new(
                cx + inner * angle.cos(),
                cy + inner * angle.sin(),
            ));
        }
    } else {
        points.push(Point::new(cx, cy));
    }

    if !points.is_empty() {
        points.push(points[0]);
    }

    points
}

/// Generate checked points along an arc for rendering.
pub fn try_arc_points(
    datum: &ArcDatum,
    segments: usize,
    cx: f64,
    cy: f64,
) -> Result<Vec<Point>, ArcGenerationError> {
    if segments == 0 {
        return Err(ArcGenerationError::ZeroSegments);
    }

    validate_arc_geometry(datum, cx, cy)?;
    Ok(arc_points(datum, segments, cx, cy))
}

fn validate_arc_geometry(
    datum: &ArcDatum,
    center_x: f64,
    center_y: f64,
) -> Result<(), ArcGenerationError> {
    validate_arc_parameter("center_x", center_x, false)?;
    validate_arc_parameter("center_y", center_y, false)?;
    validate_arc_parameter("inner_radius", datum.inner_radius, true)?;
    validate_arc_parameter("outer_radius", datum.outer_radius, true)?;
    validate_arc_parameter("start_angle", datum.start_angle, false)?;
    validate_arc_parameter("end_angle", datum.end_angle, false)?;
    validate_arc_parameter("corner_radius", datum.corner_radius, true)?;
    validate_arc_parameter("pad_angle", datum.pad_angle, true)?;

    if datum.inner_radius > datum.outer_radius {
        return Err(ArcGenerationError::InnerRadiusExceedsOuterRadius {
            inner_radius: datum.inner_radius,
            outer_radius: datum.outer_radius,
        });
    }

    Ok(())
}

fn validate_arc_parameter(
    parameter: &'static str,
    value: f64,
    non_negative: bool,
) -> Result<(), ArcGenerationError> {
    if !value.is_finite() {
        return Err(ArcGenerationError::NonFiniteParameter { parameter, value });
    }
    if non_negative && value < 0.0 {
        return Err(ArcGenerationError::NegativeParameter { parameter, value });
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_arc_datum() {
        let datum = ArcDatum::new()
            .inner_radius(50.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI);

        assert_eq!(datum.inner_radius, 50.0);
        assert_eq!(datum.outer_radius, 100.0);
    }

    #[test]
    fn test_arc_centroid() {
        let datum = ArcDatum::new()
            .inner_radius(0.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI / 2.0);

        let centroid = datum.centroid();
        assert!(centroid.x > 0.0);
        assert!(centroid.y < 0.0);
    }

    #[test]
    fn test_arc_generator() {
        let arc = Arc::new();
        let datum = ArcDatum::new()
            .inner_radius(50.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI);

        let path = arc.generate(&datum);
        assert!(!path.is_empty());
    }

    #[test]
    fn test_arc_corner_radius_matches_d3_tangent_geometry() {
        let datum = ArcDatum::new()
            .inner_radius(50.0)
            .outer_radius(100.0)
            .corner_radius(10.0)
            .start_angle(0.0)
            .end_angle(PI / 2.0);
        let path = Arc::new().generate(&datum);
        let pts = path.flatten(0.25);
        assert!(pts.len() > 10);
        // Start point should be at `(0, -sqrt(8000)) = (0, -89.442719)`
        assert!(pts[0].x.abs() < 1e-6);
        assert!((pts[0].y + 8000.0_f64.sqrt()).abs() < 1e-4);
    }

    #[test]
    fn test_arc_pad_radius_parallel_edges() {
        let datum = ArcDatum::new()
            .inner_radius(40.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI / 2.0)
            .pad_angle(0.1);
        let path = Arc::new().pad_radius(70.0).generate(&datum);
        assert!(!path.is_empty());
    }

    #[test]
    fn test_arc_points() {
        let datum = ArcDatum::new()
            .inner_radius(0.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI);

        let points = arc_points(&datum, 10, 0.0, 0.0);
        assert!(!points.is_empty());
    }

    #[test]
    fn test_full_circle_arc() {
        let arc = Arc::new();
        let datum = ArcDatum::new()
            .inner_radius(50.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(2.0 * PI);

        let path = arc.generate(&datum);
        assert!(!path.is_empty());
    }

    #[test]
    fn try_generate_matches_generate_for_valid_arc() {
        let arc = Arc::new().center(10.0, 20.0);
        let datum = ArcDatum::new()
            .inner_radius(50.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI);

        let permissive = arc.generate(&datum);
        let checked = arc.try_generate(&datum).unwrap();

        assert_eq!(permissive.commands(), checked.commands());
        assert_eq!(
            arc.path_string(&datum),
            arc.try_path_string(&datum).unwrap()
        );
    }

    #[test]
    fn try_generate_rejects_invalid_arc_geometry() {
        let arc = Arc::new().center(f64::NAN, 0.0);
        let error = arc.try_generate(&ArcDatum::new()).unwrap_err();
        match error {
            ArcGenerationError::NonFiniteParameter { parameter, value } => {
                assert_eq!(parameter, "center_x");
                assert!(value.is_nan());
            }
            _ => panic!("unexpected error: {error:?}"),
        }

        let datum = ArcDatum::new().inner_radius(-1.0);
        assert_eq!(
            Arc::new().try_generate(&datum).unwrap_err(),
            ArcGenerationError::NegativeParameter {
                parameter: "inner_radius",
                value: -1.0,
            }
        );

        let datum = ArcDatum::new().inner_radius(100.0).outer_radius(50.0);
        assert_eq!(
            Arc::new().try_generate(&datum).unwrap_err(),
            ArcGenerationError::InnerRadiusExceedsOuterRadius {
                inner_radius: 100.0,
                outer_radius: 50.0,
            }
        );
    }

    #[test]
    fn try_arc_points_rejects_invalid_sampling_inputs() {
        let datum = ArcDatum::new();
        assert_eq!(
            try_arc_points(&datum, 0, 0.0, 0.0).unwrap_err(),
            ArcGenerationError::ZeroSegments
        );

        let datum = ArcDatum::new().outer_radius(f64::INFINITY);
        assert_eq!(
            try_arc_points(&datum, 4, 0.0, 0.0).unwrap_err(),
            ArcGenerationError::NonFiniteParameter {
                parameter: "outer_radius",
                value: f64::INFINITY,
            }
        );
    }

    #[test]
    fn test_arc_default_pad_radius_gives_parallel_gaps() {
        // D3 (bugs-20251215.md): d3-shape 3.2.0 arc.js defaults padRadius
        // to sqrt(r0^2 + r1^2) when unset and pads each ring by its own
        // angular amount p = asin(rp / r * sin(pad_angle / 2)) (guarded
        // asin, math.js), so the gaps between adjacent slices are parallel:
        // inner gap == outer gap == 2 * rp * sin(ap). d3rs used to inset
        // both rings by pad_angle / 2, wedging the gap.
        let r0 = 167.5;
        let r1 = 249.0;
        let datum = ArcDatum::new()
            .inner_radius(r0)
            .outer_radius(r1)
            .start_angle(0.0)
            .end_angle(PI / 2.0)
            .pad_angle(0.004);
        let path = Arc::new().generate(&datum);
        let pts = path.flatten(0.001);
        // Sharp-cornered annular sector: MoveTo(outer_start), outer arc,
        // LineTo(inner_end), inner arc, close. pts[0] is outer_start; the
        // first point whose radius drops below the mid-radius is inner_end.
        let outer_start = pts[0];
        let mid_radius = f64::midpoint(r0, r1);
        let inner_end = *pts
            .iter()
            .find(|p| (p.x * p.x + p.y * p.y).sqrt() < mid_radius)
            .expect("inner-ring points");
        let gap_inner = 2.0 * inner_end.y.abs();
        let gap_outer = 2.0 * outer_start.x;
        assert!(
            (gap_inner - gap_outer).abs() < 1e-9,
            "slice gaps must be parallel (inner == outer), got inner {gap_inner} vs outer {gap_outer}"
        );
        // Pin the d3 values: rp * sin(ap) with rp = sqrt(r0^2 + r1^2).
        let rp = (r0 * r0 + r1 * r1).sqrt();
        let expected_gap = 2.0 * rp * (0.004 * 0.5_f64).sin();
        assert!(
            (gap_inner - expected_gap).abs() < 1e-6,
            "inner gap {gap_inner} must equal 2 * rp * sin(ap) = {expected_gap}"
        );
    }

    #[test]
    fn test_arc_oversized_pad_keeps_apex_on_inner_circle() {
        // D4 (bugs-20251215.md): with pad_radius 70 and inner_radius 3,
        // the linear pad p0 = 70 * sin(0.05) = 3.4985 exceeds r0. d3-shape
        // clamps the inner asin to pi/2 (math.js), the padded span
        // collapses, and the apex stays a point on the ORIGINAL inner
        // circle at the sector midpoint. d3rs used to relocate the apex
        // outward to p0 / sin(da/2) = 4.948 (mutating r0).
        let datum = ArcDatum::new()
            .inner_radius(3.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI / 2.0)
            .pad_angle(0.1);
        let path = Arc::new().pad_radius(70.0).generate(&datum);
        let pts = path.flatten(0.01);
        // Collapsed-inner apex branch: MoveTo(apex), LineTo(outer_start),
        // outer arc, close — pts[0] is the apex.
        let apex = pts[0];
        let radius = (apex.x * apex.x + apex.y * apex.y).sqrt();
        assert!(
            (radius - 3.0).abs() < 1e-9,
            "apex must stay on the inner circle (radius 3.0), got {radius}"
        );
        // Sector [0, pi/2] spans raw angles [-pi/2, 0]; midpoint is -pi/4.
        let angle = apex.y.atan2(apex.x);
        assert!(
            (angle + PI / 4.0).abs() < 1e-9,
            "collapsed apex must sit at the sector midpoint (-pi/4), got {angle}"
        );
    }

    #[test]
    fn test_arc_padded_annular_preserves_corner_radius() {
        // D3 + corner_radius: parallel padding on an annular arc must still
        // emit rounded corner arcs rather than silently falling back to sharp corners.
        let datum = ArcDatum::new()
            .inner_radius(60.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI / 2.0)
            .pad_angle(0.05)
            .corner_radius(8.0);
        let path_str = Arc::new().path_string(&datum);
        // 4 corner arcs + 2 ring arcs = 6 SVG 'A' commands (sharp fallback emits only 2).
        let arc_cmd_count = path_str.matches('A').count();
        assert_eq!(
            arc_cmd_count, 6,
            "padded annular arc with corner_radius must emit 6 arc segments (4 corners + 2 rings), got {arc_cmd_count}: {path_str}"
        );
    }

    #[test]
    fn test_arc_pie_with_explicit_pad_radius_closes_at_center() {
        // D4 (r0 == 0): pie slice with explicit pad_radius stays closed at (0, 0).
        let datum = ArcDatum::new()
            .inner_radius(0.0)
            .outer_radius(100.0)
            .start_angle(0.0)
            .end_angle(PI / 2.0)
            .pad_angle(0.1);
        let path = Arc::new().pad_radius(70.0).generate(&datum);
        let pts = path.flatten(0.01);
        assert!(
            pts[0].x.abs() < 1e-9 && pts[0].y.abs() < 1e-9,
            "pie apex must remain at origin, got {:?}",
            pts[0]
        );
    }
}
