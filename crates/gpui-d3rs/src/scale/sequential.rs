//! Sequential and diverging scales (d3-scale `scaleSequential`, `scaleDiverging`
//! and the log/pow/symlog sequential variants).
//!
//! Unlike the color ramps in [`crate::color`], these are true scales: they own
//! a domain, an interpolator, clamping, and tick generation, and they map data
//! values directly to [`D3Color`].
//!
//! ```
//! use d3rs::color::SequentialScheme;
//! use d3rs::scale::{SequentialScale, Scale};
//!
//! let magma = SequentialScheme::magma();
//! let scale = SequentialScale::new()
//!     .domain(0.0, 100.0)
//!     .interpolator(move |t| magma.get(t));
//!
//! let c = scale.scale(50.0);
//! assert!(c.r >= 0.0 && c.r <= 1.0);
//! ```

use super::{Scale, generate_linear_ticks, generate_log_ticks};
use crate::color::D3Color;
use std::rc::Rc;

const LUT_SIZE: usize = 256;

/// Invalid (NaN) input maps to transparent, mirroring d3's `unknown` value.
fn unknown_color() -> D3Color {
    D3Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    }
}

#[derive(Clone)]
enum ColorInterpolator {
    Grayscale,
    Fn(Rc<dyn Fn(f64) -> D3Color>),
    Lut {
        table: Rc<[D3Color; LUT_SIZE]>,
        fallback: Rc<dyn Fn(f64) -> D3Color>,
    },
}

impl ColorInterpolator {
    #[inline]
    fn sample(&self, t: f64) -> D3Color {
        match self {
            Self::Grayscale => {
                let v = t.clamp(0.0, 1.0) as f32;
                D3Color {
                    r: v,
                    g: v,
                    b: v,
                    a: 1.0,
                }
            }
            Self::Fn(f) => f(t),
            Self::Lut { table, fallback } => {
                if !(0.0..=1.0).contains(&t) {
                    return fallback(t);
                }
                if t == 0.0 {
                    return table[0];
                }
                if t == 1.0 {
                    return table[LUT_SIZE - 1];
                }
                let pos = t * (LUT_SIZE - 1) as f64;
                let idx = pos as usize;
                if idx >= LUT_SIZE - 1 {
                    return table[LUT_SIZE - 1];
                }
                let frac = (pos - idx as f64) as f32;
                let a = table[idx];
                let b = table[idx + 1];
                D3Color {
                    r: a.r + (b.r - a.r) * frac,
                    g: a.g + (b.g - a.g) * frac,
                    b: a.b + (b.b - a.b) * frac,
                    a: a.a + (b.a - a.a) * frac,
                }
            }
        }
    }

    fn bake_lut(self) -> Self {
        match self {
            Self::Grayscale | Self::Lut { .. } => self,
            Self::Fn(f) => {
                let mut table = [unknown_color(); LUT_SIZE];
                let inv_last = 1.0 / (LUT_SIZE - 1) as f64;
                for (i, slot) in table.iter_mut().enumerate() {
                    *slot = f(i as f64 * inv_last);
                }
                Self::Lut {
                    table: Rc::new(table),
                    fallback: f,
                }
            }
        }
    }
}

/// Piecewise-linear RGB interpolation through `values` at `t` in [0, 1].
fn piecewise_color(values: &[D3Color], t: f64) -> D3Color {
    let n = values.len();
    if n == 0 {
        return unknown_color();
    }
    if n == 1 || t <= 0.0 {
        return values[0];
    }
    if t >= 1.0 {
        return values[n - 1];
    }
    let pos = t * (n - 1) as f64;
    let i = pos.floor() as usize;
    let f = (pos - i as f64) as f32;
    let a = values[i];
    let b = values[i + 1];
    D3Color {
        r: a.r + (b.r - a.r) * f,
        g: a.g + (b.g - a.g) * f,
        b: a.b + (b.b - a.b) * f,
        a: a.a + (b.a - a.a) * f,
    }
}

