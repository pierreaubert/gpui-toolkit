use super::is::is_combining_mark;
use super::is::is_forward_sticky_glue;
use super::is::is_kinsoku_end;
use super::is::is_numeric_run_segment;
use super::segment::segment_contains_decimal_digit;
use super::types::RangeSeg;
use super::types::SegmentBreakKind;
use super::types::SegmentationPiece;
use super::types::WhiteSpaceProfile;
use super::types::classify_segment_break_char;

pub(super) fn split_trailing_forward_sticky_cluster(text: &str) -> Option<(&str, &str)> {
    let mut split_pos = text.len();
    for (byte_pos, ch) in text.char_indices().rev() {
        if is_combining_mark(ch) || is_kinsoku_end(ch) || is_forward_sticky_glue(ch) {
            split_pos = byte_pos;
        } else {
            break;
        }
    }

    if split_pos == 0 || split_pos == text.len() {
        return None;
    }

    Some((&text[..split_pos], &text[split_pos..]))
}

pub(super) fn split_leading_space_and_marks(segment: &str) -> Option<(&str, &str)> {
    if segment.len() < 2 || !segment.starts_with(' ') {
        return None;
    }
    let rest = &segment[1..];
    rest.chars()
        .all(is_combining_mark)
        .then(|| (&segment[..1], rest))
}

pub(super) fn for_each_break_kind_piece<'a>(
    segment: &'a str,
    is_word_like: bool,
    start: usize,
    ws_profile: &WhiteSpaceProfile,
    mut on_piece: impl FnMut(SegmentationPiece<'a>),
) {
    let mut current_kind: Option<SegmentBreakKind> = None;
    let mut current_start = start;
    let mut current_word_like = false;
    let mut offset = 0;

    for ch in segment.chars() {
        let ch_len = ch.len_utf8();
        let kind = classify_segment_break_char(ch, ws_profile);
        let word_like = kind == SegmentBreakKind::Text && is_word_like;

        if let Some(ck) = current_kind {
            if kind == ck && word_like == current_word_like {
                offset += ch_len;
                continue;
            }
            on_piece(SegmentationPiece {
                text: &segment[current_start - start..offset],
                is_word_like: current_word_like,
                kind: ck,
                start: current_start,
            });
        }

        current_kind = Some(kind);
        current_start = start + offset;
        current_word_like = word_like;
        offset += ch_len;
    }

    if let Some(ck) = current_kind {
        on_piece(SegmentationPiece {
            text: &segment[current_start - start..offset],
            is_word_like: current_word_like,
            kind: ck,
            start: current_start,
        });
    }
}

#[cfg(test)]
pub(super) fn split_segment_by_break_kind<'a>(
    segment: &'a str,
    is_word_like: bool,
    start: usize,
    ws_profile: &WhiteSpaceProfile,
) -> Vec<SegmentationPiece<'a>> {
    let mut pieces = Vec::new();
    for_each_break_kind_piece(segment, is_word_like, start, ws_profile, |piece| {
        pieces.push(piece);
    });
    pieces
}

fn is_splittable_hyphenated_numeric(text: &str) -> bool {
    if !text.contains('-') {
        return false;
    }
    let mut count = 0usize;
    for part in text.split('-') {
        if part.is_empty() || !segment_contains_decimal_digit(part) || !is_numeric_run_segment(part)
        {
            return false;
        }
        count += 1;
    }
    count > 1
}

pub(super) fn split_hyphenated_numeric_runs_in_place(normalized: &str, segs: &mut Vec<RangeSeg>) {
    let needs_split = segs
        .iter()
        .any(|s| s.kind == SegmentBreakKind::Text && is_splittable_hyphenated_numeric(s.slice(normalized)));
    if !needs_split {
        return;
    }

    let mut out = Vec::with_capacity(segs.len().saturating_add(4));
    for &seg in segs.iter() {
        if seg.kind == SegmentBreakKind::Text {
            let text = seg.slice(normalized);
            if is_splittable_hyphenated_numeric(text) {
                let mut rest = text;
                let mut offset = 0usize;
                while let Some(pos) = rest.find('-') {
                    let piece_len = pos + 1;
                    out.push(RangeSeg {
                        start: seg.start + offset,
                        end: seg.start + offset + piece_len,
                        is_word_like: true,
                        kind: SegmentBreakKind::Text,
                    });
                    offset += piece_len;
                    rest = &rest[piece_len..];
                }
                out.push(RangeSeg {
                    start: seg.start + offset,
                    end: seg.end,
                    is_word_like: true,
                    kind: SegmentBreakKind::Text,
                });
                continue;
            }
        }
        out.push(seg);
    }

    *segs = out;
}
