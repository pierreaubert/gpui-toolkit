//! Multi-cursor selection model (`SelectionSet`), rectangular column selection,
//! grapheme-cluster stepping (`unicode_segmentation::GraphemeCursor`), word and
//! subword (`camelCase` / `snake_case`) navigation, smart `Home`/`End`, and
//! RTL-aware visual caret movement (`gpui_pretext::bidi`).

use super::rope::{TextPoint, TextRope};
use smallvec::SmallVec;
use std::ops::Range;
use unicode_segmentation::GraphemeCursor;

/// Single selection or caret (`anchor == head`) in UTF-8 buffer byte offsets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EditorSelection {
    /// Fixed anchor byte offset where selection started.
    pub anchor: usize,
    /// Moving head (active caret) byte offset.
    pub head: usize,
    /// Sticky horizontal pixel target preserved across vertical Up/Down moves.
    pub goal_x: Option<f32>,
}

impl Default for EditorSelection {
    #[inline]
    fn default() -> Self {
        Self::caret(0)
    }
}

impl EditorSelection {
    /// Create a collapsed caret at `offset`.
    #[inline]
    pub const fn caret(offset: usize) -> Self {
        Self {
            anchor: offset,
            head: offset,
            goal_x: None,
        }
    }

    /// Create a selection spanning `anchor -> head`.
    #[inline]
    pub const fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            goal_x: None,
        }
    }

    /// Return a copy with `goal_x` set.
    #[inline]
    pub const fn with_goal_x(mut self, goal_x: Option<f32>) -> Self {
        self.goal_x = goal_x;
        self
    }

    /// Minimum byte offset (`min(anchor, head)`).
    #[inline]
    pub fn start(&self) -> usize {
        self.anchor.min(self.head)
    }

    /// Maximum byte offset (`max(anchor, head)`).
    #[inline]
    pub fn end(&self) -> usize {
        self.anchor.max(self.head)
    }

    /// Half-open byte range `start()..end()`.
    #[inline]
    pub fn range(&self) -> Range<usize> {
        self.start()..self.end()
    }

    /// True when `anchor == head`.
    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// True when `head < anchor`.
    #[inline]
    pub const fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }
}

/// Non-empty, sorted, non-overlapping collection of [`EditorSelection`]s.
#[derive(Debug, Clone, PartialEq)]
pub struct SelectionSet {
    selections: SmallVec<[EditorSelection; 2]>,
    primary_index: usize,
}

impl Default for SelectionSet {
    #[inline]
    fn default() -> Self {
        Self::caret(0)
    }
}

impl<'a> IntoIterator for &'a SelectionSet {
    type Item = &'a EditorSelection;
    type IntoIter = std::slice::Iter<'a, EditorSelection>;

    #[inline]
    fn into_iter(self) -> Self::IntoIter {
        self.selections.iter()
    }
}

impl SelectionSet {
    /// Construct a `SelectionSet` with a single collapsed caret at `offset`.
    #[inline]
    pub fn caret(offset: usize) -> Self {
        Self::single(EditorSelection::caret(offset))
    }

    /// Construct a `SelectionSet` with a single selection.
    #[inline]
    pub fn single(selection: EditorSelection) -> Self {
        let mut selections = SmallVec::new();
        selections.push(selection);
        Self {
            selections,
            primary_index: 0,
        }
    }

    /// Build a normalized `SelectionSet` from an iterator of selections and `primary_index`.
    pub fn from_selections(
        iter: impl IntoIterator<Item = EditorSelection>,
        primary_index: usize,
    ) -> Self {
        let mut selections: SmallVec<[EditorSelection; 2]> = iter.into_iter().collect();
        if selections.is_empty() {
            selections.push(EditorSelection::caret(0));
        }
        let clamped_primary = primary_index.min(selections.len() - 1);
        let mut set = Self {
            selections,
            primary_index: clamped_primary,
        };
        set.normalize();
        set
    }

    /// Number of active cursors/selections (`>= 1`).
    #[inline]
    pub fn len(&self) -> usize {
        self.selections.len()
    }