/// Normalize `x` in `[d0, d1]` using a precomputed reciprocal span.
#[inline]
fn normalize_cached(x: f64, d0: f64, inv_span: f64, span_is_zero: bool, clamped: bool) -> f64 {
    if x.is_nan() || d0.is_nan() || inv_span.is_nan() {
        return f64::NAN;
    }
    let mut t = if span_is_zero {
        0.5
    } else {
        (x - d0) * inv_span
    };
    if clamped {
        if t.is_nan() {
            return f64::NAN;
        }
        t = t.clamp(0.0, 1.0);
    }
    t
}

#[inline]
fn span_cache(d0: f64, d1: f64) -> (f64, bool) {
    let span = d1 - d0;
    if span == 0.0 {
        (0.0, true)
    } else {
        (1.0 / span, false)
    }
}

/// A sequential scale maps a continuous domain to colors via an interpolator.
///
/// Mirrors `d3.scaleSequential`: default domain [0, 1], optional clamping,
/// linear ticks. The default interpolator is a grayscale ramp; set a
/// chromatic one (e.g. a `SequentialScheme::magma` sampler) with
/// [`SequentialScale::interpolator`].
#[derive(Clone)]
pub struct SequentialScale {
    domain: [f64; 2],
    inv_span: f64,
    span_is_zero: bool,
    interpolator: ColorInterpolator,
    clamped: bool,
}

impl Default for SequentialScale {
    fn default() -> Self {
        Self::new()
    }
}

impl SequentialScale {
    /// Create a sequential scale with domain [0, 1] and a grayscale ramp.
    pub fn new() -> Self {
        Self {
            domain: [0.0, 1.0],
            inv_span: 1.0,
            span_is_zero: false,
            interpolator: ColorInterpolator::Grayscale,
            clamped: false,
        }
    }

    /// Set the domain (input extent). Descending domains are allowed.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.domain = [min, max];
        let (inv_span, span_is_zero) = span_cache(min, max);
        self.inv_span = inv_span;
        self.span_is_zero = span_is_zero;
        self
    }

    /// Set the interpolator mapping normalized `t` in [0, 1] to a color.
    pub fn interpolator(mut self, f: impl Fn(f64) -> D3Color + 'static) -> Self {
        self.interpolator = ColorInterpolator::Fn(Rc::new(f));
        self
    }

    /// Precompute a 256-entry RGB lookup table from the active interpolator
    /// for fast O(1) evaluation on `t` in `[0, 1]`.
    pub fn with_lut(mut self) -> Self {
        self.interpolator = self.interpolator.bake_lut();
        self
    }

    /// Set discrete output colors, sampled piecewise like a stepped ramp.
    ///
    /// Note: d3 binds `range` to a quantizing interpolator; here the values
    /// are interpolated piecewise-linearly in RGB.
    pub fn range(mut self, values: Vec<D3Color>) -> Self {
        self.interpolator = ColorInterpolator::Fn(Rc::new(move |t| piecewise_color(&values, t)));
        self
    }

    /// Clamp normalized values to [0, 1] before interpolation.
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.clamped = enabled;
        self
    }

    /// Copy the scale.
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

impl Scale<f64, D3Color> for SequentialScale {
    fn scale(&self, value: f64) -> D3Color {
        let t = normalize_cached(
            value,
            self.domain[0],
            self.inv_span,
            self.span_is_zero,
            self.clamped,
        );
        if t.is_nan() {
            return unknown_color();
        }
        self.interpolator.sample(t)
    }

    fn invert(&self, _value: D3Color) -> Option<f64> {
        // Interpolators are not generally invertible (matches d3, which
        // exposes no invert on sequential scales).
        None
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        let (lo, hi) = (
            self.domain[0].min(self.domain[1]),
            self.domain[0].max(self.domain[1]),
        );
        generate_linear_ticks(lo, hi, count)
    }

    fn domain(&self) -> (f64, f64) {
        (
            self.domain[0].min(self.domain[1]),
            self.domain[0].max(self.domain[1]),
        )
    }

    fn range(&self) -> (D3Color, D3Color) {
        (self.interpolator.sample(0.0), self.interpolator.sample(1.0))
    }
}

