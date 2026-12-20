use std::borrow::Cow;

use super::types::LayoutCursor;
use super::types::LayoutLineRange;
use super::types::PreparedCore;
use crate::line_break::{InternalLayoutLine, PreparedLineBreakData};
use crate::measurement::EngineProfile;

pub(super) fn with_line_break_data<R>(
    core: &PreparedCore,
    max_width: Option<f64>,
    profile: &EngineProfile,
    f: impl FnOnce(&PreparedLineBreakData<'_>) -> R,
) -> R {
    core.ensure_breakable(max_width, profile.prefer_prefix_widths_for_breakable_runs);
    let breakable_widths = core.breakable_widths.borrow();
    let breakable_prefix_widths = core.breakable_prefix_widths.borrow();
    let data = PreparedLineBreakData {
        widths: Cow::Borrowed(&core.widths),
        line_end_fit_advances: Cow::Borrowed(&core.line_end_fit_advances),
        line_end_paint_advances: Cow::Borrowed(&core.line_end_paint_advances),
        kinds: Cow::Borrowed(&core.kinds),
        simple_line_walk_fast_path: core.simple_line_walk_fast_path,
        breakable_widths: Cow::Borrowed(breakable_widths.as_slice()),
        breakable_prefix_widths: Cow::Borrowed(breakable_prefix_widths.as_slice()),
        discretionary_hyphen_width: core.discretionary_hyphen_width,
        tab_stop_advance: core.tab_stop_advance,
        chunks: Cow::Borrowed(&core.chunks),
        start_segment: 0,
        end_segment: core.widths.len(),
        kp_item_cache: Some(&core.kp_item_cache),
    };
    f(&data)
}

pub(super) fn to_layout_line_range(line: &InternalLayoutLine) -> LayoutLineRange {
    LayoutLineRange {
        width: line.width,
        start: LayoutCursor {
            segment_index: line.start_segment_index,
            grapheme_index: line.start_grapheme_index,
        },
        end: LayoutCursor {
            segment_index: line.end_segment_index,
            grapheme_index: line.end_grapheme_index,
        },
    }
}
