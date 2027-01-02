//! Pure-Rust immutable `Arc`-shared B-tree text rope (`TextRope`).
//!
//! Stores UTF-8 text in leaf chunks (~512–1024 bytes) split cleanly on UTF-8
//! character boundaries and never splitting `\r\n` pairs across leaves.
//! Internal nodes carry aggregated [`TextSummary`] metrics enabling $O(\log N)$
//! coordinate conversions (`byte <-> point <-> utf16 <-> char`) and $O(1)$
//! snapshot cloning.

use smallvec::SmallVec;
use std::borrow::Cow;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

/// Minimum target UTF-8 byte length for a non-root leaf chunk.
pub const MIN_LEAF_BYTES: usize = 512;
/// Maximum UTF-8 byte length for any leaf chunk.
pub const MAX_LEAF_BYTES: usize = 1024;

const MIN_CHILDREN: usize = 4;
const MAX_CHILDREN: usize = 8;

/// 0-indexed `(row, column)` buffer position where `column` is the UTF-8 byte
/// offset from the start of `row`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct TextPoint {
    /// 0-indexed logical buffer line.
    pub row: usize,
    /// 0-indexed UTF-8 byte offset within `row` (excluding line-ending `\n`/`\r\n`).
    pub column: usize,
}

impl TextPoint {
    /// Construct a [`TextPoint`] at `(row, column)`.
    #[inline]
    pub const fn new(row: usize, column: usize) -> Self {
        Self { row, column }
    }
}

/// Monoidal subtree summary stored on every [`TextRope`] node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSummary {
    /// Total UTF-8 byte count.
    pub bytes: usize,
    /// Total Unicode scalar (`char`) count.
    pub chars: usize,
    /// Total UTF-16 code unit count.
    pub utf16_cu: usize,
    /// Number of `\n` line breaks in this subtree.
    pub lines: usize,
    /// UTF-8 byte count before the first `\n` (or `bytes` when `lines == 0`).
    pub first_line_bytes: usize,
    /// UTF-8 byte count after the last `\n` (or `bytes` when `lines == 0`).
    pub last_line_bytes: usize,
    /// Maximum UTF-8 byte count between `\n` breaks inside this subtree.
    pub max_line_bytes: usize,
    /// True iff every byte in this subtree is ASCII (`< 0x80`).
    pub ascii_only: bool,
}

impl Default for TextSummary {
    #[inline]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl TextSummary {
    /// Identity summary for an empty string.
    pub const EMPTY: Self = Self {
        bytes: 0,
        chars: 0,
        utf16_cu: 0,
        lines: 0,
        first_line_bytes: 0,
        last_line_bytes: 0,
        max_line_bytes: 0,
        ascii_only: true,
    };

    /// Compute the summary of a UTF-8 slice in a single linear pass.
    pub fn from_str_slice(s: &str) -> Self {
        if s.is_empty() {
            return Self::EMPTY;
        }
        let raw = s.as_bytes();
        let ascii_only = s.is_ascii();

        let mut lines = 0usize;
        let mut first_line_bytes = 0usize;
        let mut max_line_bytes = 0usize;
        let mut line_start = 0usize;

        for (i, &b) in raw.iter().enumerate() {
            if b == b'\n' {
                let seg_len = i - line_start;
                if lines == 0 {
                    first_line_bytes = seg_len;
                }
                if seg_len > max_line_bytes {
                    max_line_bytes = seg_len;
                }
                lines += 1;
                line_start = i + 1;
            }
        }

        let last_line_bytes = raw.len() - line_start;
        if lines == 0 {
            first_line_bytes = last_line_bytes;
        }
        if last_line_bytes > max_line_bytes {
            max_line_bytes = last_line_bytes;
        }

        let (chars, utf16_cu) = if ascii_only {
            (raw.len(), raw.len())
        } else {
            let mut c_count = 0usize;
            let mut u16_count = 0usize;
            for ch in s.chars() {
                c_count += 1;
                u16_count += ch.len_utf16();
            }
            (c_count, u16_count)
        };

        Self {
            bytes: raw.len(),
            chars,
            utf16_cu,
            lines,
            first_line_bytes,
            last_line_bytes,
            max_line_bytes,
            ascii_only,
        }
    }

    /// Associative monoid combination `self + other`.
    #[inline]
    pub fn combine(self, other: Self) -> Self {
        if self.bytes == 0 {
            return other;
        }
        if other.bytes == 0 {
            return self;
        }
        let bytes = self.bytes + other.bytes;
        let chars = self.chars + other.chars;
        let utf16_cu = self.utf16_cu + other.utf16_cu;
        let lines = self.lines + other.lines;
        let ascii_only = self.ascii_only && other.ascii_only;

        let (first_line_bytes, last_line_bytes, max_line_bytes) = match (self.lines, other.lines) {
            (0, 0) => (bytes, bytes, bytes),
            (0, _) => {
                let first = self.bytes + other.first_line_bytes;
                (
                    first,
                    other.last_line_bytes,
                    first.max(other.max_line_bytes),
                )
            }
            (_, 0) => {
                let last = self.last_line_bytes + other.bytes;
                (self.first_line_bytes, last, self.max_line_bytes.max(last))
            }
            (_, _) => {
                let bridged = self.last_line_bytes + other.first_line_bytes;
                let max_l = self.max_line_bytes.max(other.max_line_bytes).max(bridged);
                (self.first_line_bytes, other.last_line_bytes, max_l)
            }
        };

        Self {
            bytes,
            chars,
            utf16_cu,
            lines,
            first_line_bytes,
            last_line_bytes,
            max_line_bytes,
            ascii_only,
        }
    }
}

