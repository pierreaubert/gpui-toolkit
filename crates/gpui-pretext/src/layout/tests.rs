use super::layout;
use super::layout_next_line;
use super::layout_optimal;
use super::layout_with_lines;
use super::layout_with_lines_optimal;
use super::misc::{build_line_text, build_line_text_cow, build_line_text_into};
use super::prepare_options::PrepareOptions;
use super::prepare_options::prepare;
use super::prepare_options::prepare_with_segments;
use super::types::LayoutCursor;
use crate::LineBreakStrategy;
use crate::WhiteSpaceMode;
use crate::analysis::SegmentBreakKind;
use crate::line_break::KnuthPlassParams;
use crate::measurement::{EngineProfile, TextMeasure};
use crate::profile_prepare;

/// Simple test measure: each character is 10px wide.
struct TestMeasure;

impl TextMeasure for TestMeasure {
    fn measure_width(&self, text: &str) -> f64 {
        text.chars().count() as f64 * 10.0
    }
}

#[test]
fn test_prepare_and_layout_empty() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare("", &measure, &profile, &options);
    let result = layout(&prepared, 200.0, 20.0, &profile);
    assert_eq!(result.line_count, 0);
    assert_eq!(result.height, 0.0);
}

#[test]
fn test_single_word() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare("hello", &measure, &profile, &options);
    let result = layout(&prepared, 200.0, 20.0, &profile);
    assert_eq!(result.line_count, 1);
    assert_eq!(result.height, 20.0);
}

#[test]
fn test_word_wrap() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    // "hello world" = 5*10 + 1*10 + 5*10 = 110px
    let prepared = prepare("hello world", &measure, &profile, &options);
    // Width 80px should force a wrap
    let result = layout(&prepared, 80.0, 20.0, &profile);
    assert_eq!(result.line_count, 2);
    assert_eq!(result.height, 40.0);
}

#[test]
fn test_layout_with_lines() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("hello world", &measure, &profile, &options);
    let result = layout_with_lines(&prepared, 80.0, 20.0, &profile);
    assert_eq!(result.line_count, 2);
    assert_eq!(result.lines.len(), 2);
    assert_eq!(result.lines[0].text, "hello ");
    assert_eq!(result.lines[1].text, "world");
}

#[test]
fn layout_count_matches_emitted_lines_when_space_overflows() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare("aaa b", &measure, &profile, &options);
    let prepared_with_segments = prepare_with_segments("aaa b", &measure, &profile, &options);

    let count_only = layout(&prepared, 34.0, 20.0, &profile);
    let with_lines = layout_with_lines(&prepared_with_segments, 34.0, 20.0, &profile);

    assert_eq!(count_only.line_count, 2);
    assert_eq!(count_only.line_count, with_lines.line_count);
    assert_eq!(with_lines.line_count, with_lines.lines.len());
    assert_eq!(with_lines.lines[0].text, "aaa ");
    assert_eq!(with_lines.lines[1].text, "b");
}

#[test]
fn test_layout_next_line() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("hello world foo", &measure, &profile, &options);

    let start = LayoutCursor {
        segment_index: 0,
        grapheme_index: 0,
    };
    let line1 = layout_next_line(&prepared, start, 80.0, &profile);
    assert!(line1.is_some());
    let line1 = line1.unwrap();
    assert_eq!(line1.text, "hello ");

    let line2 = layout_next_line(&prepared, line1.end, 80.0, &profile);
    assert!(line2.is_some());
    let line2 = line2.unwrap();
    assert_eq!(line2.text, "world ");

    let line3 = layout_next_line(&prepared, line2.end, 80.0, &profile);
    assert!(line3.is_some());
    assert_eq!(line3.unwrap().text, "foo");
}

#[test]
fn test_build_line_text_partial_graphemes() {
    let segments = vec!["a你b".to_string()];
    let kinds = vec![SegmentBreakKind::Text];

    // Skip the first grapheme ("a"), take the second ("你").
    let line = build_line_text(&segments, &kinds, 0, 1, 0, 2);
    assert_eq!(line, "你");

    // Same start/end segment with skip and take.
    let line2 = build_line_text(&segments, &kinds, 0, 1, 0, 1);
    assert_eq!(line2, "");
}

