use super::cubehelix::Cubehelix;
use super::hcl::Hcl;
use super::hsl::Hsl;
use super::lab::Lab;
use super::super::number::{interpolate_basis, interpolate_basis_closed};
use crate::color::D3Color;

#[inline]
fn interp_hue_short(a_h: f64, a_achromatic: bool, b_h: f64, b_achromatic: bool, t: f64) -> f64 {
    match (a_achromatic || a_h.is_nan(), b_achromatic || b_h.is_nan()) {
        (true, true) => 0.0,
        (true, false) => b_h.rem_euclid(360.0),
        (false, true) => a_h.rem_euclid(360.0),
        (false, false) => {
            let mut d = b_h - a_h;
            if d > 180.0 || d < -180.0 {
                d -= 360.0 * (d / 360.0).round();
            }
            (a_h + d * t).rem_euclid(360.0)
        }
    }
}

#[inline]
fn interp_hue_long(a_h: f64, a_achromatic: bool, b_h: f64, b_achromatic: bool, t: f64) -> f64 {
    match (a_achromatic || a_h.is_nan(), b_achromatic || b_h.is_nan()) {
        (true, true) => 0.0,
        (true, false) => b_h.rem_euclid(360.0),
        (false, true) => a_h.rem_euclid(360.0),
        (false, false) => {
            let mut d = (b_h - a_h) % 360.0;
            if d.abs() < 180.0 {
                if d > 0.0 {
                    d -= 360.0;
                } else if d < 0.0 {
                    d += 360.0;
                }
            }
            (a_h + d * t).rem_euclid(360.0)
        }
    }
}

/// Interpolate between two hue angles in degrees `[0, 360)` along the shortest arc.
///
/// Mirrors `d3.interpolateHue(a, b)`: if either endpoint is `NaN`, returns the
/// other endpoint's hue constantly.
pub fn interpolate_hue(a: f64, b: f64) -> impl Fn(f64) -> f64 {
    move |t| {
        if a.is_nan() && b.is_nan() {
            f64::NAN
        } else if a.is_nan() {
            b.rem_euclid(360.0)
        } else if b.is_nan() {
            a.rem_euclid(360.0)
        } else {
            let mut d = b - a;
            if d > 180.0 || d < -180.0 {
                d -= 360.0 * (d / 360.0).round();
            }
            (a + d * t).rem_euclid(360.0)
        }
    }
}

/// Configurable RGB interpolator supporting `.gamma(g)` correction (`d3.interpolateRgb.gamma`).
#[derive(Debug, Clone, Copy)]
pub struct RgbInterpolator {
    gamma: f64,
}

impl Default for RgbInterpolator {
    fn default() -> Self {
        Self { gamma: 1.0 }
    }
}

impl RgbInterpolator {
    /// Create a default linear RGB interpolator (`gamma = 1.0`).
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the gamma exponent (`gamma = 2.2` approximates linear-light sRGB blending).
    pub fn gamma(mut self, gamma: f64) -> Self {
        self.gamma = if gamma.is_finite() && gamma > 0.0 {
            gamma
        } else {
            1.0
        };
        self
    }

    /// Build an interpolator closure between `a` and `b`.
    pub fn interpolate(self, a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
        interpolate_rgb_gamma(a, b, self.gamma)
    }
}

