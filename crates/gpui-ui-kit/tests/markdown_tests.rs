//! Comprehensive unit and headless GPUI integration tests for `gpui_ui_kit::markdown`
//! (`MarkdownDocument`, `InlineRuns`, `math`, `mermaid`, `MarkdownStreamBuffer`, and `MarkdownView`).

use gpui::prelude::*;
use gpui::{Context, SharedString, VisualTestContext, Window, div, px};
use gpui_ui_kit::accessibility::{AccessibilityTree, AriaRole};
use gpui_ui_kit::markdown::*;
use gpui_ui_kit::syntax::{SyntaxLanguage, SyntaxTheme};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

// ============================================================================
// 1. Legacy Backwards-Compatibility Guard Tests
// ============================================================================

#[test]
fn legacy_parse_markdown_and_theme_remain_intact() {
    let blocks = parse_markdown("# Heading\n\nParagraph\n\n- bullet\n\n> quote");
    assert_eq!(
        blocks,
        vec![
            MarkdownBlock::Heading {
                level: 1,
                text: "Heading".into(),
            },
            MarkdownBlock::Paragraph("Paragraph".into()),
            MarkdownBlock::ListItem("bullet".into()),
            MarkdownBlock::Quote("quote".into()),
        ]
    );

    let default_theme = MarkdownTheme::default();
    let built = Markdown::new("legacy-id", "# Hello").build_with_theme(&default_theme);
    let _ = built;
}

// ============================================================================
// 2. Whole-Document Single-Pass Parser (`MarkdownDocument::parse`)
// ============================================================================

#[test]
fn parses_multi_paragraph_blockquotes_and_all_gfm_alerts() {
    let src = "\
> First quote paragraph.
>
> Second quote paragraph.
>
> > Nested quote paragraph.

> [!NOTE]
> Useful background context.

> [!TIP]
> Fast path tip.

> [!IMPORTANT]
> Crucial invariant.

> [!WARNING]
> Watch out for overflow.

> [!CAUTION] Single-line fallback alert text.
";
    let doc = MarkdownDocument::parse(src);
    assert_eq!(doc.blocks.len(), 6);

    match &doc.blocks[0] {
        MdBlock::BlockQuote(children) => {
            assert_eq!(children.len(), 3);
            assert!(matches!(&children[0], MdBlock::Paragraph(r) if r.as_str() == "First quote paragraph."));
            assert!(matches!(&children[1], MdBlock::Paragraph(r) if r.as_str() == "Second quote paragraph."));
            assert!(matches!(&children[2], MdBlock::BlockQuote(_)));
        }
        other => panic!("expected BlockQuote, got {other:?}"),
    }

    let expected_kinds = [
        MdAlertKind::Note,
        MdAlertKind::Tip,
        MdAlertKind::Important,
        MdAlertKind::Warning,
        MdAlertKind::Caution,
    ];
    for (i, expected) in expected_kinds.into_iter().enumerate() {
        match &doc.blocks[i + 1] {
            MdBlock::Alert { kind, blocks } => {
                assert_eq!(*kind, expected);
                assert!(!blocks.is_empty());
            }
            other => panic!("expected Alert({expected:?}), got {other:?}"),
        }
    }

    if let MdBlock::Alert {
        kind: MdAlertKind::Caution,
        blocks,
    } = &doc.blocks[5]
    {
        assert!(matches!(
            &blocks[0],
            MdBlock::Paragraph(r) if r.as_str() == "Single-line fallback alert text."
        ));
    }
}

