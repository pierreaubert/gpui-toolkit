//! Date and time formatting (d3-time-format)
//!
//! A lightweight UTC formatter compatible with the common D3/strftime
//! specifiers used by charts and release metadata.

const WEEKDAY_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEKDAY_LONG: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTH_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MONTH_LONG: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Date format specifier
pub struct TimeFormat {
    pattern: String,
}

/// UTC date/time fields derived from a Unix timestamp in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeFormatParts {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// Sunday = 0, Monday = 1, ..., Saturday = 6.
    pub weekday: u32,
    /// Day of year, starting at 1.
    pub day_of_year: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PadMode {
    Default,
    None,
    Space,
    Zero,
}

impl TimeFormat {
    pub fn new(pattern: &str) -> Self {
        Self {
            pattern: pattern.to_string(),
        }
    }

    /// Format a timestamp (Unix seconds)
    pub fn format(&self, timestamp: i64) -> String {
        let parts = TimeFormatParts::from_unix_seconds(timestamp);
        let mut result = String::with_capacity(self.pattern.len() + 16);
        let mut chars = self.pattern.chars().peekable();

        while let Some(ch) = chars.next() {
            if ch != '%' {
                result.push(ch);
                continue;
            }

            let mut pad_mode = PadMode::Default;
            let mut pad_prefix: Option<char> = None;
            if let Some(&next) = chars.peek() {
                match next {
                    '-' => {
                        pad_mode = PadMode::None;
                        pad_prefix = chars.next();
                    }
                    '_' => {
                        pad_mode = PadMode::Space;
                        pad_prefix = chars.next();
                    }
                    '0' => {
                        pad_mode = PadMode::Zero;
                        pad_prefix = chars.next();
                    }
                    _ => {}
                }
            }

            let Some(specifier) = chars.next() else {
                result.push('%');
                if let Some(p) = pad_prefix {
                    result.push(p);
                }
                break;
            };

            if !parts.push_specifier(specifier, pad_mode, timestamp, &mut result) {
                result.push('%');
                if let Some(p) = pad_prefix {
                    result.push(p);
                }
                result.push(specifier);
            }
        }

        result
    }

    /// Parse a formatted UTC date/time string back into Unix seconds (`d3.utcParse`).
    pub fn parse(&self, input: &str) -> Option<i64> {
        parse_with_pattern(&self.pattern, input)
    }
}

fn push_padded_i64(output: &mut String, val: i64, default_width: usize, default_space: bool, pad: PadMode) {
    let effective = match pad {
        PadMode::Default => {
            if default_space {
                PadMode::Space
            } else {
                PadMode::Zero
            }
        }
        other => other,
    };
    match effective {
        PadMode::None => output.push_str(&format!("{val}")),
        PadMode::Space => output.push_str(&format!("{val:>default_width$}")),
        PadMode::Zero | PadMode::Default => {
            if val < 0 {
                let abs_w = default_width.saturating_sub(1);
                output.push('-');
                output.push_str(&format!("{:0abs_w$}", val.unsigned_abs()));
            } else {
                output.push_str(&format!("{val:0default_width$}"));
            }
        }
    }
}

impl TimeFormatParts {
    /// Convert a Unix timestamp in seconds to UTC calendar fields.
    pub fn from_unix_seconds(timestamp: i64) -> Self {
        let days = timestamp.div_euclid(86_400);
        let seconds_in_day = timestamp.rem_euclid(86_400);
        let (year, month, day) = civil_from_days(days);

        Self {
            year,
            month,
            day,
            hour: (seconds_in_day / 3_600) as u32,
            minute: ((seconds_in_day % 3_600) / 60) as u32,
            second: (seconds_in_day % 60) as u32,
            weekday: (days + 4).rem_euclid(7) as u32,
            day_of_year: day_of_year(year, month, day),
        }
    }

