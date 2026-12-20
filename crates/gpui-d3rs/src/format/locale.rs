//! Locale-aware number formatting

use super::specifier::{Align, FormatSpecifier, FormatType, Sign};

/// SI prefixes from quecto (10^-30) to quetta (10^30)
const SI_PREFIXES: &[&str] = &[
    "q", "r", "y", "z", "a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T", "P", "E", "Z", "Y",
    "R", "Q",
];

/// Locale configuration for number formatting
#[derive(Debug, Clone)]
pub struct Locale<'a> {
    /// Decimal separator (e.g., "." or ",")
    pub decimal: &'a str,
    /// Thousands grouping separator (e.g., "," or " ")
    pub thousands: &'a str,
    /// Currency symbol prefix
    pub currency_prefix: Option<&'a str>,
    /// Currency symbol suffix
    pub currency_suffix: Option<&'a str>,
    /// Grouping pattern (e.g., `[3]` for 1,234,567)
    pub grouping: &'a [usize],
    /// Numerals (for non-ASCII number systems)
    pub numerals: Option<&'a [&'a str]>,
    /// Minus sign
    pub minus: &'a str,
    /// Percent sign
    pub percent: &'a str,
}

/// Default US English locale
pub const DEFAULT_LOCALE: Locale<'static> = Locale {
    decimal: ".",
    thousands: ",",
    currency_prefix: Some("$"),
    currency_suffix: None,
    grouping: &[3],
    numerals: None,
    minus: "-",
    percent: "%",
};