#[test]
fn parses_nested_lists_task_lists_and_roundtrips_toggle_markdown_task() {
    let src = "\
- [ ] First task
  - [x] Nested subtask
  - Normal nested bullet
- [ ] Third task

```markdown
- [ ] Fake task inside code fence must be ignored!
```

~~~txt
- [ ] Another fake task inside tilde fence
~~~

> - [ ] Quoted fourth task
";
    let doc = MarkdownDocument::parse(src);

    let MdBlock::List { ordered, items, .. } = &doc.blocks[0] else {
        panic!("expected top-level unordered list");
    };
    assert!(!ordered);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].checked, Some(false));
    assert_eq!(items[0].task_index, Some(0));

    // Verify nested list inside item 0
    let nested_list = items[0]
        .blocks
        .iter()
        .find_map(|b| match b {
            MdBlock::List { items, .. } => Some(items),
            _ => None,
        })
        .expect("nested sublist");
    assert_eq!(nested_list[0].checked, Some(true));
    assert_eq!(nested_list[0].task_index, Some(1));
    assert_eq!(nested_list[1].checked, None);

    assert_eq!(items[1].checked, Some(false));
    assert_eq!(items[1].task_index, Some(2));

    // Quoted task has index 3 (fenced fake tasks were skipped!)
    let MdBlock::BlockQuote(q_blocks) = &doc.blocks[3] else {
        panic!("expected trailing blockquote");
    };
    let MdBlock::List {
        items: q_items, ..
    } = &q_blocks[0]
    else {
        panic!("expected list inside blockquote");
    };
    assert_eq!(q_items[0].checked, Some(false));
    assert_eq!(q_items[0].task_index, Some(3));

    // Toggle task #2 -> checked, and task #3 (past two code fences!) -> checked
    let toggled_2 = toggle_markdown_task(src, 2, true);
    assert!(toggled_2.contains("- [x] Third task"));
    assert!(toggled_2.contains("- [ ] Fake task inside code fence must be ignored!"));
    assert!(toggled_2.contains("- [ ] Another fake task inside tilde fence"));

    let toggled_3 = toggle_markdown_task(&toggled_2, 3, true);
    assert!(toggled_3.contains("> - [x] Quoted fourth task"));

    // Round-trip back to unchecked
    let untoggled = toggle_markdown_task(&toggled_3, 3, false);
    assert_eq!(untoggled, toggled_2);
}

#[test]
fn parses_aligned_gfm_tables_with_code_pipes_and_natural_widths() {
    let src = "\
| Key | Centered Description with Long Text | Right Numeric |
| :--- | :---: | ---: |
| `a \\| b` | Detailed explanation spanning substantially more characters | 42 |
| `x` | Short | 1000 |
";
    let doc = MarkdownDocument::parse(src);
    assert_eq!(doc.blocks.len(), 1);
    let MdBlock::Table(tbl) = &doc.blocks[0] else {
        panic!("expected GFM table");
    };
    assert_eq!(
        tbl.alignments,
        vec![
            MdColumnAlign::Left,
            MdColumnAlign::Center,
            MdColumnAlign::Right
        ]
    );
    assert_eq!(tbl.headers.len(), 3);
    assert_eq!(tbl.rows.len(), 2);
    assert_eq!(tbl.rows[0][0].as_str(), "a | b");
    assert_eq!(tbl.column_widths.len(), 3);

    // Middle column has much longer text than column 0, and all respect [80, 420] bounds.
    assert!(tbl.column_widths[1] > tbl.column_widths[0]);
    for &w in &tbl.column_widths {
        assert!((MIN_TABLE_COL_WIDTH..=MAX_TABLE_COL_WIDTH).contains(&w));
    }
}