    fn push_specifier(
        self,
        specifier: char,
        pad: PadMode,
        timestamp: i64,
        output: &mut String,
    ) -> bool {
        match specifier {
            '%' => output.push('%'),
            'a' => output.push_str(WEEKDAY_SHORT[self.weekday as usize]),
            'A' => output.push_str(WEEKDAY_LONG[self.weekday as usize]),
            'b' => output.push_str(MONTH_SHORT[(self.month - 1) as usize]),
            'B' => output.push_str(MONTH_LONG[(self.month - 1) as usize]),
            'c' => self.push_composite_datetime(output),
            'd' => push_padded_i64(output, i64::from(self.day), 2, false, pad),
            'e' => push_padded_i64(output, i64::from(self.day), 2, true, pad),
            'H' => push_padded_i64(output, i64::from(self.hour), 2, false, pad),
            'I' => push_padded_i64(output, i64::from(self.hour_12()), 2, false, pad),
            'j' => push_padded_i64(output, i64::from(self.day_of_year), 3, false, pad),
            'L' => push_padded_i64(output, 0, 3, false, pad),
            'm' => push_padded_i64(output, i64::from(self.month), 2, false, pad),
            'M' => push_padded_i64(output, i64::from(self.minute), 2, false, pad),
            'p' => output.push_str(if self.hour < 12 { "AM" } else { "PM" }),
            'q' => push_padded_i64(output, i64::from((self.month - 1) / 3 + 1), 1, false, pad),
            'Q' => output.push_str(&format!("{}", timestamp.saturating_mul(1000))),
            's' => output.push_str(&format!("{timestamp}")),
            'S' => push_padded_i64(output, i64::from(self.second), 2, false, pad),
            'u' => push_padded_i64(output, i64::from(self.iso_weekday()), 1, false, pad),
            'U' => push_padded_i64(output, i64::from(self.sunday_week()), 2, false, pad),
            'V' => push_padded_i64(output, i64::from(self.iso_week()), 2, false, pad),
            'w' => push_padded_i64(output, i64::from(self.weekday), 1, false, pad),
            'W' => push_padded_i64(output, i64::from(self.monday_week()), 2, false, pad),
            'x' => output.push_str(&format!(
                "{:02}/{:02}/{:04}",
                self.month, self.day, self.year
            )),
            'X' => output.push_str(&format!(
                "{:02}:{:02}:{:02}",
                self.hour, self.minute, self.second
            )),
            'y' => push_padded_i64(output, self.year.rem_euclid(100), 2, false, pad),
            'Y' => {
                if pad == PadMode::Default {
                    output.push_str(&format_year(self.year));
                } else {
                    push_padded_i64(output, self.year, 4, false, pad);
                }
            }
            'Z' => output.push_str("+0000"),
            _ => return false,
        }
        true
    }

    fn sunday_week(self) -> u32 {
        let doy0 = self.day_of_year - 1;
        (doy0 + 7 - self.weekday) / 7
    }

    fn monday_week(self) -> u32 {
        let doy0 = self.day_of_year - 1;
        let mon_w = (self.weekday + 6) % 7;
        (doy0 + 7 - mon_w) / 7
    }

    fn iso_week(self) -> u32 {
        let iso_w = self.iso_weekday() as i32;
        let thu_doy = self.day_of_year as i32 + (4 - iso_w);
        if thu_doy < 1 {
            let prev_days = if is_leap_year(self.year - 1) { 366 } else { 365 };
            ((thu_doy + prev_days - 1) / 7 + 1) as u32
        } else {
            let cur_days = if is_leap_year(self.year) { 366 } else { 365 };
            if thu_doy > cur_days {
                1
            } else {
                ((thu_doy - 1) / 7 + 1) as u32
            }
        }
    }

    fn hour_12(self) -> u32 {
        let hour = self.hour % 12;
        if hour == 0 { 12 } else { hour }
    }

    fn iso_weekday(self) -> u32 {
        if self.weekday == 0 { 7 } else { self.weekday }
    }

    fn push_composite_datetime(self, output: &mut String) {
        output.push_str(WEEKDAY_SHORT[self.weekday as usize]);
        output.push(' ');
        output.push_str(MONTH_SHORT[(self.month - 1) as usize]);
        output.push(' ');
        output.push_str(&format!(
            "{:2} {:02}:{:02}:{:02} {}",
            self.day, self.hour, self.minute, self.second, self.year
        ));
    }
}