/// A diverging scale maps a continuous three-point domain `[min, mid, max]`
/// to colors, with `mid` pinned to `t = 0.5`.
///
/// Mirrors `d3.scaleDiverging`.
#[derive(Clone)]
pub struct DivergingScale {
    domain: [f64; 3],
    inv_lower_span: f64,
    lower_span_zero: bool,
    inv_upper_span: f64,
    upper_span_zero: bool,
    interpolator: ColorInterpolator,
    clamped: bool,
}

impl Default for DivergingScale {
    fn default() -> Self {
        Self::new()
    }
}

impl DivergingScale {
    /// Create a diverging scale with domain [0, 0.5, 1] and a grayscale ramp.
    pub fn new() -> Self {
        Self {
            domain: [0.0, 0.5, 1.0],
            inv_lower_span: 2.0,
            lower_span_zero: false,
            inv_upper_span: 2.0,
            upper_span_zero: false,
            interpolator: ColorInterpolator::Grayscale,
            clamped: false,
        }
    }

    /// Set the domain `[min, mid, max]`. Descending domains are allowed.
    pub fn domain(mut self, min: f64, mid: f64, max: f64) -> Self {
        self.domain = [min, mid, max];
        let (inv_lower, lower_zero) = span_cache(min, mid);
        let (inv_upper, upper_zero) = span_cache(mid, max);
        self.inv_lower_span = inv_lower;
        self.lower_span_zero = lower_zero;
        self.inv_upper_span = inv_upper;
        self.upper_span_zero = upper_zero;
        self
    }

    /// Set the interpolator mapping normalized `t` in [0, 1] to a color.
    pub fn interpolator(mut self, f: impl Fn(f64) -> D3Color + 'static) -> Self {
        self.interpolator = ColorInterpolator::Fn(Rc::new(f));
        self
    }

    /// Precompute a 256-entry RGB lookup table from the active interpolator
    /// for fast O(1) evaluation on `t` in `[0, 1]`.
    pub fn with_lut(mut self) -> Self {
        self.interpolator = self.interpolator.bake_lut();
        self
    }

    /// Set three output colors `[min, mid, max]`, interpolated piecewise.
    pub fn range(mut self, values: [D3Color; 3]) -> Self {
        self.interpolator = ColorInterpolator::Fn(Rc::new(move |t| piecewise_color(&values, t)));
        self
    }

    /// Clamp normalized values to [0, 1] before interpolation.
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.clamped = enabled;
        self
    }

    /// Copy the scale.
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

/// Sign-preserving power transform, mirroring d3's pow scale.
#[inline]
fn eval_pow(x: f64, exponent: f64) -> f64 {
    if exponent == 1.0 {
        x
    } else if exponent == 0.5 {
        if x < 0.0 { -(-x).sqrt() } else { x.sqrt() }
    } else if exponent == 2.0 {
        if x < 0.0 { -(x * x) } else { x * x }
    } else if x < 0.0 {
        -(-x).powf(exponent)
    } else {
        x.powf(exponent)
    }
}

/// Log transform with d3's sign reflection for negative domains.
#[inline]
fn eval_log(x: f64, inv_ln_base: f64, negative: bool) -> f64 {
    if negative {
        -(-x).ln() * inv_ln_base
    } else {
        x.ln() * inv_ln_base
    }
}

/// Symlog transform with reciprocal constant `inv_c`, mirroring d3's symlog scale.
#[inline]
fn eval_symlog(x: f64, inv_c: f64) -> f64 {
    x.signum() * (x.abs() * inv_c).ln_1p()
}

/// A sequential scale with logarithmic normalization (`d3.scaleSequentialLog`).
#[derive(Clone)]
pub struct SequentialLogScale {
    inner: SequentialScale,
    base_value: f64,
    inv_ln_base: f64,
    negative: bool,
    t0: f64,
    inv_t_span: f64,
    t_span_zero: bool,
}

impl Default for SequentialLogScale {
    fn default() -> Self {
        Self::new()
    }
}

/// A sequential scale with power normalization (`d3.scaleSequentialPow`; use exponent 0.5 for sqrt).
#[derive(Clone)]
pub struct SequentialPowScale {
    inner: SequentialScale,
    exponent_value: f64,
    t0: f64,
    inv_t_span: f64,
    t_span_zero: bool,
}

impl Default for SequentialPowScale {
    fn default() -> Self {
        Self::new()
    }
}

