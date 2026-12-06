//! Coalesced delta-based undo/redo history (`History`, `Transaction`, `EditDelta`).
//!
//! Stores compact old/new byte slices per edit rather than $O(N)$ full-document
//! snapshots, and coalesces consecutive single-grapheme non-whitespace typing
//! transactions within 400 ms across both single-cursor and multi-cursor edits.

use super::rope::TextRope;
use super::selection::SelectionSet;
use smallvec::SmallVec;
use std::collections::VecDeque;
use std::ops::Range;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;
use web_time::Instant;

/// Maximum number of retained undo transactions by default.
pub const DEFAULT_MAX_HISTORY_DEPTH: usize = 1_000;

/// Maximum inter-keystroke window for typing transaction coalescing.
pub const TYPING_COALESCE_WINDOW: Duration = Duration::from_millis(400);

/// Classification of an edit transaction for undo coalescing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    /// Character insertion via typing / IME commit.
    Typing,
    /// Backspace / forward delete.
    Delete,
    /// Clipboard paste.
    Paste,
    /// Tab / Shift+Tab / toggle-comment indentation change.
    Indent,
    /// Discrete editor command (line move, duplicate, single replace).
    Command,
    /// Atomic `Find & Replace All`.
    ReplaceAll,
}

/// One non-overlapping atomic replacement inside a [`Transaction`].
///
/// `old_range` is expressed in the buffer coordinate space **before** the
/// enclosing [`Transaction`] was applied, sorted in ascending byte order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditDelta {
    /// Byte range in the pre-transaction rope replaced by this delta.
    pub old_range: Range<usize>,
    /// Exact text removed from `old_range`.
    pub deleted: String,
    /// Exact text inserted in place of `old_range`.
    pub inserted: String,
}

impl EditDelta {
    /// Construct a new [`EditDelta`].
    #[inline]
    pub fn new(
        old_range: Range<usize>,
        deleted: impl Into<String>,
        inserted: impl Into<String>,
    ) -> Self {
        Self {
            old_range,
            deleted: deleted.into(),
            inserted: inserted.into(),
        }
    }
}

/// Reversible multi-cursor edit unit.
#[derive(Debug, Clone)]
pub struct Transaction {
    /// Sorted, non-overlapping deltas in pre-transaction byte coordinates.
    pub deltas: SmallVec<[EditDelta; 2]>,
    /// Selection set prior to applying `deltas`.
    pub before: SelectionSet,
    /// Selection set after applying `deltas`.
    pub after: SelectionSet,
    /// Timestamp of the latest edit in this transaction.
    pub timestamp: Instant,
    /// Semantic kind governing coalescing.
    pub kind: EditKind,
}

impl Transaction {
    /// Compute the post-transaction byte ranges occupied by each delta's `inserted` text.
    pub fn post_ranges(&self) -> SmallVec<[Range<usize>; 2]> {
        let mut out = SmallVec::<[Range<usize>; 2]>::with_capacity(self.deltas.len());
        let mut shift: isize = 0;
        for d in &self.deltas {
            let new_start = (d.old_range.start as isize + shift) as usize;
            let new_end = new_start + d.inserted.len();
            out.push(new_start..new_end);
            shift += d.inserted.len() as isize - d.deleted.len() as isize;
        }
        out
    }

    /// Apply (or redo) this transaction onto `rope`.
    pub fn apply(&self, rope: &mut TextRope) {
        for delta in self.deltas.iter().rev() {
            rope.replace(delta.old_range.clone(), &delta.inserted);
        }
    }

    /// Revert (undo) this transaction on `rope`.
    pub fn revert(&self, rope: &mut TextRope) {
        let post = self.post_ranges();
        for (delta, new_range) in self.deltas.iter().zip(post.iter()).rev() {
            rope.replace(new_range.clone(), &delta.deleted);
        }
    }