#[test]
fn test_build_line_text_into_matches() {
    let segments = vec!["a你b".to_string()];
    let kinds = vec![SegmentBreakKind::Text];

    let expected = build_line_text(&segments, &kinds, 0, 1, 0, 2);
    let mut buf = String::new();
    build_line_text_into(&segments, &kinds, 0, 1, 0, 2, &mut buf);
    assert_eq!(buf, expected);
}

// C1 regression: the single-segment fast path in `build_line_text_cow`
// must agree with the slow path for break-kind segments. The slow path
// (`build_line_text_into`) skips SoftHyphen/HardBreak segments entirely
// (and renders a soft hyphen as a visible '-'), so the fast path must
// not borrow the raw break text for them.
#[test]
fn build_line_text_cow_fast_path_agrees_with_slow_path_for_breaks() {
    let segments = vec!["word".to_string(), "\n".to_string(), "\u{AD}".to_string()];
    let kinds = vec![
        SegmentBreakKind::Text,
        SegmentBreakKind::HardBreak,
        SegmentBreakKind::SoftHyphen,
    ];

    // Positive control: a single whole Text segment still takes the fast
    // path (borrowed, not rebuilt).
    let text = build_line_text_cow(&segments, &kinds, 0, 0, 1, 0);
    assert_eq!(text, "word");
    assert!(
        matches!(text, std::borrow::Cow::Borrowed(_)),
        "the single-segment fast path must still fire for ordinary text"
    );

    // Regression: a single HardBreak segment renders as empty text, not
    // the raw break character (the empty-chunk lines emitted by
    // walk_optimal_multi_chunk hit exactly this shape).
    assert_eq!(build_line_text_cow(&segments, &kinds, 1, 0, 2, 0), "");

    // Regression: a single SoftHyphen segment renders the visible
    // discretionary hyphen '-', matching the slow path.
    assert_eq!(build_line_text_cow(&segments, &kinds, 2, 0, 3, 0), "-");
}

#[test]
fn optimal_layout_caches_kp_items() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare("hello world foo bar baz qux", &measure, &profile, &options);
    let params = KnuthPlassParams::default();

    let first = layout_optimal(&prepared, 80.0, 20.0, &profile, &params);
    assert!(
        !prepared.core.kp_item_cache.borrow().is_empty(),
        "KP items should be cached after the first optimal layout"
    );

    let second = layout_optimal(&prepared, 80.0, 20.0, &profile, &params);
    assert_eq!(first, second);
}

#[test]
fn layout_with_lines_returns_borrowed_lines_when_possible() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    // A single word produces one prepared segment, so the single resulting line
    // can borrow directly from `prepared.segments` instead of allocating.
    let prepared = prepare_with_segments("hello", &measure, &profile, &options);
    let result = layout_with_lines(&prepared, 200.0, 20.0, &profile);
    assert_eq!(result.lines.len(), 1);
    assert!(
        matches!(result.lines[0].text, std::borrow::Cow::Borrowed(_)),
        "single-segment line should be borrowed"
    );
    assert_eq!(result.lines[0].text, "hello");
}

#[test]
fn test_prepare_options_default() {
    let options = PrepareOptions::default();
    assert_eq!(options.white_space, WhiteSpaceMode::Normal);
}

#[test]
fn test_profile_prepare() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prep = profile_prepare("hello world", &measure, &profile, &options);
    assert!(prep.analysis_segments > 0);
    assert!(prep.prepared_segments >= prep.analysis_segments);
}

#[test]
fn test_prepare_with_segments_exposes_segments() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("hi", &measure, &profile, &options);
    assert_eq!(prepared.segments.len(), 1);
    assert_eq!(prepared.segments[0], "hi");
}

#[test]
fn test_prepare_cjk_splits_into_graphemes() {
    struct CjkMeasure;

    impl TextMeasure for CjkMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    let measure = CjkMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare("你好世界", &measure, &profile, &options);
    let result = layout(&prepared, 25.0, 20.0, &profile);
    // Each CJK grapheme is 10px; width 25 fits two per line.
    assert_eq!(result.line_count, 2);
}

#[test]
fn test_prepare_breakable_word_with_prefix_widths() {
    struct WideMeasure;

    impl TextMeasure for WideMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    let measure = WideMeasure;
    let profile = EngineProfile {
        prefer_prefix_widths_for_breakable_runs: true,
        ..Default::default()
    };
    let options = PrepareOptions::default();
    let prepared = prepare("abcdefghij", &measure, &profile, &options);
    let result = layout(&prepared, 25.0, 20.0, &profile);
    assert!(result.line_count >= 4);
}