#[test]
fn parses_footnotes_html_comments_br_kbd_details_and_inert_html() {
    let src = "\
<!-- Top-level comment stripped completely -->

Press <kbd>Cmd</kbd>+<kbd>C</kbd> to copy.<br/>Second line<!-- inline comment --> here[^fast].

<details open>
<summary>Expand Diagnostics</summary>

- Item inside details

</details>

<custom-widget data-x=\"1\">inert</custom-widget>

[^fast]: Zero-reparse cached footnote body.
";
    let doc = MarkdownDocument::parse(src);

    // 1. Paragraph with <kbd>, <br/>, stripped inline comment, and footnote superscript
    let MdBlock::Paragraph(p) = &doc.blocks[0] else {
        panic!("expected first block to be Paragraph, got {:?}", doc.blocks[0]);
    };
    assert!(!p.as_str().contains("<!--"));
    assert!(!p.as_str().contains("<kbd>"));
    assert!(p.as_str().contains("Press Cmd+C to copy.\nSecond line here[¹]."));
    assert!(p.spans.iter().any(|(r, s)| &p.as_str()[r.clone()] == "Cmd" && s.kbd));
    assert!(
        p.spans
            .iter()
            .any(|(_, s)| s.superscript && s.link.as_deref() == Some("#fn-fast"))
    );

    // 2. Collapsible <details open>
    let MdBlock::Details {
        summary,
        open_by_default,
        blocks,
    } = &doc.blocks[1]
    else {
        panic!("expected Details block, got {:?}", doc.blocks[1]);
    };
    assert!(*open_by_default);
    assert_eq!(summary.as_str(), "Expand Diagnostics");
    assert!(matches!(blocks.first(), Some(MdBlock::List { .. })));

    // 3. Unknown HTML rendered as inert text
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, MdBlock::Paragraph(r) if r.as_str().contains("<custom-widget")))
    );

    // 4. Footnote definition collected
    assert_eq!(doc.footnotes.len(), 1);
    assert_eq!(doc.footnotes[0].name.as_ref(), "fast");
    assert_eq!(doc.footnotes[0].number, 1);
}

#[test]
fn deduplicates_toc_slugs_and_protects_link_and_image_schemes() {
    let src = "\
# Overview
## Architecture {#arch}
## Overview
### Overview
";
    let doc = MarkdownDocument::parse(src);
    let slugs: Vec<&str> = doc.toc.iter().map(|e| e.slug.as_ref()).collect();
    assert_eq!(slugs, vec!["overview", "arch", "overview-1", "overview-2"]);

    assert!(openable("https://example.com/docs"));
    assert!(openable("http://localhost:8080"));
    assert!(openable("mailto:team@example.com"));
    assert!(!openable("javascript:alert(1)"));
    assert!(!openable("file:///etc/passwd"));
    assert!(is_safe_anchor("#overview-1"));
    assert!(is_navigable_link("#overview-1"));
    assert!(!is_navigable_link("javascript:void(0)"));

    assert!(!MarkdownImagePolicy::BlockRemote.allows("https://tracker.example/pixel.png"));
    assert!(MarkdownImagePolicy::BlockRemote.allows("assets/diagram.png"));
    assert!(MarkdownImagePolicy::BlockRemote.allows("data:image/png;base64,AAAA"));
    assert!(!MarkdownImagePolicy::AllowLocalOnly.allows("data:image/png;base64,AAAA"));
    assert!(MarkdownImagePolicy::AllowLocalOnly.allows("assets/diagram.png"));
    assert!(MarkdownImagePolicy::AllowAll.allows("https://example.com/diagram.png"));
    assert!(!MarkdownImagePolicy::AllowAll.allows("javascript:alert(1)"));
}

#[test]
fn syntax_code_block_highlights_multiline_rust_accurately() {
    let code = "fn compute(x: f64) -> f64 {\n    /* multi\n       line */\n    x * 2.0\n}";
    let spans = highlight_code_spans(SyntaxLanguage::Rust, code, &SyntaxTheme::default());
    assert!(!spans.is_empty());
    for (range, _) in &spans {
        assert!(code.is_char_boundary(range.start));
        assert!(code.is_char_boundary(range.end));
        assert!(range.start < range.end);
    }
    assert_eq!(resolve_fence_label(SyntaxLanguage::Rust, Some("rust,no_run")).as_ref(), "Rust");
    assert_eq!(
        resolve_fence_label(SyntaxLanguage::PlainText, Some("graphql")).as_ref(),
        "graphql"
    );
}

// ============================================================================
// 3. Pure-Rust LaTeX Math Parser & Formatter (`math.rs`)
// ============================================================================

