//! Incremental literal and regular-expression Find & Replace (`FindReplaceState`).

use super::history::EditDelta;
use super::rope::TextRope;
use regex::{Regex, RegexBuilder};
use std::ops::Range;

/// Interactive Find & Replace state backed by `regex::RegexBuilder`.
#[derive(Debug, Clone, Default)]
pub struct FindReplaceState {
    /// Search query string (literal or regex pattern).
    pub query: String,
    /// Replacement template (literal or regex `$1` expansion when `use_regex` is true).
    pub replacement: String,
    /// Interpret `query` and `replacement` as regular expressions.
    pub use_regex: bool,
    /// Match character case sensitively.
    pub case_sensitive: bool,
    /// Require `\b` word boundaries around each match.
    pub whole_word: bool,
    /// Whether the Find bar is visible.
    pub is_open: bool,
    /// Whether the Replace row is expanded inside the Find bar.
    pub show_replace: bool,
    /// Non-overlapping UTF-8 byte match ranges in ascending order.
    pub matches: Vec<Range<usize>>,
    /// Index of the currently focused match inside `matches`.
    pub active_match: Option<usize>,
    /// Compilation error when `use_regex` is true and `query` is invalid.
    pub regex_error: Option<String>,
}

impl FindReplaceState {
    /// Compile the current search pattern into a [`Regex`].
    pub fn compile_regex(&mut self) -> Option<Regex> {
        self.regex_error = None;
        if self.query.is_empty() {
            return None;
        }
        let base = if self.use_regex {
            self.query.clone()
        } else {
            regex::escape(&self.query)
        };
        let pattern = if self.whole_word {
            format!(r"\b(?:{base})\b")
        } else {
            base
        };
        match RegexBuilder::new(&pattern)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .build()
        {
            Ok(re) => Some(re),
            Err(err) => {
                self.regex_error = Some(err.to_string());
                None
            }
        }
    }

    /// Re-run search against `rope`, selecting the first match at or after `cursor_hint`.
    pub fn refresh_matches(&mut self, rope: &TextRope, cursor_hint: usize) {
        self.matches.clear();
        let Some(re) = self.compile_regex() else {
            self.active_match = None;
            return;
        };
        let haystack = rope.to_string();
        for m in re.find_iter(&haystack) {
            // Skip zero-length matches so navigation & replace_all always make progress.
            if m.start() < m.end() {
                self.matches.push(m.start()..m.end());
            }
        }
        if self.matches.is_empty() {
            self.active_match = None;
        } else {
            let idx = self.matches.partition_point(|r| r.start < cursor_hint);
            self.active_match = Some(if idx < self.matches.len() { idx } else { 0 });
        }
    }

    /// Currently active match byte range, if any.
    #[inline]
    pub fn active_range(&self) -> Option<Range<usize>> {
        self.active_match
            .and_then(|idx| self.matches.get(idx).cloned())
    }

    /// Advance `active_match` to the next match (wrapping around) and return its byte range.
    pub fn select_next(&mut self) -> Option<Range<usize>> {
        if self.matches.is_empty() {
            self.active_match = None;
            return None;
        }
        let next = match self.active_match {
            Some(cur) => (cur + 1) % self.matches.len(),
            None => 0,
        };
        self.active_match = Some(next);
        Some(self.matches[next].clone())
    }

    /// Retreat `active_match` to the previous match (wrapping around) and return its byte range.
    pub fn select_prev(&mut self) -> Option<Range<usize>> {
        if self.matches.is_empty() {
            self.active_match = None;
            return None;
        }
        let prev = match self.active_match {
            Some(cur) => (cur + self.matches.len() - 1) % self.matches.len(),
            None => self.matches.len() - 1,
        };
        self.active_match = Some(prev);
        Some(self.matches[prev].clone())
    }

    /// Build an [`EditDelta`] for replacing the currently active match.
    pub fn build_replace_current(&mut self, rope: &TextRope) -> Option<EditDelta> {
        let range = self.active_range()?;
        let deleted = rope.slice_to_string(range.clone());
        let inserted = if self.use_regex
            && let Some(re) = self.compile_regex()
        {
            re.replace(&deleted, self.replacement.as_str()).into_owned()
        } else {
            self.replacement.clone()
        };
        Some(EditDelta::new(range, deleted, inserted))
    }

    /// Build sorted, non-overlapping [`EditDelta`]s for replacing every match in `rope`
    /// within a single atomic undo transaction.
    pub fn build_replace_all(&mut self, rope: &TextRope) -> Vec<EditDelta> {
        let Some(re) = self.compile_regex() else {
            return Vec::new();
        };
        let haystack = rope.to_string();
        let mut deltas = Vec::new();
        for m in re.find_iter(&haystack) {
            if m.start() >= m.end() {
                continue;
            }
            let slice = &haystack[m.start()..m.end()];
            let inserted = if self.use_regex {
                re.replace(slice, self.replacement.as_str()).into_owned()
            } else {
                self.replacement.clone()
            };
            deltas.push(EditDelta::new(m.start()..m.end(), slice, inserted));
        }
        deltas
    }
}
