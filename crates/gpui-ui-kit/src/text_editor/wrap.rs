//! Fenwick-tree (Binary Indexed Tree) soft-wrap map (`WrapMap`, `WrapMode`).
//!
//! Tracks visual display-row counts per logical buffer line in $O(\log L)$ time
//! (`buffer_row_to_display_row` via prefix sum and `display_row_to_buffer_row`
//! via binary lifting), alongside intra-line UTF-8 wrap break offsets computed
//! with `gpui_pretext::TextMeasure` character/segment widths. Hidden folded
//! lines store an effective display count of `0`, allowing display-row lookup
//! to skip folded regions in $O(\log L)$ automatically.

use super::fold::FoldMap;
use super::rope::TextRope;
use gpui_pretext::TextMeasure;
use smallvec::SmallVec;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

/// Line-wrapping policy for [`super::TextEditor`] and [`super::CodeEditor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrapMode {
    /// No line wrapping; horizontal scrolling is enabled.
    #[default]
    None,
    /// Wrap lines at the editor viewport width.
    SoftWrap,
    /// Wrap lines at a fixed character/column budget (e.g. `80` or `100`).
    BoundedColumns(usize),
}

/// Monospace / proportional cell width estimator implementing [`gpui_pretext::TextMeasure`].
#[derive(Debug, Clone, Copy)]
pub struct CellTextMeasure {
    /// Width of a standard single-column glyph in pixels.
    pub cell_width_px: f64,
    /// Tab stop width in columns.
    pub tab_size: usize,
}

impl CellTextMeasure {
    /// Construct a [`CellTextMeasure`].
    #[inline]
    pub fn new(cell_width_px: f64, tab_size: usize) -> Self {
        Self {
            cell_width_px: cell_width_px.max(1.0),
            tab_size: tab_size.max(1),
        }
    }

    /// Estimate the column advance (`1`, `2` for wide CJK/emoji, or tab stop) of `grapheme`
    /// starting at `current_col`.
    #[inline]
    pub fn grapheme_columns(&self, grapheme: &str, current_col: usize) -> usize {
        if grapheme == "\t" {
            let rem = current_col % self.tab_size;
            return self.tab_size - rem;
        }
        let Some(first) = grapheme.chars().next() else {
            return 0;
        };
        if is_wide_char(first) || grapheme.len() > 4 {
            2
        } else {
            1
        }
    }
}

impl TextMeasure for CellTextMeasure {
    fn measure_width(&self, text: &str) -> f64 {
        let mut cols = 0usize;
        for g in text.graphemes(true) {
            cols += self.grapheme_columns(g, cols);
        }
        cols as f64 * self.cell_width_px
    }
}

#[inline]
fn is_wide_char(ch: char) -> bool {
    let u = ch as u32;
    (0x1100..=0x115F).contains(&u)
        || (0x2E80..=0xA4CF).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE10..=0xFE6F).contains(&u)
        || (0xFF01..=0xFF60).contains(&u)
        || (0x1F300..=0x1FAFF).contains(&u)
}

/// Compute intra-line UTF-8 byte break offsets for `line` so each visual sub-row fits
/// within `max_width_px` using `measure` (preferring word/space break opportunities).
pub fn compute_line_wrap_offsets(
    line: &str,
    max_width_px: f64,
    measure: &dyn TextMeasure,
    tab_size: usize,
) -> SmallVec<[usize; 2]> {
    let mut breaks = SmallVec::<[usize; 2]>::new();
    if line.is_empty() || max_width_px <= 0.0 {
        return breaks;
    }

    let tab_space = " ".repeat(tab_size.max(1));
    let tab_w = measure.measure_width(&tab_space).max(1.0);

    let mut row_width = 0.0f64;
    let mut row_start_byte = 0usize;
    let mut last_break_opportunity: Option<(usize, f64)> = None; // (byte_after_break, width_up_to_break)

    for (b_idx, g) in line.grapheme_indices(true) {
        let gw = if g == "\t" {
            tab_w
        } else {
            measure.measure_width(g).max(0.5)
        };

        if row_width + gw > max_width_px && b_idx > row_start_byte {
            if let Some((brk_byte, brk_width)) = last_break_opportunity
                && brk_byte > row_start_byte
                && brk_byte <= b_idx
            {
                breaks.push(brk_byte);
                row_start_byte = brk_byte;
                row_width = (row_width - brk_width).max(0.0) + gw;
                last_break_opportunity = None;
            } else {
                breaks.push(b_idx);
                row_start_byte = b_idx;
                row_width = gw;
                last_break_opportunity = None;
            }
        } else {
            row_width += gw;
        }

        let after_byte = b_idx + g.len();
        if after_byte < line.len() && is_break_after(g) {
            last_break_opportunity = Some((after_byte, row_width));
        }
    }

    breaks
}

