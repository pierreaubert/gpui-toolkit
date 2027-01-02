//! Incremental $O(\text{tail})$ Markdown streaming accumulator and GFM task-list source mutator.

use super::parser::{
    IncrementalParseState, IncrementalSourceHasher, MarkdownDocument, MdBlock, TocEntry,
    append_block_plain_text, parse_slice_with_state, parse_slice_with_state_and_base_slugs,
};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone)]
struct ReusableDoc {
    materialized_blocks: usize,
    materialized_toc: usize,
    materialized_plain_bytes: usize,
    doc: MarkdownDocument,
}

#[derive(Debug, Default)]
struct ReusableSnapshotState {
    last_snapshot_sealed: (usize, usize, usize),
    doc: Option<ReusableDoc>,
}

/// Incremental streaming Markdown buffer for LLM/chat token streams.
///
/// Seals completed top-level blocks (`Vec<MdBlock>`) once two subsequent blocks have
/// started outside open code/math/details fences, so each new token chunk only re-parses
/// the active mutable tail in $O(\text{tail})$ time while producing a final
/// [`MarkdownDocument`] identical to [`MarkdownDocument::parse`].
#[derive(Debug)]
pub struct MarkdownStreamBuffer {
    source: String,
    source_hasher: IncrementalSourceHasher,
    sealed_byte_len: usize,
    sealed_blocks: Vec<MdBlock>,
    sealed_source_ranges: Vec<Range<usize>>,
    sealed_toc: Vec<TocEntry>,
    sealed_plain_text: String,
    sealed_plain_ranges: Vec<Range<usize>>,
    sealed_state: IncrementalParseState,
    has_global_refs: bool,
    cached_doc: OnceLock<Arc<MarkdownDocument>>,
    reusable_state: Mutex<ReusableSnapshotState>,
}

impl Clone for MarkdownStreamBuffer {
    fn clone(&self) -> Self {
        let last_snapshot_sealed = self
            .reusable_state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_snapshot_sealed;
        Self {
            source: self.source.clone(),
            source_hasher: self.source_hasher.clone(),
            sealed_byte_len: self.sealed_byte_len,
            sealed_blocks: self.sealed_blocks.clone(),
            sealed_source_ranges: self.sealed_source_ranges.clone(),
            sealed_toc: self.sealed_toc.clone(),
            sealed_plain_text: self.sealed_plain_text.clone(),
            sealed_plain_ranges: self.sealed_plain_ranges.clone(),
            sealed_state: self.sealed_state.clone(),
            has_global_refs: self.has_global_refs,
            cached_doc: self.cached_doc.clone(),
            reusable_state: Mutex::new(ReusableSnapshotState {
                last_snapshot_sealed,
                doc: None,
            }),
        }
    }
}

impl Default for MarkdownStreamBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl MarkdownStreamBuffer {
    /// Create an empty streaming Markdown buffer.
    pub fn new() -> Self {
        Self {
            source: String::new(),
            source_hasher: IncrementalSourceHasher::new(),
            sealed_byte_len: 0,
            sealed_blocks: Vec::new(),
            sealed_source_ranges: Vec::new(),
            sealed_toc: Vec::new(),
            sealed_plain_text: String::new(),
            sealed_plain_ranges: Vec::new(),
            sealed_state: IncrementalParseState::default(),
            has_global_refs: false,
            cached_doc: OnceLock::new(),
            reusable_state: Mutex::new(ReusableSnapshotState::default()),
        }
    }

    /// Create a streaming buffer initialized with `source`.
    pub fn with_source(source: impl Into<String>) -> Self {
        let mut buf = Self::new();
        let initial = source.into();
        buf.push_chunk(&initial);
        buf
    }