#[derive(Debug)]
enum Node {
    Leaf {
        summary: TextSummary,
        text: Box<str>,
    },
    Internal {
        height: u8,
        summary: TextSummary,
        children: SmallVec<[Arc<Node>; MAX_CHILDREN]>,
    },
}

impl Node {
    #[inline]
    fn leaf(text: &str) -> Arc<Self> {
        Arc::new(Self::Leaf {
            summary: TextSummary::from_str_slice(text),
            text: text.into(),
        })
    }

    #[inline]
    fn internal(children: SmallVec<[Arc<Node>; MAX_CHILDREN]>) -> Arc<Self> {
        debug_assert!(!children.is_empty());
        let height = children[0].height() + 1;
        let mut summary = TextSummary::EMPTY;
        for child in &children {
            debug_assert_eq!(child.height() + 1, height);
            summary = summary.combine(child.summary());
        }
        Arc::new(Self::Internal {
            height,
            summary,
            children,
        })
    }

    #[inline]
    fn height(&self) -> u8 {
        match self {
            Self::Leaf { .. } => 0,
            Self::Internal { height, .. } => *height,
        }
    }

    #[inline]
    fn summary(&self) -> TextSummary {
        match self {
            Self::Leaf { summary, .. } | Self::Internal { summary, .. } => *summary,
        }
    }
}

/// Find a valid split boundary inside `s` near `target` that respects UTF-8
/// char boundaries and NEVER splits a `\r\n` sequence.
fn safe_split_point(s: &str, target: usize) -> usize {
    let len = s.len();
    if target >= len {
        return len;
    }
    if target == 0 {
        return 0;
    }
    let bytes = s.as_bytes();
    // Snap down to UTF-8 char boundary first.
    let mut idx = target;
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    // Never split `\r\n`.
    if idx > 0 && idx < len && bytes[idx - 1] == b'\r' && bytes[idx] == b'\n' {
        if idx < MAX_LEAF_BYTES && idx + 1 < len {
            idx += 1;
        } else {
            idx -= 1;
        }
    }
    if idx == 0 {
        // Step forward to the first safe boundary after byte 0.
        idx = s.chars().next().map_or(len, char::len_utf8);
        if idx < len && bytes[idx - 1] == b'\r' && bytes[idx] == b'\n' {
            idx += 1;
        }
    }
    idx
}

/// Partition an arbitrary `&str` into balanced leaf nodes respecting UTF-8 and `\r\n`.
fn leaves_from_str(s: &str) -> Vec<Arc<Node>> {
    if s.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(s.len().div_ceil(MIN_LEAF_BYTES));
    let mut rest = s;
    while !rest.is_empty() {
        if rest.len() <= MAX_LEAF_BYTES {
            out.push(Node::leaf(rest));
            break;
        }
        // Keep the remainder >= MIN_LEAF_BYTES so the tail leaf isn't tiny.
        let desired = if rest.len() < MAX_LEAF_BYTES + MIN_LEAF_BYTES {
            rest.len() / 2
        } else {
            MAX_LEAF_BYTES - 128 // ~896 bytes average leaf size
        };
        let split = safe_split_point(rest, desired);
        out.push(Node::leaf(&rest[..split]));
        rest = &rest[split..];
    }
    out
}

/// Build a height-balanced B-tree bottom-up from non-empty sibling nodes of equal height.
fn tree_from_equal_height_nodes(mut nodes: Vec<Arc<Node>>) -> Option<Arc<Node>> {
    if nodes.is_empty() {
        return None;
    }
    while nodes.len() > 1 {
        let total = nodes.len();
        let mut parents = Vec::with_capacity(total.div_ceil(MIN_CHILDREN));
        let mut i = 0;
        while i < total {
            let rem = total - i;
            let take = if rem <= MAX_CHILDREN {
                rem
            } else if rem < MAX_CHILDREN + MIN_CHILDREN {
                rem / 2
            } else {
                MAX_CHILDREN
            };
            let mut group = SmallVec::<[Arc<Node>; MAX_CHILDREN]>::new();
            for child in nodes[i..i + take].iter().cloned() {
                group.push(child);
            }
            parents.push(Node::internal(group));
            i += take;
        }
        nodes = parents;
    }
    nodes.pop()
}

