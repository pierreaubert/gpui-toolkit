//! Retained GPUI state entity (`TextEditorState`) and full [`gpui::EntityInputHandler`]
//! implementation for [`super::TextEditor`] and [`super::CodeEditor`].

use super::completion::{CompletionItem, CompletionPopupState, CompletionProvider};
use super::diagnostics::EditorDiagnostic;
use super::find::FindReplaceState;
use super::fold::FoldMap;
use super::history::{EditDelta, EditKind, History, Transaction};
use super::rope::{TextPoint, TextRope};
use super::selection::{
    EditorSelection, SelectionSet, line_end_offset, next_grapheme_boundary, next_subword_boundary,
    next_word_boundary, prev_grapheme_boundary, prev_subword_boundary, prev_word_boundary,
    select_line_at, select_word_at, smart_home_offset, snap_to_grapheme_boundary, visual_move_left,
    visual_move_right,
};
use super::wrap::{WrapMap, WrapMode};
use crate::syntax::{LineState, LineStateLexer, SyntaxLanguage, SyntaxTheme};
use gpui::{
    Bounds, ClipboardItem, Context, EntityInputHandler, EventEmitter, FocusHandle, Font,
    HighlightStyle, Hsla, Pixels, Point, ShapedLine, SharedString, TextInputConfiguration, TextRun,
    UTF16Selection, Window, point, px, size,
};
use rustc_hash::{FxHashMap, FxHasher};
use smallvec::SmallVec;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;
use web_time::Instant;

const UNLEXED_LINE_STATE: LineState = LineState(u16::MAX);
const EAGER_SYNTAX_LINE_THRESHOLD: usize = 5_000;
const MAX_BRACKET_SCAN_BYTES: usize = 32 * 1024;
const MAX_LINE_SYNTAX_CACHE_ENTRIES: usize = 1024;
const MAX_GUTTER_NUMBER_CACHE_ENTRIES: usize = 1024;
const MAX_FOLD_CHEVRON_CACHE_ENTRIES: usize = 16;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct LineSyntaxCacheKey {
    language: SyntaxLanguage,
    start_state: LineState,
    line_hash: u64,
    line_len: usize,
    theme_hash: u64,
}

#[derive(Default)]
pub(crate) struct LineSyntaxCache {
    entries: FxHashMap<LineSyntaxCacheKey, Rc<[(Range<usize>, HighlightStyle)]>>,
    order: VecDeque<LineSyntaxCacheKey>,
    #[cfg(test)]
    pub(crate) misses: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct GutterNumberCacheKey {
    line_number: usize,
    font_size_bits: u32,
    color_bits: [u32; 4],
    font_hash: u64,
    scale_bits: u32,
}

#[derive(Default)]
pub(crate) struct GutterNumberCache {
    entries: FxHashMap<GutterNumberCacheKey, ShapedLine>,
    order: VecDeque<GutterNumberCacheKey>,
    #[cfg(test)]
    pub(crate) misses: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct FoldChevronCacheKey {
    is_folded: bool,
    font_size_bits: u32,
    color_bits: [u32; 4],
    font_hash: u64,
    scale_bits: u32,
}

#[derive(Default)]
pub(crate) struct FoldChevronCache {
    entries: FxHashMap<FoldChevronCacheKey, ShapedLine>,
    order: VecDeque<FoldChevronCacheKey>,
}

#[inline]
fn hsla_bits(color: Hsla) -> [u32; 4] {
    [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ]
}

/// High-level semantic preset for [`super::TextEditor`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorMode {
    /// Unformatted plain-text editing.
    #[default]
    Plain,
    /// Natural-language prose / Markdown editing (enables OS text assistance & soft wrap).
    Prose,
    /// Source-code editing (monospace font, auto-indent, bracket matching, syntax highlighting).
    Code,
}

/// Indentation policy for `Tab`, `Shift+Tab`, and `Enter` auto-indent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TabPolicy {
    /// Width of one indentation stop in spaces (`1..=16`).
    pub tab_size: usize,
    /// Insert literal `'\t'` characters instead of spaces when `true`.
    pub hard_tabs: bool,
}

impl Default for TabPolicy {
    fn default() -> Self {
        Self {
            tab_size: 4,
            hard_tabs: false,
        }
    }
}

impl TabPolicy {
    /// Single indentation unit string (`"\t"` or `tab_size` spaces).
    pub fn indent_unit(self) -> String {
        if self.hard_tabs {
            "\t".to_string()
        } else {
            " ".repeat(self.tab_size.clamp(1, 16))
        }
    }
}

/// Lifecycle and editing events emitted by [`TextEditorState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextEditorEvent {
    /// Document text content mutated.
    Changed,
    /// Cursor or selection changed.
    SelectionChanged,
    /// User triggered `Cmd/Ctrl+S`.
    Saved,
    /// User triggered `Cmd/Ctrl+Enter` submit.
    Submitted,
    /// Editor gained keyboard focus.
    FocusIn,
    /// Editor lost keyboard focus.
    FocusOut,
}

/// Geometry snapshot written during paint so [`EntityInputHandler`] methods
/// (`bounds_for_range`, `character_index_for_point`) resolve exact screen coordinates
/// without dirtying the GPUI entity during paint.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LayoutSnapshot {
    pub surface_bounds: Bounds<Pixels>,
    pub text_area_bounds: Bounds<Pixels>,
    pub font_size: Pixels,
    pub line_height: Pixels,
    pub cell_width: Pixels,
}

impl Default for LayoutSnapshot {
    fn default() -> Self {
        Self {
            surface_bounds: Bounds::new(point(px(0.0), px(0.0)), size(px(600.0), px(400.0))),
            text_area_bounds: Bounds::new(point(px(48.0), px(0.0)), size(px(552.0), px(400.0))),
            font_size: px(13.0),
            line_height: px(20.0),
            cell_width: px(7.8),
        }
    }
}

/// Retained model state for [`super::TextEditor`] and [`super::CodeEditor`].
pub struct TextEditorState {
    rope: TextRope,
    revision: u64,
    selections: SelectionSet,
    history: History,
    mode: EditorMode,
    language: SyntaxLanguage,
    wrap_mode: WrapMode,
    wrap_map: WrapMap,
    fold_map: FoldMap,
    tab_policy: TabPolicy,
    read_only: bool,
    auto_pairs: bool,
    syntax_states: Vec<LineState>,
    syntax_frontier: usize,
    last_relexed_lines: usize,
    diagnostics: Vec<EditorDiagnostic>,
    /// Running prefix maximum of `d.range.end.max(d.range.start + 1)` over
    /// `diagnostics`, enabling $O(\log D)$ binary-search window queries without
    /// missing multi-line diagnostics that started before the viewport.
    diag_prefix_max_end: Vec<usize>,
    completion_provider: Option<CompletionProvider>,
    completion: CompletionPopupState,
    find: FindReplaceState,
    marked_byte_range: Option<Range<usize>>,
    focus_handle: FocusHandle,
    scroll_y: f32,
    scroll_x: f32,
    max_line_width_px: f32,
    hovered_point: Option<Point<Pixels>>,
    hovered_diagnostic: Option<usize>,
    drag_mode: DragMode,
    last_edit_instant: Instant,
    pub(crate) layout_snapshot: Rc<Cell<LayoutSnapshot>>,
    pub(crate) line_syntax_cache: RefCell<LineSyntaxCache>,
    pub(crate) gutter_number_cache: RefCell<GutterNumberCache>,
    pub(crate) fold_chevron_cache: RefCell<FoldChevronCache>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) enum DragMode {
    #[default]
    None,
    Normal {
        anchor_byte: usize,
    },
    Word {
        origin_word: (usize, usize),
    },
    Line {
        origin_row: usize,
    },
    ColumnBox {
        anchor_point: TextPoint,
    },
    VerticalScrollbar {
        grab_y: f32,
        start_scroll_y: f32,
    },
}

impl EventEmitter<TextEditorEvent> for TextEditorState {}

