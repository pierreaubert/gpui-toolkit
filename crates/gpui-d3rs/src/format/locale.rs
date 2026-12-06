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
        value = value.abs();

        // Format the number based on type (separating any SI unit suffix so trim & grouping work cleanly)
        let (mut body, si_suffix) = self.format_number_parts(spec, value);

        // Clean rounded negative zero (e.g. format(".0f")(-0.1) == "0", not "-0")
        let negative = if raw_negative
            && spec.format_type != FormatType::Character
            && spec.format_type != FormatType::Exponent
            && !body.bytes().any(|b| b.is_ascii_digit() && b != b'0')
        {
            false
        } else {
            raw_negative
        };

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

        // Apply grouping
        if spec.comma {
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
        if spec.fill == '0' && spec.format_type != FormatType::Character && self.numerals.is_some() {
            self.apply_zero_fill_numerals(padded, &prefix, &suffix)
        } else {
            padded
        }
    }

    /// Format the numeric part of the value, returning `(numeric_body, si_suffix)`.
    fn format_number_parts(&self, spec: &FormatSpecifier, value: f64) -> (String, &'static str) {
        let precision = spec.precision.unwrap_or(6);
        let mut si_suffix = "";

        let mut result = match spec.format_type {
            FormatType::None => {
                if spec.precision.is_some() {
                    format!("{value:.precision$}")
                } else {
                    format!("{value}")
                }
            }
            FormatType::Exponent => {
                format!("{value:.precision$e}")
            }
            FormatType::Fixed => {
                format!("{value:.precision$}")
            }
            FormatType::General => {
                // Use shorter of exponential or fixed
                let exp = format!("{value:.precision$e}");
                let fixed = format!("{value:.precision$}");
                if exp.len() < fixed.len() { exp } else { fixed }
            }
            FormatType::Round => {
                // Round to significant digits
                if value == 0.0 {
                    "0".to_string()
                } else {
                    let digits = precision.max(1);
                    let magnitude = value.abs().log10().floor() as i32;
                    let scale = 10_f64.powi(digits as i32 - 1 - magnitude);
                    let rounded = (value * scale).round() / scale;
                    format!("{rounded}")
                }
            }
            FormatType::Si => {
                let (num_str, pfx) = self.format_si_parts(value, precision);
                si_suffix = pfx;
                num_str
            }
            FormatType::Percent => {
                format!("{value:.precision$}")
            }
            FormatType::PercentRounded => {
                if value == 0.0 {
                    let frac = precision.saturating_sub(1);
                    format!("{:.prec$}", 0.0, prec = frac)
                } else {
                    let digits = precision.max(1);
                    let sci = format!("{value:.prec$e}", prec = digits - 1);
                    if let Some((mantissa, exp_s)) = sci.split_once('e') {
                        let exp10 = exp_s.parse::<i32>().unwrap_or(0);
                        let frac = (digits as i32 - 1 - exp10).max(0) as usize;
                        let rounded = mantissa.parse::<f64>().unwrap_or(0.0) * 10_f64.powi(exp10);
                        format!("{rounded:.frac$}")
                    } else {
                        format!("{value:.precision$}")
                    }
                }
            }
            FormatType::Decimal => {
                format!("{value:.0}")
            }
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
            FormatType::Character => {
                if let Some(c) = char::from_u32(value as u32) {
                    c.to_string()
                } else {
                    String::new()
                }
            }
        };

        // Replace decimal point with locale-specific one
        if self.decimal != "." {
            result = result.replace('.', self.decimal);
        }

        // Trim trailing zeros if requested
        if spec.trim {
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

        // Round to `p` significant digits in scientific form first so carries (e.g. 999.9 -> 1.00k)
        // promote cleanly to the next SI prefix!
        let sci = format!("{value:.prec$e}", prec = p - 1);
        let Some((mantissa, exp_str)) = sci.split_once('e') else {
            return (format!("{value}"), "");
        };
        let exp10 = exp_str.parse::<i32>().unwrap_or(0);
        let digits: String = mantissa.chars().filter(|&c| c != '.').collect();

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

    /// Trim trailing zeros after decimal point
    fn trim_trailing_zeros(&self, s: &mut String) {
        if !s.contains(self.decimal) {
            return;
        }
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with(self.decimal) {
            s.pop();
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
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".2s"), 1234.0), "1.2k");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".3s"), 1234.0), "1.23k");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".4s"), 1234.0), "1.234k");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".3s"), 999.9), "1.00k");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier(".3~s"), 1200.0), "1.2k");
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
            "1.235e3"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".4g"), 1.5),
            "1.5000"
        );
        assert_eq!(
            DEFAULT_LOCALE.format(&parse_specifier(".2r"), 1234.0),
            "1200"
        );
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("b"), 13.0), "1101");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("#o"), 9.0), "0o11");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("X"), 255.0), "FF");
        assert_eq!(DEFAULT_LOCALE.format(&parse_specifier("c"), 65.0), "A");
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
        assert_eq!(indian.format(&parse_specifier(",d"), 123_456_789.0), "12,34,56,789");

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