    /// Always `false` since a `SelectionSet` retains at least one primary cursor.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.selections.is_empty()
    }

    /// True when two or more cursors are active.
    #[inline]
    pub fn is_multi_cursor(&self) -> bool {
        self.selections.len() > 1
    }

    /// Index of the primary selection within [`Self::as_slice`].
    #[inline]
    pub const fn primary_index(&self) -> usize {
        self.primary_index
    }

    /// Primary [`EditorSelection`].
    #[inline]
    pub fn primary(&self) -> EditorSelection {
        self.selections[self.primary_index]
    }

    /// Slice of all sorted, non-overlapping selections.
    #[inline]
    pub fn as_slice(&self) -> &[EditorSelection] {
        &self.selections
    }

    /// Iterator over all selections in ascending byte order.
    #[inline]
    pub fn iter(&self) -> std::slice::Iter<'_, EditorSelection> {
        self.selections.iter()
    }

    /// Clamp all offsets into `rope` and snap to valid grapheme boundaries, then normalize.
    pub fn clamp_to_rope(&mut self, rope: &TextRope) {
        for sel in &mut self.selections {
            sel.anchor = snap_to_grapheme_boundary(rope, sel.anchor);
            sel.head = snap_to_grapheme_boundary(rope, sel.head);
        }
        self.normalize();
    }

    /// Sort selections and merge any overlapping or duplicate selections while
    /// tracking `primary_index`.
    pub fn normalize(&mut self) {
        if self.selections.is_empty() {
            self.selections.push(EditorSelection::caret(0));
            self.primary_index = 0;
            return;
        }
        if self.selections.len() == 1 {
            self.primary_index = 0;
            return;
        }

        let mut tagged: SmallVec<[(EditorSelection, bool); 4]> = self
            .selections
            .iter()
            .copied()
            .enumerate()
            .map(|(i, s)| (s, i == self.primary_index))
            .collect();

        tagged.sort_by_key(|(s, _)| (s.start(), s.end()));

        let mut merged = SmallVec::<[EditorSelection; 2]>::with_capacity(tagged.len());
        let mut new_primary = 0usize;

        for (sel, is_prim) in tagged {
            if let Some(prev) = merged.last_mut() {
                let should_merge = if prev.is_empty() && sel.is_empty() {
                    prev.start() == sel.start()
                } else if prev.is_empty() || sel.is_empty() {
                    // A caret inside or touching a non-empty selection merges into it.
                    sel.start() <= prev.end()
                } else {
                    // Two non-empty selections merge if they overlap or touch (`a.end >= b.start`).
                    sel.start() <= prev.end()
                };

                if should_merge {
                    let start = prev.start().min(sel.start());
                    let end = prev.end().max(sel.end());
                    let reversed = if is_prim {
                        sel.is_reversed()
                    } else {
                        prev.is_reversed()
                    };
                    let goal_x = if is_prim { sel.goal_x } else { prev.goal_x };
                    *prev = if reversed {
                        EditorSelection::new(end, start).with_goal_x(goal_x)
                    } else {
                        EditorSelection::new(start, end).with_goal_x(goal_x)
                    };
                    if is_prim {
                        new_primary = merged.len() - 1;
                    }
                    continue;
                }
            }
            if is_prim {
                new_primary = merged.len();
            }
            merged.push(sel);
        }

        self.selections = merged;
        self.primary_index = new_primary.min(self.selections.len() - 1);
    }

    /// Transform every cursor in place via `f` and re-normalize.
    pub fn map_selections(&mut self, mut f: impl FnMut(EditorSelection) -> EditorSelection) {
        for sel in &mut self.selections {
            *sel = f(*sel);
        }
        self.normalize();
    }

    /// `Escape`: collapse multi-cursor set down to the primary selection.
    pub fn collapse_to_primary(&mut self) {
        let primary = self.primary();
        self.selections.clear();
        self.selections.push(primary);
        self.primary_index = 0;
    }

    /// `Alt+Click`: add a secondary/primary caret at `offset` (or remove an existing
    /// secondary caret if clicked directly on it when multiple cursors exist).
    pub fn add_cursor_at(&mut self, offset: usize) {
        if self.selections.len() > 1
            && let Some(idx) = self
                .selections
                .iter()
                .position(|s| s.is_empty() && s.head == offset)
        {
            self.selections.remove(idx);
            if self.primary_index >= self.selections.len() {
                self.primary_index = self.selections.len() - 1;
            } else if idx < self.primary_index {
                self.primary_index -= 1;
            }
            return;
        }
        self.selections.push(EditorSelection::caret(offset));
        self.primary_index = self.selections.len() - 1;
        self.normalize();
    }

    /// `Ctrl+Alt+Up/Down` / `Cmd+Alt+Up/Down`: clone a cursor vertically by `delta_rows`
    /// (`-1` = above topmost cursor, `+1` = below bottommost cursor), preserving the
    /// origin cursor's char column across shorter intermediate lines.
    pub fn add_cursor_vertical(&mut self, rope: &TextRope, delta_rows: isize) {
        if delta_rows == 0 {
            return;
        }
        let (origin_sel, edge_sel) = if delta_rows < 0 {
            (
                self.selections[self.selections.len() - 1],
                self.selections[0],
            )
        } else {
            (
                self.selections[0],
                self.selections[self.selections.len() - 1],
            )
        };
        let origin_pt = rope.byte_to_point(origin_sel.head);
        let origin_line = rope.line_text(origin_pt.row);
        let char_col = origin_line[..origin_pt.column.min(origin_line.len())]
            .chars()
            .count();

        let edge_pt = rope.byte_to_point(edge_sel.head);
        let target_row_isize = edge_pt.row as isize + delta_rows;
        if target_row_isize < 0 || target_row_isize >= rope.line_count() as isize {
            return;
        }
        let target_row = target_row_isize as usize;
        let target_offset = byte_for_char_column_on_row(rope, target_row, char_col);
        self.selections.push(EditorSelection::caret(target_offset));
        self.primary_index = self.selections.len() - 1;
        self.normalize();
    }

    /// `Cmd/Ctrl+D`: if the primary cursor is empty, select the word under it;
    /// otherwise add the next case-exact match of the primary selected text.
    pub fn add_next_occurrence(&mut self, rope: &TextRope) -> bool {
        let primary = self.primary();
        if primary.is_empty() {
            let word_sel = select_word_at(rope, primary.head);
            if word_sel.is_empty() {
                return false;
            }
            self.selections[self.primary_index] = word_sel;
            self.normalize();
            return true;
        }

        let needle = rope.slice_to_string(primary.range());
        if needle.is_empty() {
            return false;
        }
        let haystack = rope.to_string();
        let search_from = self
            .selections
            .last()
            .map_or(primary.end(), EditorSelection::end);

        // Search after last selection first, then wrap around from 0.
        let candidate = find_unselected_occurrence(
            &haystack,
            &needle,
            search_from..haystack.len(),
            &self.selections,
        )
        .or_else(|| {
            find_unselected_occurrence(
                &haystack,
                &needle,
                0..search_from
                    .saturating_add(needle.len() - 1)
                    .min(haystack.len()),
                &self.selections,
            )
        });

        if let Some(range) = candidate {
            let next_sel = if primary.is_reversed() {
                EditorSelection::new(range.end, range.start)
            } else {
                EditorSelection::new(range.start, range.end)
            };
            self.selections.push(next_sel);
            self.primary_index = self.selections.len() - 1;
            self.normalize();
            true
        } else {
            false
        }
    }

    /// Select all non-overlapping occurrences of the primary selection (or word under caret).
    pub fn select_all_occurrences(&mut self, rope: &TextRope) -> usize {
        let mut primary = self.primary();
        if primary.is_empty() {
            primary = select_word_at(rope, primary.head);
            if primary.is_empty() {
                return 0;
            }
        }
        let needle = rope.slice_to_string(primary.range());
        if needle.is_empty() {
            return 0;
        }
        let haystack = rope.to_string();
        let mut next = SmallVec::<[EditorSelection; 2]>::new();
        let mut new_primary = 0usize;
        let mut pos = 0usize;
        while let Some(rel) = haystack[pos..].find(&needle) {
            let start = pos + rel;
            let end = start + needle.len();
            if start == primary.start() {
                new_primary = next.len();
            }
            next.push(EditorSelection::new(start, end));
            pos = end;
        }
        if next.is_empty() {
            return 0;
        }
        self.selections = next;
        self.primary_index = new_primary.min(self.selections.len() - 1);
        self.normalize();
        self.selections.len()
    }

    /// `Alt+Shift+Drag`: build a rectangular column box selection between `anchor_point`
    /// and `head_point` (converting columns via Unicode scalar columns so multi-byte lines align).
    pub fn select_column_box(
        &mut self,
        rope: &TextRope,
        anchor_point: TextPoint,
        head_point: TextPoint,
    ) {
        let anchor_row = anchor_point.row.min(rope.line_count().saturating_sub(1));
        let head_row = head_point.row.min(rope.line_count().saturating_sub(1));

        let anchor_line = rope.line_text(anchor_row);
        let head_line = rope.line_text(head_row);
        let anchor_char_col = anchor_line[..anchor_point.column.min(anchor_line.len())]
            .chars()
            .count();
        let head_char_col = head_line[..head_point.column.min(head_line.len())]
            .chars()
            .count();

        let min_row = anchor_row.min(head_row);
        let max_row = anchor_row.max(head_row);

        let mut next = SmallVec::<[EditorSelection; 2]>::with_capacity(max_row - min_row + 1);
        let mut prim = 0usize;
        for row in min_row..=max_row {
            let a_byte = byte_for_char_column_on_row(rope, row, anchor_char_col);
            let h_byte = byte_for_char_column_on_row(rope, row, head_char_col);
            if row == head_row {
                prim = next.len();
            }
            next.push(EditorSelection::new(a_byte, h_byte));
        }
        self.selections = next;
        self.primary_index = prim;
        self.normalize();
    }
}

