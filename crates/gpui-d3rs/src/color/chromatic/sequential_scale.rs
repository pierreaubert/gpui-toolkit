use super::super::D3Color;
use crate::color::hcl::Hcl;

const LUT_SIZE: usize = 256;

fn sample_hcl_exact(colors: &[Hcl], t: f64) -> D3Color {
    let t = t.clamp(0.0, 1.0);
    if colors.is_empty() {
        return D3Color::rgb(0, 0, 0);
    }
    if colors.len() == 1 {
        return colors[0].to_rgb();
    }
    let scaled_t = t * (colors.len() - 1) as f64;
    let i = scaled_t.floor() as usize;
    let frac = scaled_t.fract();
    if i >= colors.len() - 1 {
        return colors.last().unwrap().to_rgb();
    }
    colors[i].interpolate(&colors[i + 1], frac).to_rgb()
}

fn build_rgb_lut(colors: &[Hcl]) -> Box<[D3Color; LUT_SIZE]> {
    let mut lut = Box::new([D3Color::rgb(0, 0, 0); LUT_SIZE]);
    let inv_last = 1.0 / (LUT_SIZE - 1) as f64;
    for (idx, slot) in lut.iter_mut().enumerate() {
        *slot = sample_hcl_exact(colors, idx as f64 * inv_last);
    }
    lut
}

pub struct SequentialScale {
    pub(super) colors: Vec<Hcl>,
    pub(super) name: &'static str,
    /// Precomputed 256-entry sRGB LUT baked from the HCL stops so hot
    /// `get(t)` lookups avoid per-call HCL -> Lab -> XYZ -> sRGB trig/pow math.
    lut: Box<[D3Color; LUT_SIZE]>,
}

impl SequentialScale {
    pub fn new(colors: Vec<Hcl>, name: &'static str) -> Self {
        let lut = build_rgb_lut(&colors);
        Self { colors, name, lut }
    }

    #[inline]
    pub fn get(&self, t: f64) -> D3Color {
        if self.colors.is_empty() {
            return D3Color::rgb(0, 0, 0);
        }
        if t <= 0.0 {
            return self.lut[0];
        }
        if t >= 1.0 {
            return self.lut[LUT_SIZE - 1];
        }
        let pos = t * (LUT_SIZE - 1) as f64;
        let i = pos as usize;
        if i >= LUT_SIZE - 1 {
            return self.lut[LUT_SIZE - 1];
        }
        let frac = (pos - i as f64) as f32;
        let a = self.lut[i];
        let b = self.lut[i + 1];
        D3Color {
            r: a.r + (b.r - a.r) * frac,
            g: a.g + (b.g - a.g) * frac,
            b: a.b + (b.b - a.b) * frac,
            a: a.a + (b.a - a.a) * frac,
        }
    }

    /// Evaluate the exact HCL-space interpolation without the RGB LUT.
    pub fn get_exact(&self, t: f64) -> D3Color {
        sample_hcl_exact(&self.colors, t)
    }

    pub fn name(&self) -> &'static str {
        self.name
    }

    pub fn sample(&self, n: usize) -> Vec<D3Color> {
        (0..n)
            .map(|i| self.get(i as f64 / (n - 1).max(1) as f64))
            .collect()
    }
}
