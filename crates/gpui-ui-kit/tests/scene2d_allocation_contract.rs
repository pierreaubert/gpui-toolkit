//! Allocation contract for `Scene2DState::presented_scene` (bugs-20251215.md U6).
//!
//! `GameSurface`'s paint closure calls `presented_scene` on every frame, so
//! its allocation profile is a per-frame cost. Before the U6 fix, an idle
//! paint — no active animation, no pending removals — deep-cloned the whole
//! scene three times: the state snapshot clone, the helper's own scene
//! clone, and a per-node rebuild that re-cloned every node from the target
//! and threw the snapshot clone's nodes away. The animated path paid the
//! same triple clone on top of the motion work.
//!
//! Oracle: the counting allocator behind `gpui_profiler::AllocProbe`
//! (enabled for this crate's tests by the `global-allocator` feature on the
//! `gpui-profiler` dev-dependency) measures each phase against a baseline
//! of one hand-rolled `Scene2DScene::clone` of the same scene:
//!
//! * an idle paint must fit in ONE clone's worth of allocations;
//! * an animated paint (one moving node) must fit in TWO AND A HALF.
//!
//! Like `allocation_contracts.rs`, every check runs sequentially from a
//! single `#[test]` entry point because the probe counts process-wide;
//! phases report with non-panicking `contains` so one run surfaces both
//! measured violations.
#![cfg(test)]

use gpui_profiler::{AllocProbe, AllocationBudget};
use gpui_ui_kit::scene2d::{
    Scene2DBrush, Scene2DColor, Scene2DEasing, Scene2DNode, Scene2DNodeKind, Scene2DScene,
    Scene2DState, Scene2DTransform, Scene2DTransition, SceneRect,
};
use std::hint::black_box;

const NODE_COUNT: usize = 200;
const CLONE_ROUNDS: usize = 50;
// Same round count as the baseline so the per-phase budgets below are
// directly comparable to `baseline` without rescaling.
const ANIMATING_ROUNDS: usize = CLONE_ROUNDS;

fn build_scene() -> Scene2DScene {
    let mut scene = Scene2DScene::new(SceneRect::new(0.0, 0.0, 1000.0, 1000.0));
    for index in 0..NODE_COUNT {
        scene.nodes.push(Scene2DNode {
            id: format!("node-{index}"),
            hit_id: None,
            hit_bounds: None,
            clip: None,
            shadow: None,
            semantic: None,
            transform: Scene2DTransform::translation(0.0, 0.0),
            opacity: 1.0,
            transition: None,
            kind: Scene2DNodeKind::Rect {
                rect: SceneRect::new(0.0, 0.0, 10.0, 10.0),
                fill: Some(Scene2DBrush::solid(Scene2DColor::rgb(0.3, 0.6, 0.9))),
                stroke: None,
            },
        });
    }
    scene
}

#[test]
fn scene2d_presentation_allocation_contract() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        // Coverage instrumentation distorts the counting allocator.
        return;
    }

    let state = Scene2DState::new(build_scene()).unwrap();

    // Positive control: the idle scene presents every node and reports
    // itself inactive; if this call path were broken, every measurement
    // below would be vacuous.
    let (presented, active) = state.presented_scene();
    assert!(!active, "idle scene reported an active animation");
    assert_eq!(presented.nodes.len(), NODE_COUNT);

    let mut probe = AllocProbe::new();

    // Baseline: one hand-rolled deep clone of the same scene.
    probe.reset();
    for _ in 0..CLONE_ROUNDS {
        let clone = black_box(&presented).clone();
        black_box(clone);
    }
    let baseline = probe.sample("scene2d-one-scene-clone");

    // Phase 1 (U6 idle fast path): no animations, no removals — a paint
    // must not deep-clone the scene more than once.
    probe.reset();
    for _ in 0..CLONE_ROUNDS {
        let (frame, active) = state.presented_scene();
        black_box(frame);
        assert!(!active, "idle scene reported an active animation");
    }
    let idle = probe.sample("scene2d-idle-presented-scene");

    // Phase 2 (U6 animated path): one node carries a long-running
    // transition. The control assert proves the transition actually
    // started, so the loop below cannot silently measure idle frames.
    let mut target = presented;
    target.revision += 1;
    target.nodes[0].transition = Some(Scene2DTransition {
        duration_ms: 60_000,
        easing: Scene2DEasing::Linear,
        ..Default::default()
    });
    target.nodes[0].transform = Scene2DTransform::translation(20.0, 0.0);
    state.replace_scene(target).unwrap();
    let (_, active) = state.presented_scene();
    assert!(active, "the transition did not start");

    probe.reset();
    for _ in 0..ANIMATING_ROUNDS {
        let (frame, active) = state.presented_scene();
        black_box(frame);
        assert!(active, "the transition ended mid-measurement");
    }
    let animating = probe.sample("scene2d-animating-presented-scene");

    println!(
        "scene2d allocation contract: one scene clone = {} calls/{} bytes; \
         idle paint = {} calls ({}x baseline); animated paint = {} calls ({}x baseline)",
        baseline.count,
        baseline.bytes,
        idle.count,
        idle.count as f64 / baseline.count as f64,
        animating.count,
        animating.count as f64 / baseline.count as f64,
    );

    // Oracle: idle fits one clone pass; animated fits two (state snapshot
    // plus the animated rebuild) plus motion overhead. The buggy triple
    // clone violated both.
    let idle_budget = AllocationBudget::new(
        "scene2d-idle-presented-scene",
        baseline.count,
        baseline.bytes,
    );
    let animating_budget = AllocationBudget::new(
        "scene2d-animating-presented-scene",
        baseline.count * 5 / 2,
        baseline.bytes * 5 / 2,
    );
    let idle_ok = idle_budget.contains(idle);
    let animating_ok = animating_budget.contains(animating);
    assert!(
        idle_ok && animating_ok,
        "Scene2D presentation allocation contract violated; one scene clone = \
         {} calls/{} bytes, idle paint = {} calls/{} bytes (budget {}), \
         animated paint = {} calls/{} bytes (budget {})",
        baseline.count,
        baseline.bytes,
        idle.count,
        idle.bytes,
        idle_budget.max_count,
        animating.count,
        animating.bytes,
        animating_budget.max_count,
    );
}