    /// Append a streamed UTF-8 token chunk and incrementally seal any newly finalized blocks.
    pub fn push_chunk(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        // Reclaim the previous snapshot's owned `MarkdownDocument` when no
        // external caller holds an `Arc` clone, so the next `document()` call
        // updates only the newly sealed delta + active tail in place instead of
        // deep-cloning all sealed blocks and `plain_text` on every chunk.
        if let Some(prev_arc) = self.cached_doc.take() {
            let state = self
                .reusable_state
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !self.has_global_refs
                && let Ok(prev_doc) = Arc::try_unwrap(prev_arc)
            {
                let (materialized_blocks, materialized_toc, materialized_plain_bytes) =
                    state.last_snapshot_sealed;
                state.doc = Some(ReusableDoc {
                    materialized_blocks,
                    materialized_toc,
                    materialized_plain_bytes,
                    doc: prev_doc,
                });
            }
        }

        let mut check_from = self.source.len().saturating_sub(8);
        // The window start may land inside a multi-byte character (routine for
        // CJK/emoji token streams); snap back to a char boundary. Snapping
        // backward only enlarges the scan window, so a "]:" definition spanning
        // the chunk boundary is still caught (index 0 is always a boundary).
        while check_from > 0 && !self.source.is_char_boundary(check_from) {
            check_from -= 1;
        }
        self.source.push_str(chunk);
        self.source_hasher.update(chunk.as_bytes());

        if !self.has_global_refs && contains_ref_or_footnote_def(&self.source[check_from..]) {
            self.has_global_refs = true;
            self.reusable_state
                .get_mut()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .doc = None;
        }

        if !self.has_global_refs && chunk.contains('\n') {
            self.try_seal_completed_blocks();
        }
    }

    /// Reset the buffer to an empty state.
    pub fn clear(&mut self) {
        self.source.clear();
        self.source_hasher = IncrementalSourceHasher::new();
        self.sealed_byte_len = 0;
        self.sealed_blocks.clear();
        self.sealed_source_ranges.clear();
        self.sealed_toc.clear();
        self.sealed_plain_text.clear();
        self.sealed_plain_ranges.clear();
        self.sealed_state = IncrementalParseState::default();
        self.has_global_refs = false;
        let _ = self.cached_doc.take();
        *self
            .reusable_state
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = ReusableSnapshotState::default();
    }

    /// Full accumulated Markdown source string.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Number of top-level blocks permanently frozen in the sealed prefix.
    pub fn sealed_block_count(&self) -> usize {
        self.sealed_blocks.len()
    }

    /// Byte offset in [`Self::source`] up to which blocks are sealed and never re-parsed.
    pub fn sealed_byte_len(&self) -> usize {
        self.sealed_byte_len
    }

    /// Obtain the current whole-document AST snapshot, re-parsing only the unsealed tail
    /// (and auto-closing unclosed code/math fences in the live preview).
    pub fn document(&self) -> Arc<MarkdownDocument> {
        self.cached_doc
            .get_or_init(|| Arc::new(self.build_snapshot()))
            .clone()
    }

    fn try_seal_completed_blocks(&mut self) {
        let tail = &self.source[self.sealed_byte_len..];
        // Fast check: need at least two blank-line separations in tail to have >= 3 blocks.
        if count_blank_separators_outside_fences(tail) < 2 {
            return;
        }

        let mut probe_state = IncrementalParseState {
            slug_counts: HashMap::new(),
            task_counter: self.sealed_state.task_counter,
            block_index_offset: self.sealed_state.block_index_offset,
            source_byte_offset: self.sealed_state.source_byte_offset,
            footnote_numbers: HashMap::new(),
        };
        let parsed = parse_slice_with_state_and_base_slugs(
            tail,
            &mut probe_state,
            Some(&self.sealed_state.slug_counts),
            true,
        );
        if parsed.had_unclosed_details || parsed.blocks.len() < 3 {
            return;
        }

        // Keep the last 2 top-level blocks unsealed so loose-list continuations, Setext
        // headings, table separator rows, and active open fences can still mutate freely.
        let seal_count = parsed.blocks.len() - 2;
        let next_unsealed_global_start = parsed.block_source_ranges[seal_count].start;
        if next_unsealed_global_start <= self.sealed_byte_len {
            return;
        }
        let seal_slice = &self.source[self.sealed_byte_len..next_unsealed_global_start];
        if has_unclosed_fence_or_math_or_details(seal_slice) {
            return;
        }

        let sealed_parsed = parse_slice_with_state(seal_slice, &mut self.sealed_state, true);
        if sealed_parsed.had_unclosed_details || sealed_parsed.blocks.is_empty() {
            return;
        }

        for block in &sealed_parsed.blocks {
            if !self.sealed_plain_text.is_empty() && !self.sealed_plain_text.ends_with("\n\n") {
                self.sealed_plain_text.push_str("\n\n");
            }
            let p_start = self.sealed_plain_text.len();
            append_block_plain_text(block, &mut self.sealed_plain_text);
            let p_end = self.sealed_plain_text.len();
            self.sealed_plain_ranges.push(p_start..p_end);
        }

        self.sealed_state.block_index_offset += sealed_parsed.blocks.len();
        self.sealed_state.source_byte_offset = next_unsealed_global_start;
        self.sealed_byte_len = next_unsealed_global_start;

        self.sealed_blocks.extend(sealed_parsed.blocks);
        self.sealed_source_ranges
            .extend(sealed_parsed.block_source_ranges);
        self.sealed_toc.extend(sealed_parsed.toc);
    }