/// A sequential scale with symmetric-log normalization (`d3.scaleSequentialSymlog`).
#[derive(Clone)]
pub struct SequentialSymlogScale {
    inner: SequentialScale,
    constant_value: f64,
    inv_constant: f64,
    t0: f64,
    inv_t_span: f64,
    t_span_zero: bool,
}

impl Default for SequentialSymlogScale {
    fn default() -> Self {
        Self::new()
    }
}

impl SequentialLogScale {
    /// Create a log sequential scale with domain [1, 10] and base 10.
    pub fn new() -> Self {
        let mut scale = Self {
            inner: SequentialScale::new().domain(1.0, 10.0),
            base_value: 10.0,
            inv_ln_base: 1.0 / 10.0_f64.ln(),
            negative: false,
            t0: 0.0,
            inv_t_span: 1.0,
            t_span_zero: false,
        };
        scale.recompute_cache();
        scale
    }

    fn recompute_cache(&mut self) {
        let [d0, d1] = self.inner.domain;
        self.inv_ln_base = 1.0 / self.base_value.ln();
        self.negative = d0 < 0.0;
        self.t0 = eval_log(d0, self.inv_ln_base, self.negative);
        let t1 = eval_log(d1, self.inv_ln_base, self.negative);
        let (inv_span, span_zero) = span_cache(self.t0, t1);
        self.inv_t_span = inv_span;
        self.t_span_zero = span_zero;
    }

    /// Create with an explicit base.
    pub fn base(base: f64) -> Self {
        let mut scale = Self::new();
        scale.base_value = base;
        scale.recompute_cache();
        scale
    }

    /// Set the domain (must not span zero, like d3).
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.inner = self.inner.domain(min, max);
        self.recompute_cache();
        self
    }

    /// Set the interpolator mapping normalized `t` in [0, 1] to a color.
    pub fn interpolator(mut self, f: impl Fn(f64) -> D3Color + 'static) -> Self {
        self.inner = self.inner.interpolator(f);
        self
    }

    /// Precompute a 256-entry RGB lookup table from the active interpolator.
    pub fn with_lut(mut self) -> Self {
        self.inner = self.inner.with_lut();
        self
    }

    /// Set discrete output colors, interpolated piecewise.
    pub fn range(mut self, values: Vec<D3Color>) -> Self {
        self.inner = self.inner.range(values);
        self
    }

    /// Clamp normalized values to [0, 1].
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.inner = self.inner.clamp(enabled);
        self
    }

    /// Copy the scale.
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

impl Scale<f64, D3Color> for SequentialLogScale {
    fn scale(&self, value: f64) -> D3Color {
        if value.is_nan() {
            return unknown_color();
        }
        let tv = eval_log(value, self.inv_ln_base, self.negative);
        let t = normalize_cached(
            tv,
            self.t0,
            self.inv_t_span,
            self.t_span_zero,
            self.inner.clamped,
        );
        if t.is_nan() {
            return unknown_color();
        }
        self.inner.interpolator.sample(t)
    }

    fn invert(&self, _value: D3Color) -> Option<f64> {
        None
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        let (lo, hi) = (
            self.inner.domain[0].min(self.inner.domain[1]),
            self.inner.domain[0].max(self.inner.domain[1]),
        );
        generate_log_ticks(lo, hi, self.base_value, true)
            .into_iter()
            .take(count.max(1))
            .collect()
    }

    fn domain(&self) -> (f64, f64) {
        (
            self.inner.domain[0].min(self.inner.domain[1]),
            self.inner.domain[0].max(self.inner.domain[1]),
        )
    }

    fn range(&self) -> (D3Color, D3Color) {
        (
            self.inner.interpolator.sample(0.0),
            self.inner.interpolator.sample(1.0),
        )
    }
}

impl SequentialPowScale {
    /// Create a power sequential scale with exponent 1 and domain [0, 1].
    pub fn new() -> Self {
        let mut scale = Self {
            inner: SequentialScale::new(),
            exponent_value: 1.0,
            t0: 0.0,
            inv_t_span: 1.0,
            t_span_zero: false,
        };
        scale.recompute_cache();
        scale
    }