/// Helper to format date
pub fn format(pattern: &str, timestamp: i64) -> String {
    TimeFormat::new(pattern).format(timestamp)
}

/// Parse a UTC date/time string according to `pattern` (`d3.utcParse`).
pub fn utc_parse(pattern: &str, input: &str) -> Option<i64> {
    TimeFormat::new(pattern).parse(input)
}

/// Parse an ISO 8601 date or date-time string into Unix seconds (`d3.isoParse`).
///
/// Accepts `YYYY`, `YYYY-MM`, `YYYY-MM-DD`, and `YYYY-MM-DD[T| ]HH:MM[:SS[.sss]][Z|±HH[:MM]]`.
pub fn iso_parse(input: &str) -> Option<i64> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // Parse year (optional leading +/- for extended years, else 4 digits)
    let (year, rest) = if s.starts_with('+') || s.starts_with('-') {
        let sign = if s.starts_with('-') { -1_i64 } else { 1_i64 };
        let after = &s[1..];
        let digits_len = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len < 4 {
            return None;
        }
        let y: i64 = after[..digits_len].parse().ok()?;
        (sign * y, &after[digits_len..])
    } else {
        if s.len() < 4 || !s.as_bytes()[..4].iter().all(u8::is_ascii_digit) {
            return None;
        }
        let y: i64 = s[..4].parse().ok()?;
        (y, &s[4..])
    };

    if rest.is_empty() {
        return Some(super::interval::timestamp_from_civil(year, 1, 1, 0));
    }

    let rest = rest.strip_prefix('-')?;
    if rest.len() < 2 || !rest.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let month: u32 = rest[..2].parse().ok()?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let rest = &rest[2..];
    if rest.is_empty() {
        return Some(super::interval::timestamp_from_civil(year, month, 1, 0));
    }

    let rest = rest.strip_prefix('-')?;
    if rest.len() < 2 || !rest.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let day: u32 = rest[..2].parse().ok()?;
    if day < 1 || day > super::interval::days_in_month(year, month) {
        return None;
    }
    let rest = &rest[2..];
    if rest.is_empty() {
        return Some(super::interval::timestamp_from_civil(year, month, day, 0));
    }

    // Optional timezone-only on date or separator 'T' / 't' / ' '
    let Some(rest) = rest
        .strip_prefix('T')
        .or_else(|| rest.strip_prefix('t'))
        .or_else(|| rest.strip_prefix(' '))
    else {
        let (tz_sec, tail) = parse_tz_offset(rest)?;
        if !tail.is_empty() {
            return None;
        }
        return Some(super::interval::timestamp_from_civil(year, month, day, 0) - tz_sec);
    };

    if rest.len() < 5
        || !rest.as_bytes()[..2].iter().all(u8::is_ascii_digit)
        || rest.as_bytes()[2] != b':'
        || !rest.as_bytes()[3..5].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    let hour: u32 = rest[..2].parse().ok()?;
    let minute: u32 = rest[3..5].parse().ok()?;
    if hour > 24 || minute > 59 || (hour == 24 && minute > 0) {
        return None;
    }
    let mut rest = &rest[5..];

    let mut second: u32 = 0;
    if let Some(after_colon) = rest.strip_prefix(':') {
        if after_colon.len() < 2 || !after_colon.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
            return None;
        }
        second = after_colon[..2].parse().ok()?;
        if second > 60 || (hour == 24 && second > 0) {
            return None;
        }
        rest = &after_colon[2..];
        if let Some(after_dot) = rest.strip_prefix('.').or_else(|| rest.strip_prefix(',')) {
            let frac_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
            if frac_len == 0 {
                return None;
            }
            rest = &after_dot[frac_len..];
        }
    }

    let tz_sec = if rest.is_empty() {
        0
    } else {
        let (offset, tail) = parse_tz_offset(rest)?;
        if !tail.is_empty() {
            return None;
        }
        offset
    };

    let seconds_in_day =
        i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second.min(59));
    let extra_leap = i64::from(second == 60);
    Some(
        super::interval::timestamp_from_civil(year, month, day, seconds_in_day + extra_leap)
            - tz_sec,
    )
}