    fn build_snapshot(&self) -> MarkdownDocument {
        let source_hash = self.source_hasher.finish();
        if self.has_global_refs {
            let preview = auto_close_unclosed_math(&self.source);
            let mut doc = MarkdownDocument::parse(preview.as_ref());
            doc.source_hash = source_hash;
            doc.source_len = self.source.len();
            return doc;
        }

        let tail = &self.source[self.sealed_byte_len..];
        let tail_preview = auto_close_unclosed_math(tail);

        let mut tail_state = IncrementalParseState {
            slug_counts: HashMap::new(),
            task_counter: self.sealed_state.task_counter,
            block_index_offset: self.sealed_state.block_index_offset,
            source_byte_offset: self.sealed_state.source_byte_offset,
            footnote_numbers: HashMap::new(),
        };
        let tail_parsed = parse_slice_with_state_and_base_slugs(
            tail_preview.as_ref(),
            &mut tail_state,
            Some(&self.sealed_state.slug_counts),
            true,
        );

        let sealed_blocks_len = self.sealed_blocks.len();
        let sealed_toc_len = self.sealed_toc.len();
        let sealed_plain_len = self.sealed_plain_text.len();

        let reused = {
            let mut state = self
                .reusable_state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.last_snapshot_sealed = (sealed_blocks_len, sealed_toc_len, sealed_plain_len);
            state.doc.take()
        };

        let max_len = self.source.len();

        if let Some(reused) = reused
            && reused.materialized_blocks <= sealed_blocks_len
            && reused.materialized_toc <= sealed_toc_len
            && reused.materialized_plain_bytes <= sealed_plain_len
            && reused.doc.blocks.len() >= reused.materialized_blocks
            && reused.doc.block_source_ranges.len() >= reused.materialized_blocks
            && reused.doc.toc.len() >= reused.materialized_toc
            && reused.doc.plain_text.len() >= reused.materialized_plain_bytes
            && reused.doc.block_plain_ranges.len() >= reused.materialized_blocks
        {
            let mut doc = reused.doc;
            doc.blocks.truncate(reused.materialized_blocks);
            doc.block_source_ranges.truncate(reused.materialized_blocks);
            doc.toc.truncate(reused.materialized_toc);
            doc.plain_text.truncate(reused.materialized_plain_bytes);
            doc.block_plain_ranges.truncate(reused.materialized_blocks);

            if reused.materialized_blocks < sealed_blocks_len {
                doc.blocks.extend(
                    self.sealed_blocks[reused.materialized_blocks..]
                        .iter()
                        .cloned(),
                );
                doc.block_source_ranges.extend(
                    self.sealed_source_ranges[reused.materialized_blocks..]
                        .iter()
                        .cloned(),
                );
                doc.block_plain_ranges.extend(
                    self.sealed_plain_ranges[reused.materialized_blocks..]
                        .iter()
                        .cloned(),
                );
            }
            if reused.materialized_toc < sealed_toc_len {
                doc.toc
                    .extend(self.sealed_toc[reused.materialized_toc..].iter().cloned());
            }
            if reused.materialized_plain_bytes < sealed_plain_len {
                doc.plain_text
                    .push_str(&self.sealed_plain_text[reused.materialized_plain_bytes..]);
            }

            doc.blocks.extend(tail_parsed.blocks);
            for r in tail_parsed.block_source_ranges {
                doc.block_source_ranges
                    .push(r.start.min(max_len)..r.end.min(max_len));
            }
            doc.toc.extend(tail_parsed.toc);
            doc.footnotes = tail_parsed.footnotes;

            for block in &doc.blocks[sealed_blocks_len..] {
                if !doc.plain_text.is_empty() && !doc.plain_text.ends_with("\n\n") {
                    doc.plain_text.push_str("\n\n");
                }
                let start = doc.plain_text.len();
                append_block_plain_text(block, &mut doc.plain_text);
                let end = doc.plain_text.len();
                doc.block_plain_ranges.push(start..end);
            }

            doc.source_hash = source_hash;
            doc.source_len = self.source.len();
            return doc;
        }

        let mut blocks = Vec::with_capacity(sealed_blocks_len + tail_parsed.blocks.len());
        blocks.extend(self.sealed_blocks.iter().cloned());
        blocks.extend(tail_parsed.blocks);

        let mut block_source_ranges = Vec::with_capacity(
            self.sealed_source_ranges.len() + tail_parsed.block_source_ranges.len(),
        );
        block_source_ranges.extend(self.sealed_source_ranges.iter().cloned());
        for r in tail_parsed.block_source_ranges {
            block_source_ranges.push(r.start.min(max_len)..r.end.min(max_len));
        }

        let mut toc = Vec::with_capacity(sealed_toc_len + tail_parsed.toc.len());
        toc.extend(self.sealed_toc.iter().cloned());
        toc.extend(tail_parsed.toc);

        let mut plain_text = self.sealed_plain_text.clone();
        let mut block_plain_ranges =
            Vec::with_capacity(self.sealed_plain_ranges.len() + (blocks.len() - sealed_blocks_len));
        block_plain_ranges.extend(self.sealed_plain_ranges.iter().cloned());

        for block in &blocks[sealed_blocks_len..] {
            if !plain_text.is_empty() && !plain_text.ends_with("\n\n") {
                plain_text.push_str("\n\n");
            }
            let start = plain_text.len();
            append_block_plain_text(block, &mut plain_text);
            let end = plain_text.len();
            block_plain_ranges.push(start..end);
        }

        MarkdownDocument {
            blocks,
            toc,
            footnotes: tail_parsed.footnotes,
            plain_text,
            block_plain_ranges,
            block_source_ranges,
            source_hash,
            source_len: self.source.len(),
        }
    }
}

