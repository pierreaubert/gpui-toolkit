//! Criterion benchmarks for `MarkdownStreamBuffer` incremental streaming and
//! `Scene2DState` construction, scene replacement, and frame presentation.
//!
//! Covers:
//! - [`MarkdownStreamBuffer::push_chunk`] + [`MarkdownStreamBuffer::document`]
//!   across 100 realistic streaming Markdown chunks (with `ReusableDoc` reuse,
//!   retained-previous-`Arc` fallback, batch push, and full-reparse baseline),
//! - [`Scene2DState::new`], [`Scene2DState::presented_scene`] (idle and
//!   actively animating), and [`Scene2DState::replace_scene`] on a 200-node
//!   mixed-primitive scene.

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use gpui_ui_kit::markdown::{MarkdownDocument, MarkdownStreamBuffer};
use gpui_ui_kit::scene2d::{
    Scene2DBrush, Scene2DColor, Scene2DEasing, Scene2DNode, Scene2DNodeKind, Scene2DPathCommand,
    Scene2DScene, Scene2DState, Scene2DStroke, Scene2DTextAlign, Scene2DTransform,
    Scene2DTransition, ScenePoint, SceneRect,
};
use std::hint::black_box;

/// Build 100 realistic LLM-style streaming Markdown chunks containing headings,
/// formatted paragraphs, fenced Rust code blocks, task lists, quotes, and tables
/// separated by blank lines so `MarkdownStreamBuffer` exercises block sealing.
fn make_markdown_stream_chunks(count: usize) -> Vec<String> {
    let mut chunks = Vec::with_capacity(count);
    for i in 0..count {
        let section = i / 10;
        let chunk = match i % 10 {
            0 => format!("## Section {section}: Streaming Overview\n\n"),
            1 => {
                format!("This paragraph discusses **chunk {i}** with `inline_code_{section}` and ")
            }
            2 => "a [reference link](https://example.com/docs) plus *emphasis*.\n\n".to_string(),
            3 => "```rust\nfn process(frame: usize) -> usize {\n".to_string(),
            4 => format!("    frame.saturating_add({i})\n}}\n```\n\n"),
            5 => format!("- [x] Verified incremental block {section}\n"),
            6 => format!("- [ ] Pending validation item {i}\n\n"),
            7 => format!("> Streaming note {section}: sealed blocks stay frozen.\n\n"),
            8 => "| Metric | Value |\n| --- | ---: |\n".to_string(),
            _ => format!("| chunk_{i} | {} ms |\n\n", (i % 7) + 1),
        };
        chunks.push(chunk);
    }
    chunks
}

fn bench_markdown_stream(c: &mut Criterion) {
    let mut group = c.benchmark_group("markdown_stream");
    let chunks = make_markdown_stream_chunks(100);

    // Typical UI loop: each token chunk pushes into the buffer and replaces the
    // previous frame's `Arc<MarkdownDocument>`, allowing `Arc::try_unwrap` reuse.
    group.bench_function("stream_100_chunks_push_and_document_reuse", |b| {
        b.iter(|| {
            let mut buf = MarkdownStreamBuffer::new();
            let mut total_blocks = 0usize;
            for chunk in &chunks {
                buf.push_chunk(black_box(chunk));
                let doc = buf.document();
                total_blocks += doc.blocks.len();
            }
            debug_assert!(buf.sealed_block_count() > 0);
            black_box((total_blocks, buf.sealed_block_count()))
        });
    });

    // External caller holds the previous `Arc<MarkdownDocument>` across the next
    // `push_chunk` (e.g. diffing previous vs current snapshot), exercising the
    // non-reusable snapshot build path.
    group.bench_function("stream_100_chunks_push_and_document_retained", |b| {
        b.iter(|| {
            let mut buf = MarkdownStreamBuffer::new();
            let mut prev_doc = None;
            let mut total_blocks = 0usize;
            for chunk in &chunks {
                buf.push_chunk(black_box(chunk));
                let doc = buf.document();
                total_blocks += doc.blocks.len();
                prev_doc = Some(doc);
            }
            debug_assert!(buf.sealed_block_count() > 0);
            black_box((total_blocks, prev_doc.map(|d| d.blocks.len())))
        });
    });

    // Batch push all 100 chunks, then materialize the document snapshot once.
    group.bench_function("stream_100_chunks_push_only_then_document", |b| {
        b.iter(|| {
            let mut buf = MarkdownStreamBuffer::new();
            for chunk in &chunks {
                buf.push_chunk(black_box(chunk));
            }
            let doc = buf.document();
            debug_assert!(buf.sealed_block_count() > 0);
            black_box((doc.blocks.len(), doc.toc.len(), doc.plain_text.len()))
        });
    });

    // Full-reparse baseline across the same 100 chunks for direct comparison.
    group.bench_function("full_reparse_100_chunks_baseline", |b| {
        b.iter(|| {
            let mut source = String::new();
            let mut total_blocks = 0usize;
            for chunk in &chunks {
                source.push_str(black_box(chunk));
                let doc = MarkdownDocument::parse(&source);
                total_blocks += doc.blocks.len();
            }
            black_box(total_blocks)
        });
    });

    group.finish();
}