#[derive(Default)]
struct ParsedDateFields {
    year: Option<i64>,
    month: Option<u32>,
    quarter: Option<u32>,
    day: Option<u32>,
    day_of_year: Option<u32>,
    hour: Option<u32>,
    hour_12: Option<u32>,
    is_pm: Option<bool>,
    minute: Option<u32>,
    second: Option<u32>,
    unix_seconds: Option<i64>,
    tz_offset: Option<i64>,
}

fn parse_uint_n(input: &str, max_digits: usize, allow_leading_spaces: bool) -> Option<(u64, &str)> {
    let s = if allow_leading_spaces {
        input.trim_start_matches(' ')
    } else {
        input
    };
    let n = s
        .bytes()
        .take(max_digits)
        .take_while(u8::is_ascii_digit)
        .count();
    if n == 0 {
        return None;
    }
    let val: u64 = s[..n].parse().ok()?;
    Some((val, &s[n..]))
}

fn parse_signed_int(input: &str, max_digits: usize, allow_leading_spaces: bool) -> Option<(i64, &str)> {
    let s = if allow_leading_spaces {
        input.trim_start_matches(' ')
    } else {
        input
    };
    let (sign, rest) = if let Some(r) = s.strip_prefix('-') {
        (-1_i64, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (1_i64, r)
    } else {
        (1_i64, s)
    };
    let n = rest
        .bytes()
        .take(max_digits)
        .take_while(u8::is_ascii_digit)
        .count();
    if n == 0 {
        return None;
    }
    let mag: i64 = rest[..n].parse().ok()?;
    Some((sign.checked_mul(mag)?, &rest[n..]))
}

fn match_name<'a>(input: &'a str, table: &[&str]) -> Option<(usize, &'a str)> {
    // Match longest first in case of prefix overlap
    let mut best: Option<(usize, usize)> = None;
    for (idx, &name) in table.iter().enumerate() {
        if input.len() >= name.len()
            && input.is_char_boundary(name.len())
            && input[..name.len()].eq_ignore_ascii_case(name)
            && best.is_none_or(|(_, best_len)| name.len() > best_len)
        {
            best = Some((idx, name.len()));
        }
    }
    best.map(|(idx, len)| (idx, &input[len..]))
}

fn parse_tz_offset(input: &str) -> Option<(i64, &str)> {
    if let Some(rest) = input.strip_prefix('Z').or_else(|| input.strip_prefix('z')) {
        return Some((0, rest));
    }
    for lit in ["UTC", "GMT"] {
        if input.len() >= lit.len()
            && input.is_char_boundary(lit.len())
            && input[..lit.len()].eq_ignore_ascii_case(lit)
        {
            return Some((0, &input[lit.len()..]));
        }
    }
    let (sign, rest) = if let Some(r) = input.strip_prefix('+') {
        (1_i64, r)
    } else {
        let r = input.strip_prefix('-')?;
        (-1_i64, r)
    };
    if rest.len() < 2 || !rest.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let hh: i64 = rest[..2].parse().ok()?;
    if hh > 23 {
        return None;
    }
    let rest = &rest[2..];
    if let Some(after_colon) = rest.strip_prefix(':') {
        if after_colon.len() < 2 || !after_colon.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
            return None;
        }
        let mm: i64 = after_colon[..2].parse().ok()?;
        if mm > 59 {
            return None;
        }
        Some((sign * (hh * 3600 + mm * 60), &after_colon[2..]))
    } else if rest.len() >= 2 && rest.as_bytes()[..2].iter().all(u8::is_ascii_digit) {
        let mm: i64 = rest[..2].parse().ok()?;
        if mm > 59 {
            return None;
        }
        Some((sign * (hh * 3600 + mm * 60), &rest[2..]))
    } else {
        Some((sign * hh * 3600, rest))
    }
}