fn find_unselected_occurrence(
    haystack: &str,
    needle: &str,
    window: Range<usize>,
    existing: &[EditorSelection],
) -> Option<Range<usize>> {
    if window.start >= window.end || window.end > haystack.len() {
        return None;
    }
    let slice = &haystack[window.clone()];
    let mut local = 0usize;
    while let Some(rel) = slice[local..].find(needle) {
        let start = window.start + local + rel;
        let end = start + needle.len();
        let overlaps = existing
            .iter()
            .any(|s| s.start() < end && s.end() > start || (s.start() == start && s.end() == end));
        if !overlaps {
            return Some(start..end);
        }
        local += rel + needle.len().max(1);
    }
    None
}

fn byte_for_char_column_on_row(rope: &TextRope, row: usize, char_col: usize) -> usize {
    let range = rope.line_byte_range(row);
    let line = rope.line_text(row);
    if line.is_ascii() {
        return range.start + char_col.min(line.len());
    }
    for (idx, (b, _)) in line.char_indices().enumerate() {
        if idx == char_col {
            return range.start + b;
        }
    }
    range.end
}

/// Step backward by one extended grapheme cluster in $O(1)$ local time
/// (ASCII + CRLF fast path, falling back to [`GraphemeCursor`] on a local window).
pub fn prev_grapheme_boundary(rope: &TextRope, offset: usize) -> usize {
    let b = rope.snap_byte_to_char_boundary(offset);
    if b == 0 {
        return 0;
    }
    let (chunk, chunk_start) = rope.chunk_at_byte(b - 1);
    let local = b - chunk_start;
    let raw = chunk.as_bytes();
    if local >= 2 {
        if raw[local - 2] == b'\r' && raw[local - 1] == b'\n' {
            return b - 2;
        }
        if raw[local - 2] < 0x80 && raw[local - 1] < 0x80 && raw[local - 1] != b'\n' {
            return b - 1;
        }
    } else if local == 1 && raw[0] < 0x80 && raw[0] != b'\n' && b == 1 {
        return 0;
    }

    let win_start = rope.snap_byte_to_char_boundary(b.saturating_sub(128));
    let win_end = rope.snap_byte_to_char_boundary((b + 64).min(rope.len()));
    let win = rope.slice_cow(win_start..win_end);
    let mut cursor = GraphemeCursor::new(b - win_start, win.len(), true);
    match cursor.prev_boundary(&win, 0) {
        Ok(Some(rel)) => win_start + rel,
        _ => b.saturating_sub(1),
    }
}

