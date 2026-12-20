//! SI prefix formatting utilities

use super::locale::DEFAULT_LOCALE;
use super::specifier::{FormatType, parse_specifier};

/// SI prefix symbols (quecto 10^-30 through quetta 10^30)
const SI_PREFIXES: &[(&str, i32)] = &[
    ("q", -30),
    ("r", -27),
    ("y", -24),
    ("z", -21),
    ("a", -18),
    ("f", -15),
    ("p", -12),
    ("n", -9),
    ("µ", -6),
    ("m", -3),
    ("", 0),
    ("k", 3),
    ("M", 6),
    ("G", 9),
    ("T", 12),
    ("P", 15),
    ("E", 18),
    ("Z", 21),
    ("Y", 24),
    ("R", 27),
    ("Q", 30),
];

#[inline]
pub(crate) fn decimal_exponent(value: f64) -> i32 {
    let v = value.abs();
    if v == 0.0 || !v.is_finite() {
        return 0;
    }
    let sci = format!("{v:e}");
    if let Some((_, exp_str)) = sci.split_once('e') {
        exp_str.parse::<i32>().unwrap_or(0)
    } else {
        v.log10().floor() as i32
    }
}

/// Calculate the SI prefix exponent for a value
///
/// Returns the power of 1000 to use (e.g., 3 for kilo, 6 for mega)
///
/// # Example
///
/// ```
/// use d3rs::format::prefix_exponent;
///
/// assert_eq!(prefix_exponent(1.0), 0);
/// assert_eq!(prefix_exponent(1000.0), 3);
/// assert_eq!(prefix_exponent(1_000_000.0), 6);
/// assert_eq!(prefix_exponent(0.001), -3);
/// ```
pub fn prefix_exponent(value: f64) -> i32 {
    if value == 0.0 || !value.is_finite() {
        return 0;
    }

    let exp = decimal_exponent(value).div_euclid(3);
    exp.clamp(-10, 10) * 3
}

/// Get the SI prefix symbol for a given exponent
fn prefix_symbol(exp: i32) -> &'static str {
    let index = (exp / 3) + 10;
    if index >= 0 && (index as usize) < SI_PREFIXES.len() {
        SI_PREFIXES[index as usize].0
    } else {
        ""
    }
}

/// Suggested decimal precision for fixed-point formatting (`"f"`) given a tick `step` (`d3.precisionFixed`).
pub fn precision_fixed(step: f64) -> usize {
    if !step.is_finite() || step == 0.0 {
        return 0;
    }
    (-decimal_exponent(step)).max(0) as usize
}

/// Suggested decimal precision for `format_prefix` given `step` and reference `value` (`d3.precisionPrefix`).
pub fn precision_prefix(step: f64, value: f64) -> usize {
    if !step.is_finite() || step == 0.0 {
        return 0;
    }
    (prefix_exponent(value) - decimal_exponent(step)).max(0) as usize
}

/// Suggested significant-digit precision for `"r"` / `"g"` / `"s"` given `step` and `max` (`d3.precisionRound`).
pub fn precision_round(step: f64, max: f64) -> usize {
    if !step.is_finite() || step == 0.0 || !max.is_finite() {
        return 1;
    }
    let max_abs = max.abs();
    if max_abs == 0.0 {
        return 1;
    }
    (decimal_exponent(max_abs) - decimal_exponent(step)).max(0) as usize + 1
}

/// Create a formatter that uses a fixed SI prefix
///
/// This is useful when you want to format multiple values with the same prefix,
/// such as when labeling an axis.
///
/// # Example
///
/// ```
/// use d3rs::format::format_prefix;
///
/// // Format using kilo prefix
/// let fmt = format_prefix(".2", 1e3);
/// assert_eq!(fmt(1000.0), "1.00k");
/// assert_eq!(fmt(2500.0), "2.50k");
///
/// // Format using mega prefix
/// let fmt = format_prefix(".2", 1e6);
/// assert_eq!(fmt(1_000_000.0), "1.00M");
/// assert_eq!(fmt(2_500_000.0), "2.50M");
/// ```
pub fn format_prefix(specifier: &str, value: f64) -> impl Fn(f64) -> String {
    let mut spec = parse_specifier(specifier);
    // Match D3's `formatPrefix`, which always formats the scaled value in fixed-point (`"f"`).
    spec.format_type = FormatType::Fixed;
    let exp = prefix_exponent(value);
    let prefix = prefix_symbol(exp).to_string();
    let scale = 10_f64.powi(-exp);

    move |v: f64| {
        let scaled = v * scale;
        let formatted = DEFAULT_LOCALE.format(&spec, scaled);
        format!("{formatted}{prefix}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prefix_exponent() {
        assert_eq!(prefix_exponent(0.0), 0);
        assert_eq!(prefix_exponent(1.0), 0);
        assert_eq!(prefix_exponent(10.0), 0);
        assert_eq!(prefix_exponent(100.0), 0);
        assert_eq!(prefix_exponent(1000.0), 3);
        assert_eq!(prefix_exponent(10000.0), 3);
        assert_eq!(prefix_exponent(1_000_000.0), 6);
        assert_eq!(prefix_exponent(0.001), -3);
        assert_eq!(prefix_exponent(0.000001), -6);
    }

    #[test]
    fn test_format_prefix_kilo() {
        let fmt = format_prefix(".2", 1e3);
        assert_eq!(fmt(1000.0), "1.00k");
        assert_eq!(fmt(2000.0), "2.00k");
        assert_eq!(fmt(2500.0), "2.50k");
    }

    #[test]
    fn test_format_prefix_mega() {
        let fmt = format_prefix(".2", 1e6);
        assert_eq!(fmt(1_000_000.0), "1.00M");
        assert_eq!(fmt(2_500_000.0), "2.50M");
    }

    #[test]
    fn test_format_prefix_milli() {
        let fmt = format_prefix(".2", 1e-3);
        assert_eq!(fmt(0.001), "1.00m");
        assert_eq!(fmt(0.0025), "2.50m");
    }

    #[test]
    fn test_format_prefix_micro() {
        let fmt = format_prefix(".2", 1e-6);
        assert_eq!(fmt(0.000001), "1.00µ");
    }

    #[test]
    fn test_precision_helpers_and_ronna_quetta() {
        assert_eq!(precision_fixed(0.01), 2);
        assert_eq!(precision_fixed(0.5), 1);
        assert_eq!(precision_fixed(10.0), 0);
        assert_eq!(precision_prefix(1e5, 1.3e6), 1);
        assert_eq!(precision_round(0.01, 1.01), 3);
        assert_eq!(prefix_exponent(1e27), 27);
        assert_eq!(prefix_exponent(1e30), 30);
        assert_eq!(prefix_exponent(1e-27), -27);
        assert_eq!(prefix_exponent(1e-30), -30);
        assert_eq!(prefix_exponent(f64::INFINITY), 0);
        assert_eq!(format_prefix(".1", 1e27)(2.5e27), "2.5R");
        assert_eq!(format_prefix(".1", 1e30)(2.5e30), "2.5Q");
    }
}