fn contains_ref_or_footnote_def(s: &str) -> bool {
    s.contains("]:")
}

fn count_blank_separators_outside_fences(s: &str) -> usize {
    let mut active_fence: Option<(u8, usize)> = None;
    let mut prev_blank = false;
    let mut blank_transitions = 0usize;

    for line in s.lines() {
        let stripped = strip_quote_and_indent(line);
        if let Some((f_ch, f_len)) = active_fence {
            if is_closing_fence(stripped, f_ch, f_len) {
                active_fence = None;
            }
            prev_blank = false;
            continue;
        }
        if let Some(fence) = detect_opening_fence(stripped) {
            active_fence = Some(fence);
            prev_blank = false;
            continue;
        }
        let is_blank = line.trim().is_empty();
        if is_blank && !prev_blank {
            blank_transitions += 1;
        }
        prev_blank = is_blank;
    }

    blank_transitions
}

fn has_unclosed_fence_or_math_or_details(s: &str) -> bool {
    let mut active_fence: Option<(u8, usize)> = None;
    let mut math_dollars_double = 0usize;
    let mut details_depth = 0isize;

    for line in s.lines() {
        let stripped = strip_quote_and_indent(line);
        if let Some((f_ch, f_len)) = active_fence {
            if is_closing_fence(stripped, f_ch, f_len) {
                active_fence = None;
            }
            continue;
        }
        if let Some(fence) = detect_opening_fence(stripped) {
            active_fence = Some(fence);
            continue;
        }

        let lower = stripped.to_ascii_lowercase();
        if lower.contains("<details") {
            details_depth += 1;
        }
        if lower.contains("</details>") {
            details_depth -= 1;
        }

        math_dollars_double += count_unescaped_double_dollar(line);
    }

    active_fence.is_some() || details_depth > 0 || !math_dollars_double.is_multiple_of(2)
}

