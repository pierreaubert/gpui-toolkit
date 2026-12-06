//! Perceptually uniform color spaces: Cubehelix, Oklab, and Oklch.

use crate::color::D3Color;
use std::f64::consts::PI;

fn srgb_to_linear_channel(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb_channel(v: f64) -> f64 {
    if v <= 0.003_130_8 {
        12.92 * v
    } else {
        1.055 * v.max(0.0).powf(1.0 / 2.4) - 0.055
    }
}

/// Green (2011) Cubehelix color representation (`h` in degrees, `s` saturation, `l` lightness in `[0, 1]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cubehelix {
    pub h: f64,
    pub s: f64,
    pub l: f64,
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

    pub fn new(h: f64, s: f64, l: f64) -> Self {
        Self {
            h,
            s,
            l,
            alpha: 1.0,
        }
    }

    pub fn with_alpha(h: f64, s: f64, l: f64, alpha: f64) -> Self {
        Self {
            h,
            s,
            l,
            alpha: alpha.clamp(0.0, 1.0),
        }
    }

    pub fn from_rgb(color: &D3Color) -> Self {
        let r = f64::from(color.r);
        let g = f64::from(color.g);
        let b = f64::from(color.b);
        let l = (Self::BC_DA * b + Self::ED * r - Self::EB * g)
            / (Self::BC_DA + Self::ED - Self::EB);
        let bl = b - l;
        let k = (Self::E * (g - l) - Self::C * bl) / Self::D;
        let denom = l * (1.0 - l);
        let s = if denom.abs() <= 1e-12 {
            f64::NAN
        } else {
            (k * k + bl * bl).sqrt() / (Self::E * denom)
        };
        let h = if !s.is_finite() || s <= 1e-12 {
            f64::NAN
        } else {
            k.atan2(bl).to_degrees() - 120.0
        };
        Self {
            h: if h < 0.0 { h + 360.0 } else { h },
            s: if s.is_nan() { 0.0 } else { s },
            l,
            alpha: f64::from(color.a),
        }
    }

    pub fn to_rgb(&self) -> D3Color {
        let angle = if self.h.is_nan() {
            0.0
        } else {
            (self.h + 120.0) * (PI / 180.0)
        };
        let l = self.l;
        let amp = if self.s.is_nan() {
            0.0
        } else {
            self.s * l * (1.0 - l)
        };
        let (sin_h, cos_h) = angle.sin_cos();
        let r = l + amp * (Self::A * cos_h + Self::B * sin_h);
        let g = l + amp * (Self::C * cos_h + Self::D * sin_h);
        let b = l + amp * (Self::E * cos_h);
        D3Color {
            r: r.clamp(0.0, 1.0) as f32,
            g: g.clamp(0.0, 1.0) as f32,
            b: b.clamp(0.0, 1.0) as f32,
            a: self.alpha.clamp(0.0, 1.0) as f32,
        }
    }
}

/// Oklab perceptual color space (`l` in `[0, 1]`, `a` green-red, `b` blue-yellow).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklab {
    pub l: f64,
    pub a: f64,
    pub b: f64,
    pub alpha: f64,
}

impl Oklab {
    pub fn new(l: f64, a: f64, b: f64) -> Self {
        Self {
            l,
            a,
            b,
            alpha: 1.0,
        }
    }

    pub fn with_alpha(l: f64, a: f64, b: f64, alpha: f64) -> Self {
        Self {
            l,
            a,
            b,
            alpha: alpha.clamp(0.0, 1.0),
        }
    }

    pub fn from_rgb(color: &D3Color) -> Self {
        let r = srgb_to_linear_channel(f64::from(color.r));
        let g = srgb_to_linear_channel(f64::from(color.g));
        let b = srgb_to_linear_channel(f64::from(color.b));

        let l_lms = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
        let m_lms = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
        let s_lms = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();

        Self {
            l: 0.210_454_255_3 * l_lms + 0.793_617_785_0 * m_lms - 0.004_072_046_8 * s_lms,
            a: 1.977_998_495_1 * l_lms - 2.428_592_205_0 * m_lms + 0.450_593_709_9 * s_lms,
            b: 0.025_904_037_1 * l_lms + 0.782_771_766_2 * m_lms - 0.808_675_766_0 * s_lms,
            alpha: f64::from(color.a),
        }
    }

    pub fn to_rgb(&self) -> D3Color {
        let l_ = self.l + 0.396_337_777_4 * self.a + 0.215_803_757_3 * self.b;
        let m_ = self.l - 0.105_561_345_8 * self.a - 0.063_854_172_8 * self.b;
        let s_ = self.l - 0.089_484_177_5 * self.a - 1.291_485_548_0 * self.b;

        let l = l_ * l_ * l_;
        let m = m_ * m_ * m_;
        let s = s_ * s_ * s_;

        let r_lin = 4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s;
        let g_lin = -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s;
        let b_lin = -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701_0 * s;

        D3Color {
            r: linear_to_srgb_channel(r_lin).clamp(0.0, 1.0) as f32,
            g: linear_to_srgb_channel(g_lin).clamp(0.0, 1.0) as f32,
            b: linear_to_srgb_channel(b_lin).clamp(0.0, 1.0) as f32,
            a: self.alpha.clamp(0.0, 1.0) as f32,
        }
    }
}

/// Cylindrical Oklab representation (`l` lightness `[0, 1]`, `c` chroma, `h` hue in degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Oklch {
    pub l: f64,
    pub c: f64,
    pub h: f64,
    pub alpha: f64,
}

impl Oklch {
    pub fn new(l: f64, c: f64, h: f64) -> Self {
        Self {
            l,
            c: c.max(0.0),
            h: h.rem_euclid(360.0),
            alpha: 1.0,
        }
    }

    pub fn with_alpha(l: f64, c: f64, h: f64, alpha: f64) -> Self {
        Self {
            l,
            c: c.max(0.0),
            h: h.rem_euclid(360.0),
            alpha: alpha.clamp(0.0, 1.0),
        }
    }

    pub fn from_oklab(lab: &Oklab) -> Self {
        let c = lab.a.hypot(lab.b);
        let h = if c <= 1e-12 {
            0.0
        } else {
            lab.b.atan2(lab.a).to_degrees().rem_euclid(360.0)
        };
        Self {
            l: lab.l,
            c,
            h,
            alpha: lab.alpha,
        }
    }

    pub fn to_oklab(&self) -> Oklab {
        let rad = self.h.to_radians();
        Oklab {
            l: self.l,
            a: self.c * rad.cos(),
            b: self.c * rad.sin(),
            alpha: self.alpha,
        }
    }

    pub fn from_rgb(color: &D3Color) -> Self {
        Self::from_oklab(&Oklab::from_rgb(color))
    }

    pub fn to_rgb(&self) -> D3Color {
        self.to_oklab().to_rgb()
    }
}