#[inline]
fn is_break_after(grapheme: &str) -> bool {
    matches!(
        grapheme.chars().next(),
        Some(' ' | '\t' | '-' | '/' | ',' | ';' | ')' | ']' | '}')
    )
}

/// Fenwick-tree visual row mapper supporting $O(\log L)$ prefix sums and binary lifting.
#[derive(Debug, Clone)]
pub struct WrapMap {
    mode: WrapMode,
    wrap_width_px: f32,
    cell_width_px: f32,
    tab_size: usize,
    /// Unfolded wrapped row count (`1 + wrap_offsets[row].len()`) per buffer line.
    unfolded_counts: Vec<u32>,
    /// Effective visible row count per buffer line (`0` when hidden inside an active fold).
    effective_counts: Vec<u32>,
    /// 1-indexed Binary Indexed Tree over `effective_counts`.
    bit: Vec<u32>,
    /// Cached sum of all `effective_counts`.
    total_display_rows: usize,
    /// Intra-line UTF-8 byte break offsets per buffer line (empty when unwrapped).
    wrap_offsets: Vec<SmallVec<[usize; 2]>>,
}

impl Default for WrapMap {
    fn default() -> Self {
        Self::new(1, WrapMode::None)
    }
}

impl WrapMap {
    /// Create an unwrapped `WrapMap` for `line_count` buffer lines.
    pub fn new(line_count: usize, mode: WrapMode) -> Self {
        let n = line_count.max(1);
        let unfolded_counts = vec![1u32; n];
        let effective_counts = vec![1u32; n];
        let bit = build_fenwick(&effective_counts);
        Self {
            mode,
            wrap_width_px: 800.0,
            cell_width_px: 8.4,
            tab_size: 4,
            unfolded_counts,
            effective_counts,
            bit,
            total_display_rows: n,
            wrap_offsets: if mode == WrapMode::None {
                Vec::new()
            } else {
                vec![SmallVec::new(); n]
            },
        }
    }

    /// Build a `WrapMap` from `rope` using `mode`, viewport `wrap_width_px`, `cell_width_px`, and `tab_size`.
    pub fn from_rope(
        rope: &TextRope,
        mode: WrapMode,
        wrap_width_px: f32,
        cell_width_px: f32,
        tab_size: usize,
    ) -> Self {
        let mut map = Self::new(rope.line_count(), mode);
        map.wrap_width_px = wrap_width_px;
        map.cell_width_px = cell_width_px.max(1.0);
        map.tab_size = tab_size.max(1);
        if mode != WrapMode::None {
            map.recompute_all(rope, None);
        }
        map
    }

    /// Current [`WrapMode`].
    #[inline]
    pub const fn mode(&self) -> WrapMode {
        self.mode
    }

    /// Number of logical buffer lines tracked.
    #[inline]
    pub fn line_count(&self) -> usize {
        self.effective_counts.len()
    }

    /// Total visible display rows across the entire document in $O(1)$.
    #[inline]
    pub const fn total_display_rows(&self) -> usize {
        self.total_display_rows
    }

    /// Effective visible display rows for `buffer_row` (`0` if folded/hidden).
    #[inline]
    pub fn display_rows_for_line(&self, buffer_row: usize) -> usize {
        self.effective_counts.get(buffer_row).copied().unwrap_or(0) as usize
    }

    /// Unfolded wrapped visual row count (`>= 1`) for `buffer_row`.
    #[inline]
    pub fn unfolded_rows_for_line(&self, buffer_row: usize) -> usize {
        self.unfolded_counts.get(buffer_row).copied().unwrap_or(1) as usize
    }