#[test]
fn math_parses_fractions_radicals_sums_and_matrices() {
    // 1. \frac{a+b}{c}
    let frac = parse_math(r"\frac{a+b}{c}");
    match &frac {
        MathNode::Frac { num, den } => {
            assert_eq!(num.to_inline_string(), "a + b");
            assert_eq!(**den, MathNode::Ident("c".into()));
        }
        other => panic!("expected Frac, got {other:?}"),
    }
    assert_eq!(format_inline_math(r"\frac{a+b}{c}"), "(a + b)⁄c");

    // 2. \sqrt{x^2 + y^2}
    let sqrt = parse_math(r"\sqrt{x^2 + y^2}");
    assert!(matches!(sqrt, MathNode::Sqrt { degree: None, .. }));
    assert_eq!(format_inline_math(r"\sqrt{x^2 + y^2}"), "√(x² + y²)");

    // 3. \sum_{i=1}^{n} \alpha_i
    let sum = parse_math(r"\sum_{i=1}^{n} \alpha_i");
    match &sum {
        MathNode::Row(items) => {
            assert_eq!(items.len(), 2);
            assert!(matches!(
                &items[0],
                MathNode::SupSub {
                    base,
                    sup: Some(_),
                    sub: Some(_)
                } if **base == MathNode::Symbol("∑".into())
            ));
            assert!(matches!(
                &items[1],
                MathNode::SupSub {
                    base,
                    sup: None,
                    sub: Some(_)
                } if **base == MathNode::Symbol("α".into())
            ));
        }
        other => panic!("expected Row, got {other:?}"),
    }
    assert_eq!(format_inline_math(r"\sum_{i=1}^{n} \alpha_i"), "∑ᵢ₌₁ⁿαᵢ");

    // 4. \begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}
    let mat = parse_math(r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}");
    match &mat {
        MathNode::Matrix { kind, rows } => {
            assert_eq!(*kind, MatrixKind::Paren);
            assert_eq!(rows.len(), 2);
            assert_eq!(rows[0], vec![MathNode::Number("1".into()), MathNode::Number("0".into())]);
            assert_eq!(rows[1], vec![MathNode::Number("0".into()), MathNode::Number("1".into())]);
        }
        other => panic!("expected Matrix, got {other:?}"),
    }
    assert_eq!(
        format_inline_math(r"\begin{pmatrix} 1 & 0 \\ 0 & 1 \end{pmatrix}"),
        "(1, 0; 0, 1)"
    );

    // 5. Blackboard bold, calligraphic, accents, and stretchy delimiters
    let extra = format_inline_math(r"\forall x \in \mathbb{R}, \hat{f}(x) \in \mathcal{H}");
    assert!(extra.contains('∀'));
    assert!(extra.contains('∈'));
    assert!(extra.contains('ℝ'));
    assert!(extra.contains('ℋ'));
}

// ============================================================================
// 4. Native GPUI `Scene2D` Mermaid Parser & Layout (`mermaid.rs`)
// ============================================================================

