//! Text-editing state with grapheme-cluster cursor semantics.
//!
//! Cursor and selection positions are character indices (the contract
//! with the rest of `input.rs`), but every movement, extension, and
//! deletion lands on extended grapheme cluster boundaries
//! (`unicode_segmentation`): combining sequences, ZWJ emoji, flags, and
//! keycaps move and delete as one unit. Positions handed in from
//! outside (mouse, platform UTF-16 ranges) are snapped down to the
//! nearest grapheme boundary.
//!
//! Movement is logical-order: `move_forward` always advances toward the
//! end of the string. Bidi visual-order movement is an explicit
//! non-goal for this state machine; renderers that shape bidirectional
//! text must map visual directions to logical movement themselves.

use std::cell::Cell;
use std::collections::VecDeque;
use unicode_segmentation::GraphemeCursor;

/// Cached `(char_idx, byte_idx)` anchor for incremental non-ASCII index mapping.
#[derive(Clone, Copy, Default)]
struct IndexAnchor {
    char_idx: usize,
    byte_idx: usize,
    text_len: usize,
    valid: bool,
}

/// An internal point-in-time undo/redo entry.
///
/// `EditState` methods push incremental byte-range `Delta` entries to avoid
/// cloning large buffers on every edit. `Snapshot` is retained only as a
/// fallback for `begin_text_edit()` callers that mutate `text` directly.
#[derive(Clone)]
enum UndoKind {
    Delta {
        byte_start: usize,
        deleted: String,
        inserted: String,
    },
    Snapshot {
        text: String,
    },
}

#[derive(Clone)]
struct UndoEntry {
    kind: UndoKind,
    cursor: usize,
    selection_anchor: Option<usize>,
}

/// Internal editing state for input.
#[derive(Clone, Default)]
pub struct EditState {
    /// Whether currently editing
    pub(super) editing: bool,
    /// Current edit text
    pub(super) text: String,
    /// Text at the start of this edit session (or the last multiline submit),
    /// used to suppress no-op `on_change` commits.
    pub(super) initial_text: String,
    /// Cursor position (character index)
    pub(super) cursor: usize,
    /// Selection anchor (where selection started). If Some, selection is from anchor to cursor.
    pub(super) selection_anchor: Option<usize>,
    /// IME marked (composition) range in character indices, while a
    /// platform input method is composing. Retained across
    /// `replace_and_mark_text_in_range` calls until commit/unmark.
    pub(super) marked_range: Option<(usize, usize)>,
    /// Whether currently dragging to select
    pub(super) is_dragging: bool,
    /// Cursor index right after the previous coalesced single-char insertion.
    /// Consecutive non-whitespace character insertions at this exact cursor
    /// coalesce into a single undo entry.
    coalesce_insert_cursor: Option<usize>,
    /// Previous edit entries. This is intentionally not exposed through Debug:
    /// password inputs may retain their own undo history here.
    undo_stack: VecDeque<UndoEntry>,
    /// Edits reverted by undo that may be restored by redo.
    redo_stack: Vec<UndoEntry>,
    /// Cached char<->byte anchor to avoid repeated O(N) scans on non-ASCII text.
    anchor: Cell<IndexAnchor>,
}

impl std::fmt::Debug for EditState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditState")
            .field("editing", &self.editing)
            .field("text", &"<redacted>")
            .field("text_char_count", &self.text.chars().count())
            .field(
                "initial_text_char_count",
                &self.initial_text.chars().count(),
            )
            .field("cursor", &self.cursor)
            .field("selection_anchor", &self.selection_anchor)
            .field("marked_range", &self.marked_range)
            .field("is_dragging", &self.is_dragging)
            .field("coalesce_insert_cursor", &self.coalesce_insert_cursor)
            .field("undo_depth", &self.undo_stack.len())
            .field("redo_depth", &self.redo_stack.len())
            .finish_non_exhaustive()
    }
}

impl EditState {
    const MAX_UNDO_HISTORY: usize = 200;

    pub(super) fn sync_external_value(&mut self, previous: &str, current: &str) {
        // Preserve uncommitted edits when the parent value did not change.
        // A changed parent value can come from external undo, import, or reset.
        if previous != current && self.editing && self.text != current {
            current.clone_into(&mut self.text);
            current.clone_into(&mut self.initial_text);
            self.invalidate_anchor();
            self.undo_stack.clear();
            self.redo_stack.clear();
            self.cursor = self.cursor.min(self.char_count());
            self.marked_range = None;
            self.coalesce_insert_cursor = None;
            self.clear_selection();
        }
    }

