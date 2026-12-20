use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::Arc;

use super::misc::map_analysis_chunks_to_prepared_chunks;
use crate::analysis::{
    SegmentBreakKind, TextAnalysis, ends_with_closing_quote, is_cjk, is_kinsoku_end,
    is_kinsoku_start, is_left_sticky_punctuation,
};
use crate::line_break::{KpItemCacheStore, PreparedLineChunk};
use crate::measurement::{EngineProfile, MeasureCache, TextMeasure, with_prepare_measure_cache};
/// Main public API for text measurement and layout, ported from chenglou/pretext.
///
/// Two-phase approach:
/// 1. **Prepare**: Analyze and measure text once, producing a `PreparedText`.
/// 2. **Layout**: Use cached widths for fast arithmetic-only line breaking.
use unicode_segmentation::UnicodeSegmentation;

/// Opaque handle to prepared text data. Returned by [`crate::prepare()`].
///
/// This type is not [`Sync`] because it keeps an internal Knuth-Plass cache
/// and optional lazy per-grapheme measurement state. Keep one prepared value
/// per thread instead of sharing it concurrently.
#[derive(Debug, Clone)]
pub struct PreparedText {
    pub(super) core: PreparedCore,
}

/// Prepared text with segment strings exposed for custom rendering.
///
/// Like [`PreparedText`], this type is not [`Sync`] because it shares the
/// same internal caches.
#[derive(Debug, Clone)]
pub struct PreparedTextWithSegments {
    pub(super) core: PreparedCore,
    pub segments: Vec<String>,
}

#[derive(Clone, Copy)]
pub(super) struct LazyBreakableCandidate {
    /// Byte range `(start, end)` in `LazyBreakable::normalized`.
    pub(super) start: usize,
    pub(super) end: usize,
    /// Whether this segment follows a `SoftHyphen` before any break boundary.
    pub(super) after_soft_hyphen: bool,
}

#[derive(Clone)]
pub(super) struct LazyBreakable {
    pub(super) normalized: Arc<str>,
    pub(super) measure: Arc<dyn TextMeasure>,
    pub(super) candidates: Vec<Option<LazyBreakableCandidate>>,
    pub(super) max_unresolved_width: f64,
    pub(super) unresolved_soft_hyphen_count: usize,
    pub(super) prefix_widths_populated: bool,
}

impl std::fmt::Debug for LazyBreakable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LazyBreakable")
            .field("max_unresolved_width", &self.max_unresolved_width)
            .field(
                "unresolved_soft_hyphen_count",
                &self.unresolved_soft_hyphen_count,
            )
            .field("prefix_widths_populated", &self.prefix_widths_populated)
            .finish_non_exhaustive()
    }
}

pub(super) enum BreakableMode {
    /// Measure per-grapheme widths eagerly for word-like segments wider than
    /// `min_width` (or reachable after a soft hyphen). Use `f64::NEG_INFINITY`
    /// for full eager measurement.
    EagerAbove { min_width: f64 },
    /// Defer per-grapheme measurement until a word actually overflows `max_width`
    /// (or participates in soft-hyphen/optimal breaking) during layout.
    Lazy(Arc<dyn TextMeasure>),
}

#[derive(Debug, Clone)]
pub(super) struct PreparedCore {
    pub(super) widths: Vec<f64>,
    pub(super) line_end_fit_advances: Vec<f64>,
    pub(super) line_end_paint_advances: Vec<f64>,
    pub(super) kinds: Vec<SegmentBreakKind>,
    pub(super) simple_line_walk_fast_path: bool,
    pub(super) breakable_widths: RefCell<Vec<Option<Arc<[f64]>>>>,
    pub(super) breakable_prefix_widths: RefCell<Vec<Option<Arc<[f64]>>>>,
    pub(super) lazy_breakable: RefCell<Option<LazyBreakable>>,
    pub(super) total_width: f64,
    pub(super) discretionary_hyphen_width: f64,
    pub(super) tab_stop_advance: f64,
    pub(super) chunks: Vec<PreparedLineChunk>,
    /// Cache for Knuth-Plass breakpoint candidate lists. The cache is keyed by
    /// the segment range being laid out and the parameters that affect item
    /// construction, so repeated optimal layouts of the same prepared text with
    /// the same parameters avoid rebuilding the item vector.
    pub(super) kp_item_cache: RefCell<KpItemCacheStore>,
}