#[test]
fn mermaid_generates_validated_scene2d_for_all_supported_diagrams_and_falls_back_cleanly() {
    let palette = MermaidPalette::default();

    // 1. flowchart TD with parenthesized labels `id["Label (Extra Info)"]`, shapes, and edges
    let td_src = r#"
flowchart TD
    Start(["Boot (v2.0)"]) --> Parse["Parse AST (pulldown_cmark)"]
    Parse --> Check{"Valid? (Strict)"}
    Check -->|Yes| Cache((Cache Arc))
    Check -.->|Fallback| Warn["Render Code (Safe)"]
    Cache ==> Done[Complete]
"#;
    let td_scene = render_mermaid_scene(td_src, &palette).expect("flowchart TD scene");
    td_scene.validate().unwrap();
    assert!(td_scene.nodes.len() >= 12);

    // 2. flowchart LR with cycle handling
    let lr_src = r#"
flowchart LR
    A["Input (Stream)"] -- tokens --> B("Incremental Buffer")
    B --> C{Sealable?}
    C -->|Yes| D([Freeze Block])
    C -->|More| A
"#;
    let lr_scene = render_mermaid_scene(lr_src, &palette).expect("flowchart LR scene");
    lr_scene.validate().unwrap();

    // 3. sequenceDiagram
    let seq_src = r"
sequenceDiagram
    participant U as User (Client)
    actor A as Agent
    U->>A: Submit Markdown
    A->>A: Parse tail
    A-->>U: Render Scene2D
";
    let seq_scene = render_mermaid_scene(seq_src, &palette).expect("sequenceDiagram scene");
    seq_scene.validate().unwrap();
    assert!(seq_scene.nodes.len() >= 8);

    // 4. stateDiagram-v2
    let state_src = r"
stateDiagram-v2
    [*] --> Idle
    Idle --> Streaming : push_chunk
    Streaming --> Streaming : token
    Streaming --> Sealed : blank_line
    Sealed --> [*]
";
    let state_scene = render_mermaid_scene(state_src, &palette).expect("stateDiagram-v2 scene");
    state_scene.validate().unwrap();
    assert!(state_scene.nodes.len() >= 8);

    // 5. xychart-beta
    let xy_src = r#"
xychart-beta
    title "Frame Time (ms)"
    x-axis "Stage" [Parse, Layout, Paint, Idle]
    y-axis "Milliseconds" 0 --> 10
    bar [1.2, 2.4, 3.1, 0.2]
    line [1.0, 2.1, 2.8, 0.1]
"#;
    let xy_scene = render_mermaid_scene(xy_src, &palette).expect("xychart-beta scene");
    xy_scene.validate().unwrap();
    assert!(xy_scene.nodes.len() >= 14);

    // 6. Malformed / unsupported Mermaid falls back cleanly without panicking
    render_mermaid_scene("gantt\n    title Unsupported", &palette).unwrap_err();
    render_mermaid_scene("flowchart TD\n", &palette).unwrap_err();

    let md_with_bad_mermaid = "```mermaid\npie title Unsupported\n    \"A\" : 40\n```";
    let doc = MarkdownDocument::parse(md_with_bad_mermaid);
    assert!(matches!(
        &doc.blocks[0],
        MdBlock::Mermaid { diagram, .. } if diagram.is_err()
    ));
}

// ============================================================================
// 5. Incremental $O(\text{tail})$ Streaming (`MarkdownStreamBuffer`)
// ============================================================================

#[test]
fn stream_buffer_chunks_1_to_5_bytes_with_prefix_sealing_and_exact_final_equivalence() {
    let full_markdown = r#"# Streaming Architecture

Welcome to **incremental** `MarkdownStreamBuffer` with inline math $\alpha^2 + \beta^2 = \gamma^2$ and <kbd>Enter</kbd>.

> [!TIP]
> Completed blocks seal permanently once two later blocks begin.

- [ ] Verify parser
- [x] Verify tail sealing
  - Nested item

```rust
pub fn add(a: i32, b: i32) -> i32 {
    // Blank lines inside fences must NEVER prematurely seal!

    a + b
}
```

$$
\frac{a + b}{c} = \sqrt{x^2 + y^2}
$$

```mermaid
flowchart LR
    Stream["Token Stream (1-5B)"] --> Buffer("MarkdownStreamBuffer")
    Buffer --> View([MarkdownView])
```

| Metric | Complexity | Notes |
| :--- | :---: | ---: |
| Tail Reparse | `O(tail)` | Fast |
| Cache Hit | `O(1)` | Instant |

## Final Summary

All chunks arrived cleanly.
"#;

    let mut stream = MarkdownStreamBuffer::new();
    let step_pattern = [1usize, 3, 2, 5, 4];
    let mut cursor = 0usize;
    let mut step_ix = 0usize;
    let mut prev_sealed_count = 0usize;
    let mut prev_sealed_bytes = 0usize;
    let mut saw_unclosed_math_preview = false;

    while cursor < full_markdown.len() {
        let mut next = (cursor + step_pattern[step_ix % step_pattern.len()]).min(full_markdown.len());
        while next < full_markdown.len() && !full_markdown.is_char_boundary(next) {
            next += 1;
        }
        stream.push_chunk(&full_markdown[cursor..next]);

        // Seal counts and byte offsets must be monotonically non-decreasing (prefix stability!)
        assert!(stream.sealed_block_count() >= prev_sealed_count);
        assert!(stream.sealed_byte_len() >= prev_sealed_bytes);
        prev_sealed_count = stream.sealed_block_count();
        prev_sealed_bytes = stream.sealed_byte_len();

        let live_doc = stream.document();
        if live_doc
            .blocks
            .iter()
            .any(|b| matches!(b, MdBlock::MathBlock { .. }))
            && !stream.source().contains("$$\n\n```mermaid")
        {
            saw_unclosed_math_preview = true;
        }

        cursor = next;
        step_ix += 1;
    }

    assert!(
        saw_unclosed_math_preview,
        "unclosed $$ math block should auto-close in live streaming preview"
    );
    assert!(
        stream.sealed_block_count() >= 6,
        "expected most blocks to be sealed in O(tail) prefix, got {}",
        stream.sealed_block_count()
    );

    let streamed_doc = stream.document();
    let reference_doc = MarkdownDocument::parse(full_markdown);

    assert_eq!(streamed_doc.blocks, reference_doc.blocks);
    assert_eq!(streamed_doc.toc, reference_doc.toc);
    assert_eq!(streamed_doc.plain_text, reference_doc.plain_text);
    assert_eq!(streamed_doc.block_plain_ranges, reference_doc.block_plain_ranges);
    assert_eq!(streamed_doc.source_hash, reference_doc.source_hash);
}

