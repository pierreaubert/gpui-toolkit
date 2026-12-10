//! Unit tests for `text_editor` submodules (`rope`, `selection`, `history`, `wrap`, `fold`, `find`).

use super::*;
use proptest::prelude::*;
use smallvec::smallvec;
use std::time::Duration;
use web_time::Instant;

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 128,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    /// Random edit sequences must keep the rope byte-identical to a
    /// plain String oracle: content, summary fields, line views, and
    /// coordinate conversions after every single edit. Deterministic
    /// tests cover chosen cases; this hunts the split/merge/CRLF-seam
    /// interactions nobody picks by hand.
    #[test]
    fn rope_random_edits_match_string_oracle(
        initial in prop::collection::vec(
            prop::sample::select(vec!['a', 'b', 'c', ' ', '\n', '\r', '\t', 'é', '世', '🦀']),
            0..200,
        ),
        ops in prop::collection::vec(
            (
                0..512usize,
                0..512usize,
                prop::collection::vec(
                    prop::sample::select(vec!['x', 'y', ' ', '\n', '\r', 'é', '界', '🚀']),
                    0..24,
                ),
            ),
            1..40,
        ),
    ) {
        fn byte_of(text: &str, char_idx: usize) -> usize {
            text.char_indices()
                .nth(char_idx)
                .map_or(text.len(), |(byte, _)| byte)
        }
        let mut oracle: String = initial.into_iter().collect();
        let mut rope = TextRope::from_str_slice(&oracle);
        for (a, b, insert_chars) in &ops {
            let insert: String = insert_chars.iter().collect();
            let char_count = oracle.chars().count();
            let start_char = a % (char_count + 1);
            let span = char_count - start_char;
            let end_char = start_char + if span == 0 { 0 } else { b % (span + 1) };
            let (sb, eb) = (byte_of(&oracle, start_char), byte_of(&oracle, end_char));
            rope.replace(sb..eb, &insert);
            oracle.replace_range(sb..eb, &insert);

            rope.assert_invariants();
            prop_assert_eq!(rope.to_string(), oracle.clone());
            let summary = rope.summary();
            prop_assert_eq!(summary.bytes, oracle.len());
            prop_assert_eq!(summary.chars, oracle.chars().count());
            prop_assert_eq!(summary.utf16_cu, oracle.encode_utf16().count());
            prop_assert_eq!(summary.lines, oracle.matches('\n').count());
            prop_assert_eq!(rope.len(), oracle.len());
            prop_assert_eq!(rope.line_count(), oracle.matches('\n').count() + 1);
        }

        // Line views and coordinate conversions against the oracle.
        let oracle_lines: Vec<&str> = oracle.split('\n').collect();
        for (row, expected) in oracle_lines.iter().enumerate() {
            // Only a \r that precedes a \n is a line ending; a lone
            // trailing \r on the final line is content.
            let expected = if row + 1 < oracle_lines.len() {
                expected.strip_suffix('\r').unwrap_or(expected)
            } else {
                expected
            };
            let line = rope.line_text(row);
            prop_assert_eq!(line.as_ref(), expected, "row {}", row);
        }
        let mut line_start = 0usize;
        for (row, line) in oracle_lines.iter().enumerate() {
            prop_assert_eq!(
                rope.byte_to_point(line_start),
                TextPoint::new(row, 0),
                "line start row {}",
                row
            );
            prop_assert_eq!(rope.point_to_byte(TextPoint::new(row, 0)), line_start);
            line_start += line.len() + 1;
        }
        for (char_idx, (byte, _)) in oracle.char_indices().enumerate().step_by(7) {
            prop_assert_eq!(rope.byte_to_char(byte), char_idx);
            prop_assert_eq!(rope.char_to_byte(char_idx), byte);
            let utf16 = oracle[..byte].encode_utf16().count();
            prop_assert_eq!(rope.byte_to_utf16(byte), utf16);
            prop_assert_eq!(rope.utf16_to_byte(utf16), byte);
        }
    }
}