    /// Borrow the intra-line UTF-8 wrap break offsets for `buffer_row`.
    #[inline]
    pub fn wrap_offsets_for_line(&self, buffer_row: usize) -> &[usize] {
        self.wrap_offsets
            .get(buffer_row)
            .map_or(&[], SmallVec::as_slice)
    }

    /// Byte range within `buffer_row` (`0..line_len`) corresponding to wrapped `sub_row`.
    pub fn line_segment_range(
        &self,
        buffer_row: usize,
        sub_row: usize,
        line_len: usize,
    ) -> Range<usize> {
        let offsets = self.wrap_offsets_for_line(buffer_row);
        if offsets.is_empty() {
            return 0..line_len;
        }
        let start = if sub_row == 0 {
            0
        } else {
            offsets
                .get(sub_row - 1)
                .copied()
                .unwrap_or(line_len)
                .min(line_len)
        };
        let end = offsets
            .get(sub_row)
            .copied()
            .unwrap_or(line_len)
            .min(line_len);
        start..end.max(start)
    }

    /// Map a byte `column` on `buffer_row` to `(sub_row, segment_start_byte)`.
    pub fn sub_row_for_column(&self, buffer_row: usize, column: usize) -> (usize, usize) {
        let offsets = self.wrap_offsets_for_line(buffer_row);
        if offsets.is_empty() {
            return (0, 0);
        }
        let sub = offsets.partition_point(|&brk| brk <= column);
        let seg_start = if sub == 0 { 0 } else { offsets[sub - 1] };
        (sub, seg_start)
    }

    /// Update the intra-line wrap break offsets of a single `buffer_row` in $O(\log L)$.
    pub fn set_line_wrap_offsets(
        &mut self,
        buffer_row: usize,
        offsets: SmallVec<[usize; 2]>,
        is_hidden: bool,
    ) {
        if buffer_row >= self.effective_counts.len() {
            return;
        }
        if self.wrap_offsets.len() < self.effective_counts.len() {
            self.wrap_offsets
                .resize(self.effective_counts.len(), SmallVec::new());
        }
        let unfolded = (1 + offsets.len()) as u32;
        self.unfolded_counts[buffer_row] = unfolded;
        self.wrap_offsets[buffer_row] = offsets;
        let new_eff = if is_hidden { 0 } else { unfolded };
        self.set_effective_count(buffer_row, new_eff);
    }

    #[inline]
    fn set_effective_count(&mut self, buffer_row: usize, new_eff: u32) {
        let old_eff = self.effective_counts[buffer_row];
        if old_eff == new_eff {
            return;
        }
        self.effective_counts[buffer_row] = new_eff;
        let delta = i64::from(new_eff) - i64::from(old_eff);
        self.total_display_rows = (self.total_display_rows as i64 + delta).max(0) as usize;
        fenwick_add(&mut self.bit, buffer_row, delta);
    }

    /// Synchronize line visibility with `fold_map` in $O(L)$.
    pub fn sync_folds(&mut self, fold_map: &FoldMap) {
        let n = self.effective_counts.len();
        let mut total = 0usize;
        for row in 0..n {
            let eff = if fold_map.is_row_hidden(row) {
                0
            } else {
                self.unfolded_counts[row]
            };
            self.effective_counts[row] = eff;
            total += eff as usize;
        }
        self.bit = build_fenwick(&self.effective_counts);
        self.total_display_rows = total;
    }

    /// Update wrap geometry parameters; recomputes wraps only when wrap width / mode changed.
    pub fn update_geometry(
        &mut self,
        rope: &TextRope,
        fold_map: &FoldMap,
        mode: WrapMode,
        wrap_width_px: f32,
        cell_width_px: f32,
        tab_size: usize,
    ) {
        let line_count_changed = self.effective_counts.len() != rope.line_count();
        let width_changed = match mode {
            WrapMode::None => false,
            WrapMode::BoundedColumns(_) => {
                (self.cell_width_px - cell_width_px).abs() > 0.05 || self.tab_size != tab_size
            }
            WrapMode::SoftWrap => {
                (self.wrap_width_px - wrap_width_px).abs() > 0.5
                    || (self.cell_width_px - cell_width_px).abs() > 0.05
                    || self.tab_size != tab_size
            }
        };
        if self.mode != mode || line_count_changed || width_changed {
            self.mode = mode;
            self.wrap_width_px = wrap_width_px;
            self.cell_width_px = cell_width_px.max(1.0);
            self.tab_size = tab_size.max(1);
            self.recompute_all(rope, Some(fold_map));
        }
    }