impl Locale<'_> {
    /// Create a new locale
    pub const fn new(
        decimal: &'static str,
        thousands: &'static str,
        currency_prefix: Option<&'static str>,
        currency_suffix: Option<&'static str>,
    ) -> Self {
        Self {
            decimal,
            thousands,
            currency_prefix,
            currency_suffix,
            grouping: &[3],
            numerals: None,
            minus: "-",
            percent: "%",
        }
    }

    /// Format a number according to the given specifier
    pub fn format(&self, spec: &FormatSpecifier, value: f64) -> String {
        if value.is_nan() {
            return "NaN".to_string();
        }
        if value.is_infinite() {
            return if value > 0.0 {
                "Infinity".to_string()
            } else {
                "-Infinity".to_string()
            };
        }

        // Clean IEEE-754 negative zero before sign inspection.
        let mut value = if value == 0.0 { 0.0 } else { value };
        let mut prefix = String::new();
        let mut suffix = String::new();

        // Handle percentage types
        if spec.format_type == FormatType::Percent || spec.format_type == FormatType::PercentRounded
        {
            value *= 100.0;
            suffix.push_str(self.percent);
        }

        let raw_negative = value < 0.0;
        let signed_value = value;
        value = value.abs();

        // Format the number based on type (separating any SI unit suffix so trim & grouping work cleanly).
        // The `c` type is d3-format's raw string form of the signed value;
        // its sign travels inside the string, so no sign is applied around it.
        let is_character = spec.format_type == FormatType::Character;
        let (mut body, si_suffix) = if is_character {
            let mut body = js_number_string(signed_value);
            if self.decimal != "." {
                body = body.replace('.', self.decimal);
            }
            (body, "")
        } else {
            self.format_number_parts(spec, value)
        };

        // Clean rounded negative zero (e.g. format(".0f")(-0.1) == "0", not "-0")
        let negative = raw_negative
            && !is_character
            && (spec.format_type == FormatType::Exponent
                || body.bytes().any(|b| b.is_ascii_digit() && b != b'0'));

        match spec.sign {
            Sign::Plus if !negative => prefix.push('+'),
            Sign::Space if !negative => prefix.push(' '),
            Sign::Parens if negative => {
                prefix.push('(');
                suffix.push(')');
            }
            _ if negative => prefix.push_str(self.minus),
            _ => {}
        }

        // Prepend SI unit prefix to suffix (before currency suffix / percent / closing paren)
        if !si_suffix.is_empty() {
            let mut new_suffix = String::with_capacity(si_suffix.len() + suffix.len());
            new_suffix.push_str(si_suffix);
            new_suffix.push_str(&suffix);
            suffix = new_suffix;
        }

        // Handle currency symbol
        if spec.symbol == Some('$') {
            if let Some(cp) = self.currency_prefix {
                prefix.push_str(cp);
            }
            if let Some(cs) = self.currency_suffix {
                let mut new_suffix = String::with_capacity(cs.len() + suffix.len());
                if si_suffix.is_empty() {
                    new_suffix.push_str(cs);
                    new_suffix.push_str(&suffix);
                } else {
                    new_suffix.push_str(si_suffix);
                    new_suffix.push_str(cs);
                    new_suffix.push_str(&suffix[si_suffix.len()..]);
                }
                suffix = new_suffix;
            }
        }

        // Handle alternate form for hex/octal/binary
        if spec.symbol == Some('#') {
            match spec.format_type {
                FormatType::Binary => {
                    let mut prefixed = String::with_capacity(body.len() + 2);
                    prefixed.push_str("0b");
                    prefixed.push_str(&body);
                    body = prefixed;
                }
                FormatType::Octal => {
                    let mut prefixed = String::with_capacity(body.len() + 2);
                    prefixed.push_str("0o");
                    prefixed.push_str(&body);
                    body = prefixed;
                }
                FormatType::HexLower | FormatType::HexUpper => {
                    let mut prefixed = String::with_capacity(body.len() + 2);
                    prefixed.push_str("0x");
                    prefixed.push_str(&body);
                    body = prefixed;
                }
                _ => {}
            }
        }

        // Apply grouping (never to the raw `c` string form)
        if spec.comma && !is_character {
            body = self.apply_grouping(&body);
        }

        // Apply custom numeral glyph substitution on numeric output
        if spec.format_type != FormatType::Character {
            body = self.apply_numerals(&body);
        }

        // Assemble content
        let mut content = String::with_capacity(prefix.len() + body.len() + suffix.len());
        content.push_str(&prefix);
        content.push_str(&body);
        content.push_str(&suffix);

        // Apply padding
        let padded = self.apply_padding(spec, content, &prefix, &body, &suffix);
        if spec.fill == '0' && spec.format_type != FormatType::Character && self.numerals.is_some()
        {
            self.apply_zero_fill_numerals(padded, &prefix, &suffix)
        } else {
            padded
        }
    }

    /// Format the numeric part of the value, returning `(numeric_body, si_suffix)`.
    fn format_number_parts(&self, spec: &FormatSpecifier, value: f64) -> (String, &'static str) {
        // d3-format clamps precision: [1, 21] for significant-digit types
        // (g, p, r, s), [0, 20] otherwise; the empty type defaults to 12.
        let precision = match spec.format_type {
            FormatType::General
            | FormatType::Round
            | FormatType::Si
            | FormatType::PercentRounded => spec.precision.unwrap_or(6).clamp(1, 21),
            FormatType::None => spec.precision.unwrap_or(12).clamp(1, 21),
            _ => spec.precision.unwrap_or(6).min(20),
        };
        let mut si_suffix = "";

        let mut result = match spec.format_type {
            // The empty type is d3-format's ".12~g" alias (trim applied below).
            FormatType::None | FormatType::General => to_precision_js(value, precision),
            FormatType::Exponent => to_exponential_js(value, precision),
            FormatType::Fixed | FormatType::Percent => to_fixed_js(value, precision),
            FormatType::Round | FormatType::PercentRounded => format_rounded_js(value, precision),
            FormatType::Si => {
                let (num_str, pfx) = self.format_si_parts(value, precision);
                si_suffix = pfx;
                num_str
            }
            FormatType::Decimal => to_fixed_js(value, 0),
            FormatType::Binary => {
                format!("{:b}", value.round() as i64)
            }
            FormatType::Octal => {
                format!("{:o}", value.round() as i64)
            }
            FormatType::HexLower => {
                format!("{:x}", value.round() as i64)
            }
            FormatType::HexUpper => {
                format!("{:X}", value.round() as i64)
            }
            // Handled in `format` (needs the signed value); unreachable here.
            FormatType::Character => js_number_string(value),
        };

        // Replace decimal point with locale-specific one
        if self.decimal != "." {
            result = result.replace('.', self.decimal);
        }

        // Trim insignificant zeros if requested (forced for the empty type).
        if spec.trim || spec.format_type == FormatType::None {
            self.trim_trailing_zeros(&mut result);
        }

        (result, si_suffix)
    }

    /// Format with SI prefix using `precision` significant digits (`d3.format(".Ns")`).
    fn format_si_parts(&self, value: f64, precision: usize) -> (String, &'static str) {
        let p = precision.max(1);
        if value == 0.0 {
            let frac = p.saturating_sub(1);
            return (format!("{:.prec$}", 0.0, prec = frac), "");
        }

        // Round to `p` significant digits first so carries (e.g. 999.9 -> 1.00k)
        // promote cleanly to the next SI prefix.
        let (digits, exp10) = rounded_significant(value, p);

        let exp3 = exp10.div_euclid(3).clamp(-10, 10);
        let si_index = (exp3 + 10) as usize;
        let prefix = SI_PREFIXES[si_index];

        let int_digits = exp10 - exp3 * 3 + 1;
        let formatted = if int_digits <= 0 {
            let zeros = "0".repeat((-int_digits) as usize);
            format!("0.{zeros}{digits}")
        } else if (int_digits as usize) >= digits.len() {
            let trailing = "0".repeat(int_digits as usize - digits.len());
            format!("{digits}{trailing}")
        } else {
            let split = int_digits as usize;
            format!("{}.{}", &digits[..split], &digits[split..])
        };

        (formatted, prefix)
    }

    /// Apply variable-cycle thousands grouping (`Locale::grouping`, e.g. `&[3]` or `&[3, 2]`).
    fn apply_grouping(&self, s: &str) -> String {
        if self.grouping.is_empty() || self.thousands.is_empty() || self.grouping[0] == 0 {
            return s.to_string();
        }

        let decimal_idx = if self.decimal.is_empty() {
            None
        } else {
            s.find(self.decimal)
        };
        let integer_part = &s[..decimal_idx.unwrap_or(s.len())];
        let decimal_part = decimal_idx.map(|i| &s[i + self.decimal.len()..]);

        let chars: Vec<char> = integer_part.chars().collect();
        if chars.len() <= self.grouping[0] {
            return s.to_string();
        }

        let mut rev_chunks: Vec<String> = Vec::new();
        let mut end = chars.len();
        let mut group_idx = 0usize;
        while end > 0 {
            let width = self.grouping[group_idx];
            if width == 0 || end <= width {
                rev_chunks.push(chars[..end].iter().collect());
                break;
            }
            rev_chunks.push(chars[end - width..end].iter().collect());
            end -= width;
            if group_idx + 1 < self.grouping.len() && self.grouping[group_idx + 1] > 0 {
                group_idx += 1;
            }
        }
        rev_chunks.reverse();
        let mut grouped = rev_chunks.join(self.thousands);

        if let Some(dec) = decimal_part {
            grouped.push_str(self.decimal);
            grouped.push_str(dec);
        }

        grouped
    }

    fn apply_numerals(&self, s: &str) -> String {
        let Some(numerals) = self.numerals else {
            return s.to_string();
        };
        if numerals.len() < 10 {
            return s.to_string();
        }
        let mut out = String::with_capacity(s.len() * 2);
        for ch in s.chars() {
            if ch.is_ascii_digit() {
                out.push_str(numerals[(ch as u8 - b'0') as usize]);
            } else {
                out.push(ch);
            }
        }
        out
    }

    fn apply_zero_fill_numerals(&self, padded: String, prefix: &str, suffix: &str) -> String {
        let Some(numerals) = self.numerals else {
            return padded;
        };
        if numerals.len() < 10 {
            return padded;
        }
        let zero = numerals[0];
        let mut out = String::with_capacity(padded.len() + 8);
        if padded.starts_with(prefix)
            && padded.ends_with(suffix)
            && padded.len() >= prefix.len() + suffix.len()
        {
            out.push_str(prefix);
            let mid = &padded[prefix.len()..padded.len() - suffix.len()];
            for ch in mid.chars() {
                if ch == '0' {
                    out.push_str(zero);
                } else {
                    out.push(ch);
                }
            }
            out.push_str(suffix);
            out
        } else {
            for ch in padded.chars() {
                if ch == '0' {
                    out.push_str(zero);
                } else {
                    out.push(ch);
                }
            }
            out
        }
    }

    /// Apply padding to reach desired width
    fn apply_padding(
        &self,
        spec: &FormatSpecifier,
        content: String,
        prefix: &str,
        body: &str,
        suffix: &str,
    ) -> String {
        let width = spec.width.unwrap_or(0);
        let content_len = content.chars().count();

        if content_len >= width {
            return content;
        }

        let padding_len = width - content_len;
        let mut result = String::with_capacity(width);

        match spec.align {
            Align::Left => {
                result.push_str(&content);
                result.extend(std::iter::repeat_n(spec.fill, padding_len));
            }
            Align::Right => {
                result.extend(std::iter::repeat_n(spec.fill, padding_len));
                result.push_str(&content);
            }
            Align::Center => {
                let left = padding_len / 2;
                let right = padding_len - left;
                result.extend(std::iter::repeat_n(spec.fill, left));
                result.push_str(&content);
                result.extend(std::iter::repeat_n(spec.fill, right));
            }
            Align::AfterSign => {
                // Pad after sign/symbol but before number
                result.push_str(prefix);
                result.extend(std::iter::repeat_n(spec.fill, padding_len));
                result.push_str(body);
                result.push_str(suffix);
            }
        }

        result
    }

    /// Trim trailing zeros after the decimal point, in the mantissa when
    /// the body uses exponent notation (d3-format's `formatTrim`).
    fn trim_trailing_zeros(&self, s: &mut String) {
        if !s.contains(self.decimal) {
            return;
        }
        if let Some(e_pos) = s.find('e') {
            let exponent = s.split_off(e_pos);
            self.trim_trailing_zeros(s);
            s.push_str(&exponent);
            return;
        }
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with(self.decimal) {
            // The decimal separator is a single character in supported locales.
            s.pop();
        }
    }
}