/// Step forward by one extended grapheme cluster in $O(1)$ local time
/// (ASCII + CRLF fast path, falling back to [`GraphemeCursor`] on a local window).
pub fn next_grapheme_boundary(rope: &TextRope, offset: usize) -> usize {
    let len = rope.len();
    let b = rope.snap_byte_to_char_boundary(offset);
    if b >= len {
        return len;
    }
    let (chunk, chunk_start) = rope.chunk_at_byte(b);
    let local = b - chunk_start;
    let raw = chunk.as_bytes();
    if local + 1 < raw.len() {
        if raw[local] == b'\r' && raw[local + 1] == b'\n' {
            return b + 2;
        }
        if raw[local] < 0x80 && raw[local + 1] < 0x80 && raw[local] != b'\r' {
            return b + 1;
        }
    } else if local + 1 == raw.len() && b + 1 == len && raw[local] < 0x80 {
        return len;
    }

    let win_start = rope.snap_byte_to_char_boundary(b.saturating_sub(64));
    let win_end = rope.snap_byte_to_char_boundary((b + 128).min(len));
    let win = rope.slice_cow(win_start..win_end);
    let mut cursor = GraphemeCursor::new(b - win_start, win.len(), true);
    match cursor.next_boundary(&win, 0) {
        Ok(Some(rel)) => win_start + rel,
        _ => len,
    }
}