    fn recompute_cache(&mut self) {
        let [d0, d1] = self.inner.domain;
        self.t0 = eval_pow(d0, self.exponent_value);
        let t1 = eval_pow(d1, self.exponent_value);
        let (inv_span, span_zero) = span_cache(self.t0, t1);
        self.inv_t_span = inv_span;
        self.t_span_zero = span_zero;
    }

    /// Set the exponent (0.5 behaves like `d3.scaleSequentialSqrt`).
    pub fn exponent(mut self, exponent: f64) -> Self {
        self.exponent_value = exponent;
        self.recompute_cache();
        self
    }

    /// Set the domain.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.inner = self.inner.domain(min, max);
        self.recompute_cache();
        self
    }

    /// Set the interpolator mapping normalized `t` in [0, 1] to a color.
    pub fn interpolator(mut self, f: impl Fn(f64) -> D3Color + 'static) -> Self {
        self.inner = self.inner.interpolator(f);
        self
    }

    /// Precompute a 256-entry RGB lookup table from the active interpolator.
    pub fn with_lut(mut self) -> Self {
        self.inner = self.inner.with_lut();
        self
    }

    /// Set discrete output colors, interpolated piecewise.
    pub fn range(mut self, values: Vec<D3Color>) -> Self {
        self.inner = self.inner.range(values);
        self
    }

    /// Clamp normalized values to [0, 1].
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.inner = self.inner.clamp(enabled);
        self
    }

    /// Copy the scale.
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

impl Scale<f64, D3Color> for SequentialPowScale {
    fn scale(&self, value: f64) -> D3Color {
        if value.is_nan() {
            return unknown_color();
        }
        let tv = eval_pow(value, self.exponent_value);
        let t = normalize_cached(
            tv,
            self.t0,
            self.inv_t_span,
            self.t_span_zero,
            self.inner.clamped,
        );
        if t.is_nan() {
            return unknown_color();
        }
        self.inner.interpolator.sample(t)
    }

    fn invert(&self, _value: D3Color) -> Option<f64> {
        None
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        Scale::ticks(&self.inner, count)
    }

    fn domain(&self) -> (f64, f64) {
        Scale::domain(&self.inner)
    }

    fn range(&self) -> (D3Color, D3Color) {
        (
            self.inner.interpolator.sample(0.0),
            self.inner.interpolator.sample(1.0),
        )
    }
}

impl SequentialSymlogScale {
    /// Create a symlog sequential scale with constant 1 and domain [0, 1].
    pub fn new() -> Self {
        let mut scale = Self {
            inner: SequentialScale::new(),
            constant_value: 1.0,
            inv_constant: 1.0,
            t0: 0.0,
            inv_t_span: 1.0,
            t_span_zero: false,
        };
        scale.recompute_cache();
        scale
    }

    fn recompute_cache(&mut self) {
        let [d0, d1] = self.inner.domain;
        self.inv_constant = 1.0 / self.constant_value;
        self.t0 = eval_symlog(d0, self.inv_constant);
        let t1 = eval_symlog(d1, self.inv_constant);
        let (inv_span, span_zero) = span_cache(self.t0, t1);
        self.inv_t_span = inv_span;
        self.t_span_zero = span_zero;
    }

    /// Set the symlog constant (default 1, like d3).
    pub fn constant(mut self, c: f64) -> Self {
        self.constant_value = c;
        self.recompute_cache();
        self
    }

    /// Set the domain.
    pub fn domain(mut self, min: f64, max: f64) -> Self {
        self.inner = self.inner.domain(min, max);
        self.recompute_cache();
        self
    }

    /// Set the interpolator mapping normalized `t` in [0, 1] to a color.
    pub fn interpolator(mut self, f: impl Fn(f64) -> D3Color + 'static) -> Self {
        self.inner = self.inner.interpolator(f);
        self
    }

    /// Precompute a 256-entry RGB lookup table from the active interpolator.
    pub fn with_lut(mut self) -> Self {
        self.inner = self.inner.with_lut();
        self
    }

    /// Set discrete output colors, interpolated piecewise.
    pub fn range(mut self, values: Vec<D3Color>) -> Self {
        self.inner = self.inner.range(values);
        self
    }