    /// Recompute wrapping for all lines in `rope` ($O(L)$ linear Fenwick build; $O(1)$ per line for `WrapMode::None`).
    pub fn recompute_all(&mut self, rope: &TextRope, fold_map: Option<&FoldMap>) {
        let n = rope.line_count();
        self.unfolded_counts.clear();
        self.unfolded_counts.resize(n, 1);
        self.effective_counts.clear();
        self.effective_counts.resize(n, 1);

        if self.mode == WrapMode::None {
            self.wrap_offsets.clear();
            let mut total = 0usize;
            for (row, slot) in self.effective_counts.iter_mut().enumerate().take(n) {
                let eff = u32::from(!fold_map.is_some_and(|f| f.is_row_hidden(row)));
                *slot = eff;
                total += eff as usize;
            }
            self.bit = build_fenwick(&self.effective_counts);
            self.total_display_rows = total;
            return;
        }

        self.wrap_offsets.clear();
        self.wrap_offsets.reserve(n);
        let measure = CellTextMeasure::new(f64::from(self.cell_width_px), self.tab_size);
        let max_w = self.effective_budget_px();

        let mut total = 0usize;
        for row in 0..n {
            let line = rope.line_text(row);
            let offsets = compute_line_wrap_offsets(&line, max_w, &measure, self.tab_size);
            let unfolded = (1 + offsets.len()) as u32;
            self.unfolded_counts[row] = unfolded;
            self.wrap_offsets.push(offsets);
            let eff = if fold_map.is_some_and(|f| f.is_row_hidden(row)) {
                0
            } else {
                unfolded
            };
            self.effective_counts[row] = eff;
            total += eff as usize;
        }
        self.bit = build_fenwick(&self.effective_counts);
        self.total_display_rows = total;
    }

    /// Incrementally splice edited lines `old_rows` -> `new_rows` on `rope`.
    pub fn on_edit_lines(
        &mut self,
        rope: &TextRope,
        fold_map: &FoldMap,
        old_rows: Range<usize>,
        new_rows: Range<usize>,
    ) {
        let new_line_count = rope.line_count();
        if self.mode == WrapMode::None
            && old_rows.len() == new_rows.len()
            && self.effective_counts.len() == new_line_count
        {
            for r in new_rows {
                let eff = u32::from(!fold_map.is_row_hidden(r));
                self.set_effective_count(r, eff);
            }
            return;
        }
        if old_rows.len() == new_rows.len() && self.effective_counts.len() == new_line_count {
            let measure = CellTextMeasure::new(f64::from(self.cell_width_px), self.tab_size);
            let max_w = self.effective_budget_px();
            for r in new_rows {
                let offsets = if self.mode == WrapMode::None {
                    SmallVec::new()
                } else {
                    compute_line_wrap_offsets(&rope.line_text(r), max_w, &measure, self.tab_size)
                };
                self.set_line_wrap_offsets(r, offsets, fold_map.is_row_hidden(r));
            }
            return;
        }

        // Line count changed: splice the per-line vectors and rebuild the 1-array Fenwick tree in O(L).
        let old_end = old_rows.end.min(self.unfolded_counts.len());
        let old_start = old_rows.start.min(old_end);
        let measure = CellTextMeasure::new(f64::from(self.cell_width_px), self.tab_size);
        let max_w = self.effective_budget_px();

        let mut inserted_unfolded = Vec::with_capacity(new_rows.len());
        let mut inserted_offsets = Vec::with_capacity(if self.mode == WrapMode::None {
            0
        } else {
            new_rows.len()
        });

        for r in new_rows {
            if self.mode == WrapMode::None {
                inserted_unfolded.push(1u32);
            } else {
                let offsets =
                    compute_line_wrap_offsets(&rope.line_text(r), max_w, &measure, self.tab_size);
                inserted_unfolded.push((1 + offsets.len()) as u32);
                inserted_offsets.push(offsets);
            }
        }

        self.unfolded_counts
            .splice(old_start..old_end, inserted_unfolded);
        if self.mode == WrapMode::None {
            self.wrap_offsets.clear();
        } else if self.wrap_offsets.len() == old_end + (new_line_count - (old_end - old_start)) {
            self.wrap_offsets
                .splice(old_start..old_end, inserted_offsets);
        } else {
            self.wrap_offsets
                .resize(self.unfolded_counts.len(), SmallVec::new());
        }
        self.effective_counts.resize(self.unfolded_counts.len(), 1);
        self.sync_folds(fold_map);
    }