#[test]
fn stream_buffer_push_chunk_handles_multibyte_chunks_without_panic() {
    // Regression (bugs-20251215.md U1): push_chunk computed the "]:" scan
    // window as a byte offset (`source.len() - 8`). When that offset landed
    // inside a multi-byte character — routine for CJK/emoji token streams —
    // slicing the source panicked with "byte index N is not a char boundary".
    let mut stream = MarkdownStreamBuffer::new();
    stream.push_chunk("测试测试");
    stream.push_chunk(" hello\n");
    stream.push_chunk("世界");
    stream.push_chunk("🎉 done");
    assert_eq!(stream.source(), "测试测试 hello\n世界🎉 done");
}

#[test]
fn stream_buffer_ref_def_window_spans_chunk_boundary() {
    // Characterization guard for the same window: a "]:" definition split
    // across two chunks ("]" ends chunk 1, ":" starts chunk 2) must still be
    // detected. Detection sets has_global_refs, which suppresses sealing —
    // observable via sealed_byte_len() staying 0 despite the "\n" in chunk 2.
    let mut stream = MarkdownStreamBuffer::new();
    stream.push_chunk("see [x]");
    stream.push_chunk(": http://example.com\n\npara one\n\npara two\n\npara three\n");
    assert_eq!(
        stream.sealed_byte_len(),
        0,
        "']:' split across chunks must set has_global_refs and suppress sealing"
    );
}