#[test]
fn rope_12k_lines_split_merge_and_clone_independence() {
    let mut expected = String::new();
    for i in 0..12_000 {
        expected.push_str(&format!("line {i:05}: café 🚀 item\n"));
    }
    let mut rope = TextRope::from_str_slice(&expected);
    rope.assert_invariants();
    assert_eq!(rope.len(), expected.len());
    assert_eq!(rope.line_count(), 12_001);

    // O(1) snapshot clone remains completely independent after mutating `rope`.
    let snapshot = rope.clone();
    let r500 = rope.line_byte_range(500);
    rope.replace(r500.clone(), "REPLACED LINE 500 — 👨‍👩‍👧‍👦");
    rope.assert_invariants();

    assert_eq!(rope.line_text(500), "REPLACED LINE 500 — 👨‍👩‍👧‍👦");
    assert_eq!(snapshot.line_text(500), "line 00500: café 🚀 item");
    assert_eq!(snapshot.len(), expected.len());
}

#[test]
fn rope_multibyte_crlf_and_coordinate_roundtrips() {
    // Mix ASCII, 2-byte "é", 4-byte surrogate-pair "🚀", 25-byte ZWJ "👨‍👩‍👧‍👦", LF and CRLF,
    // repeated enough times to span multiple B-tree leaf chunks (> 3 KB) with CRLF right near seams.
    let unit = "alpha é\r\nbeta 🚀 gamma\nfamily 👨‍👩‍👧‍👦 end\r\n";
    let full = unit.repeat(80);
    let mut rope = TextRope::from_str_slice(&full);
    rope.assert_invariants();
    assert_eq!(rope.to_string(), full);

    // Insert CRLF across internal chunk boundaries to verify CRLF is never split across leaves.
    for step in (0..rope.len()).step_by(509).take(6) {
        let b = rope.snap_byte_to_char_boundary(step);
        rope.replace(b..b, "\r\n");
        rope.assert_invariants();
    }

    let materialized = rope.to_string();
    let mut expected_char_idx = 0usize;
    let mut expected_utf16_idx = 0usize;
    let bytes = materialized.as_bytes();

    for (byte_idx, ch) in materialized.char_indices() {
        assert_eq!(rope.byte_to_char(byte_idx), expected_char_idx);
        assert_eq!(rope.char_to_byte(expected_char_idx), byte_idx);
        assert_eq!(rope.byte_to_utf16(byte_idx), expected_utf16_idx);
        assert_eq!(rope.utf16_to_byte(expected_utf16_idx), byte_idx);

        // Unless `byte_idx` is the `\n` half of `\r\n`, `point_to_byte(byte_to_point(b))` round-trips.
        let is_lf_after_cr =
            ch == '\n' && byte_idx > 0 && bytes[byte_idx - 1] == b'\r';
        let pt = rope.byte_to_point(byte_idx);
        if !is_lf_after_cr {
            assert_eq!(rope.point_to_byte(pt), byte_idx);
        }

        expected_char_idx += 1;
        expected_utf16_idx += ch.len_utf16();
    }

    assert_eq!(rope.summary().chars, expected_char_idx);
    assert_eq!(rope.summary().utf16_cu, expected_utf16_idx);
}