/// Interpolate between two colors in RGB space with gamma correction (`d3.interpolateRgb.gamma(gamma)(a, b)`).
pub fn interpolate_rgb_gamma(a: D3Color, b: D3Color, gamma: f64) -> impl Fn(f64) -> D3Color {
    let g = if gamma.is_finite() && gamma > 0.0 {
        gamma
    } else {
        1.0
    };
    let inv_g = 1.0 / g;
    let ar = f64::from(a.r).max(0.0).powf(g);
    let ag = f64::from(a.g).max(0.0).powf(g);
    let ab = f64::from(a.b).max(0.0).powf(g);
    let br = f64::from(b.r).max(0.0).powf(g);
    let bg = f64::from(b.g).max(0.0).powf(g);
    let bb = f64::from(b.b).max(0.0).powf(g);
    let aa = f64::from(a.a);
    let ba = f64::from(b.a);

    move |t| {
        if (g - 1.0).abs() <= 1e-12 {
            D3Color {
                r: (f64::from(a.r) + (f64::from(b.r) - f64::from(a.r)) * t) as f32,
                g: (f64::from(a.g) + (f64::from(b.g) - f64::from(a.g)) * t) as f32,
                b: (f64::from(a.b) + (f64::from(b.b) - f64::from(a.b)) * t) as f32,
                a: (aa + (ba - aa) * t) as f32,
            }
        } else {
            let r = (ar + (br - ar) * t).max(0.0).powf(inv_g);
            let gc = (ag + (bg - ag) * t).max(0.0).powf(inv_g);
            let bc = (ab + (bb - ab) * t).max(0.0).powf(inv_g);
            D3Color {
                r: r as f32,
                g: gc as f32,
                b: bc as f32,
                a: (aa + (ba - aa) * t) as f32,
            }
        }
    }
}

/// Smooth B-spline interpolation across a sequence of RGB colors (`d3.interpolateRgbBasis`).
pub fn interpolate_rgb_basis(colors: &[D3Color]) -> impl Fn(f64) -> D3Color {
    let rs: Vec<f64> = colors.iter().map(|c| f64::from(c.r)).collect();
    let gs: Vec<f64> = colors.iter().map(|c| f64::from(c.g)).collect();
    let bs: Vec<f64> = colors.iter().map(|c| f64::from(c.b)).collect();
    let alphas: Vec<f64> = colors.iter().map(|c| f64::from(c.a)).collect();
    move |t| {
        if rs.is_empty() {
            return D3Color::rgb(0, 0, 0);
        }
        D3Color {
            r: interpolate_basis(&rs)(t).clamp(0.0, 1.0) as f32,
            g: interpolate_basis(&gs)(t).clamp(0.0, 1.0) as f32,
            b: interpolate_basis(&bs)(t).clamp(0.0, 1.0) as f32,
            a: interpolate_basis(&alphas)(t).clamp(0.0, 1.0) as f32,
        }
    }
}

/// Closed B-spline interpolation across a sequence of RGB colors (`d3.interpolateRgbBasisClosed`).
pub fn interpolate_rgb_basis_closed(colors: &[D3Color]) -> impl Fn(f64) -> D3Color {
    let rs: Vec<f64> = colors.iter().map(|c| f64::from(c.r)).collect();
    let gs: Vec<f64> = colors.iter().map(|c| f64::from(c.g)).collect();
    let bs: Vec<f64> = colors.iter().map(|c| f64::from(c.b)).collect();
    let alphas: Vec<f64> = colors.iter().map(|c| f64::from(c.a)).collect();
    move |t| {
        if rs.is_empty() {
            return D3Color::rgb(0, 0, 0);
        }
        D3Color {
            r: interpolate_basis_closed(&rs)(t).clamp(0.0, 1.0) as f32,
            g: interpolate_basis_closed(&gs)(t).clamp(0.0, 1.0) as f32,
            b: interpolate_basis_closed(&bs)(t).clamp(0.0, 1.0) as f32,
            a: interpolate_basis_closed(&alphas)(t).clamp(0.0, 1.0) as f32,
        }
    }
}

/// Interpolate between two colors in RGB space.
///
/// # Example
///
/// ```
/// use d3rs::color::D3Color;
/// use d3rs::interpolate::interpolate_rgb;
///
/// let red = D3Color::rgb(255, 0, 0);
/// let blue = D3Color::rgb(0, 0, 255);
/// let interp = interpolate_rgb(red, blue);
///
/// let purple = interp(0.5);
/// assert!((purple.r - 0.5).abs() < 0.01);
/// assert!((purple.b - 0.5).abs() < 0.01);
/// ```
pub fn interpolate_rgb(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    move |t| D3Color {
        r: (f64::from(a.r) + (f64::from(b.r) - f64::from(a.r)) * t) as f32,
        g: (f64::from(a.g) + (f64::from(b.g) - f64::from(a.g)) * t) as f32,
        b: (f64::from(a.b) + (f64::from(b.b) - f64::from(a.b)) * t) as f32,
        a: (f64::from(a.a) + (f64::from(b.a) - f64::from(a.a)) * t) as f32,
    }
}