/// Merge two adjacent leaf strings into 1 or 2 valid leaves (`<= MAX_LEAF_BYTES`, never splitting `\r\n`).
fn merge_or_split_two_leaves(left: &str, right: &str) -> SmallVec<[Arc<Node>; 2]> {
    let mut out = SmallVec::<[Arc<Node>; 2]>::new();
    let total = left.len() + right.len();
    if total == 0 {
        return out;
    }
    let crlf_across =
        left.as_bytes().last() == Some(&b'\r') && right.as_bytes().first() == Some(&b'\n');

    if total <= MAX_LEAF_BYTES {
        let mut combined = String::with_capacity(total);
        combined.push_str(left);
        combined.push_str(right);
        out.push(Node::leaf(&combined));
        return out;
    }

    if !crlf_across && left.len() >= MIN_LEAF_BYTES && right.len() >= MIN_LEAF_BYTES {
        out.push(Node::leaf(left));
        out.push(Node::leaf(right));
        return out;
    }

    let mut combined = String::with_capacity(total);
    combined.push_str(left);
    combined.push_str(right);
    let mid = safe_split_point(&combined, total / 2);
    out.push(Node::leaf(&combined[..mid]));
    if mid < combined.len() {
        out.push(Node::leaf(&combined[mid..]));
    }
    out
}

/// Merge two internal child arrays of identical child-height into 1 or 2 internal nodes.
fn pack_children(mut children: SmallVec<[Arc<Node>; 16]>) -> SmallVec<[Arc<Node>; 2]> {
    let mut out = SmallVec::<[Arc<Node>; 2]>::new();
    let len = children.len();
    if len <= MAX_CHILDREN {
        let mut group = SmallVec::<[Arc<Node>; MAX_CHILDREN]>::new();
        group.extend(children.drain(..));
        out.push(Node::internal(group));
    } else {
        let mid = len / 2;
        let mut right_group = SmallVec::<[Arc<Node>; MAX_CHILDREN]>::new();
        right_group.extend(children.drain(mid..));
        let mut left_group = SmallVec::<[Arc<Node>; MAX_CHILDREN]>::new();
        left_group.extend(children.drain(..));
        out.push(Node::internal(left_group));
        out.push(Node::internal(right_group));
    }
    out
}

/// Join two height-valid B-trees where boundary leaves already obey `\r\n` and size invariants.
/// Returns 1 or 2 sibling nodes at height `max(left.height, right.height)`.
fn join_step(left: Arc<Node>, right: Arc<Node>) -> SmallVec<[Arc<Node>; 2]> {
    let hl = left.height();
    let hr = right.height();
    if hl == hr {
        let mut pair = SmallVec::<[Arc<Node>; 2]>::new();
        pair.push(left);
        pair.push(right);
        return pair;
    }
    if hl > hr {
        let Node::Internal { children, .. } = left.as_ref() else {
            unreachable!()
        };
        let mut all = SmallVec::<[Arc<Node>; 16]>::new();
        for c in &children[..children.len() - 1] {
            all.push(c.clone());
        }
        let tail_joined = join_step(children[children.len() - 1].clone(), right);
        for c in tail_joined {
            all.push(c);
        }
        pack_children(all)
    } else {
        let Node::Internal { children, .. } = right.as_ref() else {
            unreachable!()
        };
        let mut all = SmallVec::<[Arc<Node>; 16]>::new();
        let head_joined = join_step(left, children[0].clone());
        for c in head_joined {
            all.push(c);
        }
        for c in &children[1..] {
            all.push(c.clone());
        }
        pack_children(all)
    }
}

fn finish_root(mut roots: SmallVec<[Arc<Node>; 2]>) -> Arc<Node> {
    if roots.len() == 1 {
        roots.pop().expect("len checked")
    } else {
        let mut group = SmallVec::<[Arc<Node>; MAX_CHILDREN]>::new();
        group.extend(roots.drain(..));
        Node::internal(group)
    }
}

/// Pop the rightmost leaf from `node` in $O(\log N)$, rebalancing any 1-child internal nodes.
fn pop_last_leaf(node: &Arc<Node>) -> (Option<Arc<Node>>, Box<str>) {
    match node.as_ref() {
        Node::Leaf { text, .. } => (None, text.clone()),
        Node::Internal { children, .. } => {
            let last_idx = children.len() - 1;
            let (rem_last, leaf) = pop_last_leaf(&children[last_idx]);
            let mut next_children = SmallVec::<[Arc<Node>; 16]>::new();
            for c in &children[..last_idx] {
                next_children.push(c.clone());
            }
            if let Some(rem) = rem_last {
                // `rem` might be 1 height shorter if its root collapsed; `join_step` restores equal height!
                let prev = next_children
                    .pop()
                    .expect("internal node has >= 2 children");
                for merged in join_step(prev, rem) {
                    next_children.push(merged);
                }
            }
            if next_children.len() == 1 {
                (next_children.pop(), leaf)
            } else {
                (Some(finish_root(pack_children(next_children))), leaf)
            }
        }
    }
}

/// Pop the leftmost leaf from `node` in $O(\log N)$, rebalancing any 1-child internal nodes.
fn pop_first_leaf(node: &Arc<Node>) -> (Box<str>, Option<Arc<Node>>) {
    match node.as_ref() {
        Node::Leaf { text, .. } => (text.clone(), None),
        Node::Internal { children, .. } => {
            let (leaf, rem_first) = pop_first_leaf(&children[0]);
            let mut next_children = SmallVec::<[Arc<Node>; 16]>::new();
            if let Some(rem) = rem_first {
                let second = children[1].clone();
                for merged in join_step(rem, second) {
                    next_children.push(merged);
                }
                for c in &children[2..] {
                    next_children.push(c.clone());
                }
            } else {
                for c in &children[1..] {
                    next_children.push(c.clone());
                }
            }
            if next_children.len() == 1 {
                (leaf, next_children.pop())
            } else {
                (leaf, Some(finish_root(pack_children(next_children))))
            }
        }
    }
}