    /// Clamp normalized values to [0, 1].
    pub fn clamp(mut self, enabled: bool) -> Self {
        self.inner = self.inner.clamp(enabled);
        self
    }

    /// Copy the scale.
    pub fn copy(&self) -> Self {
        self.clone()
    }
}

impl Scale<f64, D3Color> for SequentialSymlogScale {
    fn scale(&self, value: f64) -> D3Color {
        if value.is_nan() {
            return unknown_color();
        }
        let tv = eval_symlog(value, self.inv_constant);
        let t = normalize_cached(
            tv,
            self.t0,
            self.inv_t_span,
            self.t_span_zero,
            self.inner.clamped,
        );
        if t.is_nan() {
            return unknown_color();
        }
        self.inner.interpolator.sample(t)
    }

    fn invert(&self, _value: D3Color) -> Option<f64> {
        None
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        Scale::ticks(&self.inner, count)
    }

    fn domain(&self) -> (f64, f64) {
        Scale::domain(&self.inner)
    }

    fn range(&self) -> (D3Color, D3Color) {
        (
            self.inner.interpolator.sample(0.0),
            self.inner.interpolator.sample(1.0),
        )
    }
}

impl Scale<f64, D3Color> for DivergingScale {
    fn scale(&self, value: f64) -> D3Color {
        if value.is_nan() {
            return unknown_color();
        }
        let [d0, d1, _d2] = self.domain;
        // The half containing d0 ("lower") vs the half containing d2.
        let side = (value - d1) * (d0 - d1);
        let t = if side == 0.0 {
            0.5
        } else if side > 0.0 {
            if self.lower_span_zero {
                0.25
            } else {
                0.5 * (value - d0) * self.inv_lower_span
            }
        } else if self.upper_span_zero {
            0.75
        } else {
            0.5 + 0.5 * (value - d1) * self.inv_upper_span
        };
        let t = if self.clamped { t.clamp(0.0, 1.0) } else { t };
        if t.is_nan() {
            return unknown_color();
        }
        self.interpolator.sample(t)
    }

    fn invert(&self, _value: D3Color) -> Option<f64> {
        None
    }

    fn ticks(&self, count: usize) -> Vec<f64> {
        let lo = self.domain[0].min(self.domain[1]).min(self.domain[2]);
        let hi = self.domain[0].max(self.domain[1]).max(self.domain[2]);
        generate_linear_ticks(lo, hi, count)
    }

    fn domain(&self) -> (f64, f64) {
        let lo = self.domain[0].min(self.domain[1]).min(self.domain[2]);
        let hi = self.domain[0].max(self.domain[1]).max(self.domain[2]);
        (lo, hi)
    }