/// Interpolate between two colors in HSL space.
///
/// This provides smoother color transitions through the color wheel.
///
/// # Example
///
/// ```
/// use d3rs::color::D3Color;
/// use d3rs::interpolate::interpolate_hsl;
///
/// let red = D3Color::rgb(255, 0, 0);
/// let blue = D3Color::rgb(0, 0, 255);
/// let interp = interpolate_hsl(red, blue);
///
/// let mid = interp(0.5);
/// // Should be a purple/magenta color
/// ```
pub fn interpolate_hsl(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_hsl = Hsl::from_rgb(&a);
    let b_hsl = Hsl::from_rgb(&b);
    let a_achromatic = a_hsl.s <= 1e-7 || a_hsl.l <= 1e-7 || a_hsl.l >= 1.0 - 1e-7;
    let b_achromatic = b_hsl.s <= 1e-7 || b_hsl.l <= 1e-7 || b_hsl.l >= 1.0 - 1e-7;

    move |t| {
        let h = interp_hue_short(a_hsl.h, a_achromatic, b_hsl.h, b_achromatic, t);
        let s = a_hsl.s + (b_hsl.s - a_hsl.s) * t;
        let l = a_hsl.l + (b_hsl.l - a_hsl.l) * t;
        let alpha = a_hsl.a + (b_hsl.a - a_hsl.a) * t;

        Hsl { h, s, l, a: alpha }.to_rgb()
    }
}

/// Interpolate between two colors in HSL space (long arc).
///
/// Unlike `interpolate_hsl`, this always goes the long way around the color wheel.
pub fn interpolate_hsl_long(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_hsl = Hsl::from_rgb(&a);
    let b_hsl = Hsl::from_rgb(&b);
    let a_achromatic = a_hsl.s <= 1e-7 || a_hsl.l <= 1e-7 || a_hsl.l >= 1.0 - 1e-7;
    let b_achromatic = b_hsl.s <= 1e-7 || b_hsl.l <= 1e-7 || b_hsl.l >= 1.0 - 1e-7;

    move |t| {
        let h = interp_hue_long(a_hsl.h, a_achromatic, b_hsl.h, b_achromatic, t);
        let s = a_hsl.s + (b_hsl.s - a_hsl.s) * t;
        let l = a_hsl.l + (b_hsl.l - a_hsl.l) * t;
        let alpha = a_hsl.a + (b_hsl.a - a_hsl.a) * t;

        Hsl { h, s, l, a: alpha }.to_rgb()
    }
}

/// Interpolate between two colors in LAB space.
///
/// LAB interpolation is perceptually more uniform than RGB.
///
/// # Example
///
/// ```
/// use d3rs::color::D3Color;
/// use d3rs::interpolate::interpolate_lab;
///
/// let red = D3Color::rgb(255, 0, 0);
/// let blue = D3Color::rgb(0, 0, 255);
/// let interp = interpolate_lab(red, blue);
///
/// let mid = interp(0.5);
/// // LAB interpolation produces different results than RGB
/// ```
pub fn interpolate_lab(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_lab = Lab::from_rgb(&a);
    let b_lab = Lab::from_rgb(&b);

    move |t| {
        Lab {
            l: a_lab.l + (b_lab.l - a_lab.l) * t,
            a: a_lab.a + (b_lab.a - a_lab.a) * t,
            b: a_lab.b + (b_lab.b - a_lab.b) * t,
            alpha: a_lab.alpha + (b_lab.alpha - a_lab.alpha) * t,
        }
        .to_rgb()
    }
}

