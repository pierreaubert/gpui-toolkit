//! Single-pass whole-document `pulldown_cmark` AST parser and `MarkdownDocument` cache model.

use super::inline::{
    InlineBuilder, InlineRuns, InlineStyle, format_superscript_number, handle_inline_html_token,
    parse_inline_runs,
};
use super::math::{MathNode, parse_math};
use super::mermaid::{MermaidDiagram, MermaidError, parse_mermaid};
use super::table::compute_natural_column_widths;
use crate::syntax::SyntaxLanguage;
use gpui::SharedString;
use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use rustc_hash::FxHasher;
use std::collections::HashMap;
use std::hash::Hasher;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static PARSE_INVOCATIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static THREAD_PARSE_INVOCATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// GitHub-flavored Markdown alert callout variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MdAlertKind {
    /// `> [!NOTE]`
    Note,
    /// `> [!TIP]`
    Tip,
    /// `> [!IMPORTANT]`
    Important,
    /// `> [!WARNING]`
    Warning,
    /// `> [!CAUTION]`
    Caution,
}

impl MdAlertKind {
    /// Canonical title displayed in the alert header.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Note => "Note",
            Self::Tip => "Tip",
            Self::Important => "Important",
            Self::Warning => "Warning",
            Self::Caution => "Caution",
        }
    }

    /// Concise Unicode badge glyph for the alert header.
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Note => "ℹ",
            Self::Tip => "💡",
            Self::Important => "💬",
            Self::Warning => "⚠",
            Self::Caution => "⛔",
        }
    }
}

/// Column alignment in a GFM pipe table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MdColumnAlign {
    /// Unspecified alignment (renders start-aligned).
    #[default]
    None,
    /// `:---` left-aligned.
    Left,
    /// `:---:` center-aligned.
    Center,
    /// `---:` right-aligned.
    Right,
}

impl From<Alignment> for MdColumnAlign {
    fn from(value: Alignment) -> Self {
        match value {
            Alignment::None => Self::None,
            Alignment::Left => Self::Left,
            Alignment::Center => Self::Center,
            Alignment::Right => Self::Right,
        }
    }
}

/// Pre-parsed GFM table with column alignments and natural pixel width estimates.
#[derive(Debug, Clone, PartialEq)]
pub struct MdTable {
    /// Per-column horizontal alignment.
    pub alignments: Vec<MdColumnAlign>,
    /// Header cells.
    pub headers: Vec<InlineRuns>,
    /// Body rows.
    pub rows: Vec<Vec<InlineRuns>>,
    /// Natural column widths in logical pixels (clamped to `[80.0, 420.0]`).
    pub column_widths: Vec<f32>,
}

/// One item inside an ordered, unordered, or task list.
#[derive(Debug, Clone, PartialEq)]
pub struct MdListItem {
    /// `Some(true/false)` for GFM task list items (`- [x]` / `- [ ]`), `None` for normal bullets.
    pub checked: Option<bool>,
    /// Zero-based document task index matching [`super::stream::toggle_markdown_task`].
    pub task_index: Option<usize>,
    /// Nested blocks inside this list item (paragraphs, sub-lists, code blocks, quotes).
    pub blocks: Vec<MdBlock>,
}

/// Footnote definition (`[^id]: ...`) collected at document end.
#[derive(Debug, Clone, PartialEq)]
pub struct MdFootnote {
    /// Raw footnote label (`id` in `[^id]`).
    pub name: SharedString,
    /// 1-based display number assigned in reference/definition order.
    pub number: usize,
    /// Anchor slug (`fn-{name}`).
    pub slug: SharedString,
    /// Body blocks inside the footnote definition.
    pub blocks: Vec<MdBlock>,
}

/// Table-of-contents heading entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    /// Heading level (`1..=6`).
    pub level: u8,
    /// Plain heading title.
    pub title: SharedString,
    /// Deduplicated GitHub-style `#slug` identifier (without leading `#`).
    pub slug: SharedString,
    /// Index of the containing top-level block in [`MarkdownDocument::blocks`].
    pub block_index: usize,
}

/// Rich block AST node produced by single-pass `pulldown_cmark` parsing.
#[derive(Debug, Clone, PartialEq)]
pub enum MdBlock {
    /// Heading `H1`–`H6` with deduplicated anchor slug.
    Heading {
        /// Heading level (`1..=6`).
        level: u8,
        /// Anchor slug (without `#`).
        slug: SharedString,
        /// Styled heading spans.
        inline: InlineRuns,
    },
    /// Rich inline paragraph.
    Paragraph(InlineRuns),
    /// Fenced or indented code block.
    CodeBlock {
        /// Raw fence info label (if any).
        info: Option<SharedString>,
        /// Resolved syntax language.
        language: SyntaxLanguage,
        /// Code body without surrounding fences.
        code: SharedString,
    },
    /// Display LaTeX math block (`$$...$$` or ```` ```math ````).
    MathBlock {
        /// Raw LaTeX expression.
        latex: SharedString,
        /// Pre-parsed math AST.
        ast: Arc<MathNode>,
    },
    /// Mermaid diagram fence (```` ```mermaid ````) with pre-computed `Scene2D` layout or fallback error.
    Mermaid {
        /// Raw Mermaid source.
        source: SharedString,
        /// Pre-parsed diagram layout or unsupported-syntax error.
        diagram: Arc<Result<MermaidDiagram, MermaidError>>,
    },
    /// Unordered, ordered, or task list (supports arbitrary nesting).
    List {
        /// Whether items are numbered.
        ordered: bool,
        /// Starting number for ordered lists (usually `1`).
        start: u64,
        /// List items.
        items: Vec<MdListItem>,
    },
    /// Standard nested blockquote (`> ...`).
    BlockQuote(Vec<MdBlock>),
    /// GFM callout alert (`> [!NOTE]`, `[!TIP]`, `[!IMPORTANT]`, `[!WARNING]`, `[!CAUTION]`).
    Alert {
        /// Semantic alert kind.
        kind: MdAlertKind,
        /// Body blocks inside the alert.
        blocks: Vec<MdBlock>,
    },
    /// Aligned GFM table.
    Table(MdTable),
    /// Standalone or block-promoted image (`![alt](url "title")`).
    Image {
        /// Image URL or local path.
        url: SharedString,
        /// Accessible alternative text.
        alt: SharedString,
        /// Optional image title / caption.
        title: Option<SharedString>,
    },
    /// Thematic break (`---`, `***`, `___`).
    HorizontalRule,
    /// Collapsible HTML `<details><summary>...</summary>...</details>` section.
    Details {
        /// Clickable summary header runs.
        summary: InlineRuns,
        /// True when `<details open>` was specified.
        open_by_default: bool,
        /// Collapsible inner blocks.
        blocks: Vec<MdBlock>,
    },
}

