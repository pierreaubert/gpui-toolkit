use crate::line_break::{
    InternalLayoutLine, KnuthPlassParams, LineBreakCursor, LineBreakStrategy, count_prepared_lines,
    count_prepared_lines_optimal, layout_next_line_range, walk_prepared_lines,
    walk_prepared_lines_optimal,
};
use crate::measurement::EngineProfile;

mod misc;
mod prepare_options;
#[cfg(test)]
mod tests;
mod to;
mod types;
mod walk;

pub use prepare_options::*;
pub use types::*;
pub use walk::*;

use misc::build_line_text_cow;
use to::to_layout_line_range;
use to::with_line_break_data;

/// O(1) initial capacity estimate for `Vec<LayoutLine>` that avoids a separate
/// full pre-walk over all segments before `walk_prepared_lines`.
fn estimate_line_count(core: &PreparedCore, max_width: f64) -> usize {
    let min_lines = core.chunks.len().max(1);
    if !max_width.is_finite() || max_width <= 0.0 || core.total_width <= 0.0 {
        return min_lines;
    }
    let ratio = core.total_width / max_width;
    if !ratio.is_finite() || ratio <= 1.0 {
        return min_lines;
    }
    let max_estimate = core.widths.len().max(min_lines);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let raw = (ratio.ceil() as usize).min(max_estimate);
    let with_slack = raw.saturating_add(raw / 8).saturating_add(1);
    with_slack.clamp(min_lines, max_estimate)
}

/// Fast layout: returns line count and total height.
pub fn layout(
    prepared: &PreparedText,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
) -> LayoutResult {
    let line_count = with_line_break_data(&prepared.core, Some(max_width), profile, |data| {
        count_prepared_lines(data, max_width, profile)
    });
    LayoutResult {
        line_count,
        height: line_count as f64 * line_height,
    }
}

/// Layout with full line data (text content, widths, cursor positions).
pub fn layout_with_lines<'a>(
    prepared: &'a PreparedTextWithSegments,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
) -> LayoutLinesResult<'a> {
    if prepared.core.widths.is_empty() {
        return LayoutLinesResult {
            line_count: 0,
            height: 0.0,
            lines: Vec::new(),
        };
    }

    let mut lines = Vec::with_capacity(estimate_line_count(&prepared.core, max_width));
    let segments = &prepared.segments;
    let kinds = &prepared.core.kinds;

    let line_count = with_line_break_data(&prepared.core, Some(max_width), profile, |data| {
        walk_prepared_lines(
            data,
            max_width,
            profile,
            Some(&mut |line: &InternalLayoutLine| {
                lines.push(LayoutLine {
                    text: build_line_text_cow(
                        segments,
                        kinds,
                        line.start_segment_index,
                        line.start_grapheme_index,
                        line.end_segment_index,
                        line.end_grapheme_index,
                    ),
                    width: line.width,
                    start: LayoutCursor {
                        segment_index: line.start_segment_index,
                        grapheme_index: line.start_grapheme_index,
                    },
                    end: LayoutCursor {
                        segment_index: line.end_segment_index,
                        grapheme_index: line.end_grapheme_index,
                    },
                });
            }),
        )
    });

    LayoutLinesResult {
        line_count,
        height: line_count as f64 * line_height,
        lines,
    }
}

/// Fast layout using Knuth-Plass optimal line breaking: returns line count and
/// total height. Minimizes total demerits across the entire paragraph rather
/// than making greedy local decisions.
///
/// Falls back to greedy if no feasible solution exists within the tolerance.
pub fn layout_optimal(
    prepared: &PreparedText,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
    params: &KnuthPlassParams,
) -> LayoutResult {
    let line_count = with_line_break_data(&prepared.core, None, profile, |data| {
        count_prepared_lines_optimal(data, max_width, profile, params)
    });
    LayoutResult {
        line_count,
        height: line_count as f64 * line_height,
    }
}