fn prefix_sum_arc(widths: &[f64]) -> Arc<[f64]> {
    let mut prefix = Vec::with_capacity(widths.len());
    let mut running = 0.0;
    for &w in widths {
        running += w;
        prefix.push(running);
    }
    Arc::from(prefix.into_boxed_slice())
}

impl PreparedCore {
    /// Lazily resolves per-grapheme widths for segments that can overflow
    /// `max_width` (or follow a soft hyphen), or all remaining candidates when
    /// `max_width` is `None` (Knuth-Plass optimal layout).
    pub(super) fn ensure_breakable(&self, max_width: Option<f64>, prefer_prefix: bool) {
        let mut lazy_guard = self.lazy_breakable.borrow_mut();
        let Some(lazy) = lazy_guard.as_mut() else {
            return;
        };

        let needs_width_resolution = match max_width {
            Some(w) => lazy.max_unresolved_width > w || lazy.unresolved_soft_hyphen_count > 0,
            None => {
                lazy.max_unresolved_width > 0.0
                    || lazy.unresolved_soft_hyphen_count > 0
                    || lazy.candidates.iter().any(Option::is_some)
            }
        };
        let needs_prefix_backfill = prefer_prefix && !lazy.prefix_widths_populated;

        if !needs_width_resolution && !needs_prefix_backfill {
            return;
        }

        let mut bw_vec = self.breakable_widths.borrow_mut();
        let mut bpw_vec = self.breakable_prefix_widths.borrow_mut();

        if needs_width_resolution {
            let measure = lazy.measure.as_ref();
            let mut remaining_max = 0.0_f64;
            with_prepare_measure_cache(measure, |cache_storage| {
                let mut session = cache_storage.scope(measure);
                for (i, slot) in lazy.candidates.iter_mut().enumerate() {
                    let Some(cand) = *slot else {
                        continue;
                    };
                    let should_resolve = match max_width {
                        Some(w) => self.widths[i] > w || cand.after_soft_hyphen,
                        None => true,
                    };
                    if should_resolve {
                        let seg_text = &lazy.normalized[cand.start..cand.end];
                        let bw = session.get_grapheme_widths(seg_text);
                        if prefer_prefix {
                            bpw_vec[i] = bw.as_deref().map(prefix_sum_arc);
                        } else if bw.is_some() {
                            lazy.prefix_widths_populated = false;
                        }
                        bw_vec[i] = bw;
                        if cand.after_soft_hyphen {
                            lazy.unresolved_soft_hyphen_count =
                                lazy.unresolved_soft_hyphen_count.saturating_sub(1);
                        }
                        *slot = None;
                    } else {
                        remaining_max = remaining_max.max(self.widths[i]);
                    }
                }
            });
            lazy.max_unresolved_width = remaining_max;
        }

        if prefer_prefix && !lazy.prefix_widths_populated {
            for (bw, bpw) in bw_vec.iter().zip(bpw_vec.iter_mut()) {
                if bpw.is_none()
                    && let Some(widths) = bw.as_deref()
                {
                    *bpw = Some(prefix_sum_arc(widths));
                }
            }
            lazy.prefix_widths_populated = true;
        }
    }