/// Interpolate between two colors in HCL space.
///
/// HCL provides perceptually uniform interpolation through the color wheel.
///
/// # Example
///
/// ```
/// use d3rs::color::D3Color;
/// use d3rs::interpolate::interpolate_hcl;
///
/// let red = D3Color::rgb(255, 0, 0);
/// let blue = D3Color::rgb(0, 0, 255);
/// let interp = interpolate_hcl(red, blue);
///
/// let mid = interp(0.5);
/// ```
pub fn interpolate_hcl(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_hcl = Hcl::from_rgb(&a);
    let b_hcl = Hcl::from_rgb(&b);
    let a_achromatic = a_hcl.c <= 1e-4;
    let b_achromatic = b_hcl.c <= 1e-4;

    move |t| {
        let h = interp_hue_short(a_hcl.h, a_achromatic, b_hcl.h, b_achromatic, t);
        let c = a_hcl.c + (b_hcl.c - a_hcl.c) * t;
        let l = a_hcl.l + (b_hcl.l - a_hcl.l) * t;
        let alpha = a_hcl.alpha + (b_hcl.alpha - a_hcl.alpha) * t;

        Hcl { h, c, l, alpha }.to_rgb()
    }
}

/// Interpolate between two colors in HCL space (long arc).
pub fn interpolate_hcl_long(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_hcl = Hcl::from_rgb(&a);
    let b_hcl = Hcl::from_rgb(&b);
    let a_achromatic = a_hcl.c <= 1e-4;
    let b_achromatic = b_hcl.c <= 1e-4;

    move |t| {
        let h = interp_hue_long(a_hcl.h, a_achromatic, b_hcl.h, b_achromatic, t);
        let c = a_hcl.c + (b_hcl.c - a_hcl.c) * t;
        let l = a_hcl.l + (b_hcl.l - a_hcl.l) * t;
        let alpha = a_hcl.alpha + (b_hcl.alpha - a_hcl.alpha) * t;

        Hcl { h, c, l, alpha }.to_rgb()
    }
}

/// Interpolate between two colors in Cubehelix space.
///
/// Cubehelix is designed for data visualization with smooth,
/// perceptually uniform color transitions.
///
/// # Example
///
/// ```
/// use d3rs::color::D3Color;
/// use d3rs::interpolate::interpolate_cubehelix;
///
/// let black = D3Color::rgb(0, 0, 0);
/// let white = D3Color::rgb(255, 255, 255);
/// let interp = interpolate_cubehelix(black, white);
///
/// let mid = interp(0.5);
/// ```
pub fn interpolate_cubehelix(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_ch = Cubehelix::from_rgb(&a);
    let b_ch = Cubehelix::from_rgb(&b);
    let a_achromatic = a_ch.s <= 1e-7 || a_ch.l <= 1e-7 || a_ch.l >= 1.0 - 1e-7;
    let b_achromatic = b_ch.s <= 1e-7 || b_ch.l <= 1e-7 || b_ch.l >= 1.0 - 1e-7;

    move |t| {
        let h = interp_hue_short(a_ch.h, a_achromatic, b_ch.h, b_achromatic, t);
        let s = a_ch.s + (b_ch.s - a_ch.s) * t;
        let l = a_ch.l + (b_ch.l - a_ch.l) * t;
        let alpha = a_ch.alpha + (b_ch.alpha - a_ch.alpha) * t;

        Cubehelix { h, s, l, alpha }.to_rgb()
    }
}

/// Interpolate between two colors in Cubehelix space (long arc).
pub fn interpolate_cubehelix_long(a: D3Color, b: D3Color) -> impl Fn(f64) -> D3Color {
    let a_ch = Cubehelix::from_rgb(&a);
    let b_ch = Cubehelix::from_rgb(&b);
    let a_achromatic = a_ch.s <= 1e-7 || a_ch.l <= 1e-7 || a_ch.l >= 1.0 - 1e-7;
    let b_achromatic = b_ch.s <= 1e-7 || b_ch.l <= 1e-7 || b_ch.l >= 1.0 - 1e-7;

    move |t| {
        let h = interp_hue_long(a_ch.h, a_achromatic, b_ch.h, b_achromatic, t);
        let s = a_ch.s + (b_ch.s - a_ch.s) * t;
        let l = a_ch.l + (b_ch.l - a_ch.l) * t;
        let alpha = a_ch.alpha + (b_ch.alpha - a_ch.alpha) * t;

        Cubehelix { h, s, l, alpha }.to_rgb()
    }
}