/// Immutable, shareable whole-document Markdown AST cached across GPUI frames.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkdownDocument {
    /// Top-level document blocks.
    pub blocks: Vec<MdBlock>,
    /// Extracted Table of Contents with deduplicated slugs.
    pub toc: Vec<TocEntry>,
    /// Collected footnote definitions in display order.
    pub footnotes: Vec<MdFootnote>,
    /// Flattened readable plain text of the entire document.
    pub plain_text: String,
    /// Per-top-level-block byte range inside `plain_text` for cross-block selection/copy.
    pub block_plain_ranges: Vec<Range<usize>>,
    /// Per-top-level-block byte range inside the original Markdown source.
    pub block_source_ranges: Vec<Range<usize>>,
    /// Fast 64-bit `FxHash` of the source text.
    pub source_hash: u64,
    /// Byte length of the source text.
    pub source_len: usize,
}

/// Chunk-boundary-invariant streaming 64-bit `FxHash` over Markdown source bytes.
#[derive(Clone)]
pub(crate) struct IncrementalSourceHasher {
    hasher: FxHasher,
    pending: [u8; 8],
    pending_len: usize,
    total_len: usize,
}

impl std::fmt::Debug for IncrementalSourceHasher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IncrementalSourceHasher")
            .field("pending_len", &self.pending_len)
            .field("total_len", &self.total_len)
            .finish_non_exhaustive()
    }
}

impl Default for IncrementalSourceHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl IncrementalSourceHasher {
    pub(crate) fn new() -> Self {
        Self {
            hasher: FxHasher::default(),
            pending: [0; 8],
            pending_len: 0,
            total_len: 0,
        }
    }

    pub(crate) fn update(&mut self, mut bytes: &[u8]) {
        self.total_len += bytes.len();
        if self.pending_len > 0 {
            let take = (8 - self.pending_len).min(bytes.len());
            self.pending[self.pending_len..self.pending_len + take].copy_from_slice(&bytes[..take]);
            self.pending_len += take;
            bytes = &bytes[take..];
            if self.pending_len == 8 {
                self.hasher.write_u64(u64::from_le_bytes(self.pending));
                self.pending_len = 0;
            }
        }
        let (chunks, rem) = bytes.as_chunks::<8>();
        for &word in chunks {
            self.hasher.write_u64(u64::from_le_bytes(word));
        }
        if !rem.is_empty() {
            self.pending[..rem.len()].copy_from_slice(rem);
            self.pending_len = rem.len();
        }
    }

    pub(crate) fn finish(&self) -> u64 {
        let mut hasher = self.hasher.clone();
        if self.pending_len > 0 {
            let mut tail = [0u8; 8];
            tail[..self.pending_len].copy_from_slice(&self.pending[..self.pending_len]);
            hasher.write_u64(u64::from_le_bytes(tail));
        }
        hasher.write_usize(self.total_len);
        hasher.finish()
    }
}

/// Compute the deterministic 64-bit `FxHash` used to key `MarkdownDocument` caches.
pub fn hash_markdown_source(source: &str) -> u64 {
    let mut hasher = IncrementalSourceHasher::new();
    hasher.update(source.as_bytes());
    hasher.finish()
}

/// Standard full-featured `pulldown_cmark::Options` mask for `MarkdownDocument`.
pub fn markdown_parser_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_GFM
        | Options::ENABLE_MATH
        | Options::ENABLE_SMART_PUNCTUATION
}

/// Stateful counters carried across incremental tail parses in [`super::stream::MarkdownStreamBuffer`].
#[derive(Debug, Clone, Default)]
pub(crate) struct IncrementalParseState {
    pub slug_counts: HashMap<String, usize>,
    pub task_counter: usize,
    pub block_index_offset: usize,
    pub source_byte_offset: usize,
    pub footnote_numbers: HashMap<String, usize>,
}

/// Output of parsing either a full document or a streaming tail slice.
pub(crate) struct ParsedSlice {
    pub blocks: Vec<MdBlock>,
    pub block_source_ranges: Vec<Range<usize>>,
    pub toc: Vec<TocEntry>,
    pub footnotes: Vec<MdFootnote>,
    pub had_unclosed_details: bool,
}

impl MarkdownDocument {
    /// Total number of `MarkdownDocument::parse` calls executed in this process.
    pub fn parse_count() -> usize {
        PARSE_INVOCATIONS.load(Ordering::Relaxed)
    }

    /// Number of `MarkdownDocument::parse` calls executed on the current thread (isolated across parallel tests).
    pub fn thread_parse_count() -> usize {
        THREAD_PARSE_INVOCATIONS.with(std::cell::Cell::get)
    }

    /// Parse a complete Markdown document in a single `pulldown_cmark` pass.
    pub fn parse(source: &str) -> Self {
        PARSE_INVOCATIONS.fetch_add(1, Ordering::Relaxed);
        THREAD_PARSE_INVOCATIONS.with(|c| c.set(c.get() + 1));
        let mut state = IncrementalParseState::default();
        let slice = parse_slice_with_state(source, &mut state, true);
        let (plain_text, block_plain_ranges) = build_plain_text(&slice.blocks, &slice.footnotes);

        Self {
            blocks: slice.blocks,
            toc: slice.toc,
            footnotes: slice.footnotes,
            plain_text,
            block_plain_ranges,
            block_source_ranges: slice.block_source_ranges,
            source_hash: hash_markdown_source(source),
            source_len: source.len(),
        }
    }