#[test]
fn stream_buffer_reuses_sealed_prefix_without_full_reparse_and_preserves_retained_snapshots() {
    let mut full = String::new();
    for i in 0..40 {
        full.push_str(&format!(
            "## Repeated Section\n\n\
             Paragraph {i} with **bold**, *italic*, and `code_{i}`.\n\n\
             - item A-{i}\n\
             - item B-{i}\n\n\
             > Quote block {i}\n\n\
             ```rust\n\
             let x_{i} = {i} + 1;\n\
             ```\n\n\
             | Col A | Col B |\n\
             | :--- | ---: |\n\
             | v{i} | {i} |\n\n"
        ));
    }

    let parse_before = MarkdownDocument::thread_parse_count();
    let mut stream = MarkdownStreamBuffer::new();
    let mut retained_mid_snapshot = None;
    let mut retained_mid_len = 0usize;

    // Stream in varied small chunks (including 1, 7, 8, 13 bytes to stress
    // IncrementalSourceHasher's 8-byte buffer and block sealing boundaries).
    let steps = [1usize, 7, 8, 13, 5, 11];
    let mut pos = 0usize;
    let mut step_idx = 0usize;
    while pos < full.len() {
        let mut next = (pos + steps[step_idx % steps.len()]).min(full.len());
        while next < full.len() && !full.is_char_boundary(next) {
            next += 1;
        }
        stream.push_chunk(&full[pos..next]);
        let doc = stream.document();
        assert_eq!(doc.source_len, next);
        if retained_mid_snapshot.is_none() && pos > full.len() / 2 {
            retained_mid_len = doc.blocks.len();
            retained_mid_snapshot = Some(doc);
        }
        pos = next;
        step_idx += 1;
    }

    // Incremental path must never invoke whole-document `MarkdownDocument::parse`.
    assert_eq!(
        MarkdownDocument::thread_parse_count(),
        parse_before,
        "incremental MarkdownStreamBuffer must not trigger full-document re-parses"
    );

    let final_doc = stream.document();
    let reference_doc = MarkdownDocument::parse(&full);

    // Retained snapshot must remain immutable even after subsequent pushes.
    let mid_doc = retained_mid_snapshot.expect("should have captured midpoint snapshot");
    assert_eq!(mid_doc.blocks.len(), retained_mid_len);
    assert!(mid_doc.blocks.len() < final_doc.blocks.len());

    // Exact parity across every field, including deduplicated heading slugs.
    assert_eq!(final_doc.blocks, reference_doc.blocks);
    assert_eq!(final_doc.toc, reference_doc.toc);
    assert_eq!(final_doc.footnotes, reference_doc.footnotes);
    assert_eq!(final_doc.plain_text, reference_doc.plain_text);
    assert_eq!(final_doc.block_plain_ranges, reference_doc.block_plain_ranges);
    assert_eq!(final_doc.block_source_ranges, reference_doc.block_source_ranges);
    assert_eq!(final_doc.source_hash, reference_doc.source_hash);
    assert_eq!(final_doc.source_len, reference_doc.source_len);
}

// ============================================================================
// 6. Headless GPUI Window Tests (`#[gpui::test]`)
// ============================================================================