/// Fraction digits used to recover the exact decimal expansion of a
/// binary64 value. The longest exact expansion needs 767 significant
/// digits, so 800 digits are all exact (no rounding occurs within them).
const EXACT_FRACTION_DIGITS: usize = 800;

/// Exact decimal digits of a positive finite value: `(digits, exp)` with
/// `value = d1.d2d3... * 10^exp` and `digits = "d1d2d3..."`.
fn exact_digits(value: f64) -> (String, i32) {
    debug_assert!(value > 0.0 && value.is_finite());
    let sci = format!("{value:.EXACT_FRACTION_DIGITS$e}");
    let (mantissa, exp_str) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
    (digits, exp_str.parse::<i32>().unwrap_or(0))
}

/// Increments a decimal digit string by one; `true` on overflow (all nines).
fn increment_digits(digits: &mut [u8]) -> bool {
    for d in digits.iter_mut().rev() {
        if *d == b'9' {
            *d = b'0';
        } else {
            *d += 1;
            return false;
        }
    }
    true
}

/// Rounds exact `digits` (see [`exact_digits`]) half-up to `p` significant
/// digits, as JS `toFixed`/`toExponential`/`toPrecision` specify (nearest,
/// exact ties toward the larger value). Rust's float formatting rounds
/// half-even instead, e.g. `format!("{:.0}", 2.5)` is `"2"` where JS
/// `(2.5).toFixed(0)` is `"3"`.
fn round_significant_digits(digits: &str, exp: i32, p: usize) -> (String, i32) {
    debug_assert!(p >= 1);
    let bytes = digits.as_bytes();
    if bytes.len() <= p {
        let mut out = digits.to_string();
        out.extend(std::iter::repeat_n('0', p - bytes.len()));
        return (out, exp);
    }
    let mut kept: Vec<u8> = bytes[..p].to_vec();
    // Half-up: a first dropped digit of '5' rounds up whether the rest is
    // nonzero (above the tie) or all zero (exact tie).
    let round_up = bytes[p] >= b'5';
    let mut exp = exp;
    if round_up && increment_digits(&mut kept) {
        kept = vec![b'1'];
        kept.extend(std::iter::repeat_n(b'0', p - 1));
        exp += 1;
    }
    (String::from_utf8(kept).unwrap_or_default(), exp)
}

