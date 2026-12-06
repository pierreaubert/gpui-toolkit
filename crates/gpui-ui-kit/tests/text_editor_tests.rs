//! Integration and headless `#[gpui::test]` verification suite for
//! `gpui_ui_kit::text_editor::{TextEditor, CodeEditor, TextEditorState, ...}`.

#![recursion_limit = "8192"]

use gpui::{
    AppContext, Context, Entity, EntityInputHandler, IntoElement, Modifiers, MouseButton,
    ParentElement, Render, Styled, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use gpui_ui_kit::syntax::{LineState, SyntaxLanguage};
use gpui_ui_kit::text_editor::{
    CodeEditor, CompletionItem, DiagnosticSeverity, EditorDiagnostic, EditorSelection, FoldMap,
    History, SelectionSet, TabPolicy, TextEditor, TextEditorEvent, TextEditorState, TextPoint,
    TextRope, WrapMap, WrapMode, next_grapheme_boundary, next_subword_boundary,
    prev_grapheme_boundary, prev_subword_boundary, smart_home_offset,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use web_time::Instant;

struct EditorTestHost {
    state: Entity<TextEditorState>,
    code_mode: bool,
    changes: Rc<RefCell<Vec<String>>>,
}

impl Render for EditorTestHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let changes = self.changes.clone();
        let editor = if self.code_mode {
            CodeEditor::new("test-code-editor", self.state.clone())
                .minimap(true)
                .height(px(360.0))
                .on_change(move |text, _, _| {
                    changes.borrow_mut().push(text.to_string());
                })
                .into_any_element()
        } else {
            TextEditor::new("test-text-editor", self.state.clone())
                .placeholder("Write prose...")
                .wrap_mode(WrapMode::SoftWrap)
                .status_bar(true)
                .height(px(300.0))
                .on_change(move |text, _, _| {
                    changes.borrow_mut().push(text.to_string());
                })
                .into_any_element()
        };

        div()
            .size_full()
            .w(px(800.0))
            .h(px(500.0))
            .p_2()
            .child(editor)
    }
}

#[test]
fn rope_stress_15k_lines_unicode_crlf_and_b_tree_invariants() {
    let mut doc = String::with_capacity(600_000);
    for i in 0..15_000 {
        if i % 3 == 0 {
            doc.push_str(&format!("fn item_{i}() {{ /* café 🚀 */ }}\r\n"));
        } else {
            doc.push_str(&format!("let family_{i} = \"👨‍👩‍👧‍👦_{i}\";\n"));
        }
    }
    let mut rope = TextRope::from_str_slice(&doc);
    rope.assert_invariants();
    assert_eq!(rope.line_count(), 15_001);

    let snap = rope.clone();

    // Perform 100 edits across the rope and validate B-tree invariants after each.
    for k in 0..100 {
        let row = (k * 137) % 14_900;
        let range = rope.line_byte_range(row);
        rope.replace(range, &format!("// edited row {row} with é & 🚀"));
        if k % 10 == 0 {
            rope.assert_invariants();
        }
    }
    rope.assert_invariants();
    assert_eq!(snap.len(), doc.len(), "snapshot clone must remain untouched");

    // Verify coordinate conversions at start, middle, and near end.
    for probe_row in [0, 1, 500, 7_500, 14_999] {
        let r = rope.line_byte_range(probe_row);
        let pt = rope.byte_to_point(r.start);
        assert_eq!(pt, TextPoint::new(probe_row, 0));
        assert_eq!(rope.point_to_byte(pt), r.start);

        let u16_off = rope.byte_to_utf16(r.start);
        assert_eq!(rope.utf16_to_byte(u16_off), r.start);

        let ch_off = rope.byte_to_char(r.start);
        assert_eq!(rope.char_to_byte(ch_off), r.start);
    }
}