fn parse_pattern_into<'a>(
    pattern: &str,
    mut rest: &'a str,
    fields: &mut ParsedDateFields,
) -> Option<&'a str> {
    let mut chars = pattern.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            if ch.is_whitespace() {
                let trimmed = rest.trim_start();
                if trimmed.len() == rest.len() {
                    return None;
                }
                rest = trimmed;
            } else {
                rest = rest.strip_prefix(ch)?;
            }
            continue;
        }

        let mut pad = PadMode::Default;
        if let Some(&next) = chars.peek()
            && matches!(next, '-' | '_' | '0')
        {
            pad = match chars.next().unwrap() {
                '-' => PadMode::None,
                '_' => PadMode::Space,
                _ => PadMode::Zero,
            };
        }
        let spec = chars.next()?;
        let space_ok = matches!(pad, PadMode::Space | PadMode::None) || spec == 'e';

        match spec {
            '%' => {
                rest = rest.strip_prefix('%')?;
            }
            'Y' => {
                let (y, r) = parse_signed_int(rest, 6, space_ok)?;
                fields.year = Some(y);
                rest = r;
            }
            'y' => {
                let (yy, r) = parse_uint_n(rest, 2, space_ok)?;
                let y = if yy < 69 { 2000 + yy as i64 } else { 1900 + yy as i64 };
                fields.year = Some(y);
                rest = r;
            }
            'm' => {
                let (m, r) = parse_uint_n(rest, 2, space_ok)?;
                if !(1..=12).contains(&m) {
                    return None;
                }
                fields.month = Some(m as u32);
                rest = r;
            }
            'b' => {
                let (idx, r) = match_name(rest, &MONTH_SHORT)?;
                fields.month = Some(idx as u32 + 1);
                rest = r;
            }
            'B' => {
                let (idx, r) = match_name(rest, &MONTH_LONG)?;
                fields.month = Some(idx as u32 + 1);
                rest = r;
            }
            'q' => {
                let (q, r) = parse_uint_n(rest, 1, space_ok)?;
                if !(1..=4).contains(&q) {
                    return None;
                }
                fields.quarter = Some(q as u32);
                rest = r;
            }
            'd' | 'e' => {
                let (d, r) = parse_uint_n(rest, 2, space_ok)?;
                if !(1..=31).contains(&d) {
                    return None;
                }
                fields.day = Some(d as u32);
                rest = r;
            }
            'j' => {
                let (doy, r) = parse_uint_n(rest, 3, space_ok)?;
                if !(1..=366).contains(&doy) {
                    return None;
                }
                fields.day_of_year = Some(doy as u32);
                rest = r;
            }
            'H' => {
                let (h, r) = parse_uint_n(rest, 2, space_ok)?;
                if h > 24 {
                    return None;
                }
                fields.hour = Some(h as u32);
                rest = r;
            }
            'I' => {
                let (h, r) = parse_uint_n(rest, 2, space_ok)?;
                if !(1..=12).contains(&h) {
                    return None;
                }
                fields.hour_12 = Some(h as u32);
                rest = r;
            }
            'M' => {
                let (m, r) = parse_uint_n(rest, 2, space_ok)?;
                if m > 59 {
                    return None;
                }
                fields.minute = Some(m as u32);
                rest = r;
            }
            'S' => {
                let (s_val, r) = parse_uint_n(rest, 2, space_ok)?;
                if s_val > 60 {
                    return None;
                }
                fields.second = Some(s_val as u32);
                rest = r;
            }
            'L' => {
                let (_, r) = parse_uint_n(rest, 3, space_ok)?;
                rest = r;
            }
            'f' => {
                let (_, r) = parse_uint_n(rest, 6, space_ok)?;
                rest = r;
            }
            'p' => {
                let s = rest.trim_start_matches(' ');
                if s.len() >= 2 && s.is_char_boundary(2) {
                    if s[..2].eq_ignore_ascii_case("AM") {
                        fields.is_pm = Some(false);
                        rest = &s[2..];
                    } else if s[..2].eq_ignore_ascii_case("PM") {
                        fields.is_pm = Some(true);
                        rest = &s[2..];
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            }
            'a' => {
                let (_, r) = match_name(rest, &WEEKDAY_SHORT)?;
                rest = r;
            }
            'A' => {
                let (_, r) = match_name(rest, &WEEKDAY_LONG)?;
                rest = r;
            }
            'w' => {
                let (w, r) = parse_uint_n(rest, 1, space_ok)?;
                if w > 6 {
                    return None;
                }
                rest = r;
            }
            'u' => {
                let (u_val, r) = parse_uint_n(rest, 1, space_ok)?;
                if !(1..=7).contains(&u_val) {
                    return None;
                }
                rest = r;
            }
            'U' | 'W' => {
                let (wk, r) = parse_uint_n(rest, 2, space_ok)?;
                if wk > 53 {
                    return None;
                }
                rest = r;
            }
            'V' => {
                let (wk, r) = parse_uint_n(rest, 2, space_ok)?;
                if !(1..=53).contains(&wk) {
                    return None;
                }
                rest = r;
            }
            'Z' => {
                let (tz, r) = parse_tz_offset(rest)?;
                fields.tz_offset = Some(tz);
                rest = r;
            }
            's' => {
                let (ts, r) = parse_signed_int(rest, 20, space_ok)?;
                fields.unix_seconds = Some(ts);
                rest = r;
            }
            'Q' => {
                let (ms, r) = parse_signed_int(rest, 22, space_ok)?;
                fields.unix_seconds = Some(ms.div_euclid(1000));
                rest = r;
            }
            'x' => {
                rest = parse_pattern_into("%m/%d/%Y", rest, fields)?;
            }
            'X' => {
                rest = parse_pattern_into("%H:%M:%S", rest, fields)?;
            }
            'c' => {
                rest = parse_pattern_into("%a %b %e %H:%M:%S %Y", rest, fields)?;
            }
            _ => return None,
        }
    }
    Some(rest)
}