/// `value` (> 0) rounded half-up to `p` significant digits: `(digits, exp)`.
fn rounded_significant(value: f64, p: usize) -> (String, i32) {
    let (digits, exp) = exact_digits(value);
    round_significant_digits(&digits, exp, p)
}

/// Plain decimal assembly of rounded `digits` at decimal exponent `exp`
/// (d3-format's `formatRounded` shape): point placed after `exp + 1`
/// digits, zero-padded as needed, keeping significant trailing zeros.
fn assemble_plain(digits: &str, exp: i32) -> String {
    if exp >= 0 {
        let int_len = (exp + 1) as usize;
        if digits.len() > int_len {
            format!("{}.{}", &digits[..int_len], &digits[int_len..])
        } else {
            let mut out = digits.to_string();
            out.extend(std::iter::repeat_n('0', int_len - digits.len()));
            out
        }
    } else {
        let mut out = String::from("0.");
        out.extend(std::iter::repeat_n('0', (-exp - 1) as usize));
        out.push_str(digits);
        out
    }
}

/// JS `Number.prototype.toFixed(p)` for a non-negative finite value.
fn to_fixed_js(value: f64, p: usize) -> String {
    if value == 0.0 {
        return if p == 0 {
            "0".to_string()
        } else {
            format!("0.{:0<p$}", 0)
        };
    }
    let (digits, exp) = exact_digits(value);
    // Significant digits to keep so the last kept digit sits at 10^-p.
    let keep = exp + 1 + p as i32;
    if keep < 0 {
        return to_fixed_js(0.0, p);
    }
    if keep == 0 {
        // The first significant digit sits exactly one place past the cut:
        // '5' or above (tie included) rounds up to one unit in the last place.
        if digits.as_bytes()[0] >= b'5' {
            if p == 0 {
                return "1".to_string();
            }
            return format!("0.{:0<width$}1", "", width = p - 1);
        }
        return to_fixed_js(0.0, p);
    }
    let (kept, kept_exp) = round_significant_digits(&digits, exp, keep as usize);
    let plain = assemble_plain(&kept, kept_exp);
    // `assemble_plain` may yield fewer/more fraction digits than `p` when
    // the value is an integer or the rounding carried; normalize to `p`.
    let (int_part, frac_part) = match plain.split_once('.') {
        Some((i, f)) => (i.to_string(), f.to_string()),
        None => (plain, String::new()),
    };
    if p == 0 {
        return int_part;
    }
    let mut frac = frac_part;
    frac.truncate(p);
    while frac.len() < p {
        frac.push('0');
    }
    format!("{int_part}.{frac}")
}