    #[inline]
    fn effective_budget_px(&self) -> f64 {
        match self.mode {
            WrapMode::None => f64::INFINITY,
            WrapMode::SoftWrap => f64::from(self.wrap_width_px).max(f64::from(self.cell_width_px) * 4.0),
            WrapMode::BoundedColumns(cols) => {
                cols.max(1) as f64 * f64::from(self.cell_width_px)
            }
        }
    }

    /// Convert a `buffer_row` into its starting `display_row` in $O(\log L)$ via Fenwick prefix sum.
    pub fn buffer_row_to_display_row(&self, buffer_row: usize) -> usize {
        let clamped = buffer_row.min(self.effective_counts.len());
        fenwick_prefix_sum(&self.bit, clamped)
    }

    /// Convert a `display_row` into `(buffer_row, sub_row)` in $O(\log L)$ via Fenwick binary lifting.
    /// Automatically skips `0`-height folded lines.
    pub fn display_row_to_buffer_row(&self, display_row: usize) -> (usize, usize) {
        let n = self.effective_counts.len();
        if n == 0 {
            return (0, 0);
        }
        if self.total_display_rows == 0 {
            return (0, 0);
        }
        let target = display_row.min(self.total_display_rows - 1) as u32;

        // Binary lifting over 1-indexed Fenwick tree: find largest `idx` in `0..n`
        // whose prefix sum `P(idx) <= target`.
        let mut idx = 0usize;
        let mut acc = 0u32;
        let mut step = (n.next_power_of_two()) >> 1;
        if step == 0 {
            step = 1;
        }
        // Ensure `step` covers highest power of two <= n.
        let mut bit_mask = 1usize;
        while bit_mask <= n / 2 {
            bit_mask <<= 1;
        }
        let _ = step;
        let mut k = bit_mask;
        while k > 0 {
            let next = idx + k;
            if next <= n && acc + self.bit[next] <= target {
                idx = next;
                acc += self.bit[next];
            }
            k >>= 1;
        }
        let buffer_row = idx.min(n - 1);
        let sub_row = (target - acc) as usize;
        (buffer_row, sub_row)
    }
}

/// $O(N)$ linear-time Fenwick tree construction (`bit` is 1-indexed of length `counts.len() + 1`).
fn build_fenwick(counts: &[u32]) -> Vec<u32> {
    let n = counts.len();
    let mut bit = vec![0u32; n + 1];
    for (i, &c) in counts.iter().enumerate() {
        let idx = i + 1;
        bit[idx] = bit[idx].wrapping_add(c);
        let parent = idx + idx.isolate_lowest_one();
        if parent <= n {
            bit[parent] = bit[parent].wrapping_add(bit[idx]);
        }
    }
    bit
}

#[inline]
fn fenwick_add(bit: &mut [u32], zero_based_idx: usize, delta: i64) {
    let n = bit.len().saturating_sub(1);
    let mut idx = zero_based_idx + 1;
    while idx <= n {
        bit[idx] = (i64::from(bit[idx]) + delta) as u32;
        idx += idx.isolate_lowest_one();
    }
}

/// Sum of `counts[0..end_exclusive]` in $O(\log N)$.
#[inline]
fn fenwick_prefix_sum(bit: &[u32], end_exclusive: usize) -> usize {
    let mut idx = end_exclusive.min(bit.len().saturating_sub(1));
    let mut sum = 0usize;
    while idx > 0 {
        sum += bit[idx] as usize;
        idx &= idx - 1;
    }
    sum
}