/// Snap an arbitrary byte offset to the nearest valid grapheme boundary `<= offset`.
pub fn snap_to_grapheme_boundary(rope: &TextRope, offset: usize) -> usize {
    let b = rope.snap_byte_to_char_boundary(offset);
    if b == 0 || b >= rope.len() {
        return b;
    }
    let (chunk, chunk_start) = rope.chunk_at_byte(b);
    let local = b - chunk_start;
    let raw = chunk.as_bytes();
    if local > 0 && local < raw.len() && raw[local - 1] < 0x80 && raw[local] < 0x80 {
        if raw[local - 1] == b'\r' && raw[local] == b'\n' {
            return b - 1;
        }
        return b;
    }
    let win_start = rope.snap_byte_to_char_boundary(b.saturating_sub(128));
    let win_end = rope.snap_byte_to_char_boundary((b + 128).min(rope.len()));
    let win = rope.slice_cow(win_start..win_end);
    let rel = b - win_start;
    let mut cursor = GraphemeCursor::new(rel, win.len(), true);
    if cursor.is_boundary(&win, 0).unwrap_or(true) {
        b
    } else {
        cursor
            .prev_boundary(&win, 0)
            .ok()
            .flatten()
            .map_or(b, |p| win_start + p)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Punctuation,
    Whitespace,
    Newline,
}

#[inline]
fn classify_char(ch: char) -> CharClass {
    if ch == '\n' || ch == '\r' {
        CharClass::Newline
    } else if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

/// Previous word boundary (`Alt+Left` / `Ctrl+Left`).
pub fn prev_word_boundary(rope: &TextRope, offset: usize) -> usize {
    let mut pos = rope.snap_byte_to_char_boundary(offset);
    if pos == 0 {
        return 0;
    }
    let pt = rope.byte_to_point(pos);
    if pt.column == 0 {
        return prev_grapheme_boundary(rope, pos);
    }
    let line_range = rope.line_byte_range(pt.row);
    let line = rope.line_text(pt.row);
    let chars: Vec<(usize, char)> = line[..pt.column].char_indices().collect();
    if chars.is_empty() {
        return line_range.start;
    }
    let mut i = chars.len() - 1;
    while i > 0 && classify_char(chars[i].1) == CharClass::Whitespace {
        i -= 1;
    }
    let target_class = classify_char(chars[i].1);
    while i > 0 && classify_char(chars[i - 1].1) == target_class {
        i -= 1;
    }
    pos = line_range.start + chars[i].0;
    pos
}

/// Next word boundary (`Alt+Right` / `Ctrl+Right`).
pub fn next_word_boundary(rope: &TextRope, offset: usize) -> usize {
    let pos = rope.snap_byte_to_char_boundary(offset);
    if pos >= rope.len() {
        return rope.len();
    }
    let pt = rope.byte_to_point(pos);
    let line_range = rope.line_byte_range(pt.row);
    if pos >= line_range.end {
        return next_grapheme_boundary(rope, pos);
    }
    let line = rope.line_text(pt.row);
    let tail = &line[pt.column..];
    let chars: Vec<(usize, char)> = tail.char_indices().collect();
    if chars.is_empty() {
        return line_range.end;
    }
    let mut i = 0usize;
    while i < chars.len() && classify_char(chars[i].1) == CharClass::Whitespace {
        i += 1;
    }
    if i >= chars.len() {
        return line_range.end;
    }
    let target_class = classify_char(chars[i].1);
    while i < chars.len() && classify_char(chars[i].1) == target_class {
        i += 1;
    }
    if i < chars.len() {
        line_range.start + pt.column + chars[i].0
    } else {
        line_range.end
    }
}

/// Previous subword boundary supporting `camelCase`, `PascalCase`, `HTMLParser`, and `snake_case`.
pub fn prev_subword_boundary(rope: &TextRope, offset: usize) -> usize {
    let pos = rope.snap_byte_to_char_boundary(offset);
    if pos == 0 {
        return 0;
    }
    let pt = rope.byte_to_point(pos);
    if pt.column == 0 {
        return prev_grapheme_boundary(rope, pos);
    }
    let line_range = rope.line_byte_range(pt.row);
    let line = rope.line_text(pt.row);
    let chars: Vec<(usize, char)> = line[..pt.column].char_indices().collect();
    if chars.is_empty() {
        return line_range.start;
    }

    let mut i = chars.len() - 1;
    // Skip leading whitespace and `_` separators immediately left of cursor.
    while i > 0 && (chars[i].1.is_whitespace() || chars[i].1 == '_') {
        i -= 1;
    }
    if chars[i].1.is_whitespace() || chars[i].1 == '_' {
        return line_range.start + chars[i].0;
    }
    if !chars[i].1.is_alphanumeric() {
        while i > 0 && !chars[i - 1].1.is_alphanumeric() && !chars[i - 1].1.is_whitespace() {
            i -= 1;
        }
        return line_range.start + chars[i].0;
    }

    // Alphanumeric subword walk:
    // - lowercase/digit run optionally preceded by ONE uppercase letter (`camel|Case`), OR
    // - uppercase acronym run (`HTML|Parser` stops before `P` or at start of `HTML`).
    if chars[i].1.is_uppercase() {
        while i > 0 && chars[i - 1].1.is_uppercase() {
            i -= 1;
        }
    } else {
        while i > 0 && (chars[i - 1].1.is_lowercase() || chars[i - 1].1.is_ascii_digit()) {
            i -= 1;
        }
        if i > 0 && chars[i - 1].1.is_uppercase() {
            i -= 1;
        }
    }
    line_range.start + chars[i].0
}

/// Next subword boundary supporting `camelCase`, `PascalCase`, `HTMLParser`, and `snake_case`.
pub fn next_subword_boundary(rope: &TextRope, offset: usize) -> usize {
    let pos = rope.snap_byte_to_char_boundary(offset);
    if pos >= rope.len() {
        return rope.len();
    }
    let pt = rope.byte_to_point(pos);
    let line_range = rope.line_byte_range(pt.row);
    if pos >= line_range.end {
        return next_grapheme_boundary(rope, pos);
    }
    let line = rope.line_text(pt.row);
    let chars: Vec<(usize, char)> = line[pt.column..].char_indices().collect();
    if chars.is_empty() {
        return line_range.end;
    }

    let mut i = 0usize;
    while i < chars.len() && (chars[i].1.is_whitespace() || chars[i].1 == '_') {
        i += 1;
    }
    if i >= chars.len() {
        return line_range.end;
    }
    if !chars[i].1.is_alphanumeric() {
        while i < chars.len() && !chars[i].1.is_alphanumeric() && !chars[i].1.is_whitespace() {
            i += 1;
        }
    } else if chars[i].1.is_uppercase() {
        i += 1;
        if i < chars.len() && chars[i].1.is_uppercase() {
            // Acronym run (`HTMLParser` -> stop before `P`, i.e., before Upper followed by Lower).
            while i < chars.len() && chars[i].1.is_uppercase() {
                if i + 1 < chars.len() && chars[i + 1].1.is_lowercase() {
                    break;
                }
                i += 1;
            }
        } else {
            while i < chars.len() && (chars[i].1.is_lowercase() || chars[i].1.is_ascii_digit()) {
                i += 1;
            }
        }
    } else {
        while i < chars.len() && (chars[i].1.is_lowercase() || chars[i].1.is_ascii_digit()) {
            i += 1;
        }
    }

    if i < chars.len() {
        line_range.start + pt.column + chars[i].0
    } else {
        line_range.end
    }
}

/// Smart `Home`: toggles between the line's first non-whitespace byte and column `0`.
pub fn smart_home_offset(rope: &TextRope, offset: usize) -> usize {
    let pt = rope.byte_to_point(offset);
    let range = rope.line_byte_range(pt.row);
    let line = rope.line_text(pt.row);
    let indent_bytes = line
        .char_indices()
        .find(|(_, ch)| !ch.is_whitespace())
        .map_or(line.len(), |(idx, _)| idx);
    let first_non_ws = range.start + indent_bytes;
    if offset == first_non_ws {
        range.start
    } else {
        first_non_ws
    }
}

/// `End`: returns the byte offset at the end of `offset`'s logical line (excluding `\r\n`/`\n`).
pub fn line_end_offset(rope: &TextRope, offset: usize) -> usize {
    let pt = rope.byte_to_point(offset);
    rope.line_byte_range(pt.row).end
}

/// Double-click helper: select the contiguous word (or punctuation/whitespace run) containing `offset`.
pub fn select_word_at(rope: &TextRope, offset: usize) -> EditorSelection {
    let pos = rope.snap_byte_to_char_boundary(offset);
    let pt = rope.byte_to_point(pos);
    let range = rope.line_byte_range(pt.row);
    let line = rope.line_text(pt.row);
    if line.is_empty() {
        return EditorSelection::caret(range.start);
    }

    let chars: Vec<(usize, char)> = line.char_indices().collect();
    // Pick character at `pt.column`, or just before if at line end and before is word.
    let mut pivot = chars
        .partition_point(|(b, _)| *b < pt.column)
        .min(chars.len() - 1);
    if pt.column >= line.len()
        || (classify_char(chars[pivot].1) != CharClass::Word
            && pivot > 0
            && chars[pivot].0 == pt.column
            && classify_char(chars[pivot - 1].1) == CharClass::Word)
    {
        pivot = pivot.saturating_sub(1);
    }

    let class = classify_char(chars[pivot].1);
    let mut left = pivot;
    while left > 0 && classify_char(chars[left - 1].1) == class {
        left -= 1;
    }
    let mut right = pivot + 1;
    while right < chars.len() && classify_char(chars[right].1) == class {
        right += 1;
    }
    let start_b = range.start + chars[left].0;
    let end_b = if right < chars.len() {
        range.start + chars[right].0
    } else {
        range.end
    };
    EditorSelection::new(start_b, end_b)
}

/// Triple-click helper: select the full logical line (including trailing newline if present).
pub fn select_line_at(rope: &TextRope, offset: usize) -> EditorSelection {
    let pt = rope.byte_to_point(offset);
    let full = rope.line_full_byte_range(pt.row);
    EditorSelection::new(full.start, full.end)
}

/// Compute per-grapheme bidi embedding levels for `line` via [`gpui_pretext::bidi`].
/// Returns `None` for pure LTR lines.
pub fn line_bidi_levels(line: &str) -> Option<(Vec<usize>, Vec<i8>)> {
    if line.is_empty() || line.is_ascii() {
        return None;
    }
    let seg_starts: Vec<usize> =
        unicode_segmentation::UnicodeSegmentation::grapheme_indices(line, true)
            .map(|(i, _)| i)
            .collect();
    let levels = gpui_pretext::bidi::compute_segment_levels(line, &seg_starts)?;
    Some((seg_starts, levels))
}

#[inline]
fn is_rtl_at_offset(rope: &TextRope, offset: usize) -> bool {
    let pt = rope.byte_to_point(offset);
    let line = rope.line_text(pt.row);
    let Some((starts, levels)) = line_bidi_levels(&line) else {
        return false;
    };
    if starts.is_empty() {
        return false;
    }
    let idx = starts
        .partition_point(|&s| s <= pt.column)
        .saturating_sub(1)
        .min(levels.len() - 1);
    levels[idx] % 2 != 0
}

/// Visual `Left` caret step: reverses logical direction inside odd-level RTL spans.
pub fn visual_move_left(rope: &TextRope, offset: usize) -> usize {
    if is_rtl_at_offset(rope, offset) {
        next_grapheme_boundary(rope, offset)
    } else {
        prev_grapheme_boundary(rope, offset)
    }
}

/// Visual `Right` caret step: reverses logical direction inside odd-level RTL spans.
pub fn visual_move_right(rope: &TextRope, offset: usize) -> usize {
    if is_rtl_at_offset(rope, offset) {
        prev_grapheme_boundary(rope, offset)
    } else {
        next_grapheme_boundary(rope, offset)
    }
}