fn auto_close_unclosed_math(tail: &str) -> std::borrow::Cow<'_, str> {
    let mut active_fence: Option<(u8, usize)> = None;
    let mut double_dollars = 0usize;

    for line in tail.lines() {
        let stripped = strip_quote_and_indent(line);
        if let Some((f_ch, f_len)) = active_fence {
            if is_closing_fence(stripped, f_ch, f_len) {
                active_fence = None;
            }
            continue;
        }
        if let Some(fence) = detect_opening_fence(stripped) {
            active_fence = Some(fence);
            continue;
        }
        double_dollars += count_unescaped_double_dollar(line);
    }

    // Note: `pulldown_cmark` natively auto-closes unclosed ``` / ~~~ code fences at EOF.
    // For unclosed `$$` display math outside code fences, append a preview closing `$$`.
    if active_fence.is_none() && !double_dollars.is_multiple_of(2) {
        let mut owned = String::with_capacity(tail.len() + 4);
        owned.push_str(tail);
        if !owned.ends_with('\n') {
            owned.push('\n');
        }
        owned.push_str("$$");
        std::borrow::Cow::Owned(owned)
    } else {
        std::borrow::Cow::Borrowed(tail)
    }
}

fn count_unescaped_double_dollar(line: &str) -> usize {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_inline_code = false;
    let mut count = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            i += 1;
            continue;
        }
        if !in_inline_code && i + 1 < bytes.len() && bytes[i] == b'$' && bytes[i + 1] == b'$' {
            count += 1;
            i += 2;
            continue;
        }
        i += 1;
    }
    count
}

fn strip_quote_and_indent(mut line: &str) -> &str {
    loop {
        let spaces = line.bytes().take_while(|&b| b == b' ').count().min(3);
        let after_sp = &line[spaces..];
        if let Some(after_gt) = after_sp.strip_prefix('>') {
            line = after_gt.strip_prefix(' ').unwrap_or(after_gt);
        } else {
            return after_sp;
        }
    }
}

fn detect_opening_fence(trimmed: &str) -> Option<(u8, usize)> {
    let first = *trimmed.as_bytes().first()?;
    if first != b'`' && first != b'~' {
        return None;
    }
    let count = trimmed.bytes().take_while(|&b| b == first).count();
    if count < 3 {
        return None;
    }
    let info = &trimmed[count..];
    // CommonMark: backtick fence info strings cannot contain backticks.
    if first == b'`' && info.contains('`') {
        return None;
    }
    Some((first, count))
}

fn is_closing_fence(trimmed: &str, fence_char: u8, min_len: usize) -> bool {
    let count = trimmed.bytes().take_while(|&b| b == fence_char).count();
    count >= min_len
        && trimmed[count..]
            .bytes()
            .all(|b| b == b' ' || b == b'\t' || b == b'\r')
}