    /// Extract plain text covering a range of top-level block indices.
    pub fn plain_text_for_blocks(&self, block_range: Range<usize>) -> &str {
        let start_idx = block_range.start.min(self.block_plain_ranges.len());
        let end_idx = block_range.end.min(self.block_plain_ranges.len());
        if start_idx >= end_idx {
            return "";
        }
        let byte_start = self.block_plain_ranges[start_idx].start;
        let byte_end = self.block_plain_ranges[end_idx - 1].end;
        &self.plain_text[byte_start..byte_end]
    }
}

pub(crate) fn build_plain_text(
    blocks: &[MdBlock],
    footnotes: &[MdFootnote],
) -> (String, Vec<Range<usize>>) {
    let mut plain = String::new();
    let mut ranges = Vec::with_capacity(blocks.len());
    for block in blocks {
        if !plain.is_empty() && !plain.ends_with("\n\n") {
            plain.push_str("\n\n");
        }
        let start = plain.len();
        append_block_plain_text(block, &mut plain);
        let end = plain.len();
        ranges.push(start..end);
    }
    for footnote in footnotes {
        if !plain.is_empty() && !plain.ends_with("\n\n") {
            plain.push_str("\n\n");
        }
        plain.push_str(&format!("[{}]: ", footnote.number));
        for (i, b) in footnote.blocks.iter().enumerate() {
            if i > 0 {
                plain.push(' ');
            }
            append_block_plain_text(b, &mut plain);
        }
    }
    (plain, ranges)
}

pub(crate) fn append_block_plain_text(block: &MdBlock, out: &mut String) {
    match block {
        MdBlock::Heading { inline, .. } | MdBlock::Paragraph(inline) => {
            out.push_str(inline.as_str());
        }
        MdBlock::CodeBlock { code, .. } => {
            out.push_str(code.as_ref());
        }
        MdBlock::MathBlock { latex, .. } => {
            out.push_str(latex.as_ref());
        }
        MdBlock::Mermaid { source, .. } => {
            out.push_str(source.as_ref());
        }
        MdBlock::List {
            ordered,
            start,
            items,
        } => {
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push('\n');
                }
                if let Some(checked) = item.checked {
                    out.push_str(if checked { "[x] " } else { "[ ] " });
                } else if *ordered {
                    out.push_str(&format!("{}. ", start + idx as u64));
                } else {
                    out.push_str("- ");
                }
                for (bi, child) in item.blocks.iter().enumerate() {
                    if bi > 0 {
                        out.push('\n');
                    }
                    append_block_plain_text(child, out);
                }
            }
        }
        MdBlock::BlockQuote(children)
        | MdBlock::Alert {
            blocks: children, ..
        } => {
            for (i, child) in children.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                append_block_plain_text(child, out);
            }
        }
        MdBlock::Table(table) => {
            for (c, cell) in table.headers.iter().enumerate() {
                if c > 0 {
                    out.push_str(" | ");
                }
                out.push_str(cell.as_str());
            }
            for row in &table.rows {
                out.push('\n');
                for (c, cell) in row.iter().enumerate() {
                    if c > 0 {
                        out.push_str(" | ");
                    }
                    out.push_str(cell.as_str());
                }
            }
        }
        MdBlock::Image { alt, url, .. } => {
            if alt.is_empty() {
                out.push_str(url.as_ref());
            } else {
                out.push_str(alt.as_ref());
            }
        }
        MdBlock::HorizontalRule => {
            out.push_str("---");
        }
        MdBlock::Details {
            summary, blocks, ..
        } => {
            out.push_str(summary.as_str());
            for child in blocks {
                out.push('\n');
                append_block_plain_text(child, out);
            }
        }
    }
}

enum ContainerFrame {
    Document,
    BlockQuote {
        kind: Option<MdAlertKind>,
        blocks: Vec<MdBlock>,
        start_offset: usize,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<MdListItem>,
        start_offset: usize,
    },
    ListItem {
        checked: Option<bool>,
        task_index: Option<usize>,
        blocks: Vec<MdBlock>,
    },
    Details {
        summary: InlineRuns,
        open_by_default: bool,
        blocks: Vec<MdBlock>,
        start_offset: usize,
    },
    Footnote {
        name: String,
        blocks: Vec<MdBlock>,
    },
}

struct ActiveHeading {
    level: u8,
    explicit_id: Option<String>,
    start_offset: usize,
}

struct ActiveCodeBlock {
    info: Option<String>,
    buf: String,
    start_offset: usize,
}

struct ActiveTable {
    alignments: Vec<MdColumnAlign>,
    in_head: bool,
    headers: Vec<InlineRuns>,
    rows: Vec<Vec<InlineRuns>>,
    current_row: Vec<InlineRuns>,
    start_offset: usize,
}

struct ActiveImage {
    url: SharedString,
    title: SharedString,
    alt: String,
}

pub(crate) fn parse_slice_with_state(
    source: &str,
    state: &mut IncrementalParseState,
    record_toc: bool,
) -> ParsedSlice {
    parse_slice_with_state_and_base_slugs(source, state, None, record_toc)
}

