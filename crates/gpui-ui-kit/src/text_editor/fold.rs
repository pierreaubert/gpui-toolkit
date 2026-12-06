//! Code folding region detector and active-fold tracker (`FoldMap`).
//!
//! Detects multi-line (`>= 2` lines) brace-delimited (`{ ... }`) and
//! indentation-based foldable regions, and maintains active folded
//! `RangeInclusive<usize>` intervals where `start_row` stays visible and
//! `(start_row + 1)..=end_row` are hidden.

use super::rope::TextRope;
use std::ops::RangeInclusive;

/// Foldable region registry and active fold set.
#[derive(Debug, Clone, Default)]
pub struct FoldMap {
    /// Sorted candidate foldable ranges `start_row..=end_row` (`end_row > start_row`),
    /// unique by `start_row`.
    candidates: Vec<RangeInclusive<usize>>,
    /// Sorted active folded ranges `start_row..=end_row`.
    folded: Vec<RangeInclusive<usize>>,
}

impl FoldMap {
    /// Construct an empty `FoldMap`.
    #[inline]
    pub const fn new() -> Self {
        Self {
            candidates: Vec::new(),
            folded: Vec::new(),
        }
    }

    /// Analyze `rope` and construct a `FoldMap` with all detected foldable regions.
    pub fn from_rope(rope: &TextRope) -> Self {
        let mut map = Self::new();
        map.rebuild_candidates(rope);
        map
    }

    /// Re-detect foldable regions in `rope`, keeping existing active folds whose
    /// `start_row` still begins a foldable candidate.
    pub fn rebuild_candidates(&mut self, rope: &TextRope) {
        self.candidates = detect_foldable_regions(rope);
        self.folded.retain_mut(|active| {
            let start = *active.start();
            if let Ok(idx) = self.candidates.binary_search_by_key(&start, |r| *r.start()) {
                *active = self.candidates[idx].clone();
                true
            } else {
                false
            }
        });
    }

    /// Detected foldable candidate regions sorted by `start_row`.
    #[inline]
    pub fn foldable_regions(&self) -> &[RangeInclusive<usize>] {
        &self.candidates
    }

    /// Currently active folded regions sorted by `start_row`.
    #[inline]
    pub fn active_folds(&self) -> &[RangeInclusive<usize>] {
        &self.folded
    }

    /// Returns `true` when `row` is the header line of a foldable block.
    #[inline]
    pub fn is_fold_start(&self, row: usize) -> bool {
        self.candidates
            .binary_search_by_key(&row, |r| *r.start())
            .is_ok()
    }

    /// Returns `true` when `start_row` is currently folded.
    #[inline]
    pub fn is_folded(&self, start_row: usize) -> bool {
        self.folded
            .binary_search_by_key(&start_row, |r| *r.start())
            .is_ok()
    }

    /// Returns `true` when `row` lies strictly inside `(start_row + 1)..=end_row`
    /// of at least one active fold.
    pub fn is_row_hidden(&self, row: usize) -> bool {
        if self.folded.is_empty() || row == 0 {
            return false;
        }
        // Only folds with `start < row` can hide `row`.
        let upper = self.folded.partition_point(|r| *r.start() < row);
        self.folded[..upper]
            .iter()
            .rev()
            .any(|r| row > *r.start() && row <= *r.end())
    }

    /// Toggle the fold starting at `start_row`. Returns `true` if state changed.
    pub fn toggle_fold(&mut self, start_row: usize) -> bool {
        if let Ok(active_idx) = self.folded.binary_search_by_key(&start_row, |r| *r.start()) {
            self.folded.remove(active_idx);
            return true;
        }
        if let Ok(cand_idx) = self
            .candidates
            .binary_search_by_key(&start_row, |r| *r.start())
        {
            let region = self.candidates[cand_idx].clone();
            let ins = self.folded.partition_point(|r| *r.start() < start_row);
            self.folded.insert(ins, region);
            return true;
        }
        false
    }

    /// Fold all non-nested top-level candidate regions (and all remaining candidates).
    pub fn fold_all(&mut self) {
        self.folded.clear();
        let mut last_end: Option<usize> = None;
        for cand in &self.candidates {
            if last_end.is_none_or(|end| *cand.start() > end) {
                last_end = Some(*cand.end());
                self.folded.push(cand.clone());
            }
        }
    }