fn parse_with_pattern(pattern: &str, input: &str) -> Option<i64> {
    let mut fields = ParsedDateFields::default();
    let rest = parse_pattern_into(pattern, input, &mut fields)?;
    if !rest.is_empty() {
        return None;
    }

    if let Some(ts) = fields.unix_seconds {
        return Some(ts);
    }

    let year = fields.year.unwrap_or(1900);
    let hour = if let Some(h12) = fields.hour_12 {
        match fields.is_pm {
            Some(true) => if h12 == 12 { 12 } else { h12 + 12 },
            Some(false) => if h12 == 12 { 0 } else { h12 },
            None => h12 % 12,
        }
    } else {
        fields.hour.unwrap_or(0)
    };
    let minute = fields.minute.unwrap_or(0);
    let second = fields.second.unwrap_or(0);
    if hour == 24 && (minute > 0 || second > 0) {
        return None;
    }

    let seconds_in_day =
        i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second.min(59))
            + i64::from(second == 60);

    let base_ts = if let Some(doy) = fields.day_of_year {
        let max_doy = if is_leap_year(year) { 366 } else { 365 };
        if doy > max_doy {
            return None;
        }
        let jan1_days = super::interval::days_from_civil(year, 1, 1);
        (jan1_days + i64::from(doy - 1)) * 86_400 + seconds_in_day
    } else {
        let month = fields
            .month
            .or_else(|| fields.quarter.map(|q| (q - 1) * 3 + 1))
            .unwrap_or(1);
        let day = fields.day.unwrap_or(1);
        if day > super::interval::days_in_month(year, month) {
            return None;
        }
        super::interval::timestamp_from_civil(year, month, day, seconds_in_day)
    };

    Some(base_ts - fields.tz_offset.unwrap_or(0))
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = (if z >= 0 { z } else { z - 146_096 }) / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    let year = y + i64::from(month <= 2);

    (year, month as u32, day as u32)
}