pub(crate) fn parse_slice_with_state_and_base_slugs(
    source: &str,
    state: &mut IncrementalParseState,
    base_slug_counts: Option<&HashMap<String, usize>>,
    record_toc: bool,
) -> ParsedSlice {
    let mut top_blocks: Vec<MdBlock> = Vec::new();
    let mut top_ranges: Vec<Range<usize>> = Vec::new();
    let mut toc: Vec<TocEntry> = Vec::new();
    let mut raw_footnotes: Vec<(String, Vec<MdBlock>)> = Vec::new();

    let mut containers: Vec<ContainerFrame> = vec![ContainerFrame::Document];

    let mut in_paragraph = false;
    let mut para_start_offset = 0usize;
    let mut inline_builder = InlineBuilder::default();
    let mut inline_style = InlineStyle::default();
    let mut style_stack: Vec<InlineStyle> = Vec::new();
    let mut inline_in_comment = false;
    let mut para_images: Vec<(SharedString, SharedString, Option<SharedString>)> = Vec::new();
    let mut close_details_after_para = false;

    let mut active_heading: Option<ActiveHeading> = None;
    let mut active_code: Option<ActiveCodeBlock> = None;
    let mut active_table: Option<ActiveTable> = None;
    let mut active_image: Option<ActiveImage> = None;
    let mut active_html: Option<(String, usize)> = None;

    let push_block = |block: MdBlock,
                      range: Range<usize>,
                      containers: &mut Vec<ContainerFrame>,
                      top_blocks: &mut Vec<MdBlock>,
                      top_ranges: &mut Vec<Range<usize>>,
                      base_offset: usize| {
        match containers.last_mut() {
            Some(ContainerFrame::Document) | None => {
                top_blocks.push(block);
                top_ranges.push((base_offset + range.start)..(base_offset + range.end));
            }
            Some(
                ContainerFrame::BlockQuote { blocks, .. }
                | ContainerFrame::ListItem { blocks, .. }
                | ContainerFrame::Details { blocks, .. }
                | ContainerFrame::Footnote { blocks, .. },
            ) => {
                blocks.push(block);
            }
            Some(ContainerFrame::List { items, .. }) => {
                if let Some(last_item) = items.last_mut() {
                    last_item.blocks.push(block);
                }
            }
        }
    };

    let current_top_block_index = |containers: &[ContainerFrame],
                                   top_blocks_len: usize,
                                   block_index_offset: usize|
     -> usize {
        let _ = containers;
        block_index_offset + top_blocks_len
    };

    let flush_tight_item_inline =
        |inline_builder: &mut InlineBuilder,
         para_images: &mut Vec<(SharedString, SharedString, Option<SharedString>)>,
         containers: &mut Vec<ContainerFrame>| {
            if matches!(containers.last(), Some(ContainerFrame::ListItem { .. })) {
                let has_text = !inline_builder.text().trim().is_empty();
                let runs = std::mem::take(inline_builder).finish();
                if let Some(ContainerFrame::ListItem { blocks, .. }) = containers.last_mut() {
                    if has_text {
                        blocks.push(MdBlock::Paragraph(runs));
                    }
                    for (url, alt, title) in para_images.drain(..) {
                        blocks.push(MdBlock::Image { url, alt, title });
                    }
                }
            }
        };

    let parser = Parser::new_ext(source, markdown_parser_options()).into_offset_iter();

    for (event, range) in parser {
        // Inside fenced/indented code block: only accumulate raw code text until End(CodeBlock).
        if let Some(code_blk) = active_code.as_mut() {
            match event {
                Event::Text(t) => code_blk.buf.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let finished = active_code.take().expect("active code block");
                    let full_range = finished.start_offset..range.end;
                    let mut code_str = finished.buf;
                    if code_str.ends_with('\n') {
                        code_str.pop();
                        if code_str.ends_with('\r') {
                            code_str.pop();
                        }
                    }
                    let first_token = finished
                        .info
                        .as_deref()
                        .unwrap_or("")
                        .trim()
                        .split(|c: char| c.is_whitespace() || c == ',')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();

                    let block = if matches!(first_token.as_str(), "math" | "latex" | "tex") {
                        let ast = Arc::new(parse_math(&code_str));
                        MdBlock::MathBlock {
                            latex: SharedString::from(code_str),
                            ast,
                        }
                    } else if first_token == "mermaid" {
                        let parsed = Arc::new(parse_mermaid(&code_str));
                        MdBlock::Mermaid {
                            source: SharedString::from(code_str),
                            diagram: parsed,
                        }
                    } else {
                        let lang = finished
                            .info
                            .as_deref()
                            .map_or(SyntaxLanguage::PlainText, SyntaxLanguage::from_fence);
                        MdBlock::CodeBlock {
                            info: finished
                                .info
                                .filter(|s| !s.trim().is_empty())
                                .map(SharedString::from),
                            language: lang,
                            code: SharedString::from(code_str),
                        }
                    };

                    push_block(
                        block,
                        full_range,
                        &mut containers,
                        &mut top_blocks,
                        &mut top_ranges,
                        state.source_byte_offset,
                    );
                }
                _ => {}
            }
            continue;
        }

        // Inside block-level HTML (`Tag::HtmlBlock`)
        if let Some((html_buf, _)) = active_html.as_mut() {
            match event {
                Event::Html(h) | Event::Text(h) => html_buf.push_str(&h),
                Event::End(TagEnd::HtmlBlock) => {
                    let (raw_html, start_off) = active_html.take().expect("active html");
                    let full_range = start_off..range.end;
                    process_html_block(
                        &raw_html,
                        full_range,
                        &mut containers,
                        &mut top_blocks,
                        &mut top_ranges,
                        state,
                    );
                }
                _ => {}
            }
            continue;
        }

        // Inside `Tag::Image`: collect alt text
        if let Some(img) = active_image.as_mut() {
            match event {
                Event::Text(t) | Event::Code(t) => img.alt.push_str(&t),
                Event::SoftBreak | Event::HardBreak => img.alt.push(' '),
                Event::End(TagEnd::Image) => {
                    let finished = active_image.take().expect("active image");
                    para_images.push((
                        finished.url,
                        SharedString::from(finished.alt),
                        (!finished.title.is_empty()).then_some(finished.title),
                    ));
                }
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    in_paragraph = true;
                    para_start_offset = range.start;
                    inline_builder = InlineBuilder::default();
                    inline_style = InlineStyle::default();
                    style_stack.clear();
                    inline_in_comment = false;
                }
                Tag::Heading { level, id, .. } => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    active_heading = Some(ActiveHeading {
                        level: heading_level_to_u8(level),
                        explicit_id: id.map(|s| s.to_string()),
                        start_offset: range.start,
                    });
                    inline_builder = InlineBuilder::default();
                    inline_style = InlineStyle::default();
                    style_stack.clear();
                    inline_in_comment = false;
                }
                Tag::BlockQuote(kind) => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    let alert_kind = kind.map(|k| match k {
                        BlockQuoteKind::Note => MdAlertKind::Note,
                        BlockQuoteKind::Tip => MdAlertKind::Tip,
                        BlockQuoteKind::Important => MdAlertKind::Important,
                        BlockQuoteKind::Warning => MdAlertKind::Warning,
                        BlockQuoteKind::Caution => MdAlertKind::Caution,
                    });
                    containers.push(ContainerFrame::BlockQuote {
                        kind: alert_kind,
                        blocks: Vec::new(),
                        start_offset: range.start,
                    });
                }
                Tag::CodeBlock(kind) => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    let info = match kind {
                        CodeBlockKind::Fenced(info_str) => {
                            let trimmed = info_str.trim();
                            (!trimmed.is_empty()).then(|| trimmed.to_string())
                        }
                        CodeBlockKind::Indented => None,
                    };
                    active_code = Some(ActiveCodeBlock {
                        info,
                        buf: String::new(),
                        start_offset: range.start,
                    });
                }
                Tag::List(start_num) => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    containers.push(ContainerFrame::List {
                        ordered: start_num.is_some(),
                        start: start_num.unwrap_or(1),
                        items: Vec::new(),
                        start_offset: range.start,
                    });
                }
                Tag::Item => {
                    inline_builder = InlineBuilder::default();
                    inline_style = InlineStyle::default();
                    style_stack.clear();
                    inline_in_comment = false;
                    containers.push(ContainerFrame::ListItem {
                        checked: None,
                        task_index: None,
                        blocks: Vec::new(),
                    });
                }
                Tag::Table(alignments) => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    active_table = Some(ActiveTable {
                        alignments: alignments.into_iter().map(MdColumnAlign::from).collect(),
                        in_head: false,
                        headers: Vec::new(),
                        rows: Vec::new(),
                        current_row: Vec::new(),
                        start_offset: range.start,
                    });
                }
                Tag::TableHead => {
                    if let Some(tbl) = active_table.as_mut() {
                        tbl.in_head = true;
                        tbl.current_row.clear();
                    }
                }
                Tag::TableRow => {
                    if let Some(tbl) = active_table.as_mut() {
                        tbl.current_row.clear();
                    }
                }
                Tag::TableCell => {
                    inline_builder = InlineBuilder::default();
                    inline_style = InlineStyle::default();
                    style_stack.clear();
                    inline_in_comment = false;
                }
                Tag::HtmlBlock => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    active_html = Some((String::new(), range.start));
                }
                Tag::FootnoteDefinition(label) => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    let name = label.to_string();
                    let next_num = state.footnote_numbers.len() + 1;
                    state
                        .footnote_numbers
                        .entry(name.clone())
                        .or_insert(next_num);
                    containers.push(ContainerFrame::Footnote {
                        name,
                        blocks: Vec::new(),
                    });
                }
                Tag::Strong => {
                    style_stack.push(inline_style.clone());
                    inline_style.bold = true;
                }
                Tag::Emphasis => {
                    style_stack.push(inline_style.clone());
                    inline_style.italic = true;
                }
                Tag::Strikethrough => {
                    style_stack.push(inline_style.clone());
                    inline_style.strike = true;
                }
                Tag::Superscript => {
                    style_stack.push(inline_style.clone());
                    inline_style.superscript = true;
                }
                Tag::Link { dest_url, .. } => {
                    style_stack.push(inline_style.clone());
                    inline_style.link = Some(SharedString::from(dest_url.to_string()));
                }
                Tag::Image {
                    dest_url, title, ..
                } => {
                    active_image = Some(ActiveImage {
                        url: SharedString::from(dest_url.to_string()),
                        title: SharedString::from(title.to_string()),
                        alt: String::new(),
                    });
                }
                _ => {}
            },
            Event::End(tag_end) => match tag_end {
                TagEnd::Paragraph => {
                    in_paragraph = false;
                    let has_text = !inline_builder.text().trim().is_empty();
                    let runs = std::mem::take(&mut inline_builder).finish();
                    let full_range = para_start_offset..range.end;
                    if has_text {
                        push_block(
                            MdBlock::Paragraph(runs),
                            full_range.clone(),
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                    for (url, alt, title) in para_images.drain(..) {
                        push_block(
                            MdBlock::Image { url, alt, title },
                            full_range.clone(),
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                    if close_details_after_para {
                        close_details_after_para = false;
                        close_open_details_frame(
                            range.end,
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                }
                TagEnd::Heading(_) => {
                    if let Some(hd) = active_heading.take() {
                        let runs = std::mem::take(&mut inline_builder).finish();
                        let raw_slug = hd
                            .explicit_id
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| slugify_heading(runs.as_str()));
                        let slug = SharedString::from(dedup_slug(
                            raw_slug,
                            base_slug_counts,
                            &mut state.slug_counts,
                        ));
                        let block_idx = current_top_block_index(
                            &containers,
                            top_blocks.len(),
                            state.block_index_offset,
                        );
                        if record_toc {
                            toc.push(TocEntry {
                                level: hd.level,
                                title: runs.text.clone(),
                                slug: slug.clone(),
                                block_index: block_idx,
                            });
                        }
                        push_block(
                            MdBlock::Heading {
                                level: hd.level,
                                slug,
                                inline: runs,
                            },
                            hd.start_offset..range.end,
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                }
                TagEnd::BlockQuote(_) => {
                    if let Some(ContainerFrame::BlockQuote {
                        kind,
                        mut blocks,
                        start_offset,
                    }) = containers.pop()
                    {
                        let resolved_kind = kind.or_else(|| extract_fallback_alert(&mut blocks));
                        let block = match resolved_kind {
                            Some(alert_kind) => MdBlock::Alert {
                                kind: alert_kind,
                                blocks,
                            },
                            None => MdBlock::BlockQuote(blocks),
                        };
                        push_block(
                            block,
                            start_offset..range.end,
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                }
                TagEnd::Item => {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                    if let Some(ContainerFrame::ListItem {
                        checked,
                        task_index,
                        blocks,
                    }) = containers.pop()
                        && let Some(ContainerFrame::List { items, .. }) = containers.last_mut()
                    {
                        items.push(MdListItem {
                            checked,
                            task_index,
                            blocks,
                        });
                    }
                }
                TagEnd::List(_) => {
                    if let Some(ContainerFrame::List {
                        ordered,
                        start,
                        items,
                        start_offset,
                    }) = containers.pop()
                    {
                        push_block(
                            MdBlock::List {
                                ordered,
                                start,
                                items,
                            },
                            start_offset..range.end,
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                }
                TagEnd::TableCell => {
                    let cell_runs = std::mem::take(&mut inline_builder).finish();
                    if let Some(tbl) = active_table.as_mut() {
                        tbl.current_row.push(cell_runs);
                    }
                }
                TagEnd::TableHead => {
                    if let Some(tbl) = active_table.as_mut() {
                        tbl.in_head = false;
                        tbl.headers = std::mem::take(&mut tbl.current_row);
                    }
                }
                TagEnd::TableRow => {
                    if let Some(tbl) = active_table.as_mut() {
                        let row = std::mem::take(&mut tbl.current_row);
                        tbl.rows.push(row);
                    }
                }
                TagEnd::Table => {
                    if let Some(tbl) = active_table.take() {
                        let widths = compute_natural_column_widths(&tbl.headers, &tbl.rows);
                        push_block(
                            MdBlock::Table(MdTable {
                                alignments: tbl.alignments,
                                headers: tbl.headers,
                                rows: tbl.rows,
                                column_widths: widths,
                            }),
                            tbl.start_offset..range.end,
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                }
                TagEnd::FootnoteDefinition => {
                    if let Some(ContainerFrame::Footnote { name, blocks }) = containers.pop() {
                        raw_footnotes.push((name, blocks));
                    }
                }
                TagEnd::Strong
                | TagEnd::Emphasis
                | TagEnd::Strikethrough
                | TagEnd::Superscript
                | TagEnd::Link => {
                    inline_style = style_stack.pop().unwrap_or_default();
                }
                _ => {}
            },
            Event::TaskListMarker(checked) => {
                let idx = state.task_counter;
                state.task_counter += 1;
                if let Some(ContainerFrame::ListItem {
                    checked: item_checked,
                    task_index: item_task_idx,
                    ..
                }) = containers.last_mut()
                {
                    *item_checked = Some(checked);
                    *item_task_idx = Some(idx);
                }
            }
            Event::Text(text) => {
                inline_builder.append(&text, &inline_style);
            }
            Event::Code(code) => {
                let mut code_style = inline_style.clone();
                code_style.code = true;
                inline_builder.append(&code, &code_style);
            }
            Event::InlineMath(latex) => {
                let mut math_style = inline_style.clone();
                math_style.math = true;
                let formatted = super::math::format_inline_math(&latex);
                inline_builder.append(&formatted, &math_style);
            }
            Event::DisplayMath(latex) => {
                // Flush any preceding text in an active paragraph so display math renders as its own block!
                if in_paragraph && !inline_builder.text().trim().is_empty() {
                    let prev_runs = std::mem::take(&mut inline_builder).finish();
                    push_block(
                        MdBlock::Paragraph(prev_runs),
                        para_start_offset..range.start,
                        &mut containers,
                        &mut top_blocks,
                        &mut top_ranges,
                        state.source_byte_offset,
                    );
                    para_start_offset = range.end;
                } else if !in_paragraph {
                    flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                }
                let trimmed = latex.trim();
                let ast = Arc::new(parse_math(trimmed));
                push_block(
                    MdBlock::MathBlock {
                        latex: SharedString::from(trimmed.to_string()),
                        ast,
                    },
                    range,
                    &mut containers,
                    &mut top_blocks,
                    &mut top_ranges,
                    state.source_byte_offset,
                );
            }
            Event::InlineHtml(html) => {
                let trimmed = html.trim();
                if trimmed.eq_ignore_ascii_case("</details>")
                    && containers
                        .iter()
                        .any(|f| matches!(f, ContainerFrame::Details { .. }))
                {
                    if in_paragraph {
                        close_details_after_para = true;
                    } else {
                        close_open_details_frame(
                            range.end,
                            &mut containers,
                            &mut top_blocks,
                            &mut top_ranges,
                            state.source_byte_offset,
                        );
                    }
                } else {
                    handle_inline_html_token(
                        &html,
                        &mut inline_style,
                        &mut inline_in_comment,
                        &mut inline_builder,
                    );
                }
            }
            Event::Html(html) => {
                handle_inline_html_token(
                    &html,
                    &mut inline_style,
                    &mut inline_in_comment,
                    &mut inline_builder,
                );
            }
            Event::FootnoteReference(name) => {
                let key = name.to_string();
                let next_num = state.footnote_numbers.len() + 1;
                let num = *state
                    .footnote_numbers
                    .entry(key.clone())
                    .or_insert(next_num);
                let mut fn_style = inline_style.clone();
                fn_style.superscript = true;
                fn_style.link = Some(SharedString::from(format!("#fn-{key}")));
                let label = format!("[{}]", format_superscript_number(num));
                inline_builder.append(&label, &fn_style);
            }
            Event::SoftBreak => {
                inline_builder.append(" ", &inline_style);
            }
            Event::HardBreak => {
                inline_builder.append("\n", &inline_style);
            }
            Event::Rule => {
                flush_tight_item_inline(&mut inline_builder, &mut para_images, &mut containers);
                push_block(
                    MdBlock::HorizontalRule,
                    range,
                    &mut containers,
                    &mut top_blocks,
                    &mut top_ranges,
                    state.source_byte_offset,
                );
            }
        }
    }

    // Seal any unclosed `<details>` frames at EOF (e.g. while streaming).
    let mut had_unclosed_details = false;
    while containers.len() > 1 {
        match containers.pop() {
            Some(ContainerFrame::Details {
                summary,
                open_by_default,
                blocks,
                start_offset,
            }) => {
                had_unclosed_details = true;
                push_block(
                    MdBlock::Details {
                        summary,
                        open_by_default,
                        blocks,
                    },
                    start_offset..source.len(),
                    &mut containers,
                    &mut top_blocks,
                    &mut top_ranges,
                    state.source_byte_offset,
                );
            }
            _ => break,
        }
    }

    // Order footnotes by assigned display number
    let mut footnotes: Vec<MdFootnote> = raw_footnotes
        .into_iter()
        .map(|(name, blocks)| {
            let next_num = state.footnote_numbers.len() + 1;
            let number = *state
                .footnote_numbers
                .entry(name.clone())
                .or_insert(next_num);
            let slug = SharedString::from(format!("fn-{name}"));
            MdFootnote {
                name: SharedString::from(name),
                number,
                slug,
                blocks,
            }
        })
        .collect();
    footnotes.sort_by_key(|f| f.number);

    ParsedSlice {
        blocks: top_blocks,
        block_source_ranges: top_ranges,
        toc,
        footnotes,
        had_unclosed_details,
    }
}

fn close_open_details_frame(
    end_offset: usize,
    containers: &mut Vec<ContainerFrame>,
    top_blocks: &mut Vec<MdBlock>,
    top_ranges: &mut Vec<Range<usize>>,
    base_offset: usize,
) {
    if let Some(ContainerFrame::Details {
        summary,
        open_by_default,
        blocks,
        start_offset,
    }) = containers.pop()
    {
        let block = MdBlock::Details {
            summary,
            open_by_default,
            blocks,
        };
        match containers.last_mut() {
            Some(ContainerFrame::Document) | None => {
                top_blocks.push(block);
                top_ranges.push((base_offset + start_offset)..(base_offset + end_offset));
            }
            Some(
                ContainerFrame::BlockQuote { blocks: b, .. }
                | ContainerFrame::ListItem { blocks: b, .. }
                | ContainerFrame::Details { blocks: b, .. }
                | ContainerFrame::Footnote { blocks: b, .. },
            ) => b.push(block),
            Some(ContainerFrame::List { items, .. }) => {
                if let Some(last) = items.last_mut() {
                    last.blocks.push(block);
                }
            }
        }
    }
}

fn process_html_block(
    raw_html: &str,
    full_range: Range<usize>,
    containers: &mut Vec<ContainerFrame>,
    top_blocks: &mut Vec<MdBlock>,
    top_ranges: &mut Vec<Range<usize>>,
    state: &mut IncrementalParseState,
) {
    let stripped = strip_html_comments(raw_html);
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        return;
    }

    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "<br>" | "<br/>" | "<br />") {
        return;
    }

    // Closing `</details>` block
    if lower == "</details>" {
        close_open_details_frame(
            full_range.end,
            containers,
            top_blocks,
            top_ranges,
            state.source_byte_offset,
        );
        return;
    }

    // Standalone `<summary>...</summary>` inside an open `<details>` frame
    if lower.starts_with("<summary")
        && let Some((sum_text, after_sum)) = extract_summary_tag(trimmed)
        && let Some(ContainerFrame::Details {
            summary, blocks, ..
        }) = containers.last_mut()
    {
        *summary = parse_inline_runs(sum_text.trim());
        let trailing = after_sum.trim();
        if let Some(before_close) = strip_closing_details_suffix(trailing) {
            if !before_close.trim().is_empty() {
                let mut sub_state = state.clone();
                let inner = parse_slice_with_state(before_close, &mut sub_state, false);
                state.slug_counts = sub_state.slug_counts;
                state.task_counter = sub_state.task_counter;
                state.footnote_numbers = sub_state.footnote_numbers;
                blocks.extend(inner.blocks);
            }
            close_open_details_frame(
                full_range.end,
                containers,
                top_blocks,
                top_ranges,
                state.source_byte_offset,
            );
        } else if !trailing.is_empty() {
            let mut sub_state = state.clone();
            let inner = parse_slice_with_state(trailing, &mut sub_state, false);
            state.slug_counts = sub_state.slug_counts;
            state.task_counter = sub_state.task_counter;
            state.footnote_numbers = sub_state.footnote_numbers;
            blocks.extend(inner.blocks);
        }
        return;
    }

    // Opening `<details...>` (either self-contained with `</details>` or multi-block)
    if lower.starts_with("<details")
        && let Some(gt_idx) = trimmed.find('>')
    {
        let open_tag = &trimmed[..=gt_idx];
        let open_by_default = open_tag
            .to_ascii_lowercase()
            .split_whitespace()
            .any(|tok| tok.starts_with("open"));
        let after_open = trimmed[gt_idx + 1..].trim();

        if let Some(inner_all) = strip_closing_details_suffix(after_open) {
            let (summary_runs, body_str) =
                if let Some((sum_text, rest)) = extract_summary_tag(inner_all.trim()) {
                    (parse_inline_runs(sum_text.trim()), rest.trim())
                } else {
                    (parse_inline_runs("Details"), inner_all.trim())
                };
            let mut sub_state = IncrementalParseState {
                slug_counts: state.slug_counts.clone(),
                task_counter: state.task_counter,
                block_index_offset: state.block_index_offset + top_blocks.len(),
                source_byte_offset: state.source_byte_offset + full_range.start,
                footnote_numbers: state.footnote_numbers.clone(),
            };
            let inner = parse_slice_with_state(body_str, &mut sub_state, false);
            state.slug_counts = sub_state.slug_counts;
            state.task_counter = sub_state.task_counter;
            state.footnote_numbers = sub_state.footnote_numbers;

            let details_block = MdBlock::Details {
                summary: summary_runs,
                open_by_default,
                blocks: inner.blocks,
            };
            match containers.last_mut() {
                Some(ContainerFrame::Document) | None => {
                    top_blocks.push(details_block);
                    top_ranges.push(
                        (state.source_byte_offset + full_range.start)
                            ..(state.source_byte_offset + full_range.end),
                    );
                }
                Some(
                    ContainerFrame::BlockQuote { blocks, .. }
                    | ContainerFrame::ListItem { blocks, .. }
                    | ContainerFrame::Details { blocks, .. }
                    | ContainerFrame::Footnote { blocks, .. },
                ) => blocks.push(details_block),
                Some(ContainerFrame::List { items, .. }) => {
                    if let Some(last) = items.last_mut() {
                        last.blocks.push(details_block);
                    }
                }
            }
            return;
        }

        // Multi-block `<details>`: push open container frame
        let (summary_runs, trailing_body) =
            if let Some((sum_text, rest)) = extract_summary_tag(after_open) {
                (parse_inline_runs(sum_text.trim()), rest.trim())
            } else {
                (parse_inline_runs("Details"), after_open)
            };
        let mut init_blocks = Vec::new();
        if !trailing_body.is_empty() {
            let mut sub_state = IncrementalParseState {
                slug_counts: state.slug_counts.clone(),
                task_counter: state.task_counter,
                block_index_offset: state.block_index_offset + top_blocks.len(),
                source_byte_offset: state.source_byte_offset + full_range.start,
                footnote_numbers: state.footnote_numbers.clone(),
            };
            let inner = parse_slice_with_state(trailing_body, &mut sub_state, false);
            state.slug_counts = sub_state.slug_counts;
            state.task_counter = sub_state.task_counter;
            state.footnote_numbers = sub_state.footnote_numbers;
            init_blocks = inner.blocks;
        }
        containers.push(ContainerFrame::Details {
            summary: summary_runs,
            open_by_default,
            blocks: init_blocks,
            start_offset: full_range.start,
        });
        return;
    }

    // Unknown HTML block: render safely as inert literal text (never execute/interpret).
    let inert = parse_inline_runs_inert(trimmed);
    let block = MdBlock::Paragraph(inert);
    match containers.last_mut() {
        Some(ContainerFrame::Document) | None => {
            top_blocks.push(block);
            top_ranges.push(
                (state.source_byte_offset + full_range.start)
                    ..(state.source_byte_offset + full_range.end),
            );
        }
        Some(
            ContainerFrame::BlockQuote { blocks, .. }
            | ContainerFrame::ListItem { blocks, .. }
            | ContainerFrame::Details { blocks, .. }
            | ContainerFrame::Footnote { blocks, .. },
        ) => blocks.push(block),
        Some(ContainerFrame::List { items, .. }) => {
            if let Some(last) = items.last_mut() {
                last.blocks.push(block);
            }
        }
    }
}

fn parse_inline_runs_inert(text: &str) -> InlineRuns {
    let mut b = InlineBuilder::default();
    b.append(text, &InlineStyle::default());
    b.finish()
}

/// Strip all `<!-- ... -->` HTML comments from `html`.
pub fn strip_html_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 4..];
        if let Some(end) = after.find("-->") {
            rest = &after[end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn extract_summary_tag(s: &str) -> Option<(&str, &str)> {
    let lower = s.to_ascii_lowercase();
    if !lower.starts_with("<summary") {
        return None;
    }
    let gt = s.find('>')?;
    let after_gt = &s[gt + 1..];
    let after_gt_lower = after_gt.to_ascii_lowercase();
    let close_pos = after_gt_lower.find("</summary>")?;
    let inner = &after_gt[..close_pos];
    let tail = &after_gt[close_pos + "</summary>".len()..];
    Some((inner, tail))
}

fn strip_closing_details_suffix(s: &str) -> Option<&str> {
    let trimmed = s.trim_end();
    let lower = trimmed.to_ascii_lowercase();
    lower
        .ends_with("</details>")
        .then(|| &trimmed[..trimmed.len() - "</details>".len()])
}

fn extract_fallback_alert(blocks: &mut Vec<MdBlock>) -> Option<MdAlertKind> {
    let Some(MdBlock::Paragraph(first_runs)) = blocks.first_mut() else {
        return None;
    };
    let text = first_runs.as_str();
    let prefixes = [
        ("[!NOTE]", MdAlertKind::Note),
        ("[!TIP]", MdAlertKind::Tip),
        ("[!IMPORTANT]", MdAlertKind::Important),
        ("[!WARNING]", MdAlertKind::Warning),
        ("[!CAUTION]", MdAlertKind::Caution),
    ];

    let upper_prefix = text
        .chars()
        .take(14)
        .collect::<String>()
        .to_ascii_uppercase();
    for (marker, kind) in prefixes {
        if upper_prefix.starts_with(marker) {
            let after = &text[marker.len()..];
            if after.is_empty() || after.starts_with(char::is_whitespace) {
                let ws_bytes = after
                    .chars()
                    .take_while(|c| c.is_whitespace())
                    .map(char::len_utf8)
                    .sum::<usize>();
                let strip_total = marker.len() + ws_bytes;
                *first_runs = strip_inline_runs_prefix(first_runs, strip_total);
                if first_runs.as_str().trim().is_empty() {
                    blocks.remove(0);
                }
                return Some(kind);
            }
        }
    }
    None
}

fn strip_inline_runs_prefix(runs: &InlineRuns, byte_count: usize) -> InlineRuns {
    let mut b = InlineBuilder::default();
    for (range, style) in runs.spans.iter() {
        b.append(&runs.as_str()[range.clone()], style);
    }
    b.strip_leading_bytes(byte_count);
    b.finish()
}

fn heading_level_to_u8(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// Generate a GitHub-style anchor slug from heading plain text.
pub fn slugify_heading(title: &str) -> String {
    let mut slug = String::with_capacity(title.len());
    for ch in title.chars() {
        for lower in ch.to_lowercase() {
            if lower.is_alphanumeric() || lower == '_' || lower == '-' {
                slug.push(lower);
            } else if lower.is_whitespace() {
                slug.push('-');
            }
        }
    }
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        "section".to_string()
    } else {
        trimmed.to_string()
    }
}

fn dedup_slug(
    base: String,
    base_counts: Option<&HashMap<String, usize>>,
    counts: &mut HashMap<String, usize>,
) -> String {
    let count = counts
        .entry(base.clone())
        .or_insert_with(|| base_counts.and_then(|b| b.get(&base).copied()).unwrap_or(0));
    let result = if *count == 0 {
        base
    } else {
        format!("{base}-{}", *count)
    };
    *count += 1;
    result
}
