use super::ends::ends_with_arabic_no_space_punctuation;
use super::ends::ends_with_closing_quote;
use super::ends::ends_with_myanmar_medial_glue;
use super::is::is_cjk;
use super::is::is_cjk_line_start_prohibited_segment;
use super::is::is_escaped_quote_cluster_segment;
use super::is::is_forward_sticky_cluster_segment;
use super::is::is_left_sticky_punctuation_segment;
use super::is::is_repeated_single_char_run;
use super::merge::merge_ascii_punctuation_chains_in_place;
use super::merge::merge_glue_connected_text_runs_in_place;
use super::merge::merge_numeric_runs_in_place;
use super::merge::merge_url_like_runs_in_place;
use super::merge::merge_url_query_runs_in_place;
use super::merged_segmentation::carry_trailing_forward_sticky_across_cjk_boundary_in_place;
use super::misc::contains_arabic_script;
use super::normalize::normalize_whitespace_normal;
use super::normalize::normalize_whitespace_pre_wrap;
use super::segment::segment_is_word_like;
use super::split::for_each_break_kind_piece;
use super::split::split_hyphenated_numeric_runs_in_place;
use super::split::split_leading_space_and_marks;
use super::text_analysis::SegmentTexts;
use super::text_analysis::TextAnalysis;
use super::types::AnalysisProfile;
use super::types::RangeSeg;
use super::types::SegmentBreakKind;
use super::types::WhiteSpaceMode;
use super::types::WhiteSpaceProfile;
use super::types::compile_analysis_chunks;
use super::types::get_white_space_profile;
use std::cell::RefCell;
use std::sync::Arc;
/// Text segmentation and normalization, ported from chenglou/pretext.
///
/// Handles whitespace normalization, word boundary segmentation via
/// `unicode-segmentation`, segment classification by break kind,
/// URL/numeric/punctuation merging, and CJK/Arabic/Myanmar special rules.
use unicode_segmentation::UnicodeSegmentation;

const MAX_ANALYSIS_SCRATCH_BYTES: usize = 64 * 1024;

thread_local! {
    /// Reusable scratch buffer for byte-range segmentation passes.
    static ANALYSIS_SEGS_SCRATCH: RefCell<Vec<RangeSeg>> = const { RefCell::new(Vec::new()) };
}

fn with_analysis_segs_scratch<R>(f: impl FnOnce(&mut Vec<RangeSeg>) -> R) -> R {
    let mut segs = ANALYSIS_SEGS_SCRATCH.with_borrow_mut(std::mem::take);
    segs.clear();
    let result = f(&mut segs);
    segs.clear();
    let max_cap = MAX_ANALYSIS_SCRATCH_BYTES / std::mem::size_of::<RangeSeg>().max(1);
    if segs.capacity() <= max_cap {
        ANALYSIS_SEGS_SCRATCH.with_borrow_mut(|retained| {
            if retained.capacity() < segs.capacity() {
                *retained = segs;
            }
        });
    }
    result
}