#[gpui::test]
async fn markdown_view_caches_document_with_zero_reparse_across_redraws(
    cx: &mut gpui::TestAppContext,
) {
    struct Host {
        redraw_tick: usize,
        source: SharedString,
    }

    impl gpui::Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(format!("tick-{}", self.redraw_tick))
                .child(
                    MarkdownView::new("cached-md", self.source.clone())
                        .show_toc(true)
                        .code_line_numbers(true),
                )
        }
    }

    cx.update(|app| {
        app.set_global(AccessibilityTree::default());
    });
    let doc_text: SharedString =
        "# Title\n\nParagraph with **bold** and $x^2$.\n\n```rust\nlet v = 42;\n```\n".into();
    let before = MarkdownDocument::thread_parse_count();

    let window = cx.add_window(|_, _| Host {
        redraw_tick: 0,
        source: doc_text.clone(),
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    let after_first = MarkdownDocument::thread_parse_count();
    assert_eq!(
        after_first - before,
        1,
        "initial mount should parse document once"
    );

    // Trigger 5 full view re-renders without changing `source`: parse count must stay unchanged!
    for i in 1..=5 {
        window
            .update(&mut vcx, |host, window, cx| {
                host.redraw_tick = i;
                cx.notify();
                window.refresh();
            })
            .expect("window update");
        vcx.run_until_parked();
    }

    assert_eq!(
        MarkdownDocument::thread_parse_count(),
        after_first,
        "subsequent redraws must perform zero Markdown re-parsing"
    );

    // Verify accessibility roles (`Document` root + `Heading` + `Navigation` TOC)
    vcx.update(|_, cx| {
        let tree = cx.global::<AccessibilityTree>();
        let snap = tree.to_bridge_snapshot();
        assert!(snap.nodes.iter().any(|n| n.role == AriaRole::Document));
        assert!(snap.nodes.iter().any(|n| n.role == AriaRole::Heading));
        assert!(snap.nodes.iter().any(|n| n.role == AriaRole::Navigation));
    });
}

#[gpui::test]
async fn markdown_view_virtualized_streaming_task_toggle_and_code_copy_work(
    cx: &mut gpui::TestAppContext,
) {
    let toggled_slot: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    let toggled_idx_slot: Arc<AtomicUsize> = Arc::new(AtomicUsize::new(999));
    let custom_fence_rendered: Rc<Cell<usize>> = Rc::new(Cell::new(0));

    struct InteractiveDoc {
        stream: MarkdownStreamBuffer,
        virtualized: bool,
        toggled: Arc<AtomicBool>,
        toggled_idx: Arc<AtomicUsize>,
        custom_rendered: Rc<Cell<usize>>,
    }

    impl gpui::Render for InteractiveDoc {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let toggled = self.toggled.clone();
            let toggled_idx = self.toggled_idx.clone();
            let custom_count = self.custom_rendered.clone();

            div().w(px(800.0)).h(px(600.0)).child(
                MarkdownView::streaming("stream-md", &self.stream)
                    .virtualized(self.virtualized)
                    .follow_tail(true)
                    .on_toggle_task(move |idx, checked, _window, _cx| {
                        toggled_idx.store(idx, Ordering::SeqCst);
                        toggled.store(checked, Ordering::SeqCst);
                    })
                    .custom_fence_renderer("chart", move |body, _theme, _window, _cx| {
                        custom_count.set(custom_count.get() + 1);
                        div().child(format!("Chart: {}", body.trim())).into_any_element()
                    }),
            )
        }
    }

    let initial = "# Live Stream\n\n- [ ] Ship MarkdownView\n\n```rust\nfn answer() -> u32 { 42 }\n```\n\n```chart\nscatter(x, y)\n```\n";
    let toggled_clone = toggled_slot.clone();
    let idx_clone = toggled_idx_slot.clone();
    let custom_clone = custom_fence_rendered.clone();

    let window = cx.add_window(|_, _| InteractiveDoc {
        stream: MarkdownStreamBuffer::with_source(initial),
        virtualized: false,
        toggled: toggled_clone,
        toggled_idx: idx_clone,
        custom_rendered: custom_clone,
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();

    assert!(
        custom_fence_rendered.get() >= 1,
        "custom_fence_renderer should render `chart` block"
    );

    // Test interactive task checkbox click via focus + Space key!
    vcx.update(Window::focus_next);
    vcx.simulate_keystrokes("space");
    vcx.run_until_parked();

    assert_eq!(toggled_idx_slot.load(Ordering::SeqCst), 0);
    assert!(toggled_slot.load(Ordering::SeqCst));

    // Switch to virtualized mode and stream 25 additional blocks!
    window
        .update(&mut vcx, |doc, window, cx| {
            doc.virtualized = true;
            for i in 0..25 {
                doc.stream
                    .push_chunk(&format!("\n## Section {i}\n\nStreamed paragraph {i}.\n"));
            }
            cx.notify();
            window.refresh();
        })
        .expect("stream update");
    vcx.run_until_parked();

    // Test interactive code-block Copy button writing exact code to clipboard
    struct CopyHost;
    impl gpui::Render for CopyHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(600.0)).h(px(400.0)).child(
                MarkdownView::new("copy-md", "```rust\nlet copied_ok = true;\n```")
                    .selectable(true),
            )
        }
    }

    let copy_win = cx.add_window(|_, _| CopyHost);
    let mut copy_vcx = VisualTestContext::from_window(copy_win.into(), cx);
    copy_vcx.run_until_parked();

    copy_vcx.simulate_mouse_down(
        gpui::point(px(570.0), px(14.0)),
        gpui::MouseButton::Left,
        gpui::Modifiers::default(),
    );
    copy_vcx.run_until_parked();

    let copied_text = copy_vcx.update(|_, app| app.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied_text.as_deref(), Some("let copied_ok = true;"));
}