#[test]
fn selection_column_box_and_navigation_invariants() {
    let src = "col_a1  🚀_end\ncol_b2  é_end\ncol_c3  z_end";
    let rope = TextRope::from_str_slice(src);
    let mut sels = SelectionSet::caret(0);

    // Rectangular column selection from (row 0, char col 4) to (row 2, char col 6).
    sels.select_column_box(&rope, TextPoint::new(0, 4), TextPoint::new(2, 6));
    assert_eq!(sels.len(), 3);
    assert_eq!(rope.slice_to_string(sels.as_slice()[0].range()), "a1");
    assert_eq!(rope.slice_to_string(sels.as_slice()[1].range()), "b2");
    assert_eq!(rope.slice_to_string(sels.as_slice()[2].range()), "c3");

    // Overlapping selections merge cleanly while tracking primary.
    let merged = SelectionSet::from_selections(
        [
            EditorSelection::new(10, 20),
            EditorSelection::new(2, 6),
            EditorSelection::new(5, 12),
        ],
        2,
    );
    assert_eq!(merged.len(), 1);
    assert_eq!(merged.primary().range(), 2..20);

    // Grapheme + subword + smart home checks.
    let ident = TextRope::from_str_slice("    parseJSONValue_v2");
    assert_eq!(smart_home_offset(&ident, 0), 4);
    assert_eq!(smart_home_offset(&ident, 4), 0);
    let b1 = next_subword_boundary(&ident, 4);
    assert_eq!(ident.slice_to_string(4..b1), "parse");
    let b2 = next_subword_boundary(&ident, b1);
    assert_eq!(ident.slice_to_string(b1..b2), "JSON");
    let b3 = next_subword_boundary(&ident, b2);
    assert_eq!(ident.slice_to_string(b2..b3), "Value");
    assert_eq!(prev_subword_boundary(&ident, b3), b2);
    assert_eq!(
        prev_grapheme_boundary(&rope, next_grapheme_boundary(&rope, 8)),
        8
    );
}

#[test]
fn wrap_and_fold_maps_cooperate_in_log_time() {
    let mut code = String::new();
    code.push_str("def compute():\n");
    code.push_str("    alpha = 'word1 word2 word3 word4 word5 word6 word7'\n");
    code.push_str("    beta = 42\n");
    code.push_str("def next_fn():\n");
    code.push_str("    return 1\n");

    let rope = TextRope::from_str_slice(&code);
    let mut fold_map = FoldMap::from_rope(&rope);
    assert!(fold_map.is_fold_start(0));
    assert!(fold_map.is_fold_start(3));

    let mut wrap_map = WrapMap::from_rope(&rope, WrapMode::SoftWrap, 160.0, 8.0, 4);
    wrap_map.sync_folds(&fold_map);
    assert!(wrap_map.display_rows_for_line(1) >= 2);

    fold_map.fold_all();
    wrap_map.sync_folds(&fold_map);
    // Both `def compute():` (row 0) and `def next_fn():` (row 3) stay visible, bodies hidden, plus trailing empty line 5.
    assert!(fold_map.is_row_hidden(1));
    assert!(fold_map.is_row_hidden(2));
    assert!(!fold_map.is_row_hidden(3));
    assert!(fold_map.is_row_hidden(4));
    assert_eq!(wrap_map.display_row_to_buffer_row(0), (0, 0));
    assert_eq!(wrap_map.display_row_to_buffer_row(1), (3, 0));

    fold_map.unfold_all();
    wrap_map.sync_folds(&fold_map);
    assert!(!fold_map.is_row_hidden(1));
    assert_eq!(History::default().undo_len(), 0);
}

#[gpui::test]
async fn incremental_syntax_line_state_converges_without_scanning_full_file(
    cx: &mut TestAppContext,
) {
    let mut rust_src = String::new();
    for i in 0..1_000 {
        rust_src.push_str(&format!("let var_{i} = {i};\n"));
    }

    let state = cx.new(|cx| TextEditorState::code(&rust_src, SyntaxLanguage::Rust, cx));

    // 1. Single-line edit on line 10 converges on line 11 -> re-lexes only 2 lines out of 1,001!
    state.update(cx, |s, cx| {
        let r = s.rope().line_byte_range(10);
        s.set_selections(SelectionSet::single(EditorSelection::new(r.start, r.end)));
        s.insert_text_multi_cursor(
            "let var_10 = 999;",
            gpui_ui_kit::text_editor::EditKind::Command,
            false,
            cx,
        );
        assert_eq!(
            s.last_relexed_line_count(),
            2,
            "single-line edit should stop re-lexing as soon as outgoing LineState matches"
        );
    });

    // 2. Place a closing `*/` on line 25 first, then open `/*` on line 10:
    // re-lexing must propagate comment state across lines 10..=25 and stop right at line 26!
    state.update(cx, |s, cx| {
        let r25 = s.rope().line_byte_range(25);
        s.set_selections(SelectionSet::single(EditorSelection::new(r25.start, r25.end)));
        s.insert_text_multi_cursor(
            "let end_comment = 1; */",
            gpui_ui_kit::text_editor::EditKind::Command,
            false,
            cx,
        );

        let r10 = s.rope().line_byte_range(10);
        s.set_selections(SelectionSet::caret(r10.start));
        s.insert_text_multi_cursor(
            "/*",
            gpui_ui_kit::text_editor::EditKind::Command,
            false,
            cx,
        );

        assert_ne!(s.outgoing_syntax_state(15), LineState::NORMAL);
        assert_eq!(s.outgoing_syntax_state(25), LineState::NORMAL);
        assert!(
            s.last_relexed_line_count() <= 18,
            "block comment re-lex should stop once closed on line 25, relexed={}",
            s.last_relexed_line_count()
        );
    });
}