/// Concatenate two optional B-trees in $O(\log N)$ while maintaining leaf size,
/// height balance, branching factor, and `\r\n` non-splitting invariants.
fn concat_trees(left: Option<Arc<Node>>, right: Option<Arc<Node>>) -> Option<Arc<Node>> {
    match (left, right) {
        (None, r) => r,
        (l, None) => l,
        (Some(l), Some(r)) => {
            let (l_rem, l_leaf) = pop_last_leaf(&l);
            let (r_leaf, r_rem) = pop_first_leaf(&r);
            let seam_leaves = merge_or_split_two_leaves(&l_leaf, &r_leaf);

            let mut acc = l_rem;
            for leaf in seam_leaves {
                acc = Some(match acc {
                    None => leaf,
                    Some(prev) => finish_root(join_step(prev, leaf)),
                });
            }
            match (acc, r_rem) {
                (a, None) => a,
                (None, b) => b,
                (Some(a), Some(b)) => Some(finish_root(join_step(a, b))),
            }
        }
    }
}

/// Split `node` at exact UTF-8 byte `offset` (`0 <= offset <= node.summary().bytes`).
/// If `offset` falls mid-codepoint, snaps down to the start of that codepoint.
fn split_tree_at_byte(node: &Arc<Node>, offset: usize) -> (Option<Arc<Node>>, Option<Arc<Node>>) {
    let total = node.summary().bytes;
    if offset == 0 {
        return (None, Some(node.clone()));
    }
    if offset >= total {
        return (Some(node.clone()), None);
    }
    match node.as_ref() {
        Node::Leaf { text, .. } => {
            let mut split = offset.min(text.len());
            while split > 0 && !text.is_char_boundary(split) {
                split -= 1;
            }
            let left = (split > 0).then(|| Node::leaf(&text[..split]));
            let right = (split < text.len()).then(|| Node::leaf(&text[split..]));
            (left, right)
        }
        Node::Internal { children, .. } => {
            let mut rem = offset;
            for (idx, child) in children.iter().enumerate() {
                let c_bytes = child.summary().bytes;
                if rem <= c_bytes {
                    let (c_left, c_right) = split_tree_at_byte(child, rem);
                    let mut left_tree: Option<Arc<Node>> = None;
                    if idx > 0 {
                        left_tree = tree_from_equal_height_nodes(children[..idx].to_vec());
                    }
                    left_tree = concat_trees(left_tree, c_left);

                    let mut right_tree: Option<Arc<Node>> = None;
                    if idx + 1 < children.len() {
                        right_tree = tree_from_equal_height_nodes(children[idx + 1..].to_vec());
                    }
                    right_tree = concat_trees(c_right, right_tree);
                    return (left_tree, right_tree);
                }
                rem -= c_bytes;
            }
            (Some(node.clone()), None)
        }
    }
}

/// Pure-Rust, immutable `Arc`-shared B-tree rope for large multi-line documents.
#[derive(Clone)]
pub struct TextRope {
    root: Option<Arc<Node>>,
}

impl Default for TextRope {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for TextRope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextRope")
            .field("summary", &self.summary())
            .field("height", &self.tree_height())
            .finish()
    }
}

impl fmt::Display for TextRope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for chunk in self.chunks() {
            f.write_str(chunk)?;
        }
        Ok(())
    }
}

impl PartialEq for TextRope {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() || self.summary().lines != other.summary().lines {
            return false;
        }
        if let (Some(a), Some(b)) = (&self.root, &other.root)
            && Arc::ptr_eq(a, b)
        {
            return true;
        }
        // Stream byte-by-byte across leaf iterators without allocating.
        let mut it_a = self.chunks();
        let mut it_b = other.chunks();
        let mut slice_a = it_a.next().unwrap_or("");
        let mut slice_b = it_b.next().unwrap_or("");
        loop {
            if slice_a.is_empty() {
                slice_a = match it_a.next() {
                    Some(s) => s,
                    None => return slice_b.is_empty() && it_b.next().is_none(),
                };
            }
            if slice_b.is_empty() {
                slice_b = match it_b.next() {
                    Some(s) => s,
                    None => return false,
                };
            }
            let n = slice_a.len().min(slice_b.len());
            if slice_a.as_bytes()[..n] != slice_b.as_bytes()[..n] {
                return false;
            }
            slice_a = &slice_a[n..];
            slice_b = &slice_b[n..];
        }
    }
}

impl Eq for TextRope {}

impl From<&str> for TextRope {
    fn from(s: &str) -> Self {
        Self::from_str_slice(s)
    }
}

impl From<String> for TextRope {
    fn from(s: String) -> Self {
        Self::from_str_slice(&s)
    }
}

impl TextRope {
    /// Construct an empty `TextRope`.
    #[inline]
    pub const fn new() -> Self {
        Self { root: None }
    }