    fn is_coalesceable_typing_step(&self) -> bool {
        if self.kind != EditKind::Typing || self.deltas.is_empty() {
            return false;
        }
        self.deltas.iter().all(|d| {
            d.deleted.is_empty()
                && !d.inserted.is_empty()
                && !d.inserted.chars().all(char::is_whitespace)
                && d.inserted.graphemes(true).count() == 1
        })
    }

    fn can_merge_typing(&self, next: &Self) -> bool {
        if self.kind != EditKind::Typing || !next.is_coalesceable_typing_step() {
            return false;
        }
        if self.deltas.len() != next.deltas.len() {
            return false;
        }
        if next.timestamp.saturating_duration_since(self.timestamp) > TYPING_COALESCE_WINDOW {
            return false;
        }
        // First typing transaction in a coalesced chain may have replaced a selection,
        // or been a pure non-whitespace insertion; disallow merging onto whitespace typing.
        if self
            .deltas
            .iter()
            .any(|d| d.inserted.is_empty() || d.inserted.chars().any(char::is_whitespace))
        {
            return false;
        }
        let post = self.post_ranges();
        post.iter()
            .zip(next.deltas.iter())
            .all(|(prev_post, next_d)| {
                next_d.old_range.start == prev_post.end && next_d.old_range.end == prev_post.end
            })
    }
}

/// Bounded delta undo/redo stack.
#[derive(Debug, Clone)]
pub struct History {
    undo_stack: VecDeque<Transaction>,
    redo_stack: Vec<Transaction>,
    max_depth: usize,
    coalesce_barrier: bool,
}

impl Default for History {
    #[inline]
    fn default() -> Self {
        Self::new(DEFAULT_MAX_HISTORY_DEPTH)
    }
}

impl History {
    /// Construct a new [`History`] bounded to `max_depth` transactions.
    pub fn new(max_depth: usize) -> Self {
        Self {
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            max_depth: max_depth.max(1),
            coalesce_barrier: false,
        }
    }

    /// Number of available undo steps.
    #[inline]
    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    /// Number of available redo steps.
    #[inline]
    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    /// True if [`Self::undo`] can revert a transaction.
    #[inline]
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    /// True if [`Self::redo`] can replay a transaction.
    #[inline]
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Clear all undo and redo history.
    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.coalesce_barrier = false;
    }

    /// Seal the current transaction so the next keystroke starts a fresh undo group
    /// (called on explicit cursor jumps, mouse clicks, etc.).
    #[inline]
    pub fn break_coalescing(&mut self) {
        self.coalesce_barrier = true;
    }

    /// Record an already-applied [`Transaction`], coalescing consecutive typing within 400 ms.
    pub fn record(&mut self, tx: Transaction) {
        if tx.deltas.is_empty() {
            return;
        }
        self.redo_stack.clear();

        if !self.coalesce_barrier
            && let Some(prev) = self.undo_stack.back_mut()
            && prev.can_merge_typing(&tx)
        {
            for (pd, nd) in prev.deltas.iter_mut().zip(tx.deltas.iter()) {
                pd.inserted.push_str(&nd.inserted);
            }
            prev.after = tx.after;
            prev.timestamp = tx.timestamp;
            return;
        }

        self.coalesce_barrier = false;
        if self.undo_stack.len() >= self.max_depth {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(tx);
    }

    /// Revert the most recent transaction on `rope` and return the restored `SelectionSet`.
    pub fn undo(&mut self, rope: &mut TextRope) -> Option<SelectionSet> {
        let tx = self.undo_stack.pop_back()?;
        tx.revert(rope);
        let restored = tx.before.clone();
        self.redo_stack.push(tx);
        self.coalesce_barrier = true;
        Some(restored)
    }

    /// Replay the most recently undone transaction on `rope` and return the restored `SelectionSet`.
    pub fn redo(&mut self, rope: &mut TextRope) -> Option<SelectionSet> {
        let tx = self.redo_stack.pop()?;
        tx.apply(rope);
        let restored = tx.after.clone();
        if self.undo_stack.len() >= self.max_depth {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(tx);
        self.coalesce_barrier = true;
        Some(restored)
    }
}