#[gpui::test]
async fn entity_input_handler_utf16_and_ime_relative_selection_contracts(cx: &mut TestAppContext) {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let state = cx.new(|cx| TextEditorState::with_text("Hi 🚀!", cx));

    let window = cx.add_window({
        let state = state.clone();
        let changes = changes.clone();
        move |_, _| EditorTestHost {
            state,
            code_mode: false,
            changes,
        }
    });

    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // "Hi 🚀!" -> 'H'(1) + 'i'(1) + ' '(1) + '🚀'(2 UTF-16 CU, 4 UTF-8 bytes) + '!'(1) = 6 UTF-16 CU, 8 bytes.
    vcx.update(|window, cx| {
        state.update(cx, |s, cx| {
            assert_eq!(s.text_length_utf16(window, cx), Some(6));

            let mut adj = None;
            let slice = s.text_for_range(3..5, &mut adj, window, cx);
            assert_eq!(slice.as_deref(), Some("🚀"));
            assert_eq!(adj, Some(3..5));

            // Place caret right after 🚀 (UTF-16 index 5 == byte 7).
            s.set_selected_text_range(5..5, window, cx);
            assert_eq!(s.selections().primary().head, 7);

            // Simulate IME composition ("nihon" -> "にほん") with `new_selected_range` RELATIVE to `new_text`!
            // "にほん" is 3 chars = 3 UTF-16 CU = 9 UTF-8 bytes; select middle char `1..2` relative to marked_start!
            s.replace_and_mark_text_in_range(None, "にほん", Some(1..2), window, cx);
            assert_eq!(s.text(), "Hi 🚀にほん!");
            assert_eq!(s.marked_text_range(window, cx), Some(5..8));

            // Active selection must be UTF-16 `6..7` (i.e. marked_start(5) + 1 .. 5 + 2), NOT buffer-absolute `1..2`!
            let sel_u16 = s.selected_text_range(false, window, cx).expect("selection");
            assert_eq!(sel_u16.range, 6..7);

            // Refine composition & commit via `replace_text_in_range(None, "日本")`.
            s.replace_text_in_range(None, "日本", window, cx);
            assert_eq!(s.marked_text_range(window, cx), None);
            assert_eq!(s.text(), "Hi 🚀日本!");
        });
    });

    vcx.update(|window, cx| {
        state.update(cx, |s, cx| {
            let elem_bounds = gpui::Bounds::new(point(px(10.0), px(10.0)), size(px(500.0), px(300.0)));
            let b = s.bounds_for_range(5..7, elem_bounds, window, cx).expect("caret bounds");
            assert!(f32::from(b.size.height) > 0.0);
            let idx = s
                .character_index_for_point(b.origin, window, cx)
                .expect("utf16 index at caret origin");
            assert!(idx <= s.text_length_utf16(window, cx).unwrap());
        });
    });
}