/// Build a validated 200-node mixed-primitive `Scene2DScene` (rects, rounded
/// rects, circles, lines, Bézier paths, and text labels).
fn make_scene_200(revision: u64, phase: usize, with_transitions: bool) -> Scene2DScene {
    let mut scene = Scene2DScene::new(SceneRect::new(0.0, 0.0, 1200.0, 800.0));
    scene.revision = revision;
    scene.background = Some(Scene2DBrush::solid(Scene2DColor::rgb(0.08, 0.09, 0.12)));

    let shift = if phase.is_multiple_of(2) {
        0.0_f32
    } else {
        14.0_f32
    };
    let tint = if phase.is_multiple_of(2) {
        0.25_f32
    } else {
        0.75_f32
    };
    let transition = with_transitions.then_some(Scene2DTransition {
        // Long duration so `presented_scene` always exercises active
        // interpolation across multi-second Criterion measurement loops.
        duration_ms: 3_600_000,
        easing: Scene2DEasing::EaseOutCubic,
        completion_id: None,
        animate_color: true,
        reveal_path: false,
    });

    let mut nodes = Vec::with_capacity(200);
    for i in 0..200usize {
        let col = (i % 20) as f32;
        let row = (i / 20) as f32;
        let x = 20.0 + col * 58.0;
        let y = 20.0 + row * 76.0;
        let fill_color = Scene2DColor::rgba(
            0.2 + 0.03 * (col % 10.0),
            tint,
            0.35 + 0.05 * (row % 10.0),
            0.95,
        );
        let stroke = Scene2DStroke {
            width: 1.5,
            color: Scene2DColor::rgb(0.85, 0.88, 0.94),
        };

        let kind = match i % 6 {
            0 => Scene2DNodeKind::Rect {
                rect: SceneRect::new(x, y, 42.0, 32.0),
                fill: Some(Scene2DBrush::solid(fill_color)),
                stroke: Some(stroke),
            },
            1 => Scene2DNodeKind::RoundedRect {
                rect: SceneRect::new(x, y, 44.0, 34.0),
                radius: 6.0,
                fill: Some(Scene2DBrush::LinearGradient {
                    angle_degrees: 45.0,
                    from: fill_color,
                    to: Scene2DColor::rgb(0.15, 0.2, 0.35),
                }),
                stroke: Some(stroke),
            },
            2 => Scene2DNodeKind::Circle {
                center: ScenePoint::new(x + 20.0, y + 18.0),
                radius: 16.0,
                fill: Some(Scene2DBrush::solid(fill_color)),
                stroke: Some(stroke),
            },
            3 => Scene2DNodeKind::Line {
                start: ScenePoint::new(x, y),
                end: ScenePoint::new(x + 40.0, y + 30.0),
                stroke,
            },
            4 => Scene2DNodeKind::Path {
                commands: vec![
                    Scene2DPathCommand::MoveTo {
                        point: ScenePoint::new(x, y + 28.0),
                    },
                    Scene2DPathCommand::LineTo {
                        point: ScenePoint::new(x + 20.0, y),
                    },
                    Scene2DPathCommand::QuadraticTo {
                        control: ScenePoint::new(x + 36.0, y + 8.0),
                        point: ScenePoint::new(x + 40.0, y + 28.0),
                    },
                    Scene2DPathCommand::Close,
                ],
                fill: Some(Scene2DBrush::solid(fill_color)),
                stroke: Some(stroke),
            },
            _ => Scene2DNodeKind::Text {
                origin: ScenePoint::new(x, y + 14.0),
                content: format!("N{i:03}"),
                size: 12.0,
                color: Scene2DColor::rgb(0.95, 0.95, 0.98),
                font: None,
                align: Scene2DTextAlign::Left,
            },
        };

        nodes.push(Scene2DNode {
            id: format!("node-{i}"),
            hit_id: Some(format!("hit-{i}")),
            hit_bounds: None,
            clip: None,
            shadow: None,
            semantic: None,
            transform: Scene2DTransform::translation(shift, shift * 0.5),
            opacity: if phase.is_multiple_of(2) { 1.0 } else { 0.85 },
            transition: transition.clone(),
            kind,
        });
    }

    scene.nodes = nodes;
    scene
}

