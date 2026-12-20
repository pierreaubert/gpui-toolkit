use super::is::is_ascii_punctuation_chain_segment;
use super::is::is_numeric_run_segment;
use super::is::is_text_run_boundary;
use super::is::is_url_like_run_start_range;
use super::is::is_url_query_boundary_segment;
use super::misc::has_trailing_punctuation_joiners;
use super::segment::segment_contains_decimal_digit;
use super::types::RangeSeg;
use super::types::SegmentBreakKind;

pub(super) fn merge_url_like_runs_in_place(normalized: &str, segs: &mut Vec<RangeSeg>) {
    let len = segs.len();
    let mut read = 0usize;
    let mut write = 0usize;

    while read < len {
        if segs[read].kind != SegmentBreakKind::Text
            || !is_url_like_run_start_range(normalized, segs, read)
        {
            segs[write] = segs[read];
            write += 1;
            read += 1;
            continue;
        }

        let start = segs[read].start;
        let mut end = segs[read].end;
        let mut j = read + 1;
        while j < len && !is_text_run_boundary(segs[j].kind) {
            let ends_query = segs[j].slice(normalized).contains('?');
            end = segs[j].end;
            j += 1;
            if ends_query {
                break;
            }
        }

        segs[write] = RangeSeg {
            start,
            end,
            is_word_like: true,
            kind: SegmentBreakKind::Text,
        };
        write += 1;
        read = j;
    }

    segs.truncate(write);
}

pub(super) fn merge_url_query_runs_in_place(normalized: &str, segs: &mut Vec<RangeSeg>) {
    let len = segs.len();
    let mut read = 0usize;
    let mut write = 0usize;

    while read < len {
        let cur = segs[read];
        let is_query_boundary = is_url_query_boundary_segment(cur.slice(normalized));
        segs[write] = cur;
        write += 1;

        if !is_query_boundary {
            read += 1;
            continue;
        }

        let next = read + 1;
        if next >= len || is_text_run_boundary(segs[next].kind) {
            read += 1;
            continue;
        }

        let query_start = segs[next].start;
        let mut query_end = query_start;
        let mut j = next;
        while j < len && !is_text_run_boundary(segs[j].kind) {
            query_end = segs[j].end;
            j += 1;
        }

        if query_start == query_end {
            read += 1;
        } else {
            segs[write] = RangeSeg {
                start: query_start,
                end: query_end,
                is_word_like: true,
                kind: SegmentBreakKind::Text,
            };
            write += 1;
            read = j;
        }
    }

    segs.truncate(write);
}

pub(super) fn merge_numeric_runs_in_place(normalized: &str, segs: &mut Vec<RangeSeg>) {
    let len = segs.len();
    let mut read = 0usize;
    let mut write = 0usize;

    while read < len {
        let cur = segs[read];
        if cur.kind == SegmentBreakKind::Text {
            let text = cur.slice(normalized);
            if is_numeric_run_segment(text) && segment_contains_decimal_digit(text) {
                let start = cur.start;
                let mut end = cur.end;
                let mut j = read + 1;
                while j < len
                    && segs[j].kind == SegmentBreakKind::Text
                    && is_numeric_run_segment(segs[j].slice(normalized))
                {
                    end = segs[j].end;
                    j += 1;
                }
                segs[write] = RangeSeg {
                    start,
                    end,
                    is_word_like: true,
                    kind: SegmentBreakKind::Text,
                };
                write += 1;
                read = j;
                continue;
            }
        }

        segs[write] = cur;
        write += 1;
        read += 1;
    }

    segs.truncate(write);
}

pub(super) fn merge_ascii_punctuation_chains_in_place(normalized: &str, segs: &mut Vec<RangeSeg>) {
    let len = segs.len();
    let mut read = 0usize;
    let mut write = 0usize;

    while read < len {
        let cur = segs[read];
        if cur.kind == SegmentBreakKind::Text
            && cur.is_word_like
            && is_ascii_punctuation_chain_segment(cur.slice(normalized))
        {
            let start = cur.start;
            let mut end = cur.end;
            let mut j = read + 1;
            while has_trailing_punctuation_joiners(&normalized[start..end])
                && j < len
                && segs[j].kind == SegmentBreakKind::Text
                && segs[j].is_word_like
                && is_ascii_punctuation_chain_segment(segs[j].slice(normalized))
            {
                end = segs[j].end;
                j += 1;
            }
            segs[write] = RangeSeg {
                start,
                end,
                is_word_like: true,
                kind: SegmentBreakKind::Text,
            };
            write += 1;
            read = j;
            continue;
        }

        segs[write] = cur;
        write += 1;
        read += 1;
    }

    segs.truncate(write);
}

pub(super) fn merge_glue_connected_text_runs_in_place(segs: &mut Vec<RangeSeg>) {
    let len = segs.len();
    let mut read = 0usize;
    let mut write = 0usize;

    while read < len {
        let cur = segs[read];
        if cur.kind == SegmentBreakKind::Glue {
            let glue_start = cur.start;
            let mut end = cur.end;
            read += 1;
            while read < len && segs[read].kind == SegmentBreakKind::Glue {
                end = segs[read].end;
                read += 1;
            }

            if read < len && segs[read].kind == SegmentBreakKind::Text {
                end = segs[read].end;
                let mut wl = segs[read].is_word_like;
                read += 1;

                // Continue absorbing glue+text
                while read < len && segs[read].kind == SegmentBreakKind::Glue {
                    end = segs[read].end;
                    read += 1;
                    while read < len && segs[read].kind == SegmentBreakKind::Glue {
                        end = segs[read].end;
                        read += 1;
                    }
                    if read < len && segs[read].kind == SegmentBreakKind::Text {
                        end = segs[read].end;
                        wl = wl || segs[read].is_word_like;
                        read += 1;
                        continue;
                    }
                    break;
                }

                segs[write] = RangeSeg {
                    start: glue_start,
                    end,
                    is_word_like: wl,
                    kind: SegmentBreakKind::Glue,
                };
                write += 1;
                continue;
            }

            segs[write] = RangeSeg {
                start: glue_start,
                end,
                is_word_like: false,
                kind: SegmentBreakKind::Glue,
            };
            write += 1;
            continue;
        }

        segs[write] = cur;
        write += 1;
        read += 1;
    }

    segs.truncate(write);
}