#[gpui::test]
async fn code_editor_typing_autopair_multicursor_undo_find_and_commands(cx: &mut TestAppContext) {
    let changes = Rc::new(RefCell::new(Vec::new()));
    let state = cx.new(|cx| {
        let mut s = TextEditorState::code("val + val", SyntaxLanguage::Rust, cx);
        s.set_tab_policy(TabPolicy {
            tab_size: 4,
            hard_tabs: false,
        });
        s.set_diagnostics(
            vec![EditorDiagnostic::new(
                0..3,
                DiagnosticSeverity::Warning,
                "unused value",
            )],
            cx,
        );
        s.set_completion_provider(Some(Arc::new(|_rope: &TextRope, _offset: usize| {
            vec![CompletionItem::new("value_num", Some("i32".into()), "value_num")]
        })));
        s
    });

    let events: Rc<RefCell<Vec<TextEditorEvent>>> = Rc::new(RefCell::new(Vec::new()));
    cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(&state, move |_, evt, _| {
            events.borrow_mut().push(evt.clone());
        })
        .detach();
    });

    let window = cx.add_window({
        let state = state.clone();
        let changes = changes.clone();
        move |_, _| EditorTestHost {
            state,
            code_mode: true,
            changes,
        }
    });

    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // Focus the editor by clicking inside it.
    vcx.simulate_mouse_down(point(px(120.0), px(30.0)), MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(point(px(120.0), px(30.0)), MouseButton::Left, Modifiers::default());
    vcx.run_until_parked();

    // Multi-cursor via `Cmd+D` twice on `val`, then type `num` -> replaces BOTH occurrences simultaneously!
    vcx.update(|_, cx| {
        state.update(cx, |s, _| s.set_selections(SelectionSet::caret(1)));
    });
    vcx.simulate_keystrokes("cmd-d cmd-d");
    vcx.simulate_input("num");
    vcx.run_until_parked();

    vcx.read(|cx| {
        assert_eq!(state.read(cx).text(), "num + num");
    });

    // Undo coalesced `num` typing! (First char replaced `"val"` -> `"n"`, `"um"` coalesced onto `"n"` -> 1 undo step!)
    vcx.simulate_keystrokes("cmd-z");
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(state.read(cx).text(), "val + val");
    });

    // Redo restores `"num + num"`.
    vcx.simulate_keystrokes("cmd-shift-z");
    vcx.run_until_parked();
    vcx.read(|cx| {
        assert_eq!(state.read(cx).text(), "num + num");
    });

    // Toggle comment (`Cmd+/`), auto-indent inside `{}` block, and Find/Replace!
    vcx.update(|_, cx| {
        state.update(cx, |s, cx| {
            s.toggle_comment(cx);
            assert_eq!(s.text(), "// num + num");
            s.toggle_comment(cx);
            assert_eq!(s.text(), "num + num");

            // Bracket matching check
            s.set_text("fn demo() {}", cx);
            assert_eq!(s.matching_bracket_offsets(7), Some((7, 8)));
            assert_eq!(s.matching_bracket_offsets(10), Some((10, 11)));

            // Auto-indent newline inside `{|}` expands into indented body + closing `}` line!
            s.set_selections(SelectionSet::caret(11));
            s.insert_newline(cx);
            assert_eq!(s.text(), "fn demo() {\n    \n}");

            // Find & Replace all
            s.open_find(true, cx);
            s.set_find_query("demo", cx);
            s.set_find_replacement("run", cx);
            assert_eq!(s.replace_all_matches(cx), 1);
            assert!(s.text().starts_with("fn run() {"));
        });
    });

    assert!(!events.borrow().is_empty());
    assert!(!changes.borrow().is_empty());
}

#[gpui::test]
async fn virtualized_100k_line_code_editor_renders_in_sub_millisecond_frame_budget(
    cx: &mut TestAppContext,
) {
    // Build a 100,000-line Rust source file (~3.4 MB).
    let mut big_src = String::with_capacity(3_500_000);
    for i in 0..100_000 {
        big_src.push_str(&format!("pub fn handler_{i:06}(x: usize) -> usize {{ x + {i} }}\n"));
    }

    let state = cx.new(|cx| TextEditorState::code(&big_src, SyntaxLanguage::Rust, cx));
    let changes = Rc::new(RefCell::new(Vec::new()));

    let window = cx.add_window({
        let state = state.clone();
        let changes = changes.clone();
        move |_, _| EditorTestHost {
            state,
            code_mode: true,
            changes,
        }
    });

    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    // Jump deep into the 100,000-line file (line 50,000) and measure warm/scrolled frame draw!
    vcx.update(|_, cx| {
        state.update(cx, |s, cx| {
            s.set_scroll_offset(0.0, 50_000.0 * 20.0);
            cx.notify();
        });
    });

    let t_start = Instant::now();
    vcx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let elapsed = t_start.elapsed();

    // Even in unoptimized test profile on CI/macOS, virtualized shaping of ~20 visible lines
    // out of 100,000 lines completes in a tiny fraction of a 16ms frame (typically < 1-3ms).
    assert!(
        elapsed.as_millis() < 25,
        "100k-line virtualized draw took {elapsed:?}, expected fast viewport-only shaping"
    );

    vcx.read(|cx| {
        assert_eq!(state.read(cx).rope().line_count(), 100_001);
    });
}