    /// Ensures a single segment has its breakable grapheme widths resolved
    /// (used when resuming incremental `layout_next_line` mid-segment).
    pub(super) fn ensure_breakable_segment(&self, seg_idx: usize, prefer_prefix: bool) {
        let mut lazy_guard = self.lazy_breakable.borrow_mut();
        let Some(lazy) = lazy_guard.as_mut() else {
            return;
        };
        if seg_idx >= lazy.candidates.len() {
            return;
        }
        let mut bw_vec = self.breakable_widths.borrow_mut();
        let mut bpw_vec = self.breakable_prefix_widths.borrow_mut();

        if let Some(cand) = lazy.candidates[seg_idx].take() {
            let measure = lazy.measure.as_ref();
            let seg_text = &lazy.normalized[cand.start..cand.end];
            let bw = with_prepare_measure_cache(measure, |cache_storage| {
                let mut session = cache_storage.scope(measure);
                session.get_grapheme_widths(seg_text)
            });
            if prefer_prefix {
                bpw_vec[seg_idx] = bw.as_deref().map(prefix_sum_arc);
            } else if bw.is_some() {
                lazy.prefix_widths_populated = false;
            }
            bw_vec[seg_idx] = bw;
            if cand.after_soft_hyphen {
                lazy.unresolved_soft_hyphen_count =
                    lazy.unresolved_soft_hyphen_count.saturating_sub(1);
            }
            // Recompute max_unresolved_width only if this segment could have held the max.
            if self.widths[seg_idx] >= lazy.max_unresolved_width {
                lazy.max_unresolved_width = lazy
                    .candidates
                    .iter()
                    .enumerate()
                    .filter_map(|(i, c)| c.is_some().then_some(self.widths[i]))
                    .fold(0.0_f64, f64::max);
            }
        } else if prefer_prefix
            && bpw_vec[seg_idx].is_none()
            && let Some(widths) = bw_vec[seg_idx].as_deref()
        {
            bpw_vec[seg_idx] = Some(prefix_sum_arc(widths));
        }
    }
}