/// JS `Number.prototype.toExponential(p)` for a non-negative finite value.
fn to_exponential_js(value: f64, p: usize) -> String {
    if value == 0.0 {
        return if p == 0 {
            "0e+0".to_string()
        } else {
            format!("0.{:0<p$}e+0", 0)
        };
    }
    let (digits, exp) = rounded_significant(value, p + 1);
    let sign = if exp < 0 { "-" } else { "+" };
    if p == 0 {
        format!("{}e{sign}{}", &digits[..1], exp.abs())
    } else {
        format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], exp.abs())
    }
}

/// JS `Number.prototype.toPrecision(p)` for a non-negative finite value.
fn to_precision_js(value: f64, p: usize) -> String {
    if value == 0.0 {
        return if p <= 1 {
            "0".to_string()
        } else {
            format!("0.{:0<width$}", "", width = p - 1)
        };
    }
    let (digits, exp) = rounded_significant(value, p);
    if exp < -6 || exp >= p as i32 {
        let sign = if exp < 0 { "-" } else { "+" };
        if p == 1 {
            format!("{}e{sign}{}", &digits[..1], exp.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], exp.abs())
        }
    } else {
        assemble_plain(&digits, exp)
    }
}

/// d3-format's `formatRounded`: `p` significant digits, plain decimal form.
fn format_rounded_js(value: f64, p: usize) -> String {
    if value == 0.0 {
        return assemble_plain(&"0".repeat(p.max(1)), 0);
    }
    let (digits, exp) = rounded_significant(value, p);
    assemble_plain(&digits, exp)
}