fn build_merged_segmentation_into(
    normalized: &str,
    profile: &AnalysisProfile,
    ws_profile: &WhiteSpaceProfile,
    segs: &mut Vec<RangeSeg>,
) {
    segs.clear();
    let est_segments = (normalized.len() / 4).max(8);
    if segs.capacity() < est_segments {
        segs.reserve(est_segments - segs.len());
    }

    // Use unicode-segmentation for word boundary detection
    for (seg_byte_start, segment) in normalized.split_word_bound_indices() {
        let is_wl = segment_is_word_like(segment);
        for_each_break_kind_piece(segment, is_wl, seg_byte_start, ws_profile, |piece| {
            let piece_end = piece.start + piece.text.len();
            let is_text = piece.kind == SegmentBreakKind::Text;

            if is_text && let Some(last) = segs.last_mut() && last.kind == SegmentBreakKind::Text {
                let last_text = last.slice(normalized);

                // CJK closing quote carry (engine-specific)
                if profile.carry_cjk_after_closing_quote
                    && is_cjk(piece.text)
                    && is_cjk(last_text)
                    && ends_with_closing_quote(last_text)
                {
                    debug_assert_eq!(last.end, piece.start);
                    last.end = piece_end;
                    last.is_word_like = last.is_word_like || piece.is_word_like;
                    return;
                }

                // Kinsoku start prohibition
                if is_cjk_line_start_prohibited_segment(piece.text) && is_cjk(last_text) {
                    debug_assert_eq!(last.end, piece.start);
                    last.end = piece_end;
                    last.is_word_like = last.is_word_like || piece.is_word_like;
                    return;
                }

                // Myanmar medial glue
                if ends_with_myanmar_medial_glue(last_text) {
                    debug_assert_eq!(last.end, piece.start);
                    last.end = piece_end;
                    last.is_word_like = last.is_word_like || piece.is_word_like;
                    return;
                }

                // Arabic no-space punctuation
                if piece.is_word_like
                    && contains_arabic_script(piece.text)
                    && ends_with_arabic_no_space_punctuation(last_text)
                {
                    debug_assert_eq!(last.end, piece.start);
                    last.end = piece_end;
                    last.is_word_like = true;
                    return;
                }

                // Repeated single char
                if !piece.is_word_like {
                    let mut chars = piece.text.chars();
                    if let (Some(ch), None) = (chars.next(), chars.next())
                        && ch != '-'
                        && ch != '\u{2014}'
                        && is_repeated_single_char_run(last_text, ch)
                    {
                        debug_assert_eq!(last.end, piece.start);
                        last.end = piece_end;
                        return;
                    }
                }

                // Left-sticky punctuation or trailing hyphen
                if !piece.is_word_like
                    && (is_left_sticky_punctuation_segment(piece.text)
                        || (piece.text == "-" && last.is_word_like))
                {
                    debug_assert_eq!(last.end, piece.start);
                    last.end = piece_end;
                    return;
                }
            }

            // Default: new segment
            segs.push(RangeSeg {
                start: piece.start,
                end: piece_end,
                is_word_like: piece.is_word_like,
                kind: piece.kind,
            });
        });
    }

    let merged_len = segs.len();

    // Escaped quote cluster merge (forward pass)
    for i in 1..merged_len {
        if segs[i].kind == SegmentBreakKind::Text
            && !segs[i].is_word_like
            && is_escaped_quote_cluster_segment(segs[i].slice(normalized))
        {
            // Merge into the previous *non-empty* text segment: an
            // earlier cluster in this same pass may already have emptied
            // the immediate predecessor, and resurrecting that slot with
            // this segment's text would keep the predecessor's start
            // offset for text that lives later in the source.
            // Skip only slots this pass already emptied; a non-Text
            // segment (space, glue) still blocks the merge.
            let mut target = i;
            loop {
                if target == 0 {
                    target = usize::MAX;
                    break;
                }
                target -= 1;
                if segs[target].kind != SegmentBreakKind::Text {
                    target = usize::MAX;
                    break;
                }
                if !segs[target].is_empty() {
                    break;
                }
            }
            if target == usize::MAX {
                continue;
            }
            debug_assert_eq!(segs[target].end, segs[i].start);
            segs[target].end = segs[i].end;
            segs[target].is_word_like = segs[target].is_word_like || segs[i].is_word_like;
            segs[i].start = segs[i].end;
        }
    }

    // Forward-sticky cluster merge (backward pass)
    for i in (0..merged_len.saturating_sub(1)).rev() {
        if segs[i].kind == SegmentBreakKind::Text
            && !segs[i].is_word_like
            && !segs[i].is_empty()
            && is_forward_sticky_cluster_segment(segs[i].slice(normalized))
        {
            let mut j = i + 1;
            while j < merged_len && segs[j].is_empty() {
                j += 1;
            }
            if j < merged_len && segs[j].kind == SegmentBreakKind::Text {
                debug_assert_eq!(segs[i].end, segs[j].start);
                segs[j].start = segs[i].start;
                segs[i].end = segs[i].start;
            }
        }
    }

    segs.retain(|s| !s.is_empty());
    merge_glue_connected_text_runs_in_place(segs);
    merge_url_like_runs_in_place(normalized, segs);
    merge_url_query_runs_in_place(normalized, segs);
    merge_numeric_runs_in_place(normalized, segs);
    split_hyphenated_numeric_runs_in_place(normalized, segs);
    merge_ascii_punctuation_chains_in_place(normalized, segs);
    carry_trailing_forward_sticky_across_cjk_boundary_in_place(normalized, segs);

    // Arabic combining mark split
    for i in 0..segs.len().saturating_sub(1) {
        if split_leading_space_and_marks(segs[i].slice(normalized)).is_some() {
            let kind_i = segs[i].kind;
            if (kind_i != SegmentBreakKind::Space && kind_i != SegmentBreakKind::PreservedSpace)
                || segs[i + 1].kind != SegmentBreakKind::Text
                || !contains_arabic_script(segs[i + 1].slice(normalized))
            {
                continue;
            }
            let split_pos = segs[i].start + 1; // 1 byte for space
            segs[i].end = split_pos;
            segs[i].is_word_like = false;
            segs[i + 1].start = split_pos;
        }
    }
}

pub fn analyze_text(
    text: &str,
    profile: &AnalysisProfile,
    white_space: WhiteSpaceMode,
) -> TextAnalysis {
    let ws_profile = get_white_space_profile(white_space);
    let normalized = match ws_profile.mode {
        WhiteSpaceMode::PreWrap => normalize_whitespace_pre_wrap(text),
        WhiteSpaceMode::Normal => normalize_whitespace_normal(text),
    };

    if normalized.is_empty() {
        return TextAnalysis {
            normalized: Arc::from(normalized.into_owned()),
            grapheme_count: 0,
            chunks: Vec::new(),
            texts: SegmentTexts::default(),
            is_word_like: Vec::new(),
            kinds: Vec::new(),
            starts: Vec::new(),
        };
    }

    let normalized_str = normalized.as_ref();
    let (grapheme_count, ranges, is_word_like, kinds, starts) =
        with_analysis_segs_scratch(|segs| {
            build_merged_segmentation_into(normalized_str, profile, &ws_profile, segs);
            let len = segs.len();
            let mut ranges = Vec::with_capacity(len);
            let mut is_word_like = Vec::with_capacity(len);
            let mut kinds = Vec::with_capacity(len);
            let mut starts = Vec::with_capacity(len);
            let mut grapheme_count = 0usize;

            for &seg in segs.iter() {
                let s = seg.slice(normalized_str);
                grapheme_count += if s.is_ascii() && !s.contains('\r') {
                    s.len()
                } else {
                    s.graphemes(true).count()
                };
                ranges.push(seg.start..seg.end);
                is_word_like.push(seg.is_word_like);
                kinds.push(seg.kind);
                starts.push(seg.start);
            }

            (grapheme_count, ranges, is_word_like, kinds, starts)
        });

    let chunks = compile_analysis_chunks(&kinds, &ws_profile);
    let normalized: Arc<str> = Arc::from(normalized.into_owned());
    let texts = SegmentTexts::from_ranges(normalized.clone(), ranges);

    TextAnalysis {
        normalized,
        grapheme_count,
        chunks,
        texts,
        is_word_like,
        kinds,
        starts,
    }
}
