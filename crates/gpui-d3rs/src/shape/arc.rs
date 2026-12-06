//! Arc generator
//!
//! Generates arc shapes for pie and donut charts, including tangent-circle
//! `corner_radius` rounding and linear `pad_radius` parallel-edge padding.

use std::f64::consts::PI;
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

        // Compute outer and inner start/end angles after angular or parallel-edge padding.
        let (mut a01, mut a11, mut a00, mut a10) = (a0_raw, a1_raw, a0_raw, a1_raw);
        if datum.pad_angle > 0.0 {
            if let Some(rp) = self.pad_radius.filter(|&rp| rp > 0.0 && rp.is_finite()) {
                let p0 = rp * (datum.pad_angle * 0.5).sin();
                // Outer arc angles
                if p0 >= r1 {
                    let mid = f64::midpoint(a0_raw, a1_raw);
                    a01 = mid;
                    a11 = mid;
                } else {
                    let pad_out = (p0 / r1).clamp(-1.0, 1.0).asin();
                    if da > 2.0 * pad_out {
                        a01 += pad_out;
                        a11 -= pad_out;
                    } else {
                        let mid = f64::midpoint(a0_raw, a1_raw);
                        a01 = mid;
                        a11 = mid;
                    }
                }
                // Inner arc angles (or inward shifted apex if `r0 <= p0`)
                if r0 <= 1e-12 || r0 <= p0 {
                    let sin_half = (da * 0.5).sin();
                    if sin_half > 1e-9 {
                        r0 = (p0 / sin_half).min(r1);
                    }
                    let mid = f64::midpoint(a0_raw, a1_raw);
                    a00 = mid;
                    a10 = mid;
                } else {
                    let pad_in = (p0 / r0).clamp(-1.0, 1.0).asin();
                    if da > 2.0 * pad_in {
                        a00 += pad_in;
                        a10 -= pad_in;
                    } else {
                        let mid = f64::midpoint(a0_raw, a1_raw);
                        a00 = mid;
                        a10 = mid;
                    }
                }
            } else if da > datum.pad_angle {
                let pad = datum.pad_angle * 0.5;
                a01 += pad;
                a11 -= pad;
                a00 += pad;
                a10 -= pad;
            } else {
                let mid = f64::midpoint(a0_raw, a1_raw);
                a01 = mid;
                a11 = mid;
                a00 = mid;
                a10 = mid;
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

        // Standard sharp-cornered arc when `corner_radius <= 0` or parallel padding skewed ray angles.
        if rc <= 1e-9 || (a01 - a00).abs() > 1e-7 || (a11 - a10).abs() > 1e-7 || da_outer <= 1e-9 {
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

        // Rounded corners via exact tangent circles on radial rays `a0 = a01` and `a1 = a11`.
        let a0 = a01;
        let a1 = a11;
        let half = (da_outer * 0.5).min(PI * 0.5);
        let sin_half = half.sin();

        // Outer corner tangent radius clamped to sector wedge capacity.
        let rc_out_limit = r1 * sin_half / (1.0 + sin_half);
        let rc_out = rc.min(rc_out_limit);
        let r_ray_out = ((r1 - rc_out).powi(2) - rc_out * rc_out).max(0.0).sqrt();

        let p_out_ray0 = Point::new(cx + r_ray_out * a0.cos(), cy + r_ray_out * a0.sin());
        let p_out_ray1 = Point::new(cx + r_ray_out * a1.cos(), cy + r_ray_out * a1.sin());

        builder = builder.move_to(p_out_ray0.x, p_out_ray0.y);

        if rc_out >= rc_out_limit - 1e-9 {
            // Single outer cap tangent to both rays and outer arc.
            builder = builder.elliptical_arc(rc_out, rc_out, 0.0, false, true, p_out_ray1.x, p_out_ray1.y);
        } else {
            let alpha_out = (rc_out / (r1 - rc_out)).clamp(-1.0, 1.0).asin();
            let t0 = a0 + alpha_out;
            let t1 = a1 - alpha_out;
            let p_arc0 = Point::new(cx + r1 * t0.cos(), cy + r1 * t0.sin());
            let p_arc1 = Point::new(cx + r1 * t1.cos(), cy + r1 * t1.sin());
            builder = builder.elliptical_arc(rc_out, rc_out, 0.0, false, true, p_arc0.x, p_arc0.y);
            if t1 - t0 > 1e-9 {
                let large = (t1 - t0) > PI;
                builder = builder.elliptical_arc(r1, r1, 0.0, large, true, p_arc1.x, p_arc1.y);
            }
            builder = builder.elliptical_arc(rc_out, rc_out, 0.0, false, true, p_out_ray1.x, p_out_ray1.y);
        }

        if r0 > 1e-12 {
            // Inner corner tangent radius clamped to sector wedge capacity.
            let rc_in_limit = if sin_half < 1.0 - 1e-9 {
                r0 * sin_half / (1.0 - sin_half)
            } else {
                f64::INFINITY
            };
            let rc_in = rc.min(rc_in_limit);
            let r_ray_in = ((r0 + rc_in).powi(2) - rc_in * rc_in).max(0.0).sqrt();
            let p_in_ray1 = Point::new(cx + r_ray_in * a1.cos(), cy + r_ray_in * a1.sin());
            let p_in_ray0 = Point::new(cx + r_ray_in * a0.cos(), cy + r_ray_in * a0.sin());

            builder = builder.line_to(p_in_ray1.x, p_in_ray1.y);
            if rc_in >= rc_in_limit - 1e-9 {
                builder = builder.elliptical_arc(rc_in, rc_in, 0.0, false, true, p_in_ray0.x, p_in_ray0.y);
            } else {
                let alpha_in = (rc_in / (r0 + rc_in)).clamp(-1.0, 1.0).asin();
                let u1 = a1 - alpha_in;
                let u0 = a0 + alpha_in;
                let p_in_arc1 = Point::new(cx + r0 * u1.cos(), cy + r0 * u1.sin());
                let p_in_arc0 = Point::new(cx + r0 * u0.cos(), cy + r0 * u0.sin());
                builder =
                    builder.elliptical_arc(rc_in, rc_in, 0.0, false, true, p_in_arc1.x, p_in_arc1.y);
                if u1 - u0 > 1e-9 {
                    let large = (u1 - u0) > PI;
                    builder =
                        builder.elliptical_arc(r0, r0, 0.0, large, false, p_in_arc0.x, p_in_arc0.y);
                }
                builder =
                    builder.elliptical_arc(rc_in, rc_in, 0.0, false, true, p_in_ray0.x, p_in_ray0.y);
            }
            builder = builder.close_path();
        } else {
            // Pie slice apex: round inner tip if `rc > 0` and `half < PI/2`, else sharp center.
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
}