fn day_of_year(year: i64, month: u32, day: u32) -> u32 {
    const COMMON_MONTH_STARTS: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap_day = u32::from(month > 2 && is_leap_year(year));
    COMMON_MONTH_STARTS[(month - 1) as usize] + day + leap_day
}

fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn format_year(year: i64) -> String {
    if (0..=9999).contains(&year) {
        format!("{year:04}")
    } else {
        format!("{year}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_new() {
        let fmt = TimeFormat::new("%Y-%m-%d %H:%M:%S");
        let s = fmt.format(0);
        assert_eq!(s, "1970-01-01 00:00:00");
    }

    #[test]
    fn test_format_helper() {
        assert_eq!(format("%Y/%m/%d", 0), "1970/01/01");
    }

    #[test]
    fn test_format_specific_timestamp() {
        // 2024-06-21 12:13:38 UTC
        let ts = 1718972018;
        assert_eq!(format("%Y-%m-%d %H:%M:%S", ts), "2024-06-21 12:13:38");
    }

    #[test]
    fn test_format_partial_pattern() {
        assert_eq!(format("%H:%M", 3661), "01:01");
    }

    #[test]
    fn test_format_negative_timestamp() {
        assert_eq!(format("%Y-%m-%d %H:%M:%S", -7200), "1969-12-31 22:00:00");
    }

    #[test]
    fn test_format_no_tokens() {
        assert_eq!(format("hello world", 12345), "hello world");
    }

    #[test]
    fn formats_common_d3_time_specifiers() {
        let ts = 1718972018; // Friday, June 21 2024 12:13:38 UTC

        assert_eq!(
            format("%a %A %b %B %d %e %j %m %u %w %y %Y", ts),
            "Fri Friday Jun June 21 21 173 06 5 5 24 2024"
        );
        assert_eq!(
            format("%H %I %M %p %S %L %Z", ts),
            "12 12 13 PM 38 000 +0000"
        );
        assert_eq!(
            format("%x %X %c", ts),
            "06/21/2024 12:13:38 Fri Jun 21 12:13:38 2024"
        );
        assert_eq!(format("%% %s %Q", 42), "% 42 42000");
    }

    #[test]
    fn leaves_unknown_specifiers_literal() {
        assert_eq!(format("%K %Y", 0), "%K 1970");
    }

    #[test]
    fn supports_padding_modifiers_week_numbers_quarter_and_parsing() {
        // 2024-01-05 03:07:09 UTC (Friday, Q1)
        let ts = 1_704_424_029;
        assert_eq!(format("%-m/%-d/%Y %-H:%-M:%-S", ts), "1/5/2024 3:7:9");
        assert_eq!(format("%_m/%_d %0e", ts), " 1/ 5 05");
        assert_eq!(format("Q%q %V", ts), "Q1 01");
        // 2023-01-01 (Sunday) is ISO week 52 of 2022, Sunday week 01, Monday week 00
        let sun_2023 = 1_672_531_200;
        assert_eq!(format("%U %W %V", sun_2023), "01 00 52");

        let fmt = TimeFormat::new("%Y-%m-%d %H:%M:%S");
        assert_eq!(fmt.parse("2024-06-21 12:13:38"), Some(1_718_972_018));
        assert_eq!(
            utc_parse("%b %-d, %Y %I:%M %p", "Jun 5, 2024 03:30 PM"),
            Some(1_717_601_400)
        );
        assert_eq!(iso_parse("2024-06-21T12:13:38Z"), Some(1_718_972_018));
        assert_eq!(iso_parse("2024-06-21T14:13:38+02:00"), Some(1_718_972_018));
        assert_eq!(iso_parse("2024-06-21"), Some(1_718_928_000));
    }

    #[test]
    fn exposes_calendar_parts_for_release_tests() {
        let parts = TimeFormatParts::from_unix_seconds(951_782_400);

        assert_eq!(
            parts,
            TimeFormatParts {
                year: 2000,
                month: 2,
                day: 29,
                hour: 0,
                minute: 0,
                second: 0,
                weekday: 2,
                day_of_year: 60,
            }
        );
    }
}