fn bench_scene2d(c: &mut Criterion) {
    let mut group = c.benchmark_group("scene2d_200_nodes");

    let static_scene = make_scene_200(1, 0, false);
    static_scene
        .validate()
        .expect("static 200-node benchmark scene must be valid");

    group.bench_function("state_new_200_nodes", |b| {
        b.iter_batched(
            || static_scene.clone(),
            |scene| {
                let state = Scene2DState::new(black_box(scene)).expect("scene must validate");
                black_box(state)
            },
            BatchSize::SmallInput,
        );
    });

    let idle_state = Scene2DState::new(static_scene.clone()).expect("valid static scene");
    group.bench_function("presented_scene_idle_200_nodes", |b| {
        b.iter(|| {
            let (presented, active) = idle_state.presented_scene();
            debug_assert!(!active);
            debug_assert_eq!(presented.nodes.len(), 200);
            black_box((presented.nodes.len(), active))
        });
    });

    let anim_scene_a = make_scene_200(1, 0, true);
    let anim_scene_b = make_scene_200(2, 1, true);
    let anim_state = Scene2DState::new(anim_scene_a.clone()).expect("valid initial animated scene");
    anim_state
        .replace_scene(anim_scene_b.clone())
        .expect("valid target animated scene");
    assert!(
        anim_state.is_animating(),
        "animated 200-node state must have active transitions"
    );

    group.bench_function("presented_scene_animating_200_nodes", |b| {
        b.iter(|| {
            let (presented, active) = anim_state.presented_scene();
            debug_assert!(active);
            debug_assert_eq!(presented.nodes.len(), 200);
            black_box((presented.nodes.len(), active))
        });
    });

    let replace_static_state =
        Scene2DState::new(static_scene.clone()).expect("valid static scene for replacement");
    let mut static_rev = 1_u64;
    group.bench_function("replace_scene_static_200_nodes", |b| {
        b.iter_batched(
            || {
                static_rev += 1;
                let mut next = static_scene.clone();
                next.revision = static_rev;
                next
            },
            |next| {
                replace_static_state
                    .replace_scene(black_box(next))
                    .expect("static replace_scene must succeed");
            },
            BatchSize::SmallInput,
        );
    });

    let replace_anim_state =
        Scene2DState::new(anim_scene_a.clone()).expect("valid animated scene for replacement");
    let mut anim_rev = 1_u64;
    group.bench_function("replace_scene_animated_200_nodes", |b| {
        b.iter_batched(
            || {
                anim_rev += 1;
                let mut next = if anim_rev.is_multiple_of(2) {
                    anim_scene_b.clone()
                } else {
                    anim_scene_a.clone()
                };
                next.revision = anim_rev;
                next
            },
            |next| {
                replace_anim_state
                    .replace_scene(black_box(next))
                    .expect("animated replace_scene must succeed");
            },
            BatchSize::SmallInput,
        );
    });

    group.finish();
}

criterion_group!(benches, bench_markdown_stream, bench_scene2d);
criterion_main!(benches);