#[test]
fn test_prepare_prewrap_preserves_tabs_and_spaces() {
    struct FixedMeasure;

    impl TextMeasure for FixedMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    let measure = FixedMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions {
        white_space: WhiteSpaceMode::PreWrap,
    };
    let prepared = prepare("a\tb", &measure, &profile, &options);
    let result = layout(&prepared, 200.0, 20.0, &profile);
    assert_eq!(result.line_count, 1);
}

#[test]
fn test_prepare_cjk_with_kinsoku() {
    struct CjkMeasure;

    impl TextMeasure for CjkMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    let measure = CjkMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    // Mixed CJK with punctuation to exercise kinsoku merge paths.
    let prepared = prepare("（你好）世界", &measure, &profile, &options);
    let result = layout(&prepared, 30.0, 20.0, &profile);
    assert!(result.line_count >= 1);
}

#[test]
fn test_prepare_soft_hyphen() {
    struct FixedMeasure;

    impl TextMeasure for FixedMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    let measure = FixedMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let text = "abcdef\u{00AD}ghij";
    let prepared = prepare(text, &measure, &profile, &options);
    let result = layout(&prepared, 40.0, 20.0, &profile);
    assert!(result.line_count >= 2);
}

#[test]
fn partial_soft_hyphen_break_places_hyphen_after_fitted_graphemes() {
    struct FixedMeasure;

    impl TextMeasure for FixedMeasure {
        fn measure_width(&self, text: &str) -> f64 {
            text.chars().count() as f64 * 10.0
        }
    }

    let measure = FixedMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("ab\u{00AD}cdefgh", &measure, &profile, &options);
    let result = layout_with_lines(&prepared, 50.0, 20.0, &profile);

    assert!(result.line_count >= 2);
    assert_eq!(result.lines[0].text, "abcd-");
    assert_eq!(result.lines[0].width, 50.0);
}

#[test]
fn test_layout_with_strategy_optimal() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare("hello world foo", &measure, &profile, &options);
    let params = KnuthPlassParams::default();
    let result = crate::layout_with_strategy(
        &prepared,
        80.0,
        20.0,
        &profile,
        LineBreakStrategy::Optimal,
        &params,
    );
    assert!(result.line_count >= 1);
}

#[test]
fn optimal_multi_chunk_fallback_does_not_duplicate_emitted_lines() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions {
        white_space: WhiteSpaceMode::PreWrap,
    };
    let params = KnuthPlassParams {
        looseness_recovery: false,
        ..KnuthPlassParams::default()
    };
    let prepared = prepare_with_segments("ok\n=====", &measure, &profile, &options);
    let result = layout_with_lines_optimal(&prepared, 20.0, 20.0, &profile, &params);

    assert_eq!(result.line_count, result.lines.len());
    assert_eq!(
        result.lines.iter().filter(|line| line.text == "ok").count(),
        1
    );
}

#[test]
fn test_layout_with_lines_and_strategy_optimal() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("hello world", &measure, &profile, &options);
    let params = KnuthPlassParams::default();
    let result = crate::layout_with_lines_and_strategy(
        &prepared,
        80.0,
        20.0,
        &profile,
        LineBreakStrategy::Optimal,
        &params,
    );
    assert!(result.line_count >= 1);
}

#[test]
fn test_layout_with_lines_and_strategy_greedy() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("hello world", &measure, &profile, &options);
    let params = KnuthPlassParams::default();
    let result = crate::layout_with_lines_and_strategy(
        &prepared,
        80.0,
        20.0,
        &profile,
        LineBreakStrategy::Greedy,
        &params,
    );
    assert!(result.line_count >= 1);
}

#[test]
fn test_build_line_text_cow_moves_long_lines() {
    let segments = vec!["a".repeat(200)];
    let kinds = vec![SegmentBreakKind::Text];
    let cow = crate::layout::misc::build_line_text_cow(&segments, &kinds, 0, 0, 1, 0);
    assert_eq!(cow.len(), 200);
}

#[test]
fn test_walk_line_ranges_empty() {
    let measure = TestMeasure;
    let profile = EngineProfile::default();
    let options = PrepareOptions::default();
    let prepared = prepare_with_segments("", &measure, &profile, &options);
    let count = crate::walk_line_ranges(&prepared, 100.0, &profile, |_line| {});
    assert_eq!(count, 0);
}