/// Layout with full line data using Knuth-Plass optimal line breaking.
pub fn layout_with_lines_optimal<'a>(
    prepared: &'a PreparedTextWithSegments,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
    params: &KnuthPlassParams,
) -> LayoutLinesResult<'a> {
    if prepared.core.widths.is_empty() {
        return LayoutLinesResult {
            line_count: 0,
            height: 0.0,
            lines: Vec::new(),
        };
    }

    let mut lines = Vec::with_capacity(estimate_line_count(&prepared.core, max_width));
    let segments = &prepared.segments;
    let kinds = &prepared.core.kinds;

    let line_count = with_line_break_data(&prepared.core, None, profile, |data| {
        walk_prepared_lines_optimal(
            data,
            max_width,
            profile,
            params,
            Some(&mut |line: &InternalLayoutLine| {
                lines.push(LayoutLine {
                    text: build_line_text_cow(
                        segments,
                        kinds,
                        line.start_segment_index,
                        line.start_grapheme_index,
                        line.end_segment_index,
                        line.end_grapheme_index,
                    ),
                    width: line.width,
                    start: LayoutCursor {
                        segment_index: line.start_segment_index,
                        grapheme_index: line.start_grapheme_index,
                    },
                    end: LayoutCursor {
                        segment_index: line.end_segment_index,
                        grapheme_index: line.end_grapheme_index,
                    },
                });
            }),
        )
    });

    LayoutLinesResult {
        line_count,
        height: line_count as f64 * line_height,
        lines,
    }
}

/// Layout dispatching to either greedy or optimal based on strategy.
pub fn layout_with_strategy(
    prepared: &PreparedText,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
    strategy: LineBreakStrategy,
    params: &KnuthPlassParams,
) -> LayoutResult {
    match strategy {
        LineBreakStrategy::Greedy => layout(prepared, max_width, line_height, profile),
        LineBreakStrategy::Optimal => {
            layout_optimal(prepared, max_width, line_height, profile, params)
        }
    }
}

/// Layout with full line data, dispatching based on strategy.
pub fn layout_with_lines_and_strategy<'a>(
    prepared: &'a PreparedTextWithSegments,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
    strategy: LineBreakStrategy,
    params: &KnuthPlassParams,
) -> LayoutLinesResult<'a> {
    match strategy {
        LineBreakStrategy::Greedy => layout_with_lines(prepared, max_width, line_height, profile),
        LineBreakStrategy::Optimal => {
            layout_with_lines_optimal(prepared, max_width, line_height, profile, params)
        }
    }
}

/// Layout a single line starting from a cursor position.
pub fn layout_next_line<'a>(
    prepared: &'a PreparedTextWithSegments,
    start: LayoutCursor,
    max_width: f64,
    profile: &EngineProfile,
) -> Option<LayoutLine<'a>> {
    if start.grapheme_index > 0 {
        prepared.core.ensure_breakable_segment(
            start.segment_index,
            profile.prefer_prefix_widths_for_breakable_runs,
        );
    }
    let cursor = LineBreakCursor {
        segment_index: start.segment_index,
        grapheme_index: start.grapheme_index,
    };

    let line = with_line_break_data(&prepared.core, Some(max_width), profile, |data| {
        layout_next_line_range(data, cursor, max_width, profile)
    })?;
    let range = to_layout_line_range(&line);

    Some(LayoutLine {
        text: build_line_text_cow(
            &prepared.segments,
            &prepared.core.kinds,
            range.start.segment_index,
            range.start.grapheme_index,
            range.end.segment_index,
            range.end.grapheme_index,
        ),
        width: range.width,
        start: range.start,
        end: range.end,
    })
}

/// Layout lines together with visually ordered directional runs per line.
///
/// Logical [`LayoutLine::text`] is preserved; [`VisualLayoutLine::visual_runs`]
/// reorders runs left-to-right according to Unicode Bidi Rules L1 and L2 when
/// the prepared text contains strongly directional RTL characters, and
/// preserves logical order with zero bidi overhead for pure-ASCII / LTR text.
pub fn layout_visual_lines<'a>(
    prepared: &'a PreparedTextWithSegments,
    max_width: f64,
    line_height: f64,
    profile: &EngineProfile,
) -> VisualLayoutLinesResult<'a> {
    let logical = layout_with_lines(prepared, max_width, line_height, profile);
    let lines = logical
        .lines
        .into_iter()
        .map(|line| {
            let visual_runs = prepared.visual_runs_for_line(&line);
            VisualLayoutLine { line, visual_runs }
        })
        .collect();
    VisualLayoutLinesResult {
        line_count: logical.line_count,
        height: logical.height,
        lines,
    }
}
