use crate::color::D3Color;
use std::f64::consts::PI;

/// Cubehelix color representation.
///
/// Cubehelix is designed for perceptually uniform color maps.
#[derive(Debug, Clone, Copy)]
pub struct Cubehelix {
    pub h: f64, // Hue in degrees
    pub s: f64, // Saturation
    pub l: f64, // Lightness
    pub alpha: f64,
}

impl Cubehelix {
    const A: f64 = -0.14861;
    const B: f64 = 1.78277;
    const C: f64 = -0.29227;
    const D: f64 = -0.90649;
    const E: f64 = 1.97294;
    const ED: f64 = Self::E * Self::D;
    const EB: f64 = Self::E * Self::B;
    const BC_DA: f64 = Self::B * Self::C - Self::D * Self::A;

    /// Create a new Cubehelix color.
    pub fn new(h: f64, s: f64, l: f64) -> Self {
        Self {
            h,
            s,
            l,
            alpha: 1.0,
        }
    }

    /// Create from RGB using the exact Green (2011) / d3-color inverse transform.
    pub fn from_rgb(color: &D3Color) -> Self {
        let r = f64::from(color.r);
        let g = f64::from(color.g);
        let b = f64::from(color.b);

        let l = ((Self::BC_DA * b + Self::ED * r - Self::EB * g)
            / (Self::BC_DA + Self::ED - Self::EB))
            .clamp(0.0, 1.0);
        let bl = b - l;
        let k = (Self::E * (g - l) - Self::C * bl) / Self::D;
        let denom = l * (1.0 - l);
        let s = if denom.abs() <= 1e-12 {
            0.0
        } else {
            (k * k + bl * bl).sqrt() / (Self::E * denom)
        };
        let h = if !s.is_finite() || s <= 1e-7 {
            0.0
        } else {
            let deg = k.atan2(bl) * 180.0 / PI - 120.0;
            deg.rem_euclid(360.0)
        };

        Self {
            h,
            s: if s.is_finite() { s } else { 0.0 },
            l,
            alpha: f64::from(color.a),
        }
    }

    /// Convert to RGB.
    pub fn to_rgb(&self) -> D3Color {
        let h = if self.h.is_nan() {
            0.0
        } else {
            (self.h + 120.0) * PI / 180.0
        };
        let l = self.l;
        let a = if self.s.is_nan() {
            0.0
        } else {
            self.s * l * (1.0 - l)
        };

        let cos_h = h.cos();
        let sin_h = h.sin();

        D3Color {
            r: (l + a * (Self::A * cos_h + Self::B * sin_h)).clamp(0.0, 1.0) as f32,
            g: (l + a * (Self::C * cos_h + Self::D * sin_h)).clamp(0.0, 1.0) as f32,
            b: (l + a * (Self::E * cos_h)).clamp(0.0, 1.0) as f32,
            a: self.alpha as f32,
        }
    }
}

/// Create a cubehelix color ramp with customizable parameters.
///
/// # Arguments
/// * `start` - Starting hue (0-360)
/// * `rotations` - Number of rotations through the color wheel
/// * `hue` - Hue intensity (saturation multiplier)
/// * `gamma` - Gamma correction
///
/// # Example
///
/// ```
/// use d3rs::interpolate::cubehelix_default;
///
/// let interp = cubehelix_default();
/// let color = interp(0.5);
/// ```
pub fn cubehelix_default() -> impl Fn(f64) -> D3Color {
    cubehelix_custom(300.0, -1.5, 1.0, 1.0)
}

/// Create a custom cubehelix interpolator.
pub fn cubehelix_custom(
    start: f64,
    rotations: f64,
    hue: f64,
    gamma: f64,
) -> impl Fn(f64) -> D3Color {
    move |t| {
        let t = t.clamp(0.0, 1.0);
        let l = t.powf(gamma);
        let h = start + 360.0 * rotations * t;
        let s = hue * l * (1.0 - l);

        Cubehelix {
            h: h.rem_euclid(360.0),
            s,
            l,
            alpha: 1.0,
        }
        .to_rgb()
    }
}
