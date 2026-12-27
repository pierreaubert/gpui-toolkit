use super::types::AnalyzeBudgetError;
use std::borrow::Cow;

fn is_normalized_normal_whitespace(text: &str) -> bool {
    let mut saw_non_whitespace = false;
    let mut previous_was_space = false;

    for ch in text.chars() {
        let is_whitespace = matches!(ch, ' ' | '\t' | '\n' | '\r' | '\x0C');
        if !is_whitespace {
            saw_non_whitespace = true;
            previous_was_space = false;
            continue;
        }

        if ch != ' ' || !saw_non_whitespace || previous_was_space {
            return false;
        }
        previous_was_space = true;
    }

    !previous_was_space
}

pub fn normalize_whitespace_normal(text: &str) -> Cow<'_, str> {
    // Collapse runs of [ \t\n\r\f]+ to a single space, strip leading/trailing spaces.
    // If the input already satisfies this, return it borrowed without allocating.
    if is_normalized_normal_whitespace(text) {
        return Cow::Borrowed(text);
    }

    let mut result = String::with_capacity(text.len());
    let mut in_ws = false;
    for ch in text.chars() {
        if ch == ' ' || ch == '\t' || ch == '\n' || ch == '\r' || ch == '\x0C' {
            in_ws = true;
        } else {
            if in_ws && !result.is_empty() {
                result.push(' ');
            }
            in_ws = false;
            result.push(ch);
        }
    }
    Cow::Owned(result)
}

pub fn normalize_whitespace_pre_wrap(text: &str) -> Cow<'_, str> {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut changed = false;
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            changed = true;
            // Consume all consecutive \r and at most one following \n
            // so that \r\r\n produces a single \n instead of double.
            while chars.peek() == Some(&'\r') {
                chars.next();
            }
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            result.push('\n');
        } else if ch == '\x0C' {
            changed = true;
            result.push('\n');
        } else {
            result.push(ch);
        }
    }
    if changed {
        Cow::Owned(result)
    } else {
        Cow::Borrowed(text)
    }
}

pub(super) fn normalize_whitespace_normal_bounded<'a, F: FnMut() -> bool>(
    text: &'a str,
    max_graphemes: usize,
    cancelled: &mut F,
) -> Result<Cow<'a, str>, AnalyzeBudgetError> {
    if cancelled() {
        return Err(AnalyzeBudgetError::Cancelled);
    }
    if is_normalized_normal_whitespace(text) {
        return Ok(Cow::Borrowed(text));
    }

    let initial_cap = text
        .len()
        .min(max_graphemes.saturating_mul(4).max(64))
        .min(64 * 1024);
    let mut result = String::with_capacity(initial_cap);
    let mut in_ws = false;
    let mut ascii_only = true;
    for (idx, ch) in text.chars().enumerate() {
        if (idx & 4095) == 4095 && cancelled() {
            return Err(AnalyzeBudgetError::Cancelled);
        }
        if !ch.is_ascii() {
            ascii_only = false;
        }
        if ch == ' ' || ch == '\t' || ch == '\n' || ch == '\r' || ch == '\x0C' {
            in_ws = true;
        } else {
            if in_ws && !result.is_empty() {
                result.push(' ');
            }
            in_ws = false;
            result.push(ch);
            // Every ASCII char followed by another ASCII char (no '\r') is a
            // distinct extended grapheme cluster, so `max_graphemes + 2` ASCII
            // bytes guarantees at least `max_graphemes + 1` final graphemes.
            if ascii_only && result.len() > max_graphemes.saturating_add(1) {
                return Err(AnalyzeBudgetError::GraphemesExceeded {
                    limit: max_graphemes,
                    actual: result.len() - 1,
                });
            }
        }
    }
    Ok(Cow::Owned(result))
}

pub(super) fn normalize_whitespace_pre_wrap_bounded<'a, F: FnMut() -> bool>(
    text: &'a str,
    max_graphemes: usize,
    cancelled: &mut F,
) -> Result<Cow<'a, str>, AnalyzeBudgetError> {
    if cancelled() {
        return Err(AnalyzeBudgetError::Cancelled);
    }
    if !text.as_bytes().iter().any(|&b| b == b'\r' || b == 0x0C) {
        return Ok(Cow::Borrowed(text));
    }

    let initial_cap = text
        .len()
        .min(max_graphemes.saturating_mul(4).max(64))
        .min(64 * 1024);
    let mut result = String::with_capacity(initial_cap);
    let mut chars = text.chars().peekable();
    let mut ascii_only = true;
    let mut idx = 0usize;
    while let Some(ch) = chars.next() {
        if (idx & 4095) == 4095 && cancelled() {
            return Err(AnalyzeBudgetError::Cancelled);
        }
        idx += 1;
        if !ch.is_ascii() {
            ascii_only = false;
        }
        if ch == '\r' {
            while chars.peek() == Some(&'\r') {
                chars.next();
            }
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            result.push('\n');
        } else if ch == '\x0C' {
            result.push('\n');
        } else {
            result.push(ch);
        }
        if ascii_only && result.len() > max_graphemes.saturating_add(1) {
            return Err(AnalyzeBudgetError::GraphemesExceeded {
                limit: max_graphemes,
                actual: result.len() - 1,
            });
        }
    }
    Ok(Cow::Owned(result))
}