impl TextEditorState {
    /// Construct an empty plain-text [`TextEditorState`].
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_text("", cx)
    }

    /// Construct a [`TextEditorState`] initialized with `text`.
    pub fn with_text(text: impl AsRef<str>, cx: &mut Context<Self>) -> Self {
        Self::build(
            text.as_ref(),
            EditorMode::Plain,
            SyntaxLanguage::PlainText,
            WrapMode::None,
            cx,
        )
    }

    /// Construct a code-oriented [`TextEditorState`] with `language` syntax highlighting.
    pub fn code(text: impl AsRef<str>, language: SyntaxLanguage, cx: &mut Context<Self>) -> Self {
        Self::build(
            text.as_ref(),
            EditorMode::Code,
            language,
            WrapMode::None,
            cx,
        )
    }

    fn build(
        text: &str,
        mode: EditorMode,
        language: SyntaxLanguage,
        wrap_mode: WrapMode,
        cx: &mut Context<Self>,
    ) -> Self {
        let rope = TextRope::from_str_slice(text);
        let fold_map = FoldMap::from_rope(&rope);
        let mut wrap_map = WrapMap::from_rope(&rope, wrap_mode, 720.0, 7.8, 4);
        wrap_map.sync_folds(&fold_map);

        let line_count = rope.line_count();
        let mut state = Self {
            rope,
            revision: 1,
            selections: SelectionSet::caret(0),
            history: History::default(),
            mode,
            language,
            wrap_mode,
            wrap_map,
            fold_map,
            tab_policy: TabPolicy::default(),
            read_only: false,
            auto_pairs: true,
            syntax_states: vec![UNLEXED_LINE_STATE; line_count],
            syntax_frontier: 0,
            last_relexed_lines: 0,
            diagnostics: Vec::new(),
            diag_prefix_max_end: Vec::new(),
            completion_provider: None,
            completion: CompletionPopupState::default(),
            find: FindReplaceState::default(),
            marked_byte_range: None,
            focus_handle: cx.focus_handle().tab_stop(true),
            scroll_y: 0.0,
            scroll_x: 0.0,
            max_line_width_px: 0.0,
            hovered_point: None,
            hovered_diagnostic: None,
            drag_mode: DragMode::None,
            last_edit_instant: Instant::now(),
            layout_snapshot: Rc::new(Cell::new(LayoutSnapshot::default())),
            line_syntax_cache: RefCell::new(LineSyntaxCache::default()),
            gutter_number_cache: RefCell::new(GutterNumberCache::default()),
            fold_chevron_cache: RefCell::new(FoldChevronCache::default()),
        };
        if language != SyntaxLanguage::PlainText && line_count <= EAGER_SYNTAX_LINE_THRESHOLD {
            state.ensure_syntax_up_to(line_count.saturating_sub(1));
        }
        state
    }

    /// Focus handle for this editor.
    #[inline]
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    /// Monotonic document content revision counter.
    #[inline]
    pub const fn revision(&self) -> u64 {
        self.revision
    }

    /// Materialize the full buffer text as a `String`.
    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    /// Replace the entire document text, resetting undo history and clamping cursors.
    pub fn set_text(&mut self, text: impl AsRef<str>, cx: &mut Context<Self>) {
        let s = text.as_ref();
        self.rope = TextRope::from_str_slice(s);
        self.revision = self.revision.wrapping_add(1);
        self.history.clear();
        self.marked_byte_range = None;
        self.completion.close();
        self.selections.clamp_to_rope(&self.rope);
        self.fold_map.rebuild_candidates(&self.rope);
        self.wrap_map
            .recompute_all(&self.rope, Some(&self.fold_map));
        let line_count = self.rope.line_count();
        self.syntax_states.clear();
        self.syntax_states.resize(line_count, UNLEXED_LINE_STATE);
        self.syntax_frontier = 0;
        if self.language != SyntaxLanguage::PlainText && line_count <= EAGER_SYNTAX_LINE_THRESHOLD {
            self.ensure_syntax_up_to(line_count.saturating_sub(1));
        }
        if self.find.is_open && !self.find.query.is_empty() {
            let hint = self.selections.primary().start();
            self.find.refresh_matches(&self.rope, hint);
        }
        cx.emit(TextEditorEvent::Changed);
        cx.notify();
    }

    /// Underlying [`TextRope`] buffer.
    #[inline]
    pub const fn rope(&self) -> &TextRope {
        &self.rope
    }

    /// Active [`SelectionSet`].
    #[inline]
    pub const fn selections(&self) -> &SelectionSet {
        &self.selections
    }

    /// Set the active [`SelectionSet`], clamping to valid grapheme boundaries.
    pub fn set_selections(&mut self, mut selections: SelectionSet) {
        selections.clamp_to_rope(&self.rope);
        self.selections = selections;
        self.history.break_coalescing();
    }

    /// Current [`EditorMode`].
    #[inline]
    pub const fn mode(&self) -> EditorMode {
        self.mode
    }

    /// Set [`EditorMode`].
    pub fn set_mode(&mut self, mode: EditorMode) {
        self.mode = mode;
    }

    /// Current [`SyntaxLanguage`].
    #[inline]
    pub const fn language(&self) -> SyntaxLanguage {
        self.language
    }

    /// Change syntax highlighting language and invalidate cached `LineState`s.
    pub fn set_language(&mut self, language: SyntaxLanguage, cx: &mut Context<Self>) {
        if self.language == language {
            return;
        }
        self.language = language;
        let line_count = self.rope.line_count();
        self.syntax_states.clear();
        self.syntax_states.resize(line_count, UNLEXED_LINE_STATE);
        self.syntax_frontier = 0;
        if language != SyntaxLanguage::PlainText && line_count <= EAGER_SYNTAX_LINE_THRESHOLD {
            self.ensure_syntax_up_to(line_count.saturating_sub(1));
        }
        cx.notify();
    }

    /// Current [`WrapMode`].
    #[inline]
    pub const fn wrap_mode(&self) -> WrapMode {
        self.wrap_mode
    }

    /// Set [`WrapMode`] and immediately recompute visual wrapping.
    pub fn set_wrap_mode(&mut self, mode: WrapMode) {
        if self.wrap_mode != mode {
            self.wrap_mode = mode;
            let snap = self.layout_snapshot.get();
            self.wrap_map.update_geometry(
                &self.rope,
                &self.fold_map,
                mode,
                f32::from(snap.text_area_bounds.size.width).max(80.0),
                f32::from(snap.cell_width).max(4.0),
                self.tab_policy.tab_size,
            );
            if mode != WrapMode::None {
                self.scroll_x = 0.0;
            }
        }
    }

    /// Current [`TabPolicy`].
    #[inline]
    pub const fn tab_policy(&self) -> TabPolicy {
        self.tab_policy
    }

    /// Set [`TabPolicy`].
    pub fn set_tab_policy(&mut self, policy: TabPolicy) {
        self.tab_policy = TabPolicy {
            tab_size: policy.tab_size.clamp(1, 16),
            hard_tabs: policy.hard_tabs,
        };
    }

    /// True if buffer rejects user mutations.
    #[inline]
    pub const fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Configure read-only state.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Enable or disable auto-closing bracket/quote pairs.
    pub fn set_auto_pairs(&mut self, enabled: bool) {
        self.auto_pairs = enabled;
    }

    /// Borrow active [`EditorDiagnostic`]s.
    #[inline]
    pub fn diagnostics(&self) -> &[EditorDiagnostic] {
        &self.diagnostics
    }

    /// Replace diagnostics and trigger a repaint.
    pub fn set_diagnostics(
        &mut self,
        mut diagnostics: Vec<EditorDiagnostic>,
        cx: &mut Context<Self>,
    ) {
        let len = self.rope.len();
        for d in &mut diagnostics {
            let s = self.rope.snap_byte_to_char_boundary(d.range.start.min(len));
            let e = self
                .rope
                .snap_byte_to_char_boundary(d.range.end.min(len))
                .max(s);
            d.range = s..e;
        }
        diagnostics.sort_by_key(|d| (d.range.start, d.severity));
        self.diagnostics = diagnostics;
        self.rebuild_diag_prefix_max_end();
        cx.notify();
    }

    fn rebuild_diag_prefix_max_end(&mut self) {
        self.diag_prefix_max_end.clear();
        self.diag_prefix_max_end.reserve(self.diagnostics.len());
        let mut running_max = 0usize;
        for d in &self.diagnostics {
            let eff_end = d.range.end.max(d.range.start.saturating_add(1));
            running_max = running_max.max(eff_end);
            self.diag_prefix_max_end.push(running_max);
        }
    }

    /// Return the $O(\log D)$ slice of diagnostics that may intersect `line_byte_range`
    /// under the gutter-dot predicate (`ds <= line_end && de > line_start`).
    #[inline]
    pub(crate) fn diagnostics_for_line(
        &self,
        line_byte_range: Range<usize>,
    ) -> &[EditorDiagnostic] {
        if self.diagnostics.is_empty() {
            return &[];
        }
        let lo = self
            .diag_prefix_max_end
            .partition_point(|&max_end| max_end <= line_byte_range.start);
        let hi = self
            .diagnostics
            .partition_point(|d| d.range.start <= line_byte_range.end);
        if lo >= hi {
            &[]
        } else {
            &self.diagnostics[lo..hi]
        }
    }

    /// Return the $O(\log D)$ slice of diagnostics that may strictly overlap `byte_range`
    /// (`d.range.end > byte_range.start && d.range.start < byte_range.end`).
    #[inline]
    pub(crate) fn diagnostics_overlapping_strict(
        &self,
        byte_range: Range<usize>,
    ) -> &[EditorDiagnostic] {
        if self.diagnostics.is_empty() || byte_range.is_empty() {
            return &[];
        }
        let lo = self
            .diag_prefix_max_end
            .partition_point(|&max_end| max_end <= byte_range.start);
        let hi = self
            .diagnostics
            .partition_point(|d| d.range.start < byte_range.end);
        if lo >= hi {
            &[]
        } else {
            &self.diagnostics[lo..hi]
        }
    }

    /// Read the already-computed incoming [`LineState`] for `row` without mutating state.
    #[inline]
    pub(crate) fn incoming_syntax_state_cached(&self, row: usize) -> LineState {
        if self.language == SyntaxLanguage::PlainText || row == 0 {
            return LineState::NORMAL;
        }
        self.syntax_states
            .get(row - 1)
            .copied()
            .filter(|&s| s != UNLEXED_LINE_STATE)
            .unwrap_or(LineState::NORMAL)
    }

    /// Return cached lexed syntax highlight runs for one visible line, keyed by
    /// `(language, start_state, line_content_hash, line_len, theme_hash)`.
    pub(crate) fn cached_line_highlights(
        &self,
        language: SyntaxLanguage,
        start_state: LineState,
        line: &str,
        syntax_theme: &SyntaxTheme,
        theme_hash: u64,
    ) -> Rc<[(Range<usize>, HighlightStyle)]> {
        if language == SyntaxLanguage::PlainText || line.is_empty() {
            return Rc::from([]);
        }
        let mut hasher = FxHasher::default();
        line.hash(&mut hasher);
        let key = LineSyntaxCacheKey {
            language,
            start_state,
            line_hash: hasher.finish(),
            line_len: line.len(),
            theme_hash,
        };
        let mut cache = self.line_syntax_cache.borrow_mut();
        if let Some(cached) = cache.entries.get(&key) {
            return Rc::clone(cached);
        }
        #[cfg(test)]
        let () = { cache.misses += 1 };
        let (_, hl) =
            LineStateLexer::highlights_for_line(language, start_state, line, syntax_theme);
        let hl: Rc<[(Range<usize>, HighlightStyle)]> = hl.into();
        while cache.entries.len() >= MAX_LINE_SYNTAX_CACHE_ENTRIES {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        cache.order.push_back(key);
        cache.entries.insert(key, Rc::clone(&hl));
        hl
    }

    /// Return a cached shaped gutter line number for `line_number` (1-indexed).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cached_gutter_number(
        &self,
        line_number: usize,
        font_size: Pixels,
        color: Hsla,
        base_font: &Font,
        font_hash: u64,
        scale_bits: u32,
        window: &mut Window,
    ) -> ShapedLine {
        let key = GutterNumberCacheKey {
            line_number,
            font_size_bits: f32::from(font_size).to_bits(),
            color_bits: hsla_bits(color),
            font_hash,
            scale_bits,
        };
        let mut cache = self.gutter_number_cache.borrow_mut();
        if let Some(cached) = cache.entries.get(&key) {
            return cached.clone();
        }
        #[cfg(test)]
        let () = { cache.misses += 1 };
        let num_str = SharedString::from(line_number.to_string());
        let num_run = TextRun {
            len: num_str.len(),
            font: base_font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(num_str, font_size, &[num_run], None);
        while cache.entries.len() >= MAX_GUTTER_NUMBER_CACHE_ENTRIES {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        cache.order.push_back(key);
        cache.entries.insert(key, shaped.clone());
        shaped
    }

    /// Return a cached shaped fold chevron (`▸` or `▾`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn cached_fold_chevron(
        &self,
        is_folded: bool,
        font_size: Pixels,
        color: Hsla,
        base_font: &Font,
        font_hash: u64,
        scale_bits: u32,
        window: &mut Window,
    ) -> ShapedLine {
        let key = FoldChevronCacheKey {
            is_folded,
            font_size_bits: f32::from(font_size).to_bits(),
            color_bits: hsla_bits(color),
            font_hash,
            scale_bits,
        };
        let mut cache = self.fold_chevron_cache.borrow_mut();
        if let Some(cached) = cache.entries.get(&key) {
            return cached.clone();
        }
        let chev = if is_folded {
            SharedString::new_static("▸")
        } else {
            SharedString::new_static("▾")
        };
        let chev_run = TextRun {
            len: chev.len(),
            font: base_font.clone(),
            color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .shape_line(chev, font_size, &[chev_run], None);
        while cache.entries.len() >= MAX_FOLD_CHEVRON_CACHE_ENTRIES {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        cache.order.push_back(key);
        cache.entries.insert(key, shaped.clone());
        shaped
    }

    /// Install or clear an autocomplete [`CompletionProvider`].
    pub fn set_completion_provider(&mut self, provider: Option<CompletionProvider>) {
        self.completion_provider = provider;
    }

    /// Borrow the active [`CompletionPopupState`].
    #[inline]
    pub const fn completion(&self) -> &CompletionPopupState {
        &self.completion
    }

    /// Borrow the [`FindReplaceState`].
    #[inline]
    pub const fn find(&self) -> &FindReplaceState {
        &self.find
    }

    /// Mutably borrow the [`FindReplaceState`].
    #[inline]
    pub fn find_mut(&mut self) -> &mut FindReplaceState {
        &mut self.find
    }

    /// Borrow the [`WrapMap`].
    #[inline]
    pub const fn wrap_map(&self) -> &WrapMap {
        &self.wrap_map
    }

    /// Borrow the [`FoldMap`].
    #[inline]
    pub const fn fold_map(&self) -> &FoldMap {
        &self.fold_map
    }

    /// Borrow the [`History`].
    #[inline]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// Current `(scroll_x, scroll_y)` pixel scroll offset (non-negative).
    #[inline]
    pub const fn scroll_offset(&self) -> (f32, f32) {
        (self.scroll_x, self.scroll_y)
    }

    /// Set pixel scroll offset, clamped to valid document bounds.
    pub fn set_scroll_offset(&mut self, scroll_x: f32, scroll_y: f32) {
        let snap = self.layout_snapshot.get();
        let line_h = f32::from(snap.line_height).max(1.0);
        let view_h = f32::from(snap.text_area_bounds.size.height).max(line_h);
        let max_y =
            ((self.wrap_map.total_display_rows() as f32) * line_h - view_h + line_h).max(0.0);
        self.scroll_y = scroll_y.clamp(0.0, max_y);
        if self.wrap_mode == WrapMode::None {
            let view_w = f32::from(snap.text_area_bounds.size.width).max(40.0);
            let approx_doc_w = (self.rope.summary().max_line_bytes as f32
                * f32::from(snap.cell_width))
            .max(self.max_line_width_px);
            let max_x = (approx_doc_w + 48.0 - view_w).max(0.0);
            self.scroll_x = scroll_x.clamp(0.0, max_x);
        } else {
            self.scroll_x = 0.0;
        }
    }

    /// Toggle fold at `start_row` and synchronize visual display rows.
    pub fn toggle_fold_at_row(&mut self, start_row: usize, cx: &mut Context<Self>) -> bool {
        if self.fold_map.toggle_fold(start_row) {
            self.wrap_map.sync_folds(&self.fold_map);
            self.set_scroll_offset(self.scroll_x, self.scroll_y);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Number of lines re-lexed during the most recent incremental syntax update.
    #[inline]
    pub const fn last_relexed_line_count(&self) -> usize {
        self.last_relexed_lines
    }

    /// Ensure cached `LineState`s are computed up through `target_row` (inclusive).
    pub fn ensure_syntax_up_to(&mut self, target_row: usize) {
        if self.language == SyntaxLanguage::PlainText {
            return;
        }
        let line_count = self.rope.line_count();
        if self.syntax_states.len() != line_count {
            self.syntax_states.resize(line_count, UNLEXED_LINE_STATE);
            self.syntax_frontier = self.syntax_frontier.min(line_count);
        }
        let limit = (target_row + 1).min(line_count);
        while self.syntax_frontier < limit {
            let row = self.syntax_frontier;
            let in_state = if row == 0 {
                LineState::NORMAL
            } else {
                let prev = self.syntax_states[row - 1];
                if prev == UNLEXED_LINE_STATE {
                    LineState::NORMAL
                } else {
                    prev
                }
            };
            let line = self.rope.line_text(row);
            let (out_state, _) = LineStateLexer::tokenize_line(self.language, in_state, &line);
            self.syntax_states[row] = out_state;
            self.syntax_frontier += 1;
        }
    }

    /// Incoming [`LineState`] at the start of `row`, lazily lexing up to `row` if needed.
    pub fn incoming_syntax_state(&mut self, row: usize) -> LineState {
        if self.language == SyntaxLanguage::PlainText || row == 0 {
            return LineState::NORMAL;
        }
        self.ensure_syntax_up_to(row.saturating_sub(1));
        self.syntax_states
            .get(row - 1)
            .copied()
            .filter(|&s| s != UNLEXED_LINE_STATE)
            .unwrap_or(LineState::NORMAL)
    }

    /// Outgoing [`LineState`] at the end of `row`, lazily lexing up to `row` if needed.
    pub fn outgoing_syntax_state(&mut self, row: usize) -> LineState {
        if self.language == SyntaxLanguage::PlainText {
            return LineState::NORMAL;
        }
        let clamped = row.min(self.rope.line_count().saturating_sub(1));
        self.ensure_syntax_up_to(clamped);
        self.syntax_states
            .get(clamped)
            .copied()
            .filter(|&s| s != UNLEXED_LINE_STATE)
            .unwrap_or(LineState::NORMAL)
    }

    fn update_syntax_incrementally(&mut self, old_rows: Range<usize>, new_rows: Range<usize>) {
        self.last_relexed_lines = 0;
        let line_count = self.rope.line_count();
        if self.language == SyntaxLanguage::PlainText {
            self.syntax_states.resize(line_count, LineState::NORMAL);
            self.syntax_frontier = 0;
            return;
        }

        let old_end = old_rows.end.min(self.syntax_states.len());
        let old_start = old_rows.start.min(old_end);
        self.syntax_states.splice(
            old_start..old_end,
            std::iter::repeat_n(UNLEXED_LINE_STATE, new_rows.len()),
        );
        if self.syntax_states.len() != line_count {
            self.syntax_states.resize(line_count, UNLEXED_LINE_STATE);
        }

        if old_start <= self.syntax_frontier {
            let delta = new_rows.len() as isize - (old_end - old_start) as isize;
            self.syntax_frontier = ((self.syntax_frontier as isize + delta).max(0) as usize)
                .max(new_rows.end)
                .min(line_count);
        }

        // If the edit happens beyond the lazy frontier on a 100k-line file and is small,
        // only advance if within eager budget or near visible frontier.
        if new_rows.start > self.syntax_frontier
            && line_count > EAGER_SYNTAX_LINE_THRESHOLD
            && new_rows.start > self.syntax_frontier + 256
        {
            return;
        }

        if new_rows.start > 0 {
            self.ensure_syntax_up_to(new_rows.start - 1);
        }

        let mut row = new_rows.start;
        while row < line_count {
            let in_state = if row == 0 {
                LineState::NORMAL
            } else {
                let s = self.syntax_states[row - 1];
                if s == UNLEXED_LINE_STATE {
                    LineState::NORMAL
                } else {
                    s
                }
            };
            let line = self.rope.line_text(row);
            let (out_state, _) = LineStateLexer::tokenize_line(self.language, in_state, &line);
            let prev_cached = self.syntax_states[row];
            self.syntax_states[row] = out_state;
            self.last_relexed_lines += 1;
            if row + 1 > self.syntax_frontier {
                self.syntax_frontier = row + 1;
            }

            if row >= new_rows.end && prev_cached != UNLEXED_LINE_STATE && prev_cached == out_state
            {
                break;
            }
            if row >= new_rows.end
                && prev_cached == UNLEXED_LINE_STATE
                && row >= self.syntax_frontier
            {
                break;
            }
            row += 1;
        }
    }

    /// Find matching bracket offsets `(open_byte, close_byte)` when `offset` sits on or
    /// immediately after `(`, `)`, `[`, `]`, `{`, or `}`.
    pub fn matching_bracket_offsets(&self, offset: usize) -> Option<(usize, usize)> {
        let len = self.rope.len();
        if len == 0 {
            return None;
        }
        let clamped = offset.min(len);
        let candidates = [Some(clamped), clamped.checked_sub(1)];
        for cand in candidates.into_iter().flatten() {
            let Some(b) = self.rope.byte_at(cand) else {
                continue;
            };
            match b {
                b'(' | b'[' | b'{' => {
                    let close = matching_close_bracket(b);
                    let end_limit = (cand + MAX_BRACKET_SCAN_BYTES).min(len);
                    let slice = self.rope.slice_cow(cand..end_limit);
                    let mut depth = 0i32;
                    for (rel, &ch) in slice.as_bytes().iter().enumerate() {
                        if ch == b {
                            depth += 1;
                        } else if ch == close {
                            depth -= 1;
                            if depth == 0 {
                                return Some((cand, cand + rel));
                            }
                        }
                    }
                }
                b')' | b']' | b'}' => {
                    let open = matching_open_bracket(b);
                    let start_limit = cand.saturating_sub(MAX_BRACKET_SCAN_BYTES);
                    let slice = self.rope.slice_cow(start_limit..cand + 1);
                    let mut depth = 0i32;
                    for (rel, &ch) in slice.as_bytes().iter().enumerate().rev() {
                        if ch == b {
                            depth += 1;
                        } else if ch == open {
                            depth -= 1;
                            if depth == 0 {
                                return Some((start_limit + rel, cand));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Apply sorted, non-overlapping `deltas` as one atomic undo [`Transaction`],
    /// updating syntax states, folds, wraps, diagnostics, and active search matches.
    pub fn apply_deltas(
        &mut self,
        deltas: SmallVec<[EditDelta; 2]>,
        after_selections: SelectionSet,
        kind: EditKind,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || deltas.is_empty() {
            return;
        }

        let first_old_byte = deltas.first().map_or(0, |d| d.old_range.start);
        let last_old_byte = deltas.last().map_or(0, |d| d.old_range.end);
        let old_start_row = self.rope.byte_to_point(first_old_byte).row;
        let old_end_row = self.rope.byte_to_point(last_old_byte).row;

        let before_selections = self.selections.clone();
        let tx = Transaction {
            deltas,
            before: before_selections,
            after: after_selections.clone(),
            timestamp: Instant::now(),
            kind,
        };

        tx.apply(&mut self.rope);
        self.rebase_diagnostics(&tx.deltas);
        let post_ranges = tx.post_ranges();
        let new_end_byte = post_ranges.last().map_or(first_old_byte, |r| r.end);
        let new_end_row = self.rope.byte_to_point(new_end_byte).row;

        self.selections = after_selections;
        self.selections.clamp_to_rope(&self.rope);
        let mut recorded_tx = tx;
        recorded_tx.after = self.selections.clone();
        self.last_edit_instant = recorded_tx.timestamp;
        self.history.record(recorded_tx);

        self.revision = self.revision.wrapping_add(1);
        self.fold_map.rebuild_candidates(&self.rope);
        self.wrap_map.on_edit_lines(
            &self.rope,
            &self.fold_map,
            old_start_row..(old_end_row + 1),
            old_start_row..(new_end_row + 1),
        );
        self.update_syntax_incrementally(
            old_start_row..(old_end_row + 1),
            old_start_row..(new_end_row + 1),
        );

        if self.find.is_open && !self.find.query.is_empty() {
            let hint = self.selections.primary().start();
            self.find.refresh_matches(&self.rope, hint);
        }

        self.ensure_primary_cursor_visible();
        cx.emit(TextEditorEvent::Changed);
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn rebase_diagnostics(&mut self, deltas: &[EditDelta]) {
        if self.diagnostics.is_empty() || deltas.is_empty() {
            return;
        }
        let max_len = self.rope.len();
        for diag in &mut self.diagnostics {
            diag.range.start = rebase_offset(diag.range.start, deltas).min(max_len);
            diag.range.end = rebase_offset(diag.range.end, deltas)
                .min(max_len)
                .max(diag.range.start);
        }
        self.diagnostics
            .sort_by_key(|d| (d.range.start, d.severity));
        self.rebuild_diag_prefix_max_end();
    }

    /// Undo the last edit transaction.
    pub fn undo(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let Some(restored) = self.history.undo(&mut self.rope) else {
            return false;
        };
        self.after_history_step(restored, cx);
        true
    }

    /// Redo the most recently undone edit transaction.
    pub fn redo(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let Some(restored) = self.history.redo(&mut self.rope) else {
            return false;
        };
        self.after_history_step(restored, cx);
        true
    }

    fn after_history_step(&mut self, mut restored: SelectionSet, cx: &mut Context<Self>) {
        restored.clamp_to_rope(&self.rope);
        self.selections = restored;
        self.marked_byte_range = None;
        self.completion.close();
        self.revision = self.revision.wrapping_add(1);
        self.fold_map.rebuild_candidates(&self.rope);
        self.wrap_map
            .recompute_all(&self.rope, Some(&self.fold_map));
        let line_count = self.rope.line_count();
        self.syntax_states.clear();
        self.syntax_states.resize(line_count, UNLEXED_LINE_STATE);
        self.syntax_frontier = 0;
        if self.language != SyntaxLanguage::PlainText && line_count <= EAGER_SYNTAX_LINE_THRESHOLD {
            self.ensure_syntax_up_to(line_count.saturating_sub(1));
        }
        if self.find.is_open && !self.find.query.is_empty() {
            let hint = self.selections.primary().start();
            self.find.refresh_matches(&self.rope, hint);
        }
        self.ensure_primary_cursor_visible();
        cx.emit(TextEditorEvent::Changed);
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    /// Open the embedded Find (and optional Replace) bar.
    pub fn open_find(&mut self, show_replace: bool, cx: &mut Context<Self>) {
        self.find.is_open = true;
        self.find.show_replace = show_replace && !self.read_only;
        let primary = self.selections.primary();
        if !primary.is_empty() {
            let sel_text = self.rope.slice_to_string(primary.range());
            if !sel_text.contains('\n') {
                self.find.query = sel_text;
            }
        }
        self.find.refresh_matches(&self.rope, primary.start());
        cx.notify();
    }

    /// Close the embedded Find/Replace bar.
    pub fn close_find(&mut self, cx: &mut Context<Self>) {
        if self.find.is_open {
            self.find.is_open = false;
            cx.notify();
        }
    }

    /// Update the search query and jump to the nearest match.
    pub fn set_find_query(&mut self, query: impl Into<String>, cx: &mut Context<Self>) {
        self.find.query = query.into();
        let hint = self.selections.primary().start();
        self.find.refresh_matches(&self.rope, hint);
        if let Some(r) = self.find.active_range() {
            self.selections = SelectionSet::single(EditorSelection::new(r.start, r.end));
            self.ensure_primary_cursor_visible();
            cx.emit(TextEditorEvent::SelectionChanged);
        }
        cx.notify();
    }

    /// Update the replacement string in `FindReplaceState`.
    pub fn set_find_replacement(&mut self, replacement: impl Into<String>, cx: &mut Context<Self>) {
        self.find.replacement = replacement.into();
        cx.notify();
    }

    /// Jump to the next search match (`Enter` / `F3`).
    pub fn find_next(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(r) = self.find.select_next() {
            self.unfold_row_if_hidden(self.rope.byte_to_point(r.start).row);
            self.selections = SelectionSet::single(EditorSelection::new(r.start, r.end));
            self.history.break_coalescing();
            self.ensure_primary_cursor_visible();
            cx.emit(TextEditorEvent::SelectionChanged);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Jump to the previous search match (`Shift+Enter` / `Shift+F3`).
    pub fn find_prev(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(r) = self.find.select_prev() {
            self.unfold_row_if_hidden(self.rope.byte_to_point(r.start).row);
            self.selections = SelectionSet::single(EditorSelection::new(r.start, r.end));
            self.history.break_coalescing();
            self.ensure_primary_cursor_visible();
            cx.emit(TextEditorEvent::SelectionChanged);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Replace the currently active search match and advance to the next match.
    pub fn replace_current_match(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let Some(delta) = self.find.build_replace_current(&self.rope) else {
            return false;
        };
        let new_caret = delta.old_range.start + delta.inserted.len();
        let mut deltas = SmallVec::new();
        deltas.push(delta);
        self.apply_deltas(
            deltas,
            SelectionSet::caret(new_caret),
            EditKind::Command,
            cx,
        );
        if let Some(r) = self.find.active_range() {
            self.selections = SelectionSet::single(EditorSelection::new(r.start, r.end));
            self.ensure_primary_cursor_visible();
        }
        true
    }

    /// Replace all search matches in one atomic [`EditKind::ReplaceAll`] transaction.
    pub fn replace_all_matches(&mut self, cx: &mut Context<Self>) -> usize {
        if self.read_only {
            return 0;
        }
        let vec_deltas = self.find.build_replace_all(&self.rope);
        let count = vec_deltas.len();
        if count == 0 {
            return 0;
        }
        let deltas: SmallVec<[EditDelta; 2]> = vec_deltas.into();
        let last_caret = {
            let mut shift: isize = 0;
            let mut end = 0usize;
            for d in &deltas {
                let s = (d.old_range.start as isize + shift) as usize;
                end = s + d.inserted.len();
                shift += d.inserted.len() as isize - d.deleted.len() as isize;
            }
            end
        };
        self.apply_deltas(
            deltas,
            SelectionSet::caret(last_caret),
            EditKind::ReplaceAll,
            cx,
        );
        count
    }

    /// Toggle line comments across all lines touched by any cursor (`Cmd/Ctrl+/`).
    pub fn toggle_comment(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let prefix = self.language.line_comment_prefix().unwrap_or("//");
        let rows = self.selected_unique_rows();
        if rows.is_empty() {
            return;
        }

        let all_commented = rows.iter().all(|&row| {
            let line = self.rope.line_text(row);
            let trimmed = line.trim_start();
            !trimmed.is_empty() && trimmed.starts_with(prefix)
        });

        let mut deltas = SmallVec::<[EditDelta; 2]>::new();
        if all_commented {
            for &row in &rows {
                let range = self.rope.line_byte_range(row);
                let line = self.rope.line_text(row);
                let ws_len = line.len() - line.trim_start().len();
                let p_start = range.start + ws_len;
                let after_prefix = &line[ws_len + prefix.len()..];
                let strip_len = prefix.len() + usize::from(after_prefix.starts_with(' '));
                let del_range = p_start..(p_start + strip_len);
                let deleted = self.rope.slice_to_string(del_range.clone());
                deltas.push(EditDelta::new(del_range, deleted, ""));
            }
        } else {
            let min_indent = rows
                .iter()
                .filter_map(|&row| {
                    let line = self.rope.line_text(row);
                    if line.trim().is_empty() {
                        None
                    } else {
                        Some(line.len() - line.trim_start().len())
                    }
                })
                .min()
                .unwrap_or(0);
            let insert_str = format!("{prefix} ");
            for &row in &rows {
                let range = self.rope.line_byte_range(row);
                let line = self.rope.line_text(row);
                if line.trim().is_empty() {
                    continue;
                }
                let ins_at = range.start + min_indent.min(line.len());
                deltas.push(EditDelta::new(ins_at..ins_at, "", insert_str.clone()));
            }
        }

        if deltas.is_empty() {
            return;
        }
        let rebased = self.rebase_selections(&deltas);
        self.apply_deltas(deltas, rebased, EditKind::Indent, cx);
    }

    /// Indent selected lines (or insert indentation at carets when single-line empty selections).
    pub fn indent_selection(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let unit = self.tab_policy.indent_unit();
        let multi_line = self.selections.iter().any(|s| {
            !s.is_empty()
                && self.rope.byte_to_point(s.start()).row != self.rope.byte_to_point(s.end()).row
        });

        if !multi_line && self.selections.iter().all(EditorSelection::is_empty) {
            self.insert_text_multi_cursor(&unit, EditKind::Indent, false, cx);
            return;
        }

        let rows = self.selected_unique_rows();
        let mut deltas = SmallVec::<[EditDelta; 2]>::new();
        for row in rows {
            let start = self.rope.line_byte_range(row).start;
            deltas.push(EditDelta::new(start..start, "", unit.clone()));
        }
        let rebased = self.rebase_selections(&deltas);
        self.apply_deltas(deltas, rebased, EditKind::Indent, cx);
    }

    /// Outdent selected lines by up to one [`TabPolicy`] stop (`Shift+Tab`).
    pub fn outdent_selection(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let rows = self.selected_unique_rows();
        let mut deltas = SmallVec::<[EditDelta; 2]>::new();
        for row in rows {
            let range = self.rope.line_byte_range(row);
            let line = self.rope.line_text(row);
            let remove_bytes = if line.starts_with('\t') {
                1
            } else {
                line.bytes()
                    .take(self.tab_policy.tab_size)
                    .take_while(|&b| b == b' ')
                    .count()
            };
            if remove_bytes > 0 {
                let del_range = range.start..(range.start + remove_bytes);
                let deleted = self.rope.slice_to_string(del_range.clone());
                deltas.push(EditDelta::new(del_range, deleted, ""));
            }
        }
        if deltas.is_empty() {
            return;
        }
        let rebased = self.rebase_selections(&deltas);
        self.apply_deltas(deltas, rebased, EditKind::Indent, cx);
    }

    /// Move the primary selected block of lines up by 1 line (`Alt+Up`).
    pub fn move_lines_up(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let sel = self.selections.primary();
        let start_row = self.rope.byte_to_point(sel.start()).row;
        let end_pt = self.rope.byte_to_point(sel.end());
        let end_row = if !sel.is_empty() && end_pt.column == 0 && end_pt.row > start_row {
            end_pt.row - 1
        } else {
            end_pt.row
        };
        if start_row == 0 {
            return;
        }
        let above_row = start_row - 1;
        let above_content = self.rope.line_text(above_row).into_owned();
        let block_content_start = self.rope.line_byte_range(start_row).start;
        let block_content_end = self.rope.line_byte_range(end_row).end;
        let block_text = self
            .rope
            .slice_to_string(block_content_start..block_content_end);

        let full_start = self.rope.line_byte_range(above_row).start;
        let full_end = self.rope.line_byte_range(end_row).end;
        let nl = self.detect_newline_at_row(above_row);
        let replaced_old = self.rope.slice_to_string(full_start..full_end);
        let inserted = format!("{block_text}{nl}{above_content}");

        let shift_back = block_content_start - full_start;
        let new_sel = EditorSelection::new(
            sel.anchor.saturating_sub(shift_back),
            sel.head.saturating_sub(shift_back),
        );
        let mut deltas = SmallVec::new();
        deltas.push(EditDelta::new(full_start..full_end, replaced_old, inserted));
        self.apply_deltas(deltas, SelectionSet::single(new_sel), EditKind::Command, cx);
    }

    /// Move the primary selected block of lines down by 1 line (`Alt+Down`).
    pub fn move_lines_down(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let sel = self.selections.primary();
        let start_row = self.rope.byte_to_point(sel.start()).row;
        let end_pt = self.rope.byte_to_point(sel.end());
        let end_row = if !sel.is_empty() && end_pt.column == 0 && end_pt.row > start_row {
            end_pt.row - 1
        } else {
            end_pt.row
        };
        if end_row + 1 >= self.rope.line_count() {
            return;
        }
        let below_row = end_row + 1;
        let below_content = self.rope.line_text(below_row).into_owned();
        let block_start = self.rope.line_byte_range(start_row).start;
        let block_end = self.rope.line_byte_range(end_row).end;
        let block_text = self.rope.slice_to_string(block_start..block_end);

        let full_start = block_start;
        let full_end = self.rope.line_byte_range(below_row).end;
        let nl = self.detect_newline_at_row(end_row);
        let replaced_old = self.rope.slice_to_string(full_start..full_end);
        let inserted = format!("{below_content}{nl}{block_text}");

        let shift_fwd = below_content.len() + nl.len();
        let new_sel = EditorSelection::new(sel.anchor + shift_fwd, sel.head + shift_fwd);
        let mut deltas = SmallVec::new();
        deltas.push(EditDelta::new(full_start..full_end, replaced_old, inserted));
        self.apply_deltas(deltas, SelectionSet::single(new_sel), EditKind::Command, cx);
    }

    /// Duplicate the primary selection (if non-empty) or current line (`Cmd/Ctrl+Shift+D`).
    pub fn duplicate_selection_or_line(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let sel = self.selections.primary();
        let mut deltas = SmallVec::new();
        if sel.is_empty() {
            let row = self.rope.byte_to_point(sel.head).row;
            let line_range = self.rope.line_byte_range(row);
            let line_text = self.rope.line_text(row).into_owned();
            let nl = self.detect_newline_at_row(row);
            let inserted = format!("{nl}{line_text}");
            let shift = inserted.len();
            deltas.push(EditDelta::new(line_range.end..line_range.end, "", inserted));
            self.apply_deltas(
                deltas,
                SelectionSet::caret(sel.head + shift),
                EditKind::Command,
                cx,
            );
        } else {
            let range = sel.range();
            let text = self.rope.slice_to_string(range.clone());
            let len = text.len();
            deltas.push(EditDelta::new(range.end..range.end, "", text));
            self.apply_deltas(
                deltas,
                SelectionSet::single(EditorSelection::new(range.end, range.end + len)),
                EditKind::Command,
                cx,
            );
        }
    }

    fn detect_newline_at_row(&self, row: usize) -> &'static str {
        let content_end = self.rope.line_byte_range(row).end;
        if self.rope.byte_at(content_end) == Some(b'\r') {
            "\r\n"
        } else {
            "\n"
        }
    }

    fn selected_unique_rows(&self) -> Vec<usize> {
        let mut rows = Vec::new();
        for sel in &self.selections {
            let r0 = self.rope.byte_to_point(sel.start()).row;
            let end_pt = self.rope.byte_to_point(sel.end());
            let r1 = if !sel.is_empty() && end_pt.column == 0 && end_pt.row > r0 {
                end_pt.row - 1
            } else {
                end_pt.row
            };
            for r in r0..=r1 {
                if rows.last().copied() != Some(r) {
                    rows.push(r);
                }
            }
        }
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    fn rebase_selections(&self, deltas: &[EditDelta]) -> SelectionSet {
        let mapped: SmallVec<[EditorSelection; 2]> = self
            .selections
            .iter()
            .map(|s| {
                EditorSelection::new(
                    rebase_offset(s.anchor, deltas),
                    rebase_offset(s.head, deltas),
                )
                .with_goal_x(s.goal_x)
            })
            .collect();
        SelectionSet::from_selections(mapped, self.selections.primary_index())
    }

    /// Insert newline with smart auto-indentation and `{}`/`()`/`[]` block expansion.
    pub fn insert_newline(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let unit = self.tab_policy.indent_unit();
        let mut deltas = SmallVec::<[EditDelta; 2]>::with_capacity(self.selections.len());
        let mut new_carets = SmallVec::<[EditorSelection; 2]>::with_capacity(self.selections.len());
        let mut shift: isize = 0;

        for sel in &self.selections {
            let range = sel.range();
            let pt = self.rope.byte_to_point(range.start);
            let line = self.rope.line_text(pt.row);
            let base_indent: String = line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            let nl = self.detect_newline_at_row(pt.row);

            let before_trim = line[..pt.column.min(line.len())].trim_end();
            let opens_indent =
                self.mode == EditorMode::Code && before_trim.ends_with(['{', '(', '[', ':']);

            let next_byte = self.rope.byte_at(range.end);
            let prev_byte = range
                .start
                .checked_sub(1)
                .and_then(|i| self.rope.byte_at(i));
            let between_pair = self.mode == EditorMode::Code
                && matches!(
                    (prev_byte, next_byte),
                    (Some(b'{'), Some(b'}')) | (Some(b'('), Some(b')')) | (Some(b'['), Some(b']'))
                );

            let (inserted, caret_offset_in_ins) = if between_pair {
                let first_part = format!("{nl}{base_indent}{unit}");
                let caret_rel = first_part.len();
                let full = format!("{first_part}{nl}{base_indent}");
                (full, caret_rel)
            } else if opens_indent {
                let ins = format!("{nl}{base_indent}{unit}");
                let caret_rel = ins.len();
                (ins, caret_rel)
            } else {
                let ins = format!("{nl}{base_indent}");
                let caret_rel = ins.len();
                (ins, caret_rel)
            };

            let deleted = self.rope.slice_to_string(range.clone());
            let new_start = (range.start as isize + shift) as usize;
            let caret = new_start + caret_offset_in_ins;
            shift += inserted.len() as isize - deleted.len() as isize;
            deltas.push(EditDelta::new(range, deleted, inserted));
            new_carets.push(EditorSelection::caret(caret));
        }

        let after = SelectionSet::from_selections(new_carets, self.selections.primary_index());
        self.apply_deltas(deltas, after, EditKind::Typing, cx);
    }

    /// Insert `text` across all active cursors, supporting auto-closing pairs & skip-over.
    pub fn insert_text_multi_cursor(
        &mut self,
        text: &str,
        kind: EditKind,
        allow_auto_pairs: bool,
        cx: &mut Context<Self>,
    ) {
        if self.read_only || text.is_empty() {
            return;
        }

        // Single closing delimiter skip-over when every cursor is empty and precedes that char.
        if allow_auto_pairs
            && self.auto_pairs
            && text.len() == 1
            && let Some(ch) = text.as_bytes().first().copied()
            && is_closing_pair_byte(ch)
            && self
                .selections
                .iter()
                .all(|s| s.is_empty() && self.rope.byte_at(s.head) == Some(ch))
        {
            self.selections
                .map_selections(|s| EditorSelection::caret(s.head + 1));
            self.history.break_coalescing();
            cx.emit(TextEditorEvent::SelectionChanged);
            cx.notify();
            return;
        }

        let pair_close = if allow_auto_pairs && self.auto_pairs && text.len() == 1 {
            auto_close_for_byte(text.as_bytes()[0])
        } else {
            None
        };

        let mut deltas = SmallVec::<[EditDelta; 2]>::with_capacity(self.selections.len());
        let mut new_sels = SmallVec::<[EditorSelection; 2]>::with_capacity(self.selections.len());
        let mut shift: isize = 0;

        for sel in &self.selections {
            let range = sel.range();
            let deleted = self.rope.slice_to_string(range.clone());

            let (inserted, new_anchor_rel, new_head_rel) = if let Some(close_ch) = pair_close {
                if sel.is_empty() {
                    let next_b = self.rope.byte_at(range.end);
                    let can_pair = next_b.is_none_or(|b| {
                        b.is_ascii_whitespace()
                            || matches!(b, b')' | b']' | b'}' | b',' | b';' | b':')
                    });
                    if can_pair {
                        let mut pair_s = String::with_capacity(2);
                        pair_s.push_str(text);
                        pair_s.push(close_ch);
                        (pair_s, 1, 1)
                    } else {
                        (text.to_string(), text.len(), text.len())
                    }
                } else {
                    // Wrap non-empty selection in pair!
                    let mut wrapped = String::with_capacity(deleted.len() + 2);
                    wrapped.push_str(text);
                    wrapped.push_str(&deleted);
                    wrapped.push(close_ch);
                    (wrapped, 1, 1 + deleted.len())
                }
            } else {
                (text.to_string(), text.len(), text.len())
            };

            let new_start = (range.start as isize + shift) as usize;
            shift += inserted.len() as isize - deleted.len() as isize;
            deltas.push(EditDelta::new(range, deleted, inserted));
            new_sels.push(EditorSelection::new(
                new_start + new_anchor_rel,
                new_start + new_head_rel,
            ));
        }

        let after = SelectionSet::from_selections(new_sels, self.selections.primary_index());
        self.apply_deltas(deltas, after, kind, cx);
        if kind == EditKind::Typing {
            self.maybe_refresh_completions();
        } else {
            self.completion.close();
        }
    }

    /// Backspace across all cursors (deleting empty auto-pairs `()`/`[]`/`{}`/`""` together).
    pub fn backspace(&mut self, by_word: bool, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let mut raw_ranges = SmallVec::<[Range<usize>; 2]>::with_capacity(self.selections.len());
        for sel in &self.selections {
            if !sel.is_empty() {
                raw_ranges.push(sel.range());
            } else if sel.head > 0 {
                let prev = if by_word {
                    prev_word_boundary(&self.rope, sel.head)
                } else {
                    prev_grapheme_boundary(&self.rope, sel.head)
                };
                // Check empty auto-pair deletion.
                let prev_b = self.rope.byte_at(prev);
                let next_b = self.rope.byte_at(sel.head);
                let end = if !by_word
                    && self.auto_pairs
                    && sel.head - prev == 1
                    && let (Some(o), Some(c)) = (prev_b, next_b)
                    && auto_close_for_byte(o) == Some(c as char)
                {
                    sel.head + 1
                } else {
                    sel.head
                };
                raw_ranges.push(prev..end);
            } else {
                raw_ranges.push(0..0);
            }
        }
        self.apply_deletion_ranges(raw_ranges, cx);
    }

    /// Forward `Delete` across all cursors.
    pub fn delete_forward(&mut self, by_word: bool, cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        let len = self.rope.len();
        let mut raw_ranges = SmallVec::<[Range<usize>; 2]>::with_capacity(self.selections.len());
        for sel in &self.selections {
            if !sel.is_empty() {
                raw_ranges.push(sel.range());
            } else if sel.head < len {
                let next = if by_word {
                    next_word_boundary(&self.rope, sel.head)
                } else {
                    next_grapheme_boundary(&self.rope, sel.head)
                };
                raw_ranges.push(sel.head..next);
            } else {
                raw_ranges.push(len..len);
            }
        }
        self.apply_deletion_ranges(raw_ranges, cx);
    }

    fn apply_deletion_ranges(
        &mut self,
        ranges: SmallVec<[Range<usize>; 2]>,
        cx: &mut Context<Self>,
    ) {
        // Merge overlapping deletion ranges while keeping empty carets.
        let mut merged = SmallVec::<[Range<usize>; 2]>::new();
        for r in ranges {
            if let Some(last) = merged.last_mut()
                && r.start <= last.end
                && (r.start < r.end || last.start < last.end)
            {
                last.start = last.start.min(r.start);
                last.end = last.end.max(r.end);
                continue;
            }
            merged.push(r);
        }

        let mut deltas = SmallVec::<[EditDelta; 2]>::new();
        let mut carets = SmallVec::<[EditorSelection; 2]>::new();
        let mut shift: isize = 0;
        for r in merged {
            let new_pos = (r.start as isize + shift) as usize;
            carets.push(EditorSelection::caret(new_pos));
            if r.start < r.end {
                let deleted = self.rope.slice_to_string(r.clone());
                shift -= deleted.len() as isize;
                deltas.push(EditDelta::new(r, deleted, ""));
            }
        }
        if deltas.is_empty() {
            return;
        }
        let after = SelectionSet::from_selections(carets, 0);
        self.apply_deltas(deltas, after, EditKind::Delete, cx);
        self.maybe_refresh_completions();
    }

    /// Invoke `completion_provider` at the primary caret (`Ctrl+Space` or identifier typing).
    pub fn trigger_completion(&mut self, cx: &mut Context<Self>) {
        self.maybe_refresh_completions();
        cx.notify();
    }

    /// Move completion selection up (`Up` when completion menu is open).
    pub fn completion_select_prev(&mut self, cx: &mut Context<Self>) {
        self.completion.select_prev();
        cx.notify();
    }

    /// Move completion selection down (`Down` when completion menu is open).
    pub fn completion_select_next(&mut self, cx: &mut Context<Self>) {
        self.completion.select_next();
        cx.notify();
    }

    /// Dismiss active completion popup (`Escape`).
    pub fn dismiss_completion(&mut self, cx: &mut Context<Self>) {
        if self.completion.is_open {
            self.completion.close();
            cx.notify();
        }
    }

    fn maybe_refresh_completions(&mut self) {
        let Some(provider) = &self.completion_provider else {
            self.completion.close();
            return;
        };
        let caret = self.selections.primary().head;
        let pt = self.rope.byte_to_point(caret);
        let line = self.rope.line_text(pt.row);
        let prefix_bytes = line[..pt.column.min(line.len())]
            .bytes()
            .rev()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let trigger_offset = caret.saturating_sub(prefix_bytes);
        let items: Vec<CompletionItem> = provider(&self.rope, caret);
        if items.is_empty() {
            self.completion.close();
        } else {
            self.completion.is_open = true;
            self.completion.trigger_offset = trigger_offset;
            self.completion.selected_index = self.completion.selected_index.min(items.len() - 1);
            self.completion.items = items;
        }
    }

    /// Accept the currently highlighted completion item.
    pub fn accept_completion(&mut self, cx: &mut Context<Self>) -> bool {
        if self.read_only {
            return false;
        }
        let Some(item) = self.completion.active_item().cloned() else {
            return false;
        };
        let caret = self.selections.primary().head;
        let start = self.completion.trigger_offset.min(caret);
        self.completion.close();
        let deleted = self.rope.slice_to_string(start..caret);
        let inserted = item.insert_text.to_string();
        let new_caret = start + inserted.len();
        let mut deltas = SmallVec::new();
        deltas.push(EditDelta::new(start..caret, deleted, inserted));
        self.apply_deltas(
            deltas,
            SelectionSet::caret(new_caret),
            EditKind::Command,
            cx,
        );
        true
    }

    /// Copy selected text (or current line when selection is empty) to system clipboard.
    pub fn copy_selection(&self, cx: &mut Context<Self>) -> String {
        let mut parts = Vec::with_capacity(self.selections.len());
        for sel in &self.selections {
            if sel.is_empty() {
                let row = self.rope.byte_to_point(sel.head).row;
                parts.push(
                    self.rope
                        .slice_to_string(self.rope.line_full_byte_range(row)),
                );
            } else {
                parts.push(self.rope.slice_to_string(sel.range()));
            }
        }
        let joined = parts.join("\n");
        if !joined.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(joined.clone()));
        }
        joined
    }

    /// Cut selected text (or current line when empty) to system clipboard.
    pub fn cut_selection(&mut self, cx: &mut Context<Self>) {
        if self.read_only {
            let _ = self.copy_selection(cx);
            return;
        }
        let copied = self.copy_selection(cx);
        if copied.is_empty() {
            return;
        }
        if self.selections.iter().all(EditorSelection::is_empty) {
            let row = self.rope.byte_to_point(self.selections.primary().head).row;
            let full = self.rope.line_full_byte_range(row);
            let deleted = self.rope.slice_to_string(full.clone());
            let mut deltas = SmallVec::new();
            deltas.push(EditDelta::new(full.clone(), deleted, ""));
            self.apply_deltas(
                deltas,
                SelectionSet::caret(full.start),
                EditKind::Delete,
                cx,
            );
        } else {
            self.backspace(false, cx);
        }
    }

    /// Paste `text` from clipboard; if line count matches cursor count, distributes one line per cursor!
    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.read_only || text.is_empty() {
            return;
        }
        let lines: Vec<&str> = text.lines().collect();
        if self.selections.len() > 1 && lines.len() == self.selections.len() {
            let mut deltas = SmallVec::<[EditDelta; 2]>::with_capacity(lines.len());
            let mut new_sels = SmallVec::<[EditorSelection; 2]>::with_capacity(lines.len());
            let mut shift: isize = 0;
            for (sel, &piece) in self.selections.iter().zip(lines.iter()) {
                let r = sel.range();
                let deleted = self.rope.slice_to_string(r.clone());
                let new_start = (r.start as isize + shift) as usize;
                let new_caret = new_start + piece.len();
                shift += piece.len() as isize - deleted.len() as isize;
                deltas.push(EditDelta::new(r, deleted, piece));
                new_sels.push(EditorSelection::caret(new_caret));
            }
            let after = SelectionSet::from_selections(new_sels, self.selections.primary_index());
            self.apply_deltas(deltas, after, EditKind::Paste, cx);
        } else {
            self.insert_text_multi_cursor(text, EditKind::Paste, false, cx);
        }
    }

    /// Select the entire document (`Cmd/Ctrl+A`).
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selections = SelectionSet::single(EditorSelection::new(0, self.rope.len()));
        self.history.break_coalescing();
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    /// Move all cursors horizontally (`left`/`right`, word/subword/line/doc modifiers, `extend` for `Shift`).
    pub fn move_horizontal(
        &mut self,
        left: bool,
        granularity: MoveGranularity,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        self.completion.close();
        let rope = &self.rope;
        self.selections.map_selections(|sel| {
            if !extend && !sel.is_empty() && matches!(granularity, MoveGranularity::Grapheme) {
                let target = if left { sel.start() } else { sel.end() };
                return EditorSelection::caret(target);
            }
            let next_head = match (left, granularity) {
                (true, MoveGranularity::Grapheme) => visual_move_left(rope, sel.head),
                (false, MoveGranularity::Grapheme) => visual_move_right(rope, sel.head),
                (true, MoveGranularity::Word) => prev_word_boundary(rope, sel.head),
                (false, MoveGranularity::Word) => next_word_boundary(rope, sel.head),
                (true, MoveGranularity::Subword) => prev_subword_boundary(rope, sel.head),
                (false, MoveGranularity::Subword) => next_subword_boundary(rope, sel.head),
                (true, MoveGranularity::LineBoundary) => smart_home_offset(rope, sel.head),
                (false, MoveGranularity::LineBoundary) => line_end_offset(rope, sel.head),
                (true, MoveGranularity::Document) => 0,
                (false, MoveGranularity::Document) => rope.len(),
            };
            if extend {
                EditorSelection::new(sel.anchor, next_head)
            } else {
                EditorSelection::caret(next_head)
            }
        });
        self.history.break_coalescing();
        self.ensure_primary_cursor_visible();
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    /// Move all cursors vertically by `delta_display_rows` (`Up`/`Down`/`PageUp`/`PageDown`),
    /// preserving sticky `goal_x` across short lines.
    pub fn move_vertical(
        &mut self,
        delta_display_rows: isize,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if delta_display_rows == 0 {
            return;
        }
        let snap = self.layout_snapshot.get();
        let cell_w = f32::from(snap.cell_width).max(4.0);
        let total_disp = self.wrap_map.total_display_rows();
        if total_disp == 0 {
            return;
        }

        let rope = &self.rope;
        let wrap_map = &self.wrap_map;
        self.selections.map_selections(|sel| {
            let base = if !extend && !sel.is_empty() {
                if delta_display_rows < 0 {
                    sel.start()
                } else {
                    sel.end()
                }
            } else {
                sel.head
            };
            let pt = rope.byte_to_point(base);
            let line = rope.line_text(pt.row);
            let (sub_row, seg_start) = wrap_map.sub_row_for_column(pt.row, pt.column);
            let cur_disp = wrap_map.buffer_row_to_display_row(pt.row) + sub_row;

            let goal_x = sel.goal_x.unwrap_or_else(|| {
                let seg_slice = &line[seg_start..pt.column.min(line.len())];
                (seg_slice.chars().count() as f32) * cell_w
            });

            let target_disp_isize = cur_disp as isize + delta_display_rows;
            if target_disp_isize < 0 {
                let anchor = if extend { sel.anchor } else { 0 };
                return EditorSelection::new(anchor, 0).with_goal_x(Some(goal_x));
            }
            if target_disp_isize >= total_disp as isize {
                let end = rope.len();
                let anchor = if extend { sel.anchor } else { end };
                return EditorSelection::new(anchor, end).with_goal_x(Some(goal_x));
            }

            let (target_buf_row, target_sub_row) =
                wrap_map.display_row_to_buffer_row(target_disp_isize as usize);
            let target_line = rope.line_text(target_buf_row);
            let target_line_range = rope.line_byte_range(target_buf_row);
            let seg_range =
                wrap_map.line_segment_range(target_buf_row, target_sub_row, target_line.len());
            let target_char_col = ((goal_x / cell_w).round().max(0.0)) as usize;
            let seg_str = &target_line[seg_range.clone()];
            let rel_byte = seg_str
                .char_indices()
                .nth(target_char_col)
                .map_or(seg_str.len(), |(b, _)| b);
            let next_head = target_line_range.start + seg_range.start + rel_byte;
            let anchor = if extend { sel.anchor } else { next_head };
            EditorSelection::new(anchor, next_head).with_goal_x(Some(goal_x))
        });
        self.history.break_coalescing();
        self.ensure_primary_cursor_visible();
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn unfold_row_if_hidden(&mut self, row: usize) {
        if self.fold_map.is_row_hidden(row) {
            let starts: Vec<usize> = self
                .fold_map
                .active_folds()
                .iter()
                .filter(|r| row > *r.start() && row <= *r.end())
                .map(|r| *r.start())
                .collect();
            for s in starts {
                self.fold_map.toggle_fold(s);
            }
            self.wrap_map.sync_folds(&self.fold_map);
        }
    }

    /// Scroll the viewport just enough to keep the primary caret visible.
    pub fn ensure_primary_cursor_visible(&mut self) {
        let snap = self.layout_snapshot.get();
        let line_h = f32::from(snap.line_height).max(1.0);
        let view_h = f32::from(snap.text_area_bounds.size.height).max(line_h);
        let view_w = f32::from(snap.text_area_bounds.size.width).max(40.0);
        let cell_w = f32::from(snap.cell_width).max(4.0);

        let head = self.selections.primary().head;
        let pt = self.rope.byte_to_point(head);
        let (sub_row, seg_start) = self.wrap_map.sub_row_for_column(pt.row, pt.column);
        let disp_row = self.wrap_map.buffer_row_to_display_row(pt.row) + sub_row;
        let caret_top = disp_row as f32 * line_h;
        let caret_bottom = caret_top + line_h;

        if caret_top < self.scroll_y {
            self.scroll_y = caret_top;
        } else if caret_bottom > self.scroll_y + view_h {
            self.scroll_y = (caret_bottom - view_h).max(0.0);
        }

        if self.wrap_mode == WrapMode::None {
            let line = self.rope.line_text(pt.row);
            let char_col = line[seg_start..pt.column.min(line.len())].chars().count();
            let caret_x = char_col as f32 * cell_w;
            let margin = cell_w * 3.0;
            if caret_x < self.scroll_x + margin {
                self.scroll_x = (caret_x - margin).max(0.0);
            } else if caret_x + margin > self.scroll_x + view_w {
                self.scroll_x = caret_x + margin - view_w;
            }
        } else {
            self.scroll_x = 0.0;
        }
    }

    // --- Internal surface / pointer helpers used by `element.rs` ---

    #[allow(dead_code)]
    pub(crate) fn update_max_line_width(&mut self, seen_width_px: f32) {
        if seen_width_px > self.max_line_width_px {
            self.max_line_width_px = seen_width_px;
        }
    }

    pub(crate) fn sync_wrap_geometry(&mut self, wrap_width_px: f32, cell_width_px: f32) {
        self.wrap_map.update_geometry(
            &self.rope,
            &self.fold_map,
            self.wrap_mode,
            wrap_width_px,
            cell_width_px,
            self.tab_policy.tab_size,
        );
    }

    pub(crate) fn marked_byte_range(&self) -> Option<Range<usize>> {
        self.marked_byte_range.clone()
    }

    pub(crate) const fn drag_mode(&self) -> DragMode {
        self.drag_mode
    }

    pub(crate) fn set_drag_mode(&mut self, mode: DragMode) {
        self.drag_mode = mode;
    }

    pub(crate) const fn last_edit_instant(&self) -> Instant {
        self.last_edit_instant
    }

    pub(crate) fn hovered_diagnostic(&self) -> Option<(Point<Pixels>, &EditorDiagnostic)> {
        let pos = self.hovered_point?;
        let idx = self.hovered_diagnostic?;
        self.diagnostics.get(idx).map(|d| (pos, d))
    }

    pub(crate) fn update_hover(
        &mut self,
        point: Option<Point<Pixels>>,
        byte_at_point: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let next_diag = byte_at_point.and_then(|b| {
            self.diagnostics
                .iter()
                .position(|d| b >= d.range.start && b <= d.range.end.max(d.range.start + 1))
        });
        if self.hovered_diagnostic != next_diag {
            self.hovered_diagnostic = next_diag;
            self.hovered_point = point;
            cx.notify();
        } else if next_diag.is_some() {
            self.hovered_point = point;
        }
    }

    /// Map a window `Point<Pixels>` to a buffer UTF-8 byte offset using shaped line metrics.
    pub fn byte_offset_for_window_point(&mut self, point: Point<Pixels>, window: &Window) -> usize {
        let snap = self.layout_snapshot.get();
        let line_h = f32::from(snap.line_height).max(1.0);
        let rel_y = (f32::from(point.y - snap.text_area_bounds.origin.y) + self.scroll_y).max(0.0);
        let disp_row = (rel_y / line_h).floor() as usize;
        let (buf_row, sub_row) = self.wrap_map.display_row_to_buffer_row(disp_row);
        let line_range = self.rope.line_byte_range(buf_row);
        let line = self.rope.line_text(buf_row);
        let seg_range = self
            .wrap_map
            .line_segment_range(buf_row, sub_row, line.len());
        let seg_text = &line[seg_range.clone()];
        if seg_text.is_empty() {
            return line_range.start + seg_range.start;
        }

        let local_x = px(
            (f32::from(point.x - snap.text_area_bounds.origin.x) + self.scroll_x - 6.0).max(0.0),
        );
        let shaped = shape_plain_segment(seg_text, snap.font_size, window);
        let seg_byte = if shaped.width() > px(0.0) {
            shaped.closest_index_for_x(local_x).min(seg_text.len())
        } else {
            let approx_chars =
                (f32::from(local_x) / f32::from(snap.cell_width).max(1.0)).round() as usize;
            seg_text
                .char_indices()
                .nth(approx_chars)
                .map_or(seg_text.len(), |(b, _)| b)
        };
        snap_to_grapheme_boundary(&self.rope, line_range.start + seg_range.start + seg_byte)
    }

    pub(crate) fn apply_click_at_byte(
        &mut self,
        byte: usize,
        click_count: usize,
        shift: bool,
        alt: bool,
        cx: &mut Context<Self>,
    ) {
        self.completion.close();
        if alt && shift {
            let anchor_pt = self.rope.byte_to_point(self.selections.primary().anchor);
            let head_pt = self.rope.byte_to_point(byte);
            self.selections
                .select_column_box(&self.rope, anchor_pt, head_pt);
            self.drag_mode = DragMode::ColumnBox {
                anchor_point: anchor_pt,
            };
        } else if alt {
            self.selections.add_cursor_at(byte);
            self.drag_mode = DragMode::Normal { anchor_byte: byte };
        } else if click_count >= 3 {
            let line_sel = select_line_at(&self.rope, byte);
            let row = self.rope.byte_to_point(byte).row;
            self.selections = SelectionSet::single(line_sel);
            self.drag_mode = DragMode::Line { origin_row: row };
        } else if click_count == 2 {
            let word_sel = select_word_at(&self.rope, byte);
            self.selections = SelectionSet::single(word_sel);
            self.drag_mode = DragMode::Word {
                origin_word: (word_sel.start(), word_sel.end()),
            };
        } else if shift {
            let anchor = self.selections.primary().anchor;
            self.selections = SelectionSet::single(EditorSelection::new(anchor, byte));
            self.drag_mode = DragMode::Normal {
                anchor_byte: anchor,
            };
        } else {
            self.selections = SelectionSet::caret(byte);
            self.drag_mode = DragMode::Normal { anchor_byte: byte };
        }
        self.history.break_coalescing();
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    pub(crate) fn apply_drag_to_byte(
        &mut self,
        byte: usize,
        alt_shift: bool,
        cx: &mut Context<Self>,
    ) {
        match self.drag_mode {
            DragMode::None | DragMode::VerticalScrollbar { .. } => return,
            DragMode::Normal { anchor_byte } => {
                if alt_shift {
                    let anchor_pt = self.rope.byte_to_point(anchor_byte);
                    let head_pt = self.rope.byte_to_point(byte);
                    self.selections
                        .select_column_box(&self.rope, anchor_pt, head_pt);
                } else {
                    self.selections = SelectionSet::single(EditorSelection::new(anchor_byte, byte));
                }
            }
            DragMode::Word {
                origin_word: (w_start, w_end),
            } => {
                let cur = select_word_at(&self.rope, byte);
                let sel = if cur.start() < w_start {
                    EditorSelection::new(w_end, cur.start())
                } else {
                    EditorSelection::new(w_start, cur.end())
                };
                self.selections = SelectionSet::single(sel);
            }
            DragMode::Line { origin_row } => {
                let cur_row = self.rope.byte_to_point(byte).row;
                let r_min = origin_row.min(cur_row);
                let r_max = origin_row.max(cur_row);
                let start = self.rope.line_full_byte_range(r_min).start;
                let end = self.rope.line_full_byte_range(r_max).end;
                let sel = if cur_row < origin_row {
                    EditorSelection::new(end, start)
                } else {
                    EditorSelection::new(start, end)
                };
                self.selections = SelectionSet::single(sel);
            }
            DragMode::ColumnBox { anchor_point } => {
                let head_pt = self.rope.byte_to_point(byte);
                self.selections
                    .select_column_box(&self.rope, anchor_point, head_pt);
            }
        }
        self.ensure_primary_cursor_visible();
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }
}

/// Horizontal movement granularity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveGranularity {
    /// Single extended grapheme cluster (RTL-aware).
    Grapheme,
    /// Identifier / punctuation word.
    Word,
    /// `camelCase` / `snake_case` subword.
    Subword,
    /// Smart `Home` / `End` line boundary.
    LineBoundary,
    /// Start or end of entire document.
    Document,
}

impl EntityInputHandler for TextEditorState {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let b_start = self.rope.utf16_to_byte(range.start);
        let b_end = self.rope.utf16_to_byte(range.end).max(b_start);
        *adjusted_range = Some(self.rope.byte_to_utf16(b_start)..self.rope.byte_to_utf16(b_end));
        Some(self.rope.slice_to_string(b_start..b_end))
    }

    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.read_only && !ignore_disabled_input {
            return None;
        }
        let sel = self.selections.primary();
        Some(UTF16Selection {
            range: self.rope.byte_to_utf16(sel.start())..self.rope.byte_to_utf16(sel.end()),
            reversed: sel.is_reversed(),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let r = self.marked_byte_range.as_ref()?;
        Some(self.rope.byte_to_utf16(r.start)..self.rope.byte_to_utf16(r.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_byte_range.take().is_some() {
            cx.notify();
        }
    }

    fn paste(&mut self, item: ClipboardItem, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = item.text() {
            self.paste_text(&text, cx);
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        if let Some(u16_range) = range {
            self.marked_byte_range = None;
            let b_start = self.rope.utf16_to_byte(u16_range.start);
            let b_end = self.rope.utf16_to_byte(u16_range.end).max(b_start);
            let deleted = self.rope.slice_to_string(b_start..b_end);
            let new_caret = b_start + text.len();
            let mut deltas = SmallVec::new();
            deltas.push(EditDelta::new(b_start..b_end, deleted, text));
            self.apply_deltas(deltas, SelectionSet::caret(new_caret), EditKind::Typing, cx);
            return;
        }
        if let Some(marked) = self.marked_byte_range.take() {
            let deleted = self.rope.slice_to_string(marked.clone());
            let new_caret = marked.start + text.len();
            let mut deltas = SmallVec::new();
            deltas.push(EditDelta::new(marked, deleted, text));
            self.apply_deltas(deltas, SelectionSet::caret(new_caret), EditKind::Typing, cx);
            return;
        }

        self.insert_text_multi_cursor(text, EditKind::Typing, true, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_only {
            return;
        }
        let target_bytes = if let Some(u16_range) = range {
            let s = self.rope.utf16_to_byte(u16_range.start);
            let e = self.rope.utf16_to_byte(u16_range.end).max(s);
            s..e
        } else if let Some(marked) = self.marked_byte_range.take() {
            marked
        } else {
            self.selections.primary().range()
        };

        let marked_start = target_bytes.start;
        let deleted = self.rope.slice_to_string(target_bytes.clone());
        let marked_end = marked_start + new_text.len();

        // Resolve `new_selected_range` in UTF-16 code units RELATIVE to `new_text` (`marked_start`).
        let selected = if let Some(rel_u16) = new_selected_range {
            let rel_s = str_utf16_to_byte(new_text, rel_u16.start);
            let rel_e = str_utf16_to_byte(new_text, rel_u16.end).max(rel_s);
            EditorSelection::new(marked_start + rel_s, marked_start + rel_e)
        } else {
            EditorSelection::caret(marked_end)
        };

        let mut deltas = SmallVec::new();
        deltas.push(EditDelta::new(target_bytes, deleted, new_text));
        self.apply_deltas(deltas, SelectionSet::single(selected), EditKind::Typing, cx);
        self.marked_byte_range = (!new_text.is_empty()).then_some(marked_start..marked_end);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let snap = self.layout_snapshot.get();
        let area = if f32::from(snap.text_area_bounds.size.width) > 1.0 {
            snap.text_area_bounds
        } else {
            element_bounds
        };

        let b_start = self.rope.utf16_to_byte(range_utf16.start);
        let b_end = self.rope.utf16_to_byte(range_utf16.end).max(b_start);
        let pt_start = self.rope.byte_to_point(b_start);
        let (sub_row, _) = self
            .wrap_map
            .sub_row_for_column(pt_start.row, pt_start.column);
        let disp_row = self.wrap_map.buffer_row_to_display_row(pt_start.row) + sub_row;

        let line = self.rope.line_text(pt_start.row);
        let seg_range = self
            .wrap_map
            .line_segment_range(pt_start.row, sub_row, line.len());
        let seg_text = &line[seg_range.clone()];
        let shaped = shape_plain_segment(seg_text, snap.font_size, window);

        let local_start = pt_start
            .column
            .saturating_sub(seg_range.start)
            .min(seg_text.len());
        let x0 = if shaped.width() > px(0.0) {
            shaped.x_for_index(local_start)
        } else {
            px((seg_text[..local_start].chars().count() as f32) * f32::from(snap.cell_width))
        };

        let pt_end = self.rope.byte_to_point(b_end);
        let x1 = if pt_end.row == pt_start.row && pt_end.column <= seg_range.end {
            let local_end = pt_end
                .column
                .saturating_sub(seg_range.start)
                .min(seg_text.len());
            if shaped.width() > px(0.0) {
                shaped.x_for_index(local_end)
            } else {
                px((seg_text[..local_end].chars().count() as f32) * f32::from(snap.cell_width))
            }
        } else {
            x0 + px(1.5)
        };

        let screen_x = area.origin.x + px(6.0) + x0 - px(self.scroll_x);
        let screen_y =
            area.origin.y + px(disp_row as f32 * f32::from(snap.line_height) - self.scroll_y);
        let width = (x1 - x0).max(px(1.5));
        Some(Bounds::new(
            point(screen_x, screen_y),
            size(width, snap.line_height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        let byte = self.byte_offset_for_window_point(point, window);
        Some(self.rope.byte_to_utf16(byte))
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let b_start = self.rope.utf16_to_byte(range_utf16.start);
        let b_end = self.rope.utf16_to_byte(range_utf16.end).max(b_start);
        self.selections = SelectionSet::single(EditorSelection::new(b_start, b_end));
        self.history.break_coalescing();
        self.ensure_primary_cursor_visible();
        cx.emit(TextEditorEvent::SelectionChanged);
        cx.notify();
    }

    fn text_length_utf16(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.rope.summary().utf16_cu)
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        !self.read_only
    }

    fn text_input_configuration(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> TextInputConfiguration {
        match self.mode {
            EditorMode::Code => TextInputConfiguration {
                autocorrect: false,
                autocapitalize: gpui::Autocapitalize::None,
                suggestions: false,
                input_action: gpui::TextInputAction::Enter,
            },
            EditorMode::Prose => TextInputConfiguration {
                autocorrect: true,
                autocapitalize: gpui::Autocapitalize::Sentences,
                suggestions: true,
                input_action: gpui::TextInputAction::Enter,
            },
            EditorMode::Plain => TextInputConfiguration::default(),
        }
    }
}

fn shape_plain_segment(seg_text: &str, font_size: Pixels, window: &Window) -> gpui::ShapedLine {
    let style = window.text_style();
    let run = style.to_run(seg_text.len());
    window.text_system().shape_line(
        SharedString::from(seg_text.to_string()),
        font_size,
        &[run],
        None,
    )
}

fn str_utf16_to_byte(s: &str, u16_target: usize) -> usize {
    if s.is_ascii() {
        return u16_target.min(s.len());
    }
    let mut u16_pos = 0usize;
    for (b_idx, ch) in s.char_indices() {
        let cu = ch.len_utf16();
        if u16_target < u16_pos + cu {
            return b_idx;
        }
        u16_pos += cu;
    }
    s.len()
}

fn rebase_offset(offset: usize, deltas: &[EditDelta]) -> usize {
    let mut shift: isize = 0;
    for d in deltas {
        if offset < d.old_range.start {
            break;
        }
        if offset <= d.old_range.end {
            let new_start = (d.old_range.start as isize + shift) as usize;
            return new_start + d.inserted.len();
        }
        shift += d.inserted.len() as isize - d.deleted.len() as isize;
    }
    (offset as isize + shift).max(0) as usize
}

#[inline]
const fn auto_close_for_byte(b: u8) -> Option<char> {
    match b {
        b'(' => Some(')'),
        b'[' => Some(']'),
        b'{' => Some('}'),
        b'"' => Some('"'),
        b'\'' => Some('\''),
        b'`' => Some('`'),
        _ => None,
    }
}

#[inline]
const fn is_closing_pair_byte(b: u8) -> bool {
    matches!(b, b')' | b']' | b'}' | b'"' | b'\'' | b'`')
}

#[inline]
const fn matching_close_bracket(b: u8) -> u8 {
    match b {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        _ => b,
    }
}

#[inline]
const fn matching_open_bracket(b: u8) -> u8 {
    match b {
        b')' => b'(',
        b']' => b'[',
        b'}' => b'{',
        _ => b,
    }
}

#[cfg(test)]
mod perf_cache_tests {
    use super::*;
    use crate::text_editor::diagnostics::DiagnosticSeverity;
    use gpui::{AppContext, TestAppContext};

    #[gpui::test]
    fn binary_search_diagnostics_matches_full_scan(cx: &mut TestAppContext) {
        let mut text = String::new();
        for i in 0..400 {
            text.push_str(&format!("let var_{i:04}: usize = {i};\n"));
        }
        let state = cx.new(|cx| TextEditorState::code(&text, SyntaxLanguage::Rust, cx));
        let mut diags = Vec::new();
        // Mix of single-line, zero-length, and multi-line diagnostics.
        for row in (0..400).step_by(3) {
            let range = state.read_with(cx, |s, _| s.rope().line_byte_range(row));
            diags.push(EditorDiagnostic::warning(
                range.start..(range.start + 5),
                "warn",
            ));
            diags.push(EditorDiagnostic::info(range.start..range.start, "point"));
        }
        // Multi-line diagnostic spanning lines 50..120.
        let r50 = state.read_with(cx, |s, _| s.rope().line_byte_range(50));
        let r120 = state.read_with(cx, |s, _| s.rope().line_byte_range(120));
        diags.push(EditorDiagnostic::error(r50.start..r120.end, "multiline"));

        state.update(cx, |s, cx| s.set_diagnostics(diags, cx));

        state.read_with(cx, |s, _| {
            for row in 0..400 {
                let lr = s.rope().line_byte_range(row);
                let expected_worst = s
                    .diagnostics()
                    .iter()
                    .filter(|d| {
                        let ds = d.range.start;
                        let de = d.range.end.max(d.range.start + 1);
                        ds <= lr.end && de > lr.start
                    })
                    .map(|d| d.severity)
                    .min();
                let fast_worst = s
                    .diagnostics_for_line(lr.clone())
                    .iter()
                    .filter(|d| {
                        let ds = d.range.start;
                        let de = d.range.end.max(d.range.start + 1);
                        ds <= lr.end && de > lr.start
                    })
                    .map(|d| d.severity)
                    .min();
                assert_eq!(fast_worst, expected_worst, "row {row} mismatch");

                let strict_expected: Vec<DiagnosticSeverity> = s
                    .diagnostics()
                    .iter()
                    .filter(|d| d.range.end > lr.start && d.range.start < lr.end)
                    .map(|d| d.severity)
                    .collect();
                let strict_fast: Vec<DiagnosticSeverity> = s
                    .diagnostics_overlapping_strict(lr.clone())
                    .iter()
                    .filter(|d| d.range.end > lr.start && d.range.start < lr.end)
                    .map(|d| d.severity)
                    .collect();
                assert_eq!(strict_fast, strict_expected, "strict row {row} mismatch");
            }
        });
    }

    #[gpui::test]
    fn line_syntax_cache_hits_on_matching_content_and_state(cx: &mut TestAppContext) {
        let state = cx.new(|cx| TextEditorState::code("fn demo() {}", SyntaxLanguage::Rust, cx));
        let theme = SyntaxTheme::default();
        let theme_hash = theme.theme_hash();

        state.read_with(cx, |s, _| {
            let line = "fn demo(x: usize) -> usize { x + 1 }";
            let h1 = s.cached_line_highlights(
                SyntaxLanguage::Rust,
                LineState::NORMAL,
                line,
                &theme,
                theme_hash,
            );
            let misses_1 = s.line_syntax_cache.borrow().misses;
            let h2 = s.cached_line_highlights(
                SyntaxLanguage::Rust,
                LineState::NORMAL,
                line,
                &theme,
                theme_hash,
            );
            let misses_2 = s.line_syntax_cache.borrow().misses;
            assert_eq!(misses_1, 1);
            assert_eq!(misses_2, 1, "identical line and state must hit cache");
            assert!(Rc::ptr_eq(&h1, &h2));

            // Changing start_state must miss cache.
            let _h3 = s.cached_line_highlights(
                SyntaxLanguage::Rust,
                LineState(1),
                line,
                &theme,
                theme_hash,
            );
            assert_eq!(s.line_syntax_cache.borrow().misses, 2);
        });
    }
}