/// Toggle the `task_index`-th GFM task list item (`- [ ]` <-> `- [x]`) in `source`
/// outside fenced code blocks while preserving exact surrounding formatting and byte offsets.
pub fn toggle_markdown_task(source: &str, task_index: usize, checked: bool) -> String {
    let mut active_fence: Option<(u8, usize)> = None;
    let mut in_list_context = false;
    let mut seen_tasks = 0usize;
    let mut line_start = 0usize;

    for raw_line in source.split_inclusive('\n') {
        let line_no_nl = raw_line.trim_end_matches(['\r', '\n']);
        let stripped = strip_quote_and_indent(line_no_nl);

        if let Some((f_ch, f_len)) = active_fence {
            if is_closing_fence(stripped, f_ch, f_len) {
                active_fence = None;
            }
            line_start += raw_line.len();
            continue;
        }

        if let Some(fence) = detect_opening_fence(stripped) {
            active_fence = Some(fence);
            line_start += raw_line.len();
            continue;
        }

        if line_no_nl.trim().is_empty() {
            line_start += raw_line.len();
            continue;
        }

        // Top-level 4-space indented code block (when not inside a list or blockquote)
        let has_quote = line_no_nl.trim_start_matches(' ').starts_with('>');
        let leading_spaces = line_no_nl.bytes().take_while(|&b| b == b' ').count();
        if !has_quote && !in_list_context && leading_spaces >= 4 {
            line_start += raw_line.len();
            continue;
        }

        if let Some(rel_check_char_idx) = find_task_marker_in_line(line_no_nl) {
            in_list_context = true;
            if seen_tasks == task_index {
                let global_idx = line_start + rel_check_char_idx;
                let mut out = String::with_capacity(source.len());
                out.push_str(&source[..global_idx]);
                out.push(if checked { 'x' } else { ' ' });
                out.push_str(&source[global_idx + 1..]);
                return out;
            }
            seen_tasks += 1;
        } else {
            in_list_context =
                is_any_list_item(line_no_nl) || (in_list_context && leading_spaces >= 2);
        }

        line_start += raw_line.len();
    }

    source.to_string()
}

fn is_any_list_item(line: &str) -> bool {
    let after_quotes = strip_all_quotes_and_ws(line);
    if after_quotes.starts_with("- ")
        || after_quotes.starts_with("* ")
        || after_quotes.starts_with("+ ")
        || after_quotes.starts_with("-\t")
        || after_quotes.starts_with("*\t")
        || after_quotes.starts_with("+\t")
    {
        return true;
    }
    let digits = after_quotes.bytes().take_while(u8::is_ascii_digit).count();
    (1..=9).contains(&digits)
        && (after_quotes[digits..].starts_with(". ")
            || after_quotes[digits..].starts_with(") ")
            || after_quotes[digits..].starts_with(".\t")
            || after_quotes[digits..].starts_with(")\t"))
}

fn strip_all_quotes_and_ws(line: &str) -> &str {
    let mut idx = 0usize;
    let bytes = line.as_bytes();
    while idx < bytes.len() {
        while idx < bytes.len() && (bytes[idx] == b' ' || bytes[idx] == b'\t') {
            idx += 1;
        }
        if idx < bytes.len() && bytes[idx] == b'>' {
            idx += 1;
        } else {
            break;
        }
    }
    &line[idx..]
}

fn find_task_marker_in_line(line: &str) -> Option<usize> {
    let rest = strip_all_quotes_and_ws(line);
    let prefix_len = line.len() - rest.len();

    let after_marker_offset = if rest.starts_with("- ")
        || rest.starts_with("* ")
        || rest.starts_with("+ ")
        || rest.starts_with("-\t")
        || rest.starts_with("*\t")
        || rest.starts_with("+\t")
    {
        2usize
    } else {
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        if !(1..=9).contains(&digits) {
            return None;
        }
        let after_d = &rest[digits..];
        if after_d.starts_with(". ")
            || after_d.starts_with(") ")
            || after_d.starts_with(".\t")
            || after_d.starts_with(")\t")
        {
            digits + 2
        } else {
            return None;
        }
    };

    let after_marker = &rest[after_marker_offset..];
    let extra_ws = after_marker
        .bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count();
    let candidate = &after_marker[extra_ws..];
    let cand_bytes = candidate.as_bytes();
    (cand_bytes.len() >= 3
        && cand_bytes[0] == b'['
        && matches!(cand_bytes[1], b' ' | b'x' | b'X')
        && cand_bytes[2] == b']'
        && (cand_bytes.len() == 3 || matches!(cand_bytes[3], b' ' | b'\t')))
    .then_some(prefix_len + after_marker_offset + extra_ws + 1)
}