/// JS `String(number)` (d3-format's `c` type): shortest round-trip digits,
/// fixed notation for decimal exponents in `(-6, 21]`, else exponential.
fn js_number_string(value: f64) -> String {
    if value == 0.0 {
        return "0".to_string();
    }
    if value < 0.0 {
        return format!("-{}", js_number_string(-value));
    }
    // Rust's lower-exp display already yields shortest round-trip digits.
    let sci = format!("{value:e}");
    let (mantissa, exp_str) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp_str.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(|&c| c != '.').collect();
    let digits = digits.trim_end_matches('0');
    let digits = if digits.is_empty() { "0" } else { digits };
    let k = digits.len() as i32;
    let n = exp + 1; // value = digits * 10^(n - k)
    if (1..=21).contains(&n) && n >= k {
        let mut out = digits.to_string();
        out.extend(std::iter::repeat_n('0', (n - k) as usize));
        out
    } else if (1..=21).contains(&n) {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if (-5..=0).contains(&n) {
        // JS fixed-notation window is -6 < n <= 0 (n = -6 is exponential).
        let mut out = String::from("0.");
        out.extend(std::iter::repeat_n('0', (-n) as usize));
        out.push_str(digits);
        out
    } else {
        let sign = if exp < 0 { "-" } else { "+" };
        if k == 1 {
            format!("{digits}e{sign}{}", exp.abs())
        } else {
            format!("{}.{}e{sign}{}", &digits[..1], &digits[1..], exp.abs())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::specifier::parse_specifier;

    #[test]
    fn test_format_decimal() {
        let spec = parse_specifier("d");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 42.0), "42");
        assert_eq!(DEFAULT_LOCALE.format(&spec, -42.0), "-42");
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn test_format_fixed() {
        let spec = parse_specifier(".2f");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 3.14159), "3.14");
    }

    #[test]
    fn test_format_grouping() {
        let spec = parse_specifier(",d");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 1234567.0), "1,234,567");
    }

    #[test]
    fn test_format_sign() {
        let spec = parse_specifier("+d");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 42.0), "+42");
        assert_eq!(DEFAULT_LOCALE.format(&spec, -42.0), "-42");
    }

    #[test]
    fn test_format_padding() {
        let spec = parse_specifier("8d");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 42.0), "      42");

        let spec = parse_specifier("08d");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 42.0), "00000042");
    }

    #[test]
    fn test_format_si() {
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".2s"), 1234.0),
            "1.2k"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".3s"), 1234.0),
            "1.23k"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".4s"), 1234.0),
            "1.234k"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".3s"), 999.9),
            "1.00k"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".3~s"), 1200.0),
            "1.2k"
        );
    }

    #[test]
    fn test_format_percent() {
        let spec = parse_specifier(".0%");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 0.5), "50%");
    }

    #[test]
    fn test_format_hex() {
        let spec = parse_specifier("x");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 255.0), "ff");

        let spec = parse_specifier("#x");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 255.0), "0xff");
    }

    #[test]
    fn test_format_special_values() {
        let spec = parse_specifier(".2f");
        assert_eq!(DEFAULT_LOCALE.format(&spec, f64::NAN), "NaN");
        assert_eq!(DEFAULT_LOCALE.format(&spec, f64::INFINITY), "Infinity");
        assert_eq!(DEFAULT_LOCALE.format(&spec, f64::NEG_INFINITY), "-Infinity");
    }

    #[test]
    fn test_format_sign_variants() {
        let plus = parse_specifier("+d");
        assert_eq!(DEFAULT_LOCALE.format(&plus, 5.0), "+5");

        let space = parse_specifier(" d");
        assert_eq!(DEFAULT_LOCALE.format(&space, 5.0), " 5");

        let parens = parse_specifier("(d");
        assert_eq!(DEFAULT_LOCALE.format(&parens, -5.0), "(5)");
    }

    #[test]
    fn test_format_currency() {
        let spec = parse_specifier("$.2f");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 1234.5), "$1234.50");
    }

    #[test]
    fn test_format_types() {
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".3e"), 1234.6),
            "1.235e+3"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".4g"), 1.5),
            "1.500"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".2r"), 1234.0),
            "1200"
        );
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("b"), 13.0), "1101");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("#o"), 9.0), "0o11");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("X"), 255.0), "FF");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("c"), 65.0), "65");
    }

    #[test]
    fn test_format_trim() {
        let spec = parse_specifier("#.4f");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 1.5), "1.5000");
        let spec_trim = parse_specifier("#.4~f");
        assert_eq!(DEFAULT_LOCALE.format(&spec_trim, 1.5), "1.5");
    }

    #[test]
    fn test_format_si_negative() {
        let spec = parse_specifier(".3s");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 0.00123), "1.23m");
        assert_eq!(DEFAULT_LOCALE.format(&spec, -1234.0), "-1.23k");
    }

    #[test]
    fn test_negative_zero_grouping_cycle_and_numerals() {
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".2f"), -0.0), "0.00");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".0f"), -0.1), "0");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("+d"), -0.0), "+0");

        let indian = Locale {
            decimal: ".",
            thousands: ",",
            currency_prefix: Some("₹"),
            currency_suffix: None,
            grouping: &[3, 2],
            numerals: None,
            minus: "-",
            percent: "%",
        };
        assert_eq!(
            indian.format(&parse_specifier(",d"), 123_456_789.0),
            "12,34,56,789"
        );

        const ARABIC_INDIC: &[&str] = &["٠", "١", "٢", "٣", "٤", "٥", "٦", "٧", "٨", "٩"];
        let arabic = Locale {
            decimal: "٫",
            thousands: "٬",
            currency_prefix: None,
            currency_suffix: None,
            grouping: &[3],
            numerals: Some(ARABIC_INDIC),
            minus: "-",
            percent: "%",
        };
        assert_eq!(arabic.format(&parse_specifier(",.1f"), 1234.5), "١٬٢٣٤٫٥");
    }

    #[test]
    fn test_format_locale_new_and_decimal() {
        let locale = Locale::new(",", " ", Some("€"), None);
        let spec = parse_specifier(",.2f");
        assert_eq!(locale.format(&spec, 1234.5), "1 234,50");
    }

    #[test]
    fn test_format_padding_alignments() {
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier("<8d"), 42.0),
            "42      "
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(">8d"), 42.0),
            "      42"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier("^8d"), 42.0),
            "   42   "
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier("=+8d"), 42.0),
            "+     42"
        );
    }

    #[test]
    fn test_format_no_padding_needed() {
        let spec = parse_specifier("2d");
        assert_eq!(DEFAULT_LOCALE.format(&spec, 1234.0), "1234");
    }
}