    fn range(&self) -> (D3Color, D3Color) {
        (self.interpolator.sample(0.0), self.interpolator.sample(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::SequentialScheme;

    fn gray(t: f64) -> D3Color {
        SequentialScale::new().interpolator(|_| D3Color {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        });
        let _ = t;
        D3Color {
            r: t as f32,
            g: t as f32,
            b: t as f32,
            a: 1.0,
        }
    }

    #[test]
    fn sequential_maps_domain_to_interpolator() {
        let scale = SequentialScale::new().domain(0.0, 100.0).interpolator(gray);
        assert_eq!(scale.scale(0.0).r, 0.0);
        assert_eq!(scale.scale(100.0).r, 1.0);
        assert!((scale.scale(50.0).r - 0.5).abs() < 1e-6);
    }

    #[test]
    fn sequential_descending_and_clamp() {
        let scale = SequentialScale::new().domain(100.0, 0.0).interpolator(gray);
        assert_eq!(scale.scale(100.0).r, 0.0);
        assert_eq!(scale.scale(0.0).r, 1.0);
        // Unclamped extrapolation passes t through.
        assert!((scale.scale(-50.0).r - 1.5).abs() < 1e-6);
        let clamped = SequentialScale::new()
            .domain(100.0, 0.0)
            .clamp(true)
            .interpolator(gray);
        assert_eq!(clamped.scale(-50.0).r, 1.0);
        // NaN maps to transparent unknown.
        assert_eq!(scale.scale(f64::NAN).a, 0.0);
    }

    #[test]
    fn sequential_range_piecewise() {
        let black = D3Color::rgb(0, 0, 0);
        let white = D3Color::rgb(255, 255, 255);
        let scale = SequentialScale::new()
            .domain(0.0, 1.0)
            .range(vec![black, white]);
        let mid = scale.scale(0.5);
        assert!((mid.r - 0.5).abs() < 0.01);
        assert_eq!(scale.scale(0.0).r, 0.0);
        assert_eq!(scale.scale(1.0).r, 1.0);
    }

    #[test]
    fn sequential_ticks_follow_domain() {
        let scale = SequentialScale::new().domain(0.0, 100.0);
        let ticks = scale.ticks(5);
        assert!(ticks.contains(&0.0));
        assert!(ticks.contains(&100.0));
    }

    #[test]
    fn diverging_pins_midpoint() {
        let scale = DivergingScale::new()
            .domain(-10.0, 0.0, 10.0)
            .interpolator(gray);
        assert_eq!(scale.scale(-10.0).r, 0.0);
        assert_eq!(scale.scale(0.0).r, 0.5);
        assert_eq!(scale.scale(10.0).r, 1.0);
        assert!((scale.scale(5.0).r - 0.75).abs() < 1e-9);
    }

    #[test]
    fn diverging_descending_domain() {
        let scale = DivergingScale::new()
            .domain(10.0, 0.0, -10.0)
            .interpolator(gray);
        assert_eq!(scale.scale(10.0).r, 0.0);
        assert_eq!(scale.scale(0.0).r, 0.5);
        assert_eq!(scale.scale(-10.0).r, 1.0);
        assert!((scale.scale(-5.0).r - 0.75).abs() < 1e-9);
    }

    #[test]
    fn diverging_range_three_stops() {
        let red = D3Color::rgb(255, 0, 0);
        let white = D3Color::rgb(255, 255, 255);
        let blue = D3Color::rgb(0, 0, 255);
        let scale = DivergingScale::new()
            .domain(0.0, 5.0, 10.0)
            .range([red, white, blue]);
        let mid = scale.scale(5.0);
        assert!(mid.r > 0.99 && mid.g > 0.99 && mid.b > 0.99);
        let lo = scale.scale(0.0);
        assert!(lo.r > 0.99 && lo.g < 0.01);
    }

    #[test]
    fn pow_variant_matches_hand_computation() {
        let scale = SequentialPowScale::new()
            .domain(0.0, 100.0)
            .exponent(2.0)
            .interpolator(gray);
        // t = (50^2 - 0) / (100^2 - 0) = 0.25.
        assert!((scale.scale(50.0).r - 0.25).abs() < 1e-9);
        let sqrt = SequentialPowScale::new()
            .domain(0.0, 100.0)
            .exponent(0.5)
            .interpolator(gray);
        // t = sqrt(25)/sqrt(100) = 0.5.
        assert!((sqrt.scale(25.0).r - 0.5).abs() < 1e-9);
    }

    #[test]
    fn log_variant_matches_hand_computation() {
        let scale = SequentialLogScale::new()
            .domain(1.0, 1000.0)
            .interpolator(gray);
        // t = ln(10)/ln(1000) = 1/3.
        assert!((scale.scale(10.0).r - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn symlog_variant_handles_zero_and_negatives() {
        let scale = SequentialSymlogScale::new()
            .domain(-10.0, 10.0)
            .interpolator(gray);
        let t0 = f64::from(scale.scale(0.0).r);
        let tp = f64::from(scale.scale(10.0).r);
        let tn = f64::from(scale.scale(-10.0).r);
        assert!((t0 - 0.5).abs() < 1e-9);
        assert!((tp + tn - 1.0).abs() < 1e-9);
    }

    #[test]
    fn sequential_drives_chromatic_ramp() {
        let magma = SequentialScheme::magma();
        let scale = SequentialScale::new()
            .domain(8.0, 0.0)
            .interpolator(move |t| magma.get(t));
        // Descending domain maps height 8 -> t=0, height 0 -> t=1.
        let hi = scale.scale(8.0);
        let lo = scale.scale(0.0);
        assert!(hi.r != lo.r || hi.g != lo.g || hi.b != lo.b);
    }
}