    /// Unfold all folded regions.
    pub fn unfold_all(&mut self) {
        self.folded.clear();
    }

    /// Map a logical `buffer_row` to an unfolded/folded `visible_row` index (assuming 1 row per visible line).
    pub fn buffer_row_to_visible_row(&self, buffer_row: usize) -> usize {
        let mut hidden = 0usize;
        for r in 0..buffer_row {
            if self.is_row_hidden(r) {
                hidden += 1;
            }
        }
        buffer_row.saturating_sub(hidden)
    }

    /// Map a `visible_row` index back to its logical `buffer_row` (assuming 1 row per visible line).
    pub fn visible_row_to_buffer_row(&self, visible_row: usize, total_lines: usize) -> usize {
        let mut seen = 0usize;
        for r in 0..total_lines {
            if self.is_row_hidden(r) {
                continue;
            }
            if seen == visible_row {
                return r;
            }
            seen += 1;
        }
        total_lines.saturating_sub(1)
    }
}

/// Detect foldable regions in `rope` (brace blocks `{ ... }` + off-side indentation blocks).
/// For performance on huge files, caps full indentation/brace scan cleanly while covering large files.
fn detect_foldable_regions(rope: &TextRope) -> Vec<RangeInclusive<usize>> {
    let line_count = rope.line_count();
    if !(2..=50_000).contains(&line_count) {
        return Vec::new();
    }

    let mut by_start: Vec<Option<usize>> = vec![None; line_count];
    let mut brace_stack: Vec<usize> = Vec::new();
    let mut indents: Vec<Option<usize>> = Vec::with_capacity(line_count);

    for row in 0..line_count {
        let line = rope.line_text(row);
        let trimmed = line.trim();
        if trimmed.is_empty() {
            indents.push(None);
        } else {
            let indent = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum::<usize>();
            indents.push(Some(indent));
        }

        // Scan braces outside simple string literals / `//` line comments.
        let bytes = line.as_bytes();
        let mut i = 0usize;
        let mut in_str: Option<u8> = None;
        while i < bytes.len() {
            let b = bytes[i];
            if let Some(q) = in_str {
                if b == b'\\' {
                    i += 2;
                    continue;
                }
                if b == q {
                    in_str = None;
                }
                i += 1;
                continue;
            }
            if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
                break;
            }
            if b == b'"' || b == b'\'' {
                in_str = Some(b);
                i += 1;
                continue;
            }
            if b == b'{' {
                brace_stack.push(row);
            } else if b == b'}'
                && let Some(open_row) = brace_stack.pop()
                && row > open_row
            {
                by_start[open_row] = Some(by_start[open_row].map_or(row, |prev| prev.max(row)));
            }
            i += 1;
        }
    }

    // Indentation-based blocks (for Python / YAML / Markdown / indent-structured code)
    // on lines that didn't already open a `{ ... }` fold.
    let mut indent_stack: Vec<(usize, usize)> = Vec::new(); // (start_row, base_indent)
    let mut last_non_empty_row = 0usize;
    for (row, maybe_indent) in indents.iter().copied().enumerate() {
        let Some(indent) = maybe_indent else {
            continue;
        };
        while let Some(&(start_row, base_indent)) = indent_stack.last() {
            if indent <= base_indent {
                indent_stack.pop();
                if last_non_empty_row > start_row && by_start[start_row].is_none() {
                    by_start[start_row] = Some(last_non_empty_row);
                }
            } else {
                break;
            }
        }
        // Check if next non-empty line is strictly deeper indented.
        let next_indent = indents[row + 1..].iter().flatten().next().copied();
        if let Some(next_ind) = next_indent
            && next_ind > indent
        {
            indent_stack.push((row, indent));
        }
        last_non_empty_row = row;
    }
    while let Some((start_row, _)) = indent_stack.pop() {
        if last_non_empty_row > start_row && by_start[start_row].is_none() {
            by_start[start_row] = Some(last_non_empty_row);
        }
    }

    by_start
        .into_iter()
        .enumerate()
        .filter_map(|(start, maybe_end)| maybe_end.map(|end| start..=end))
        .collect()
}