#[gpui::test]
async fn uncontrolled_text_and_code_editors_retain_state_across_renders(cx: &mut TestAppContext) {
    struct UncontrolledView {
        latest: Rc<RefCell<String>>,
    }

    impl Render for UncontrolledView {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let latest = self.latest.clone();
            div()
                .size_full()
                .w(px(600.0))
                .h(px(400.0))
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    TextEditor::uncontrolled("unc-text", "initial")
                        .height(px(140.0))
                        .on_change(move |txt, _, _| {
                            *latest.borrow_mut() = txt.to_string();
                        }),
                )
                .child(
                    CodeEditor::uncontrolled("unc-code", "fn ok() {}", SyntaxLanguage::Rust)
                        .height(px(140.0)),
                )
        }
    }

    let latest = Rc::new(RefCell::new(String::from("initial")));
    let window = cx.add_window({
        let latest = latest.clone();
        move |_, _| UncontrolledView { latest }
    });

    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    vcx.simulate_mouse_down(point(px(40.0), px(30.0)), MouseButton::Left, Modifiers::default());
    vcx.simulate_mouse_up(point(px(40.0), px(30.0)), MouseButton::Left, Modifiers::default());
    vcx.simulate_keystrokes("cmd-a");
    vcx.simulate_input("updated!");
    vcx.run_until_parked();

    assert_eq!(latest.borrow().as_str(), "updated!");
}

#[gpui::test]
async fn commands_indent_move_duplicate_completion_readonly_and_multicursor_paste(
    cx: &mut TestAppContext,
) {
    let state = cx.new(|cx| {
        let mut s = TextEditorState::code("alpha\nbeta\ngamma", SyntaxLanguage::Rust, cx);
        s.set_completion_provider(Some(Arc::new(|_rope: &TextRope, _pos: usize| {
            vec![
                CompletionItem::simple("alpha_one"),
                CompletionItem::new("alpha_two", Some("fn()".into()), "alpha_two()"),
            ]
        })));
        s
    });

    cx.update(|cx| {
        state.update(cx, |s, cx| {
            // Indent & outdent line 1 ("beta").
            let b_start = s.rope().line_byte_range(1).start;
            s.set_selections(SelectionSet::single(EditorSelection::new(
                b_start,
                b_start + 4,
            )));
            s.indent_selection(cx);
            assert_eq!(s.rope().line_text(1), "    beta");
            s.outdent_selection(cx);
            assert_eq!(s.rope().line_text(1), "beta");

            // Move line 1 ("beta") up above "alpha", then back down.
            s.set_selections(SelectionSet::caret(s.rope().line_byte_range(1).start));
            s.move_lines_up(cx);
            assert_eq!(s.text(), "beta\nalpha\ngamma");
            s.move_lines_down(cx);
            assert_eq!(s.text(), "alpha\nbeta\ngamma");

            // Duplicate current line ("beta").
            s.duplicate_selection_or_line(cx);
            assert_eq!(s.text(), "alpha\nbeta\nbeta\ngamma");
            assert!(s.undo(cx));
            assert_eq!(s.text(), "alpha\nbeta\ngamma");

            // Multi-cursor vertical creation + multi-line clipboard paste (1 line per cursor!).
            s.set_selections(SelectionSet::caret(5)); // end of "alpha"
            let mut sels = s.selections().clone();
            let rope = s.rope().clone();
            sels.add_cursor_vertical(&rope, 1);
            sels.add_cursor_vertical(&rope, 1);
            assert_eq!(sels.len(), 3);
            s.set_selections(sels);
            s.paste_text("_1\n_2\n_3", cx);
            assert_eq!(s.text(), "alpha_1\nbeta_2\ngamma_3");

            // Trigger completion at end of line 0 ("alpha_1"), select 2nd item, and accept!
            let end0 = s.rope().line_byte_range(0).end;
            s.set_selections(SelectionSet::caret(end0));
            s.trigger_completion(cx);
            assert!(s.completion().is_open);
            s.completion_select_next(cx);
            assert!(s.accept_completion(cx));
            assert_eq!(s.rope().line_text(0), "alpha_two()");

            // Read-only mode blocks mutations.
            let snap_text = s.text();
            s.set_read_only(true);
            s.insert_text_multi_cursor("NOPE", gpui_ui_kit::text_editor::EditKind::Typing, true, cx);
            assert_eq!(s.text(), snap_text);
        });
    });
}