    /// Construct a `TextRope` from a `&str` in $O(N)$ time.
    pub fn from_str_slice(s: &str) -> Self {
        let leaves = leaves_from_str(s);
        Self {
            root: tree_from_equal_height_nodes(leaves),
        }
    }

    /// Aggregate [`TextSummary`] of the entire rope in $O(1)$.
    #[inline]
    pub fn summary(&self) -> TextSummary {
        self.root
            .as_ref()
            .map_or(TextSummary::EMPTY, |r| r.summary())
    }

    /// Total UTF-8 byte length in $O(1)$.
    #[inline]
    pub fn len(&self) -> usize {
        self.summary().bytes
    }

    /// Returns `true` when the rope contains 0 bytes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Total number of logical lines (`summary.lines + 1`, always `>= 1`).
    #[inline]
    pub fn line_count(&self) -> usize {
        self.summary().lines + 1
    }

    /// Internal B-tree height (`0` for empty or single leaf).
    #[inline]
    pub fn tree_height(&self) -> u8 {
        self.root.as_ref().map_or(0, |r| r.height())
    }

    /// Snap `byte` down to a valid UTF-8 character boundary within `0..=self.len()` in $O(\log N)$.
    pub fn snap_byte_to_char_boundary(&self, byte: usize) -> usize {
        let clamped = byte.min(self.len());
        if clamped == 0 || clamped == self.len() || self.summary().ascii_only {
            return clamped;
        }
        let (chunk, start) = self.chunk_at_byte(clamped);
        let mut local = clamped - start;
        while local > 0 && !chunk.is_char_boundary(local) {
            local -= 1;
        }
        start + local
    }

    /// Return `(leaf_str, leaf_start_byte)` for the leaf containing `byte`
    /// (for `byte == len`, returns the final leaf). $O(\log N)$.
    pub fn chunk_at_byte(&self, byte: usize) -> (&str, usize) {
        let Some(mut cur) = self.root.as_deref() else {
            return ("", 0);
        };
        let target = byte.min(cur.summary().bytes);
        let mut acc_bytes = 0usize;
        loop {
            match cur {
                Node::Leaf { text, .. } => return (text, acc_bytes),
                Node::Internal { children, .. } => {
                    let mut chosen = None;
                    for (i, child) in children.iter().enumerate() {
                        let cb = child.summary().bytes;
                        let is_last = i + 1 == children.len();
                        if target < acc_bytes + cb || (is_last && target <= acc_bytes + cb) {
                            chosen = Some(child.as_ref());
                            break;
                        }
                        acc_bytes += cb;
                    }
                    cur = chosen.expect("clamped target must match a child");
                }
            }
        }
    }

    /// Return the byte at `index` in $O(\log N)$, or `None` if `index >= self.len()`.
    pub fn byte_at(&self, index: usize) -> Option<u8> {
        if index >= self.len() {
            return None;
        }
        let (chunk, start) = self.chunk_at_byte(index);
        chunk.as_bytes().get(index - start).copied()
    }

    /// Return the `char` starting at `byte_index` (if valid boundary and `< len()`) in $O(\log N)$.
    pub fn char_at(&self, byte_index: usize) -> Option<char> {
        if byte_index >= self.len() {
            return None;
        }
        let (chunk, start) = self.chunk_at_byte(byte_index);
        let local = byte_index - start;
        if !chunk.is_char_boundary(local) {
            return None;
        }
        chunk[local..].chars().next()
    }

    /// Locate the byte index of the `newline_idx`-th `b'\n'` (`0`-indexed) and
    /// whether it is immediately preceded by `b'\r'`. $O(\log N)$.
    fn nth_newline_info(&self, newline_idx: usize) -> Option<(usize, bool)> {
        let mut cur = self.root.as_deref()?;
        if newline_idx >= cur.summary().lines {
            return None;
        }
        let mut rem_lines = newline_idx;
        let mut acc_bytes = 0usize;
        loop {
            match cur {
                Node::Leaf { text, .. } => {
                    let bytes = text.as_bytes();
                    for (i, &b) in bytes.iter().enumerate() {
                        if b == b'\n' {
                            if rem_lines == 0 {
                                // Because `\r\n` is never split across leaves, `i > 0` holds
                                // whenever this `\n` is preceded by `\r`.
                                let has_cr = i > 0 && bytes[i - 1] == b'\r';
                                return Some((acc_bytes + i, has_cr));
                            }
                            rem_lines -= 1;
                        }
                    }
                    return None;
                }
                Node::Internal { children, .. } => {
                    for child in children {
                        let cl = child.summary().lines;
                        if rem_lines < cl {
                            cur = child.as_ref();
                            break;
                        }
                        rem_lines -= cl;
                        acc_bytes += child.summary().bytes;
                    }
                }
            }
        }
    }

    /// Return the UTF-8 byte range of logical line `row` **excluding** any trailing `\n` or `\r\n`.
    /// Clamps out-of-range `row` to `len()..len()`. $O(\log N)$.
    pub fn line_byte_range(&self, row: usize) -> Range<usize> {
        let total_lines = self.line_count();
        if row >= total_lines {
            let end = self.len();
            return end..end;
        }
        let start = if row == 0 {
            0
        } else {
            self.nth_newline_info(row - 1)
                .map_or(self.len(), |(nl_byte, _)| nl_byte + 1)
        };
        let end = if row + 1 < total_lines {
            self.nth_newline_info(row)
                .map_or(
                    self.len(),
                    |(nl_byte, has_cr)| {
                        if has_cr { nl_byte - 1 } else { nl_byte }
                    },
                )
        } else {
            self.len()
        };
        start..end.max(start)
    }