#[test]
fn selection_multi_cursor_cmd_d_box_grapheme_subword_and_bidi() {
    let rope = TextRope::from_str_slice("foo bar foo\n  camelCaseHTML_snake\nfoo end");
    let mut sels = SelectionSet::caret(1); // inside first `foo`
    assert!(sels.add_next_occurrence(&rope));
    assert_eq!(sels.len(), 1);
    assert_eq!(sels.primary().range(), 0..3);

    assert!(sels.add_next_occurrence(&rope));
    assert_eq!(sels.len(), 2);
    assert_eq!(sels.as_slice()[0].range(), 0..3);
    assert_eq!(sels.as_slice()[1].range(), 8..11);

    assert!(sels.add_next_occurrence(&rope));
    assert_eq!(sels.len(), 3);

    // Smart Home on line 1 ("  camelCaseHTML_snake", starts at byte 12, non-ws at 14).
    assert_eq!(smart_home_offset(&rope, 20), 14);
    assert_eq!(smart_home_offset(&rope, 14), 12);
    assert_eq!(smart_home_offset(&rope, 12), 14);

    // Subword boundaries across `camelCaseHTML_snake` (starts at byte 14).
    let s0 = 14;
    let s1 = next_subword_boundary(&rope, s0); // after "camel"
    assert_eq!(rope.slice_to_string(s0..s1), "camel");
    let s2 = next_subword_boundary(&rope, s1); // after "Case"
    assert_eq!(rope.slice_to_string(s1..s2), "Case");
    let s3 = next_subword_boundary(&rope, s2); // after "HTML"
    assert_eq!(rope.slice_to_string(s2..s3), "HTML");
    let s4 = next_subword_boundary(&rope, s3); // skips `_` and stops after "snake"
    assert_eq!(rope.slice_to_string(s3..s4), "_snake");
    assert_eq!(prev_subword_boundary(&rope, s4), s3 + 1); // before "snake"

    // ZWJ emoji grapheme cluster stepping (`👨‍👩‍👧‍👦` is 25 bytes, 1 grapheme).
    let emoji_rope = TextRope::from_str_slice("A👨‍👩‍👧‍👦B\r\nC");
    let g1 = next_grapheme_boundary(&emoji_rope, 0);
    assert_eq!(g1, 1);
    let g2 = next_grapheme_boundary(&emoji_rope, g1);
    assert_eq!(g2, 1 + "👨‍👩‍👧‍👦".len());
    assert_eq!(prev_grapheme_boundary(&emoji_rope, g2), 1);
    let g3 = next_grapheme_boundary(&emoji_rope, g2); // after 'B'
    let g4 = next_grapheme_boundary(&emoji_rope, g3); // steps over `\r\n` together!
    assert_eq!(g4 - g3, 2);

    // RTL visual caret movement via `gpui_pretext::bidi`.
    let rtl_rope = TextRope::from_str_slice("שלום");
    assert!(line_bidi_levels("שלום").is_some());
    // Inside RTL text, visual left advances logically!
    assert_eq!(visual_move_left(&rtl_rope, 0), "ש".len());
    assert_eq!(visual_move_right(&rtl_rope, "ש".len()), 0);
}

#[test]
fn history_coalesces_typing_within_400ms_and_restores_multi_cursor() {
    let mut rope = TextRope::from_str_slice("a\nb");
    let mut history = History::default();
    let t0 = Instant::now();

    // Multi-cursor typing 'x' then 'y' within 100ms coalesces into ONE undo step!
    let before = SelectionSet::from_selections(
        [EditorSelection::caret(1), EditorSelection::caret(3)],
        1,
    );
    let tx1 = Transaction {
        deltas: smallvec![
            EditDelta::new(1..1, "", "x"),
            EditDelta::new(3..3, "", "x"),
        ],
        before: before.clone(),
        after: SelectionSet::from_selections(
            [EditorSelection::caret(2), EditorSelection::caret(5)],
            1,
        ),
        timestamp: t0,
        kind: EditKind::Typing,
    };
    tx1.apply(&mut rope);
    history.record(tx1);
    assert_eq!(rope.to_string(), "ax\nbx");

    let tx2 = Transaction {
        deltas: smallvec![
            EditDelta::new(2..2, "", "y"),
            EditDelta::new(5..5, "", "y"),
        ],
        before: SelectionSet::from_selections(
            [EditorSelection::caret(2), EditorSelection::caret(5)],
            1,
        ),
        after: SelectionSet::from_selections(
            [EditorSelection::caret(3), EditorSelection::caret(7)],
            1,
        ),
        timestamp: t0 + Duration::from_millis(120),
        kind: EditKind::Typing,
    };
    tx2.apply(&mut rope);
    history.record(tx2);
    assert_eq!(rope.to_string(), "axy\nbxy");
    assert_eq!(history.undo_len(), 1, "consecutive typing within 400ms must coalesce");

    // Typing after >400ms starts a second undo step.
    let tx3 = Transaction {
        deltas: smallvec![
            EditDelta::new(3..3, "", "z"),
            EditDelta::new(7..7, "", "z"),
        ],
        before: SelectionSet::from_selections(
            [EditorSelection::caret(3), EditorSelection::caret(7)],
            1,
        ),
        after: SelectionSet::from_selections(
            [EditorSelection::caret(4), EditorSelection::caret(9)],
            1,
        ),
        timestamp: t0 + Duration::from_millis(700),
        kind: EditKind::Typing,
    };
    tx3.apply(&mut rope);
    history.record(tx3);
    assert_eq!(rope.to_string(), "axyz\nbxyz");
    assert_eq!(history.undo_len(), 2);

    let sel_after_undo1 = history.undo(&mut rope).expect("undo 1");
    assert_eq!(rope.to_string(), "axy\nbxy");
    assert_eq!(sel_after_undo1.as_slice()[1].head, 7);

    let sel_after_undo2 = history.undo(&mut rope).expect("undo 2");
    assert_eq!(rope.to_string(), "a\nb");
    assert_eq!(sel_after_undo2, before);

    let _ = history.redo(&mut rope).expect("redo 1");
    assert_eq!(rope.to_string(), "axy\nbxy");
    let _ = history.redo(&mut rope).expect("redo 2");
    assert_eq!(rope.to_string(), "axyz\nbxyz");
}