    /// Replace `text` directly and invalidate any cached index anchor so
    /// byte-length-preserving replacements (e.g. `"🔥"` -> `"αβ"`) cannot
    /// leave a stale anchor.
    pub(super) fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.invalidate_anchor();
    }

    #[inline]
    fn get_valid_anchor(&self) -> Option<(usize, usize)> {
        let a = self.anchor.get();
        (a.valid
            && a.text_len == self.text.len()
            && a.byte_idx <= self.text.len()
            && self.text.is_char_boundary(a.byte_idx))
        .then_some((a.char_idx, a.byte_idx))
    }

    #[inline]
    fn set_anchor(&self, char_idx: usize, byte_idx: usize) {
        self.anchor.set(IndexAnchor {
            char_idx,
            byte_idx,
            text_len: self.text.len(),
            valid: true,
        });
    }

    #[inline]
    fn invalidate_anchor(&self) {
        self.anchor.set(IndexAnchor::default());
    }

    #[inline]
    fn char_count(&self) -> usize {
        if self.text.is_ascii() {
            self.text.len()
        } else if let Some((a_char, a_byte)) = self.get_valid_anchor() {
            let total = a_char + self.text[a_byte..].chars().count();
            self.set_anchor(total, self.text.len());
            total
        } else {
            let total = self.text.chars().count();
            self.set_anchor(total, self.text.len());
            total
        }
    }

    fn snapshot_entry(&self) -> UndoEntry {
        UndoEntry {
            kind: UndoKind::Snapshot {
                text: self.text.clone(),
            },
            cursor: self.cursor,
            selection_anchor: self.selection_anchor,
        }
    }

    /// Start a single undoable text mutation for external callers that mutate
    /// `self.text` directly. Cursor-only operations must not call this.
    pub(super) fn begin_text_edit(&mut self) {
        self.coalesce_insert_cursor = None;
        self.invalidate_anchor();
        self.push_undo_snapshot();
    }

    fn push_undo_snapshot(&mut self) {
        if self.undo_stack.len() == Self::MAX_UNDO_HISTORY {
            // Recycle the evicted entry's allocation in O(1) via VecDeque.
            if let Some(mut entry) = self.undo_stack.pop_front() {
                entry.cursor = self.cursor;
                entry.selection_anchor = self.selection_anchor;
                match &mut entry.kind {
                    UndoKind::Snapshot { text } => {
                        text.clear();
                        text.push_str(&self.text);
                    }
                    UndoKind::Delta { deleted, .. } => {
                        let mut buf = std::mem::take(deleted);
                        buf.clear();
                        buf.push_str(&self.text);
                        entry.kind = UndoKind::Snapshot { text: buf };
                    }
                }
                self.undo_stack.push_back(entry);
            }
        } else {
            self.undo_stack.push_back(self.snapshot_entry());
        }
        self.redo_stack.clear();
    }

    fn push_undo_delta(
        &mut self,
        byte_start: usize,
        deleted: &str,
        inserted: &str,
        cursor: usize,
        selection_anchor: Option<usize>,
    ) {
        if self.undo_stack.len() == Self::MAX_UNDO_HISTORY {
            // Recycle the evicted delta buffers in O(1) via VecDeque so warmed
            // edit cycles perform zero heap allocations.
            if let Some(mut entry) = self.undo_stack.pop_front() {
                entry.cursor = cursor;
                entry.selection_anchor = selection_anchor;
                match &mut entry.kind {
                    UndoKind::Delta {
                        byte_start: bs,
                        deleted: del,
                        inserted: ins,
                    } => {
                        *bs = byte_start;
                        del.clear();
                        del.push_str(deleted);
                        ins.clear();
                        ins.push_str(inserted);
                    }
                    UndoKind::Snapshot { text } => {
                        let mut del = std::mem::take(text);
                        del.clear();
                        del.push_str(deleted);
                        entry.kind = UndoKind::Delta {
                            byte_start,
                            deleted: del,
                            inserted: inserted.to_string(),
                        };
                    }
                }
                self.undo_stack.push_back(entry);
            }
        } else {
            self.undo_stack.push_back(UndoEntry {
                kind: UndoKind::Delta {
                    byte_start,
                    deleted: deleted.to_string(),
                    inserted: inserted.to_string(),
                },
                cursor,
                selection_anchor,
            });
        }
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.pop_back() else {
            return false;
        };
        let current_cursor = self.cursor;
        let current_selection = self.selection_anchor;
        match entry.kind {
            UndoKind::Delta {
                byte_start,
                deleted,
                inserted,
            } => {
                let end = byte_start + inserted.len();
                if byte_start <= self.text.len()
                    && end <= self.text.len()
                    && self.text.is_char_boundary(byte_start)
                    && self.text.is_char_boundary(end)
                {
                    self.text.replace_range(byte_start..end, &deleted);
                }
                self.redo_stack.push(UndoEntry {
                    kind: UndoKind::Delta {
                        byte_start,
                        deleted,
                        inserted,
                    },
                    cursor: current_cursor,
                    selection_anchor: current_selection,
                });
            }
            UndoKind::Snapshot { text } => {
                let current_text = std::mem::replace(&mut self.text, text);
                self.redo_stack.push(UndoEntry {
                    kind: UndoKind::Snapshot { text: current_text },
                    cursor: current_cursor,
                    selection_anchor: current_selection,
                });
            }
        }
        self.cursor = entry.cursor;
        self.selection_anchor = entry.selection_anchor;
        self.marked_range = None;
        self.is_dragging = false;
        self.coalesce_insert_cursor = None;
        self.invalidate_anchor();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.redo_stack.pop() else {
            return false;
        };
        let current_cursor = self.cursor;
        let current_selection = self.selection_anchor;
        if self.undo_stack.len() == Self::MAX_UNDO_HISTORY {
            let _ = self.undo_stack.pop_front();
        }
        match entry.kind {
            UndoKind::Delta {
                byte_start,
                deleted,
                inserted,
            } => {
                let end = byte_start + deleted.len();
                if byte_start <= self.text.len()
                    && end <= self.text.len()
                    && self.text.is_char_boundary(byte_start)
                    && self.text.is_char_boundary(end)
                {
                    self.text.replace_range(byte_start..end, &inserted);
                }
                self.undo_stack.push_back(UndoEntry {
                    kind: UndoKind::Delta {
                        byte_start,
                        deleted,
                        inserted,
                    },
                    cursor: current_cursor,
                    selection_anchor: current_selection,
                });
            }
            UndoKind::Snapshot { text } => {
                let current_text = std::mem::replace(&mut self.text, text);
                self.undo_stack.push_back(UndoEntry {
                    kind: UndoKind::Snapshot { text: current_text },
                    cursor: current_cursor,
                    selection_anchor: current_selection,
                });
            }
        }
        self.cursor = entry.cursor;
        self.selection_anchor = entry.selection_anchor;
        self.marked_range = None;
        self.is_dragging = false;
        self.coalesce_insert_cursor = None;
        self.invalidate_anchor();
        true
    }

    /// End an edit and return its raw value to the caller. The edit buffer and
    /// history are cleared immediately so a password is not retained in the
    /// thread-local widget state after focus leaves the field.
    pub(super) fn finish_edit(&mut self) -> String {
        self.initial_text.clear();
        self.editing = false;
        self.marked_range = None;
        self.clear_selection();
        self.is_dragging = false;
        self.coalesce_insert_cursor = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.cursor = 0;
        self.invalidate_anchor();
        std::mem::take(&mut self.text)
    }

    /// Discard an uncommitted edit without retaining its raw text or history.
    pub(super) fn abandon_edit(&mut self) {
        self.initial_text.clear();
        self.editing = false;
        self.marked_range = None;
        self.clear_selection();
        self.is_dragging = false;
        self.coalesce_insert_cursor = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.cursor = 0;
        self.invalidate_anchor();
        self.text.clear();
    }
    pub fn new(value: &str) -> Self {
        let len = if value.is_ascii() {
            value.len()
        } else {
            value.chars().count()
        };
        Self {
            editing: true,
            text: value.to_string(),
            initial_text: value.to_string(),
            cursor: len,
            selection_anchor: Some(0), // Select all by default
            marked_range: None,
            is_dragging: false,
            coalesce_insert_cursor: None,
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            anchor: Cell::new(IndexAnchor {
                char_idx: len,
                byte_idx: value.len(),
                text_len: value.len(),
                valid: true,
            }),
        }
    }

    /// Convert a character index to `(clamped_char_idx, byte_idx)`.
    #[inline]
    fn char_index_to_clamped_char_and_byte(&self, char_idx: usize) -> (usize, usize) {
        if self.text.is_ascii() {
            let c = char_idx.min(self.text.len());
            return (c, c);
        }
        if char_idx == 0 {
            return (0, 0);
        }
        if let Some((a_char, a_byte)) = self.get_valid_anchor() {
            if char_idx == a_char {
                return (a_char, a_byte);
            }
            if char_idx > a_char {
                let target = char_idx - a_char;
                let mut stepped = 0usize;
                for (rel_byte, _) in self.text[a_byte..].char_indices() {
                    if stepped == target {
                        let byte_idx = a_byte + rel_byte;
                        self.set_anchor(char_idx, byte_idx);
                        return (char_idx, byte_idx);
                    }
                    stepped += 1;
                }
                let total = a_char + stepped;
                self.set_anchor(total, self.text.len());
                return (total, self.text.len());
            }
            let back_steps = a_char - char_idx;
            if back_steps <= char_idx {
                let mut cur_char = a_char;
                for (byte_idx, _) in self.text[..a_byte].char_indices().rev() {
                    cur_char -= 1;
                    if cur_char == char_idx {
                        self.set_anchor(char_idx, byte_idx);
                        return (char_idx, byte_idx);
                    }
                }
                self.set_anchor(0, 0);
                return (0, 0);
            }
        }
        let mut count = 0usize;
        for (byte_idx, _) in self.text.char_indices() {
            if count == char_idx {
                self.set_anchor(char_idx, byte_idx);
                return (char_idx, byte_idx);
            }
            count += 1;
        }
        self.set_anchor(count, self.text.len());
        (count, self.text.len())
    }

    /// Convert a character index to the byte index of the start of that character.
    /// Returns `self.text.len()` if `char_idx` is past the end of the text.
    #[inline]
    fn char_index_to_byte(&self, char_idx: usize) -> usize {
        self.char_index_to_clamped_char_and_byte(char_idx).1
    }

    /// Convert a byte index to a character index.
    #[inline]
    fn byte_to_char_index(&self, byte_idx: usize) -> usize {
        let clamped = byte_idx.min(self.text.len());
        if self.text.is_ascii() {
            return clamped;
        }
        if clamped == 0 {
            return 0;
        }
        if let Some((a_char, a_byte)) = self.get_valid_anchor() {
            if clamped == a_byte {
                return a_char;
            }
            let res = if clamped > a_byte {
                a_char + self.text[a_byte..clamped].chars().count()
            } else if a_byte - clamped <= clamped {
                a_char - self.text[clamped..a_byte].chars().count()
            } else {
                self.text[..clamped].chars().count()
            };
            if self.text.is_char_boundary(clamped) {
                self.set_anchor(res, clamped);
            }
            return res;
        }
        let res = self.text[..clamped].chars().count();
        if self.text.is_char_boundary(clamped) {
            self.set_anchor(res, clamped);
        }
        res
    }

    /// Start of the grapheme cluster at or before `char_idx`.
    ///
    /// Uses O(1) ASCII fast-path (handling CRLF) and local `GraphemeCursor`
    /// boundary stepping for Unicode.
    pub(super) fn snap_to_grapheme(&self, char_idx: usize) -> usize {
        if self.text.is_ascii() {
            let bytes = self.text.as_bytes();
            let b = char_idx.min(bytes.len());
            if b > 0 && b < bytes.len() && bytes[b - 1] == b'\r' && bytes[b] == b'\n' {
                return b - 1;
            }
            return b;
        }
        let (clamped_char, byte) = self.char_index_to_clamped_char_and_byte(char_idx);
        if byte == 0 || byte >= self.text.len() {
            return clamped_char;
        }
        let mut gc = GraphemeCursor::new(byte, self.text.len(), true);
        if gc.is_boundary(&self.text, 0).unwrap_or(true) {
            clamped_char
        } else {
            let start_byte = gc.prev_boundary(&self.text, 0).ok().flatten().unwrap_or(0);
            clamped_char - self.text[start_byte..byte].chars().count()
        }
    }

    /// Step to the next extended grapheme cluster boundary, returning `(start_char_idx, new_char_idx, start_byte, next_byte)`.
    fn step_next_grapheme(&self, char_idx: usize) -> (usize, usize, usize, usize) {
        if self.text.is_ascii() {
            let bytes = self.text.as_bytes();
            let b = char_idx.min(bytes.len());
            if b >= bytes.len() {
                return (bytes.len(), bytes.len(), bytes.len(), bytes.len());
            }
            let next = if bytes[b] == b'\r' && b + 1 < bytes.len() && bytes[b + 1] == b'\n' {
                b + 2
            } else {
                b + 1
            };
            return (b, next, b, next);
        }
        let (clamped_char, byte) = self.char_index_to_clamped_char_and_byte(char_idx);
        if byte >= self.text.len() {
            return (clamped_char, clamped_char, byte, byte);
        }
        let mut gc = GraphemeCursor::new(byte, self.text.len(), true);
        let next_byte = gc
            .next_boundary(&self.text, 0)
            .ok()
            .flatten()
            .unwrap_or(self.text.len());
        let delta_chars = self.text[byte..next_byte].chars().count();
        (clamped_char, clamped_char + delta_chars, byte, next_byte)
    }

    /// Step to the previous extended grapheme cluster boundary, returning `(new_char_idx, prev_byte, end_byte)`.
    fn step_prev_grapheme(&self, char_idx: usize) -> (usize, usize, usize) {
        if self.text.is_ascii() {
            let bytes = self.text.as_bytes();
            let b = char_idx.min(bytes.len());
            if b == 0 {
                return (0, 0, 0);
            }
            let prev = if b >= 2 && bytes[b - 2] == b'\r' && bytes[b - 1] == b'\n' {
                b - 2
            } else {
                b - 1
            };
            return (prev, prev, b);
        }
        let (clamped_char, byte) = self.char_index_to_clamped_char_and_byte(char_idx);
        if byte == 0 {
            return (0, 0, 0);
        }
        let mut gc = GraphemeCursor::new(byte, self.text.len(), true);
        let prev_byte = gc.prev_boundary(&self.text, 0).ok().flatten().unwrap_or(0);
        let delta_chars = self.text[prev_byte..byte].chars().count();
        (clamped_char - delta_chars, prev_byte, byte)
    }

    /// Character index one grapheme cluster after `char_idx`.
    fn next_grapheme(&self, char_idx: usize) -> usize {
        self.step_next_grapheme(char_idx).1
    }

    /// Character index one grapheme cluster before `char_idx`.
    fn prev_grapheme(&self, char_idx: usize) -> usize {
        self.step_prev_grapheme(char_idx).0
    }

    /// Set the IME marked (composition) range, clamped and grapheme-snapped.
    pub(super) fn set_marked_range(&mut self, range: Option<(usize, usize)>) {
        self.marked_range = range.map(|(start, end)| {
            let start = self.snap_to_grapheme(start);
            let end = self.snap_to_grapheme(end).max(start);
            (start, end)
        });
    }

    /// Return the character immediately before `byte_pos`, along with its starting byte index.
    fn char_before_byte(&self, byte_pos: usize) -> Option<(usize, char)> {
        if byte_pos == 0 {
            return None;
        }
        let prev_byte = self.text.floor_char_boundary(byte_pos - 1);
        self.text[prev_byte..]
            .chars()
            .next()
            .map(|c| (prev_byte, c))
    }

    /// Return the character immediately at/after `byte_pos`, along with the byte index just after it.
    fn char_after_byte(&self, byte_pos: usize) -> Option<(usize, char)> {
        if byte_pos >= self.text.len() {
            return None;
        }
        self.text[byte_pos..].chars().next().map(|c| {
            let next_byte = byte_pos + c.len_utf8();
            (next_byte, c)
        })
    }

    /// Check if there's any selection
    #[allow(dead_code)]
    pub fn has_selection(&self) -> bool {
        if let Some(anchor) = self.selection_anchor {
            anchor != self.cursor
        } else {
            false
        }
    }

    /// Get selection range (start, end) where start <= end
    pub fn selection_range(&self) -> Option<(usize, usize)> {
        self.selection_anchor.map(|anchor| {
            let start = anchor.min(self.cursor);
            let end = anchor.max(self.cursor);
            (start, end)
        })
    }

    /// Check if all text is selected
    #[allow(dead_code)]
    pub fn is_all_selected(&self) -> bool {
        if let Some((start, end)) = self.selection_range() {
            start == 0 && end == self.char_count()
        } else {
            false
        }
    }

    /// Get the currently selected text
    pub fn get_selected_text(&self) -> Option<String> {
        if let Some((start, end)) = self.selection_range()
            && start != end
        {
            let start_byte = self.char_index_to_byte(start);
            let end_byte = self.char_index_to_byte(end);
            return Some(self.text[start_byte..end_byte].to_string());
        }
        None
    }

    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
    }

    pub fn move_to_start(&mut self) {
        self.coalesce_insert_cursor = None;
        self.cursor = 0;
        self.clear_selection();
    }

    pub fn move_to_end(&mut self) {
        self.coalesce_insert_cursor = None;
        self.cursor = self.char_count();
        self.clear_selection();
    }

    pub fn move_forward(&mut self) {
        self.coalesce_insert_cursor = None;
        self.cursor = self.next_grapheme(self.cursor);
        self.clear_selection();
    }

    pub fn move_backward(&mut self) {
        self.coalesce_insert_cursor = None;
        self.cursor = self.prev_grapheme(self.cursor);
        self.clear_selection();
    }

    pub fn select_all(&mut self) {
        self.coalesce_insert_cursor = None;
        self.selection_anchor = Some(0);
        self.cursor = self.char_count();
    }

    pub fn kill_to_end(&mut self) {
        self.coalesce_insert_cursor = None;
        let (clamped_cursor, byte_pos) = self.char_index_to_clamped_char_and_byte(self.cursor);
        let prev_cursor = self.cursor;
        let prev_sel = self.selection_anchor;
        self.record_delta_range(byte_pos, self.text.len(), "", prev_cursor, prev_sel);
        self.text.truncate(byte_pos);
        self.set_anchor(clamped_cursor, byte_pos);
        self.clear_selection();
    }

    pub fn kill_to_start(&mut self) {
        self.coalesce_insert_cursor = None;
        let byte_pos = self.char_index_to_byte(self.cursor);
        let prev_cursor = self.cursor;
        let prev_sel = self.selection_anchor;
        self.record_delta_range(0, byte_pos, "", prev_cursor, prev_sel);
        self.text.replace_range(0..byte_pos, "");
        self.cursor = 0;
        self.set_anchor(0, 0);
        self.clear_selection();
    }

    pub fn kill_word_backward(&mut self) {
        if self.cursor == 0 {
            return;
        }
        self.coalesce_insert_cursor = None;
        let new_pos = self.word_start_backward();
        let start_byte = self.char_index_to_byte(new_pos);
        let end_byte = self.char_index_to_byte(self.cursor);
        let prev_cursor = self.cursor;
        let prev_sel = self.selection_anchor;
        self.record_delta_range(start_byte, end_byte, "", prev_cursor, prev_sel);
        self.text.replace_range(start_byte..end_byte, "");
        self.cursor = new_pos;
        self.set_anchor(new_pos, start_byte);
        self.clear_selection();
    }

    pub fn kill_word_forward(&mut self) {
        self.coalesce_insert_cursor = None;
        let new_pos = self.word_end_forward();
        let (clamped_cursor, start_byte) = self.char_index_to_clamped_char_and_byte(self.cursor);
        let end_byte = self.char_index_to_byte(new_pos);
        let prev_cursor = self.cursor;
        let prev_sel = self.selection_anchor;
        self.record_delta_range(start_byte, end_byte, "", prev_cursor, prev_sel);
        self.text.replace_range(start_byte..end_byte, "");
        self.set_anchor(clamped_cursor, start_byte);
        self.clear_selection();
    }

    pub fn word_start_backward(&self) -> usize {
        let (mut char_pos, mut byte_pos) = self.char_index_to_clamped_char_and_byte(self.cursor);

        // Skip trailing whitespace
        while let Some((prev_byte, ch)) = self.char_before_byte(byte_pos) {
            if !ch.is_whitespace() {
                break;
            }
            byte_pos = prev_byte;
            char_pos -= 1;
        }
        // Skip word characters
        while let Some((prev_byte, ch)) = self.char_before_byte(byte_pos) {
            if ch.is_whitespace() {
                break;
            }
            byte_pos = prev_byte;
            char_pos -= 1;
        }
        char_pos
    }

    pub fn word_end_forward(&self) -> usize {
        let (mut char_pos, mut byte_pos) = self.char_index_to_clamped_char_and_byte(self.cursor);

        // Skip leading whitespace
        while let Some((next_byte, ch)) = self.char_after_byte(byte_pos) {
            if !ch.is_whitespace() {
                break;
            }
            byte_pos = next_byte;
            char_pos += 1;
        }
        // Skip word characters
        while let Some((next_byte, ch)) = self.char_after_byte(byte_pos) {
            if ch.is_whitespace() {
                break;
            }
            byte_pos = next_byte;
            char_pos += 1;
        }
        char_pos
    }

    pub fn move_word_backward(&mut self) {
        self.coalesce_insert_cursor = None;
        self.cursor = self.word_start_backward();
        self.clear_selection();
    }

    pub fn move_word_forward(&mut self) {
        self.coalesce_insert_cursor = None;
        self.cursor = self.word_end_forward();
        self.clear_selection();
    }

    pub fn extend_selection_to(&mut self, new_cursor: usize) {
        self.coalesce_insert_cursor = None;
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor);
        }
        self.cursor = self.snap_to_grapheme(new_cursor);
    }

    pub fn extend_backward(&mut self) {
        let new = self.prev_grapheme(self.cursor);
        self.extend_selection_to(new);
    }

    pub fn extend_forward(&mut self) {
        let new = self.next_grapheme(self.cursor);
        self.extend_selection_to(new);
    }

    pub fn extend_to_start(&mut self) {
        self.extend_selection_to(0);
    }

    pub fn extend_to_end(&mut self) {
        self.extend_selection_to(self.char_count());
    }

    pub fn extend_word_backward(&mut self) {
        let new = self.word_start_backward();
        self.extend_selection_to(new);
    }

    pub fn extend_word_forward(&mut self) {
        let new = self.word_end_forward();
        self.extend_selection_to(new);
    }

    /// Record a byte-range replacement delta in `undo_stack` before mutating `self.text`.
    fn record_delta_range(
        &mut self,
        start_byte: usize,
        end_byte: usize,
        inserted: &str,
        prev_cursor: usize,
        prev_selection: Option<usize>,
    ) {
        let len = self.text.len();
        let s = start_byte.min(len);
        let e = end_byte.min(len).max(s);
        if self.undo_stack.len() == Self::MAX_UNDO_HISTORY {
            if let Some(mut entry) = self.undo_stack.pop_front() {
                entry.cursor = prev_cursor;
                entry.selection_anchor = prev_selection;
                match &mut entry.kind {
                    UndoKind::Delta {
                        byte_start: bs,
                        deleted: del,
                        inserted: ins,
                    } => {
                        *bs = s;
                        del.clear();
                        del.push_str(&self.text[s..e]);
                        ins.clear();
                        ins.push_str(inserted);
                    }
                    UndoKind::Snapshot { text } => {
                        let mut del = std::mem::take(text);
                        del.clear();
                        del.push_str(&self.text[s..e]);
                        entry.kind = UndoKind::Delta {
                            byte_start: s,
                            deleted: del,
                            inserted: inserted.to_string(),
                        };
                    }
                }
                self.undo_stack.push_back(entry);
            }
            self.redo_stack.clear();
        } else {
            // Borrow `&self.text[s..e]` to construct `deleted` before pushing.
            let deleted = self.text[s..e].to_string();
            self.push_undo_delta(s, &deleted, inserted, prev_cursor, prev_selection);
        }
    }

    /// Delete selected text, returning true if something was deleted
    pub fn delete_selection(&mut self) -> bool {
        if let Some((start, end)) = self.selection_range()
            && start != end
        {
            self.coalesce_insert_cursor = None;
            let start_byte = self.char_index_to_byte(start);
            let end_byte = self.char_index_to_byte(end);
            let prev_cursor = self.cursor;
            let prev_sel = self.selection_anchor;
            self.record_delta_range(start_byte, end_byte, "", prev_cursor, prev_sel);
            self.text.replace_range(start_byte..end_byte, "");
            self.cursor = start;
            self.set_anchor(start, start_byte);
            self.clear_selection();
            true
        } else {
            false
        }
    }

    pub fn do_backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.cursor > 0 {
            let (new_char, start_byte, end_byte) = self.step_prev_grapheme(self.cursor);
            if start_byte < end_byte {
                self.coalesce_insert_cursor = None;
                let prev_cursor = self.cursor;
                let prev_sel = self.selection_anchor;
                self.record_delta_range(start_byte, end_byte, "", prev_cursor, prev_sel);
                self.text.replace_range(start_byte..end_byte, "");
                self.cursor = new_char;
                self.set_anchor(new_char, start_byte);
            }
        }
    }

    pub fn do_delete(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (start_char, _, start_byte, end_byte) = self.step_next_grapheme(self.cursor);
        if start_byte < end_byte {
            self.coalesce_insert_cursor = None;
            let prev_cursor = self.cursor;
            let prev_sel = self.selection_anchor;
            self.record_delta_range(start_byte, end_byte, "", prev_cursor, prev_sel);
            self.text.replace_range(start_byte..end_byte, "");
            self.set_anchor(start_char, start_byte);
        }
    }

    pub fn insert_text(&mut self, char_text: &str) {
        self.coalesce_insert_cursor = None;
        let prev_cursor = self.cursor;
        let prev_sel = self.selection_anchor;
        let (new_cursor_base, start_byte, end_byte) = if let Some((start, end)) =
            self.selection_range()
            && start != end
        {
            (
                start,
                self.char_index_to_byte(start),
                self.char_index_to_byte(end),
            )
        } else {
            let (clamped_cursor, byte_pos) = self.char_index_to_clamped_char_and_byte(self.cursor);
            (clamped_cursor, byte_pos, byte_pos)
        };
        self.record_delta_range(start_byte, end_byte, char_text, prev_cursor, prev_sel);
        self.text.replace_range(start_byte..end_byte, char_text);
        self.clear_selection();
        let added = if char_text.is_ascii() {
            char_text.len()
        } else {
            char_text.chars().count()
        };
        self.cursor = new_cursor_base + added;
        self.set_anchor(self.cursor, start_byte + char_text.len());
    }

    /// Insert a single character without allocating a temporary `String`.
    /// Consecutive non-whitespace character insertions at the advancing cursor
    /// coalesce into one undo delta (word-level typing undo).
    pub fn insert_char(&mut self, ch: char) {
        let prev_cursor = self.cursor;
        let prev_sel = self.selection_anchor;
        let sel = self.selection_range().filter(|(start, end)| start != end);
        let has_sel = sel.is_some();
        let (new_cursor_base, start_byte, end_byte) = if let Some((start, end)) = sel {
            (
                start,
                self.char_index_to_byte(start),
                self.char_index_to_byte(end),
            )
        } else {
            let (clamped_cursor, byte_pos) = self.char_index_to_clamped_char_and_byte(self.cursor);
            (clamped_cursor, byte_pos, byte_pos)
        };

        let coalesced = !has_sel
            && !ch.is_whitespace()
            && self.coalesce_insert_cursor == Some(self.cursor)
            && matches!(
                self.undo_stack.back_mut(),
                Some(UndoEntry {
                    kind: UndoKind::Delta { byte_start, inserted, .. },
                    ..
                }) if *byte_start + inserted.len() == start_byte
            );

        if coalesced {
            if let Some(UndoEntry {
                kind: UndoKind::Delta { inserted, .. },
                ..
            }) = self.undo_stack.back_mut()
            {
                inserted.push(ch);
            }
            self.redo_stack.clear();
        } else {
            let mut ch_buf = [0u8; 4];
            let ch_str = ch.encode_utf8(&mut ch_buf);
            self.record_delta_range(start_byte, end_byte, ch_str, prev_cursor, prev_sel);
        }

        if start_byte == end_byte {
            self.text.insert(start_byte, ch);
        } else {
            self.text.replace_range(start_byte..end_byte, "");
            self.text.insert(start_byte, ch);
        }
        self.clear_selection();
        let next_cursor = new_cursor_base + 1;
        self.cursor = next_cursor;
        self.set_anchor(next_cursor, start_byte + ch.len_utf8());
        self.coalesce_insert_cursor = if ch.is_whitespace() {
            None
        } else {
            Some(next_cursor)
        };
    }

    /// Start a selection at the given position
    pub fn start_selection(&mut self, pos: usize) {
        self.coalesce_insert_cursor = None;
        let pos = self.snap_to_grapheme(pos);
        self.cursor = pos;
        self.selection_anchor = Some(pos);
        self.is_dragging = true;
    }

    /// Select word at the given position
    #[allow(dead_code)]
    pub fn select_word_at(&mut self, pos: usize) {
        if self.text.is_empty() {
            return;
        }
        // Byte-stepping scans (char_before_byte/char_after_byte are O(1)
        // per step): the whole selection is O(text) for the two index
        // conversions plus O(word) of scanning, never O(n^2) `nth` calls.
        let is_word_char = |c: char| c.is_alphanumeric() || c == '_';
        let pos_byte = self.char_index_to_byte(pos);
        let char_at_pos = self.text[pos_byte..].chars().next();
        let char_before_pos = self.char_before_byte(pos_byte);

        let mut start_byte = pos_byte;
        if let Some(curr) = char_at_pos
            && !is_word_char(curr)
            && let Some((prev_byte, prev)) = char_before_pos
            && is_word_char(prev)
        {
            start_byte = prev_byte;
        }

        // On a non-word char (like whitespace), select the run of
        // whitespace/symbols, matching standard double-click behavior.
        let target_is_word = self.text[start_byte..]
            .chars()
            .next()
            .is_some_and(is_word_char);

        while let Some((prev_byte, prev)) = self.char_before_byte(start_byte) {
            if is_word_char(prev) != target_is_word {
                break;
            }
            start_byte = prev_byte;
        }

        let mut end_byte = pos_byte.max(start_byte);
        while let Some((next_byte, curr)) = self.char_after_byte(end_byte) {
            if is_word_char(curr) != target_is_word {
                break;
            }
            end_byte = next_byte;
        }

        self.selection_anchor = Some(self.byte_to_char_index(start_byte));
        self.cursor = self.byte_to_char_index(end_byte);
    }

    /// Update selection during drag
    pub fn update_selection(&mut self, pos: usize) {
        self.cursor = self.snap_to_grapheme(pos);
    }

    /// End selection drag
    pub fn end_selection(&mut self) {
        self.is_dragging = false;
        // If no actual selection (anchor == cursor), clear the anchor
        if let Some(anchor) = self.selection_anchor
            && anchor == self.cursor
        {
            self.selection_anchor = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grapheme_clusters_move_and_delete_as_units() {
        // "a" + "e\u{301}" (combining) + family ZWJ emoji + flag + keycap.
        let text = "ae\u{301}👨\u{200d}👩\u{200d}👧🇫🇷1\u{fe0f}\u{20e3}z";
        let mut state = EditState::new(text);
        state.clear_selection();
        state.move_to_start();
        // Five clusters: a | é | family | flag | keycap, then z.
        for expected in [1, 3, 8, 10, 13, 14] {
            state.move_forward();
            assert_eq!(state.cursor, expected, "forward over {text:?}");
        }
        state.move_forward();
        assert_eq!(state.cursor, 14, "clamped at end");
        for expected in [13, 10, 8, 3, 1, 0] {
            state.move_backward();
            assert_eq!(state.cursor, expected, "backward over {text:?}");
        }

        // Backspace from the end removes whole clusters only.
        state.move_to_end();
        state.do_backspace();
        assert_eq!(
            state.text,
            "ae\u{301}👨\u{200d}👩\u{200d}👧🇫🇷1\u{fe0f}\u{20e3}"
        );
        state.do_backspace();
        assert_eq!(state.text, "ae\u{301}👨\u{200d}👩\u{200d}👧🇫🇷");
        state.do_backspace();
        assert_eq!(state.text, "ae\u{301}👨\u{200d}👩\u{200d}👧");
        state.do_backspace();
        assert_eq!(state.text, "ae\u{301}");
        state.do_backspace();
        assert_eq!(state.text, "a");
        assert_eq!(state.cursor, 1);

        // Forward delete removes the cluster at the cursor.
        state.cursor = 0;
        state.do_delete();
        assert_eq!(state.text, "");
    }

    #[test]
    fn grapheme_snap_and_extend_never_land_inside_clusters() {
        let mut state = EditState::new("e\u{301}👍🏽x");
        state.clear_selection();
        // Skin-tone modifier cluster: chars 2..4.
        assert_eq!(state.snap_to_grapheme(3), 2);
        assert_eq!(state.snap_to_grapheme(2), 2);
        assert_eq!(state.snap_to_grapheme(1), 0);
        state.cursor = 0;
        state.extend_forward();
        assert_eq!(state.cursor, 2);
        state.extend_forward();
        assert_eq!(state.cursor, 4);
        state.extend_backward();
        assert_eq!(state.cursor, 2);
        // External positions snap on entry.
        state.start_selection(3);
        assert_eq!(state.cursor, 2);
        state.update_selection(1);
        assert_eq!(state.cursor, 0);
        // CRLF is one cluster.
        let mut crlf = EditState::new("a\r\nb");
        crlf.clear_selection();
        crlf.move_to_start();
        crlf.move_forward();
        crlf.move_forward();
        assert_eq!(crlf.cursor, 3);
        crlf.do_backspace();
        assert_eq!(crlf.text, "ab");
    }

    #[test]
    fn select_word_at_scales_to_long_inputs() {
        let text = "word ".repeat(4000); // 20k chars
        let mut state = EditState::new(&text);
        state.select_word_at(10_002);
        assert_eq!(state.selection_range(), Some((10_000, 10_004)));
    }

    #[test]
    fn marked_range_is_retained_clamped_and_cleared() {
        let mut state = EditState::new("ae\u{301}b");
        state.set_marked_range(Some((1, 3)));
        assert_eq!(state.marked_range, Some((1, 3)));
        // Mid-cluster ends snap to the cluster start.
        state.set_marked_range(Some((2, 99)));
        assert_eq!(state.marked_range, Some((1, 4)));
        state.finish_edit();
        assert_eq!(state.marked_range, None);
    }

    #[test]
    fn unicode_insert_delete_backspace() {
        let mut state = EditState::new("αβγ δε");
        state.clear_selection();
        state.cursor = 4; // After "αβγ "

        state.insert_text("🔥");
        assert_eq!(state.text, "αβγ 🔥δε");
        assert_eq!(state.cursor, 5);

        state.do_backspace();
        assert_eq!(state.text, "αβγ δε");
        assert_eq!(state.cursor, 4);

        state.cursor = 3; // After "αβγ"
        state.do_delete();
        assert_eq!(state.text, "αβγδε");
        assert_eq!(state.cursor, 3);
    }

    #[test]
    fn unicode_kill_word_backward() {
        let mut state = EditState::new("hello αβγ world");
        state.clear_selection();
        state.cursor = 10; // Between the space before "world" and "w"

        state.kill_word_backward();
        assert_eq!(state.text, "hello world");
        assert_eq!(state.cursor, 6);

        state.kill_word_backward();
        assert_eq!(state.text, "world");
        assert_eq!(state.cursor, 0);
    }

    #[test]
    fn unicode_kill_word_forward() {
        let mut state = EditState::new("hello αβγ world");
        state.clear_selection();
        state.cursor = 0;

        state.kill_word_forward();
        assert_eq!(state.text, " αβγ world");
        assert_eq!(state.cursor, 0);

        state.kill_word_forward();
        assert_eq!(state.text, " world");
        assert_eq!(state.cursor, 0);
    }

    #[test]
    fn unicode_kill_to_start_and_end() {
        let mut state = EditState::new("αβγ δε");
        state.clear_selection();
        state.cursor = 4;

        state.kill_to_start();
        assert_eq!(state.text, "δε");
        assert_eq!(state.cursor, 0);

        let mut state = EditState::new("αβγ δε");
        state.clear_selection();
        state.cursor = 4;

        state.kill_to_end();
        assert_eq!(state.text, "αβγ ");
        assert_eq!(state.cursor, 4);
    }

    #[test]
    fn unicode_get_selected_text_and_delete_selection() {
        let mut state = EditState::new("αβγ δε");
        state.selection_anchor = Some(1);
        state.cursor = 4;

        assert_eq!(state.get_selected_text(), Some("βγ ".to_string()));

        assert!(state.delete_selection());
        assert_eq!(state.text, "αδε");
        assert_eq!(state.cursor, 1);
        assert!(state.selection_anchor.is_none());
    }

    #[test]
    fn unicode_word_boundaries() {
        let state = EditState::new("αβγ  δε");
        // cursor after "δε"
        let mut state = state;
        state.cursor = 7;
        assert_eq!(state.word_start_backward(), 5);
        assert_eq!(state.word_end_forward(), 7);
    }

    #[test]
    fn unicode_select_word_at() {
        let mut state = EditState::new("αβγ δε");
        state.select_word_at(2); // Inside "αβγ"
        assert_eq!(state.selection_anchor, Some(0));
        assert_eq!(state.cursor, 3);

        state.select_word_at(3); // On space between words
        assert_eq!(state.selection_anchor, Some(0));
        assert_eq!(state.cursor, 3);
    }

    #[test]
    fn emoji_single_codepoint_behavior() {
        // Each emoji is a single char for this API, even though multi-byte.
        let mut state = EditState::new("🔥 family");
        state.clear_selection();
        state.cursor = 1; // After the fire emoji

        state.do_backspace();
        assert_eq!(state.text, " family");
        assert_eq!(state.cursor, 0);

        state.move_forward();
        state.move_forward();
        state.move_forward();
        state.move_forward();
        state.move_forward();
        state.move_forward();
        assert_eq!(state.cursor, 6); // " family" has 6 chars (space + family)
    }

    #[test]
    fn selection_helpers_and_movement() {
        let mut state = EditState::new("hello world");
        assert!(state.has_selection());
        assert!(state.is_all_selected());

        state.clear_selection();
        assert!(!state.has_selection());
        assert!(!state.is_all_selected());

        state.move_to_start();
        assert_eq!(state.cursor, 0);
        state.move_forward();
        assert_eq!(state.cursor, 1);
        state.move_backward();
        assert_eq!(state.cursor, 0);
        state.move_to_end();
        assert_eq!(state.cursor, 11);
    }

    #[test]
    fn extend_selection_operations() {
        let mut state = EditState::new("hello world");
        state.clear_selection();
        state.cursor = 0;

        state.extend_forward();
        assert_eq!(state.cursor, 1);
        assert!(state.has_selection());

        state.extend_to_end();
        assert_eq!(state.cursor, 11);

        state.extend_to_start();
        assert_eq!(state.cursor, 0);

        state.clear_selection();
        state.cursor = 6;
        state.extend_word_forward();
        assert_eq!(state.cursor, 11);

        state.extend_word_backward();
        assert_eq!(state.cursor, 6);
    }

    #[test]
    fn start_update_end_selection() {
        let mut state = EditState::new("hello");
        state.start_selection(2);
        assert_eq!(state.cursor, 2);
        assert!(state.is_dragging);

        state.update_selection(4);
        assert_eq!(state.cursor, 4);

        state.end_selection();
        assert!(!state.is_dragging);
        assert_eq!(state.selection_range(), Some((2, 4)));

        state.cursor = 2;
        state.selection_anchor = Some(2);
        state.end_selection();
        assert!(state.selection_anchor.is_none());
    }

    #[test]
    fn delete_selection_returns_false_when_empty() {
        let mut state = EditState {
            text: "abc".into(),
            cursor: 1,
            selection_anchor: None,
            ..Default::default()
        };
        assert!(!state.delete_selection());
        assert_eq!(state.text, "abc");
    }

    #[test]
    fn select_word_at_edges() {
        let mut state = EditState::new("hello world");
        state.select_word_at(0);
        assert_eq!(state.selection_range(), Some((0, 5)));

        state.select_word_at(6);
        assert_eq!(state.selection_range(), Some((6, 11)));

        // On whitespace with word before should select previous word
        state.select_word_at(5);
        assert_eq!(state.selection_range(), Some((0, 5)));
    }

    #[test]
    fn char_before_after_byte_positions() {
        let state = EditState::new("αβ");
        assert!(state.char_before_byte(0).is_none());
        assert_eq!(state.char_before_byte(2).unwrap().1, 'α');
        assert_eq!(state.char_after_byte(0).unwrap().1, 'α');
        assert!(state.char_after_byte(4).is_none());
    }
}

#[cfg(test)]
mod password_history_tests {
    use super::EditState;

    #[test]
    fn undo_redo_restores_text_cursor_and_selection() {
        let mut state = EditState::new("sëcret");
        state.clear_selection();
        state.cursor = 1;
        state.insert_text("•");
        assert_eq!(state.text, "s•ëcret");
        assert_eq!(state.cursor, 2);

        assert!(state.undo());
        assert_eq!(state.text, "sëcret");
        assert_eq!(state.cursor, 1);
        assert!(state.redo());
        assert_eq!(state.text, "s•ëcret");
        assert_eq!(state.cursor, 2);
    }

    #[test]
    fn debug_output_redacts_edit_text_and_history() {
        let mut state = EditState::new("not-for-debug-output");
        state.clear_selection();
        state.insert_char('!');

        let dump = format!("{state:?}");
        assert!(dump.contains("<redacted>"));
        assert!(!dump.contains("not-for-debug-output"));
    }

    #[test]
    fn undo_history_is_bounded() {
        let mut state = EditState::new("");

        for _ in 0..(EditState::MAX_UNDO_HISTORY + 5) {
            state.insert_text("x ");
        }

        assert_eq!(state.undo_stack.len(), EditState::MAX_UNDO_HISTORY);
        for _ in 0..EditState::MAX_UNDO_HISTORY {
            assert!(state.undo());
        }
        assert!(!state.undo());
    }

    #[test]
    fn consecutive_char_insertions_coalesce_undo_entries() {
        let mut state = EditState::new("");
        state.clear_selection();
        for ch in "hello".chars() {
            state.insert_char(ch);
        }
        assert_eq!(state.text, "hello");
        assert_eq!(state.undo_stack.len(), 1);

        // Space starts a new undo group, and the next word coalesces into a second group.
        state.insert_char(' ');
        for ch in "world".chars() {
            state.insert_char(ch);
        }
        assert_eq!(state.text, "hello world");
        assert_eq!(state.undo_stack.len(), 3);

        assert!(state.undo());
        assert_eq!(state.text, "hello ");
        assert!(state.undo());
        assert_eq!(state.text, "hello");
        assert!(state.undo());
        assert_eq!(state.text, "");
    }

    #[test]
    fn finish_edit_releases_text_and_undo_history() {
        let mut state = EditState::new("not-retained-after-focus-loss");
        state.clear_selection();
        state.insert_char('!');

        assert_eq!(state.finish_edit(), "not-retained-after-focus-loss!");
        assert!(state.text.is_empty());
        assert!(!state.undo());
        assert!(!state.redo());
    }

    #[test]
    fn non_ascii_20k_char_edits_and_undo_redo_stay_accurate() {
        let base = "αβγδεζηθικ".repeat(2_000); // 20,000 non-ASCII chars (40,000 UTF-8 bytes)
        let mut state = EditState::new(&base);
        state.clear_selection();
        state.cursor = 10_000;

        // Incremental anchor-accelerated inserts, backspaces, and deletes around the midpoint.
        for ch in ['🔥', 'é', '日', '本'] {
            state.insert_char(ch);
        }
        state.insert_text("語 ");
        state.move_backward();
        state.do_backspace();
        state.move_forward();
        state.do_delete();

        let edited_text = state.text.clone();
        let edited_cursor = state.cursor;
        assert_ne!(edited_text, base);

        // Undo every edit back to the original 20,000-char non-ASCII buffer.
        let mut steps = 0usize;
        while state.undo() {
            steps += 1;
        }
        assert!(steps >= 3);
        assert_eq!(state.text, base);
        assert_eq!(state.cursor, 10_000);

        // Redo back to the edited state.
        for _ in 0..steps {
            assert!(state.redo());
        }
        assert_eq!(state.text, edited_text);
        assert_eq!(state.cursor, edited_cursor);
    }

    #[test]
    fn set_text_invalidates_anchor_on_same_byte_len_different_char_count() {
        // "🔥x" = 5 bytes, 2 chars. Position anchor at (char=1, byte=4).
        let mut state = EditState::new("🔥x");
        state.clear_selection();
        assert_eq!(state.char_index_to_byte(1), 4);
        assert_eq!(state.get_valid_anchor(), Some((1, 4)));

        // "αβx" = 5 bytes, 3 chars; byte 4 is still a valid char boundary ('x').
        state.set_text("αβx");
        assert_eq!(state.get_valid_anchor(), None);
        assert_eq!(state.char_index_to_byte(1), 2);
        assert_eq!(state.char_index_to_byte(2), 4);
        assert_eq!(state.byte_to_char_index(4), 2);

        state.cursor = 1;
        state.insert_char('δ');
        assert_eq!(state.text, "αδβx");
        assert_eq!(state.cursor, 2);
    }

    #[test]
    fn do_delete_updates_anchor_and_cursor_accurately_on_multibyte_utf8() {
        let mut state = EditState::new("αe\u{301}🔥βγ");
        state.clear_selection();
        state.cursor = 1;

        // Forward-delete removes the entire "e\u{301}" grapheme cluster.
        state.do_delete();
        assert_eq!(state.text, "α🔥βγ");
        assert_eq!(state.cursor, 1);
        assert_eq!(state.get_valid_anchor(), Some((1, 2)));

        // Second forward-delete removes "🔥" (4 bytes).
        state.do_delete();
        assert_eq!(state.text, "αβγ");
        assert_eq!(state.cursor, 1);
        assert_eq!(state.get_valid_anchor(), Some((1, 2)));

        // Subsequent insert and move rely on the updated O(1) anchor.
        state.insert_char('δ');
        assert_eq!(state.text, "αδβγ");
        assert_eq!(state.cursor, 2);
        state.move_forward();
        assert_eq!(state.cursor, 3);

        assert!(state.undo());
        assert_eq!(state.text, "αβγ");
        assert!(state.undo());
        assert_eq!(state.text, "α🔥βγ");
        assert!(state.undo());
        assert_eq!(state.text, "αe\u{301}🔥βγ");
    }
}