    /// Return the UTF-8 byte range of logical line `row` **including** its trailing `\n` or `\r\n`
    /// (if not the final line). $O(\log N)$.
    pub fn line_full_byte_range(&self, row: usize) -> Range<usize> {
        let total_lines = self.line_count();
        if row >= total_lines {
            let end = self.len();
            return end..end;
        }
        let start = if row == 0 {
            0
        } else {
            self.nth_newline_info(row - 1)
                .map_or(self.len(), |(nl_byte, _)| nl_byte + 1)
        };
        let end = if row + 1 < total_lines {
            self.nth_newline_info(row)
                .map_or(self.len(), |(nl_byte, _)| nl_byte + 1)
        } else {
            self.len()
        };
        start..end.max(start)
    }

    /// Borrow or materialize the text of `row` (excluding `\n` / `\r\n`) in $O(\log N)$.
    /// Zero-allocation (`Cow::Borrowed`) whenever the line resides within a single leaf chunk.
    pub fn line_text(&self, row: usize) -> Cow<'_, str> {
        self.slice_cow(self.line_byte_range(row))
    }

    /// Borrow or materialize `range` as `Cow<'_, str>` in $O(\log N + |\text{range}|)$.
    pub fn slice_cow(&self, range: Range<usize>) -> Cow<'_, str> {
        let start = self.snap_byte_to_char_boundary(range.start);
        let end = self.snap_byte_to_char_boundary(range.end).max(start);
        if start == end {
            return Cow::Borrowed("");
        }
        let (chunk, chunk_start) = self.chunk_at_byte(start);
        let local_start = start - chunk_start;
        let local_end = end - chunk_start;
        if local_end <= chunk.len() {
            return Cow::Borrowed(&chunk[local_start..local_end]);
        }
        Cow::Owned(self.slice_to_string(start..end))
    }

    /// Materialize `range` into an owned `String` in $O(\log N + |\text{range}|)$.
    pub fn slice_to_string(&self, range: Range<usize>) -> String {
        let start = self.snap_byte_to_char_boundary(range.start);
        let end = self.snap_byte_to_char_boundary(range.end).max(start);
        if start == end {
            return String::new();
        }
        let mut out = String::with_capacity(end - start);
        if let Some(root) = &self.root {
            collect_slice(root, 0, start, end, &mut out);
        }
        out
    }

    /// Convert a UTF-8 byte offset into a `(row, column)` [`TextPoint`] in $O(\log N)$.
    /// If `byte` sits between `\r` and `\n`, `column` is clamped to the line's content end.
    pub fn byte_to_point(&self, byte: usize) -> TextPoint {
        let Some(mut cur) = self.root.as_deref() else {
            return TextPoint::new(0, 0);
        };
        let target = self.snap_byte_to_char_boundary(byte);
        let mut acc_bytes = 0usize;
        let mut acc_lines = 0usize;
        // Track byte offset immediately after the most recent `\n` seen before `target`.
        let mut line_start_byte = 0usize;

        loop {
            match cur {
                Node::Leaf { text, .. } => {
                    let local_end = target - acc_bytes;
                    let bytes = text.as_bytes();
                    for (i, &b) in bytes[..local_end].iter().enumerate() {
                        if b == b'\n' {
                            acc_lines += 1;
                            line_start_byte = acc_bytes + i + 1;
                        }
                    }
                    let mut col = target - line_start_byte;
                    // If `target` sits right on `\n` of a `\r\n` pair, clamp before `\r`.
                    if local_end < bytes.len()
                        && bytes[local_end] == b'\n'
                        && local_end > 0
                        && bytes[local_end - 1] == b'\r'
                    {
                        col = col.saturating_sub(1);
                    }
                    return TextPoint::new(acc_lines, col);
                }
                Node::Internal { children, .. } => {
                    let mut chosen = None;
                    for (i, child) in children.iter().enumerate() {
                        let cs = child.summary();
                        let is_last = i + 1 == children.len();
                        if target < acc_bytes + cs.bytes
                            || (is_last && target <= acc_bytes + cs.bytes)
                        {
                            chosen = Some(child.as_ref());
                            break;
                        }
                        if cs.lines > 0 {
                            line_start_byte = acc_bytes + cs.bytes - cs.last_line_bytes;
                        }
                        acc_bytes += cs.bytes;
                        acc_lines += cs.lines;
                    }
                    cur = chosen.expect("clamped target must match a child");
                }
            }
        }
    }

    /// Convert a [`TextPoint`] into a UTF-8 byte offset in $O(\log N)$,
    /// clamping out-of-range rows to the last line and out-of-range columns to line end.
    pub fn point_to_byte(&self, point: TextPoint) -> usize {
        let clamped_row = point.row.min(self.line_count().saturating_sub(1));
        let line_range = self.line_byte_range(clamped_row);
        let raw_byte = (line_range.start + point.column).min(line_range.end);
        self.snap_byte_to_char_boundary(raw_byte)
    }

    /// Convert a UTF-8 byte offset into UTF-16 code units in $O(\log N)$ ($O(1)$ for ASCII).
    pub fn byte_to_utf16(&self, byte: usize) -> usize {
        let summary = self.summary();
        let target = self.snap_byte_to_char_boundary(byte);
        if summary.ascii_only {
            return target;
        }
        let Some(mut cur) = self.root.as_deref() else {
            return 0;
        };
        let mut acc_bytes = 0usize;
        let mut acc_u16 = 0usize;
        loop {
            match cur {
                Node::Leaf { text, summary, .. } => {
                    let local = target - acc_bytes;
                    if summary.ascii_only {
                        return acc_u16 + local;
                    }
                    let extra: usize = text[..local].chars().map(char::len_utf16).sum();
                    return acc_u16 + extra;
                }
                Node::Internal { children, .. } => {
                    let mut chosen = None;
                    for (i, child) in children.iter().enumerate() {
                        let cs = child.summary();
                        let is_last = i + 1 == children.len();
                        if target < acc_bytes + cs.bytes
                            || (is_last && target <= acc_bytes + cs.bytes)
                        {
                            chosen = Some(child.as_ref());
                            break;
                        }
                        acc_bytes += cs.bytes;
                        acc_u16 += cs.utf16_cu;
                    }
                    cur = chosen.expect("clamped target must match a child");
                }
            }
        }
    }

    /// Convert a UTF-16 code-unit offset into a valid UTF-8 byte offset in $O(\log N)$
    /// ($O(1)$ for ASCII). Snaps surrogate-pair interiors down to the start of the scalar `char`.
    pub fn utf16_to_byte(&self, utf16: usize) -> usize {
        let summary = self.summary();
        let target = utf16.min(summary.utf16_cu);
        if summary.ascii_only {
            return target;
        }
        let Some(mut cur) = self.root.as_deref() else {
            return 0;
        };
        let mut acc_u16 = 0usize;
        let mut acc_bytes = 0usize;
        loop {
            match cur {
                Node::Leaf { text, summary, .. } => {
                    let rem = target - acc_u16;
                    if summary.ascii_only {
                        return acc_bytes + rem.min(text.len());
                    }
                    let mut u16_pos = 0usize;
                    for (byte_idx, ch) in text.char_indices() {
                        let cu = ch.len_utf16();
                        if rem < u16_pos + cu {
                            return acc_bytes + byte_idx;
                        }
                        u16_pos += cu;
                    }
                    return acc_bytes + text.len();
                }
                Node::Internal { children, .. } => {
                    let mut chosen = None;
                    for (i, child) in children.iter().enumerate() {
                        let cs = child.summary();
                        let is_last = i + 1 == children.len();
                        if target < acc_u16 + cs.utf16_cu
                            || (is_last && target <= acc_u16 + cs.utf16_cu)
                        {
                            chosen = Some(child.as_ref());
                            break;
                        }
                        acc_u16 += cs.utf16_cu;
                        acc_bytes += cs.bytes;
                    }
                    cur = chosen.expect("clamped target must match a child");
                }
            }
        }
    }

    /// Convert a UTF-8 byte offset into a Unicode scalar (`char`) index in $O(\log N)$ ($O(1)$ for ASCII).
    pub fn byte_to_char(&self, byte: usize) -> usize {
        let summary = self.summary();
        let target = self.snap_byte_to_char_boundary(byte);
        if summary.ascii_only {
            return target;
        }
        let Some(mut cur) = self.root.as_deref() else {
            return 0;
        };
        let mut acc_bytes = 0usize;
        let mut acc_chars = 0usize;
        loop {
            match cur {
                Node::Leaf { text, summary, .. } => {
                    let local = target - acc_bytes;
                    if summary.ascii_only {
                        return acc_chars + local;
                    }
                    return acc_chars + text[..local].chars().count();
                }
                Node::Internal { children, .. } => {
                    let mut chosen = None;
                    for (i, child) in children.iter().enumerate() {
                        let cs = child.summary();
                        let is_last = i + 1 == children.len();
                        if target < acc_bytes + cs.bytes
                            || (is_last && target <= acc_bytes + cs.bytes)
                        {
                            chosen = Some(child.as_ref());
                            break;
                        }
                        acc_bytes += cs.bytes;
                        acc_chars += cs.chars;
                    }
                    cur = chosen.expect("clamped target must match a child");
                }
            }
        }
    }

    /// Convert a Unicode scalar (`char`) index into a UTF-8 byte offset in $O(\log N)$ ($O(1)$ for ASCII).
    pub fn char_to_byte(&self, char_idx: usize) -> usize {
        let summary = self.summary();
        let target = char_idx.min(summary.chars);
        if summary.ascii_only {
            return target;
        }
        let Some(mut cur) = self.root.as_deref() else {
            return 0;
        };
        let mut acc_chars = 0usize;
        let mut acc_bytes = 0usize;
        loop {
            match cur {
                Node::Leaf { text, summary, .. } => {
                    let rem = target - acc_chars;
                    if summary.ascii_only {
                        return acc_bytes + rem.min(text.len());
                    }
                    for (k, (byte_idx, _)) in text.char_indices().enumerate() {
                        if k == rem {
                            return acc_bytes + byte_idx;
                        }
                    }
                    return acc_bytes + text.len();
                }
                Node::Internal { children, .. } => {
                    let mut chosen = None;
                    for (i, child) in children.iter().enumerate() {
                        let cs = child.summary();
                        let is_last = i + 1 == children.len();
                        if target < acc_chars + cs.chars
                            || (is_last && target <= acc_chars + cs.chars)
                        {
                            chosen = Some(child.as_ref());
                            break;
                        }
                        acc_chars += cs.chars;
                        acc_bytes += cs.bytes;
                    }
                    cur = chosen.expect("clamped target must match a child");
                }
            }
        }
    }

    /// Replace UTF-8 byte `range` with `inserted` in $O(\log N + |\text{inserted}|)$.
    pub fn replace(&mut self, range: Range<usize>, inserted: &str) {
        let start = self.snap_byte_to_char_boundary(range.start);
        let end = self.snap_byte_to_char_boundary(range.end).max(start);
        if start == end && inserted.is_empty() {
            return;
        }
        let ins_tree = tree_from_equal_height_nodes(leaves_from_str(inserted));
        let Some(root) = self.root.take() else {
            self.root = ins_tree;
            return;
        };
        let (left, rest) = split_tree_at_byte(&root, start);
        let right = match rest {
            Some(r) => split_tree_at_byte(&r, end - start).1,
            None => None,
        };
        self.root = concat_trees(concat_trees(left, ins_tree), right);
    }

    /// Iterate over all leaf `&str` chunks in document order.
    pub fn chunks(&self) -> RopeChunks<'_> {
        let mut stack = SmallVec::<[(&Node, usize); 12]>::new();
        if let Some(root) = self.root.as_deref() {
            stack.push((root, 0));
        }
        RopeChunks { stack }
    }

    /// Debug/test helper asserting all B-tree structural and `\r\n` invariants.
    pub fn assert_invariants(&self) {
        let Some(root) = &self.root else {
            return;
        };
        fn check(node: &Node) -> (u8, TextSummary, Option<u8>, Option<u8>) {
            match node {
                Node::Leaf { summary, text } => {
                    assert!(
                        !text.is_empty(),
                        "non-empty rope must not contain empty leaf"
                    );
                    assert!(
                        text.len() <= MAX_LEAF_BYTES,
                        "leaf exceeded MAX_LEAF_BYTES: {}",
                        text.len()
                    );
                    assert_eq!(*summary, TextSummary::from_str_slice(text));
                    let raw = text.as_bytes();
                    (0, *summary, raw.first().copied(), raw.last().copied())
                }
                Node::Internal {
                    height,
                    summary,
                    children,
                } => {
                    assert!(
                        (2..=MAX_CHILDREN).contains(&children.len()),
                        "internal child count out of bounds: {}",
                        children.len()
                    );
                    let mut agg = TextSummary::EMPTY;
                    let mut prev_last: Option<u8> = None;
                    let mut first_byte: Option<u8> = None;
                    let mut last_byte: Option<u8> = None;
                    for child in children {
                        let (ch_h, ch_sum, ch_first, ch_last) = check(child);
                        assert_eq!(ch_h + 1, *height, "unbalanced B-tree height");
                        assert!(
                            !(prev_last == Some(b'\r') && ch_first == Some(b'\n')),
                            "CRLF split across adjacent B-tree leaves"
                        );
                        if first_byte.is_none() {
                            first_byte = ch_first;
                        }
                        last_byte = ch_last;
                        prev_last = ch_last;
                        agg = agg.combine(ch_sum);
                    }
                    assert_eq!(agg, *summary, "cached TextSummary mismatch");
                    (*height, agg, first_byte, last_byte)
                }
            }
        }
        check(root);
    }
}