/// Key for caching Knuth-Plass item lists inside the prepared-text core.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct KpItemCacheKey {
    pub start_segment: usize,
    pub end_segment: usize,
    pub line_penalty: u64,
    pub hyphen_penalty: u64,
    pub prefer_prefix_widths: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutCursor {
    pub segment_index: usize,
    pub grapheme_index: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutResult {
    pub line_count: usize,
    pub height: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLine<'a> {
    pub text: Cow<'a, str>,
    pub width: f64,
    pub start: LayoutCursor,
    pub end: LayoutCursor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLineRange {
    pub width: f64,
    pub start: LayoutCursor,
    pub end: LayoutCursor,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLinesResult<'a> {
    pub line_count: usize,
    pub height: f64,
    pub lines: Vec<LayoutLine<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrepareProfile {
    pub analysis_segments: usize,
    pub prepared_segments: usize,
    pub breakable_segments: usize,
}

pub(super) fn measure_analysis(
    analysis: &TextAnalysis,
    measure: &dyn TextMeasure,
    profile: &EngineProfile,
    include_segments: bool,
    breakable_mode: BreakableMode,
) -> (PreparedCore, Option<Vec<String>>) {
    with_prepare_measure_cache(measure, |cache| {
        measure_analysis_with_cache(
            analysis,
            measure,
            profile,
            include_segments,
            cache,
            breakable_mode,
        )
    })
}

pub(super) fn measure_analysis_with_cache(
    analysis: &TextAnalysis,
    measure: &dyn TextMeasure,
    profile: &EngineProfile,
    include_segments: bool,
    cache_storage: &mut MeasureCache,
    breakable_mode: BreakableMode,
) -> (PreparedCore, Option<Vec<String>>) {
    if analysis.is_empty() {
        return (
            PreparedCore {
                widths: Vec::new(),
                line_end_fit_advances: Vec::new(),
                line_end_paint_advances: Vec::new(),
                kinds: Vec::new(),
                simple_line_walk_fast_path: true,
                breakable_widths: RefCell::new(Vec::new()),
                breakable_prefix_widths: RefCell::new(Vec::new()),
                lazy_breakable: RefCell::new(None),
                total_width: 0.0,
                discretionary_hyphen_width: 0.0,
                tab_stop_advance: 0.0,
                chunks: Vec::new(),
                kp_item_cache: RefCell::new(KpItemCacheStore::new()),
            },
            include_segments.then(Vec::new),
        );
    }

    let mut cache = cache_storage.scope(measure);

    let discretionary_hyphen_width = cache.get_width("-");
    let space_width = cache.get_width(" ");
    let tab_stop_advance = space_width * 8.0;

    let initial_cap = analysis.len();
    let mut widths = Vec::with_capacity(initial_cap);
    let mut line_end_fit_advances = Vec::with_capacity(initial_cap);
    let mut line_end_paint_advances = Vec::with_capacity(initial_cap);
    let mut kinds = Vec::with_capacity(initial_cap);
    let mut simple_fast_path = analysis.chunks.len() <= 1;
    let mut breakable_widths_out: Vec<Option<Arc<[f64]>>> = Vec::with_capacity(initial_cap);
    let mut breakable_prefix_widths_out: Vec<Option<Arc<[f64]>>> = Vec::with_capacity(initial_cap);
    let mut segments: Vec<String> = if include_segments {
        Vec::with_capacity(initial_cap)
    } else {
        Vec::new()
    };
    let mut prepared_start_by_analysis = vec![0usize; initial_cap];
    let mut prepared_end_by_analysis = vec![0usize; initial_cap];

    let is_lazy = matches!(breakable_mode, BreakableMode::Lazy(_));
    let mut lazy_candidates: Vec<Option<LazyBreakableCandidate>> = if is_lazy {
        Vec::with_capacity(initial_cap)
    } else {
        Vec::new()
    };
    let mut max_unresolved_width = 0.0_f64;
    let mut unresolved_soft_hyphen_count = 0usize;
    let mut total_width = 0.0_f64;
    let mut after_soft_hyphen = false;

    macro_rules! push_segment {
        ($text:expr, $width:expr, $fit_adv:expr, $paint_adv:expr, $kind:expr, $breakable:expr, $breakable_prefix:expr, $lazy_cand:expr) => {{
            let kind = $kind;
            if kind != SegmentBreakKind::Text
                && kind != SegmentBreakKind::Space
                && kind != SegmentBreakKind::ZeroWidthBreak
            {
                simple_fast_path = false;
            }
            let width = $width;
            total_width += width;
            widths.push(width);
            line_end_fit_advances.push($fit_adv);
            line_end_paint_advances.push($paint_adv);
            kinds.push(kind);
            breakable_widths_out.push($breakable);
            breakable_prefix_widths_out.push($breakable_prefix);
            if is_lazy {
                lazy_candidates.push($lazy_cand);
            }
            if include_segments {
                segments.push($text.to_string());
            }
        }};
    }

    for mi in 0..analysis.len() {
        prepared_start_by_analysis[mi] = widths.len();
        let seg_text = &analysis.texts[mi];
        let seg_word_like = analysis.is_word_like[mi];
        let seg_kind = analysis.kinds[mi];
        let seg_start = analysis.starts[mi];

        match seg_kind {
            SegmentBreakKind::SoftHyphen => {
                after_soft_hyphen = true;
                push_segment!(
                    seg_text,
                    0.0,
                    discretionary_hyphen_width,
                    discretionary_hyphen_width,
                    seg_kind,
                    None,
                    None,
                    None
                );
                prepared_end_by_analysis[mi] = widths.len();
                continue;
            }
            SegmentBreakKind::HardBreak | SegmentBreakKind::Tab => {
                after_soft_hyphen = false;
                push_segment!(seg_text, 0.0, 0.0, 0.0, seg_kind, None, None, None);
                prepared_end_by_analysis[mi] = widths.len();
                continue;
            }
            SegmentBreakKind::Space
            | SegmentBreakKind::PreservedSpace
            | SegmentBreakKind::ZeroWidthBreak => {
                after_soft_hyphen = false;
                let w = cache.get_width(seg_text);
                let line_end_paint = match seg_kind {
                    SegmentBreakKind::PreservedSpace => w,
                    _ => 0.0,
                };
                push_segment!(seg_text, w, 0.0, line_end_paint, seg_kind, None, None, None);
                prepared_end_by_analysis[mi] = widths.len();
                continue;
            }
            SegmentBreakKind::Text | SegmentBreakKind::Glue => {}
        }

        // Check CJK — split into per-grapheme units, using byte-offset slices
        // into the original segment text instead of allocating a new String per
        // grapheme.
        let seg_metrics = cache.get_segment_metrics(seg_text);
        if seg_kind == SegmentBreakKind::Text && seg_metrics.contains_cjk {
            let mut unit_start = 0usize;
            let mut unit_end = 0usize;

            for (gi, grapheme) in seg_text.grapheme_indices(true) {
                let grapheme_end = gi + grapheme.len();
                if unit_start == unit_end {
                    unit_start = gi;
                    unit_end = grapheme_end;
                    continue;
                }

                let unit_text = &seg_text[unit_start..unit_end];
                let first_char = grapheme.chars().next().unwrap_or('\0');
                if is_kinsoku_end(unit_text.chars().next().unwrap_or('\0'))
                    || is_kinsoku_start(first_char)
                    || is_left_sticky_punctuation(first_char)
                    || (profile.carry_cjk_after_closing_quote
                        && is_cjk(grapheme)
                        && ends_with_closing_quote(unit_text))
                {
                    unit_end = grapheme_end;
                    continue;
                }

                let w = cache.get_width(unit_text);
                push_segment!(
                    unit_text,
                    w,
                    w,
                    w,
                    SegmentBreakKind::Text,
                    None,
                    None,
                    None
                );

                unit_start = gi;
                unit_end = grapheme_end;
            }

            if unit_start < unit_end {
                let unit_text = &seg_text[unit_start..unit_end];
                let w = cache.get_width(unit_text);
                push_segment!(
                    unit_text,
                    w,
                    w,
                    w,
                    SegmentBreakKind::Text,
                    None,
                    None,
                    None
                );
            }
            prepared_end_by_analysis[mi] = widths.len();
            continue;
        }

        let w = seg_metrics.width;
        let mut lazy_cand = None;
        let (breakable, breakable_prefix) = if seg_word_like && seg_text.len() > 1 {
            match &breakable_mode {
                BreakableMode::EagerAbove { min_width } => {
                    if w > *min_width || after_soft_hyphen {
                        let bw = match seg_metrics.grapheme_widths {
                            Some(cached) => (!cached.is_empty()).then_some(cached),
                            None => cache.get_grapheme_widths(seg_text),
                        };
                        let bpw = if profile.prefer_prefix_widths_for_breakable_runs {
                            match seg_metrics.grapheme_prefix_widths {
                                Some(cached) => (!cached.is_empty()).then_some(cached),
                                None => cache.get_grapheme_prefix_widths(seg_text),
                            }
                        } else {
                            None
                        };
                        (bw, bpw)
                    } else {
                        (None, None)
                    }
                }
                BreakableMode::Lazy(_) => {
                    max_unresolved_width = max_unresolved_width.max(w);
                    if after_soft_hyphen {
                        unresolved_soft_hyphen_count += 1;
                    }
                    lazy_cand = Some(LazyBreakableCandidate {
                        start: seg_start,
                        end: seg_start + seg_text.len(),
                        after_soft_hyphen,
                    });
                    (None, None)
                }
            }
        } else {
            (None, None)
        };

        push_segment!(
            seg_text,
            w,
            w,
            w,
            seg_kind,
            breakable,
            breakable_prefix,
            lazy_cand
        );
        prepared_end_by_analysis[mi] = widths.len();
    }

    let prepared_chunks = map_analysis_chunks_to_prepared_chunks(
        &analysis.chunks,
        &prepared_start_by_analysis,
        &prepared_end_by_analysis,
    );

    let lazy_breakable = match breakable_mode {
        BreakableMode::Lazy(shared_measure) => Some(LazyBreakable {
            normalized: Arc::clone(&analysis.normalized),
            measure: shared_measure,
            candidates: lazy_candidates,
            max_unresolved_width,
            unresolved_soft_hyphen_count,
            prefix_widths_populated: false,
        }),
        BreakableMode::EagerAbove { .. } => None,
    };

    let core = PreparedCore {
        widths,
        line_end_fit_advances,
        line_end_paint_advances,
        kinds,
        simple_line_walk_fast_path: simple_fast_path,
        breakable_widths: RefCell::new(breakable_widths_out),
        breakable_prefix_widths: RefCell::new(breakable_prefix_widths_out),
        lazy_breakable: RefCell::new(lazy_breakable),
        total_width,
        discretionary_hyphen_width,
        tab_stop_advance,
        chunks: prepared_chunks,
        kp_item_cache: RefCell::new(KpItemCacheStore::new()),
    };

    let segs = include_segments.then_some(segments);

    (core, segs)
}