#[test]
fn wrap_map_fenwick_and_fold_map_display_rows() {
    let src = "\
fn outer() {
    let long_line = \"alpha beta gamma delta epsilon zeta eta theta\";
    if true {
        println!(\"nested\");
    }
}
fn tail() {}";
    let rope = TextRope::from_str_slice(src);
    let mut folds = FoldMap::from_rope(&rope);
    assert!(folds.is_fold_start(0));
    assert!(folds.is_fold_start(2));

    let mut wraps = WrapMap::from_rope(&rope, WrapMode::BoundedColumns(24), 240.0, 8.0, 4);
    assert!(wraps.unfolded_rows_for_line(1) >= 3);
    let unfolded_total = wraps.total_display_rows();

    // Verify Fenwick round-trip for every display row when unfolded.
    for disp in 0..unfolded_total {
        let (buf_row, sub_row) = wraps.display_row_to_buffer_row(disp);
        assert_eq!(wraps.buffer_row_to_display_row(buf_row) + sub_row, disp);
    }

    // Fold `fn outer() { ... }` (rows 0..=5 -> hides rows 1..=5).
    assert!(folds.toggle_fold(0));
    assert!(!folds.is_row_hidden(0));
    assert!(folds.is_row_hidden(1));
    assert!(folds.is_row_hidden(5));
    assert!(!folds.is_row_hidden(6));

    wraps.sync_folds(&folds);
    // Only row 0 (1 row) and row 6 (1 row) remain visible!
    assert_eq!(wraps.total_display_rows(), 2);
    assert_eq!(wraps.display_row_to_buffer_row(0), (0, 0));
    assert_eq!(wraps.display_row_to_buffer_row(1), (6, 0));
}

#[test]
fn find_replace_literal_regex_and_atomic_replace_all() {
    let rope = TextRope::from_str_slice("item_01 + item_02 + ITEM_03");
    let mut find = FindReplaceState {
        query: "item_(\\d+)".to_string(),
        replacement: "val[$1]".to_string(),
        use_regex: true,
        case_sensitive: true,
        whole_word: true,
        is_open: true,
        show_replace: true,
        ..Default::default()
    };
    find.refresh_matches(&rope, 0);
    assert_eq!(find.matches.len(), 2);

    find.case_sensitive = false;
    find.refresh_matches(&rope, 0);
    assert_eq!(find.matches.len(), 3);

    let deltas = find.build_replace_all(&rope);
    assert_eq!(deltas.len(), 3);

    let mut edited = rope.clone();
    let tx = Transaction {
        deltas: deltas.into(),
        before: SelectionSet::caret(0),
        after: SelectionSet::caret(0),
        timestamp: Instant::now(),
        kind: EditKind::ReplaceAll,
    };
    tx.apply(&mut edited);
    assert_eq!(edited.to_string(), "val[01] + val[02] + val[03]");
    tx.revert(&mut edited);
    assert_eq!(edited, rope);
}