fn collect_slice(node: &Node, node_start: usize, start: usize, end: usize, out: &mut String) {
    let node_end = node_start + node.summary().bytes;
    if end <= node_start || start >= node_end {
        return;
    }
    match node {
        Node::Leaf { text, .. } => {
            let s = start.saturating_sub(node_start).min(text.len());
            let e = (end - node_start).min(text.len());
            if s < e {
                out.push_str(&text[s..e]);
            }
        }
        Node::Internal { children, .. } => {
            let mut offset = node_start;
            for child in children {
                let cb = child.summary().bytes;
                if offset + cb > start && offset < end {
                    collect_slice(child, offset, start, end, out);
                }
                offset += cb;
            }
        }
    }
}

/// Forward iterator over leaf `&str` slices of a [`TextRope`].
pub struct RopeChunks<'a> {
    stack: SmallVec<[(&'a Node, usize); 12]>,
}

impl<'a> Iterator for RopeChunks<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<Self::Item> {
        while let Some((node, idx)) = self.stack.pop() {
            match node {
                Node::Leaf { text, .. } => return Some(text),
                Node::Internal { children, .. } => {
                    if idx < children.len() {
                        self.stack.push((node, idx + 1));
                        self.stack.push((children[idx].as_ref(), 0));
                    }
                }
            }
        }
        None
    }
}
