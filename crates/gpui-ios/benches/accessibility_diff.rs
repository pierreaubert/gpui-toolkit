use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use gpui_ios::accessibility::{
    AccessibilityDiffScratch, IosAccessibilityFrame, IosAccessibilityNode, IosAccessibilityRole,
    IosAccessibilitySnapshot, compute_accessibility_diff, compute_accessibility_diff_into,
};
use std::hint::black_box;

fn frame_for_index(i: usize) -> IosAccessibilityFrame {
    IosAccessibilityFrame {
        x: (i % 10) as f32 * 44.0,
        y: (i / 10) as f32 * 44.0,
        width: 44.0,
        height: 44.0,
    }
}

fn snapshot_with_nodes(count: usize) -> IosAccessibilityNode {
    let mut root = IosAccessibilityNode::new("root", IosAccessibilityRole::Container);
    for i in 0..count {
        let id = format!("node-{i}");
        let node = IosAccessibilityNode::new(id, IosAccessibilityRole::Button)
            .label(format!("Button {i}"))
            .frame(frame_for_index(i));
        root = root.child(node);
    }
    root
}

fn apply_churn(root: &mut IosAccessibilityNode, churn_percent: usize) {
    if churn_percent == 0 {
        return;
    }
    let total = root.children.len();
    let churn_count = (total * churn_percent).div_ceil(100).max(1);
    for i in 0..churn_count {
        let idx = i % total;
        let child = &mut root.children[idx];
        child.label = Some(format!("Button {idx} updated"));
    }
}

/// Cold diffing: every iteration receives fresh `IosAccessibilitySnapshot`
/// instances with unpopulated `OnceLock` (`flattened_cache` and `id_index_cache`)
/// caches, measuring the real per-frame cost when new snapshots arrive.
fn bench_diff_cold(c: &mut Criterion) {
    let mut group = c.benchmark_group("accessibility_diff_cold");

    for &size in &[100usize, 1_000, 5_000] {
        let batch_size = if size >= 1_000 {
            BatchSize::LargeInput
        } else {
            BatchSize::SmallInput
        };
        for &churn in &[0usize, 1, 5] {
            let prev_root = snapshot_with_nodes(size);
            let mut next_root = prev_root.clone();
            apply_churn(&mut next_root, churn);

            group.bench_function(format!("size_{size}_churn_{churn}_pct"), |b| {
                b.iter_batched(
                    || {
                        (
                            IosAccessibilitySnapshot::new(prev_root.clone()),
                            IosAccessibilitySnapshot::new(next_root.clone()),
                        )
                    },
                    |(prev, next)| {
                        let diff =
                            compute_accessibility_diff(Some(black_box(&prev)), black_box(&next));
                        black_box((
                            diff.unchanged.len(),
                            diff.changed.len(),
                            diff.added.len(),
                            diff.removed.len(),
                            diff.order_changed,
                        ))
                    },
                    batch_size,
                );
            });

            let mut scratch = AccessibilityDiffScratch::default();
            group.bench_function(format!("size_{size}_churn_{churn}_pct_reuse"), |b| {
                b.iter_batched(
                    || {
                        (
                            IosAccessibilitySnapshot::new(prev_root.clone()),
                            IosAccessibilitySnapshot::new(next_root.clone()),
                        )
                    },
                    |(prev, next)| {
                        compute_accessibility_diff_into(
                            Some(black_box(&prev)),
                            black_box(&next),
                            &mut scratch,
                        );
                        black_box((
                            scratch.unchanged_indices().len(),
                            scratch.changed_indices().len(),
                            scratch.added_indices().len(),
                            scratch.removed_indices().len(),
                            scratch.order_changed,
                        ))
                    },
                    batch_size,
                );
            });
        }
    }

    group.finish();
}

/// Warm diffing: `OnceLock` flatten and ID-index caches are pre-populated once
/// before timing, isolating pure snapshot comparison and scratch reuse cost.
/// Keeps the canonical `"accessibility_diff"` group name for baseline parity.
fn bench_diff_warm(c: &mut Criterion) {
    let mut group = c.benchmark_group("accessibility_diff");

    for &size in &[100usize, 1_000, 5_000] {
        for &churn in &[0usize, 1, 5] {
            let prev_root = snapshot_with_nodes(size);
            let mut next_root = prev_root.clone();
            apply_churn(&mut next_root, churn);

            let prev = IosAccessibilitySnapshot::new(prev_root);
            let next = IosAccessibilitySnapshot::new(next_root);
            // Explicitly warm both snapshots' `OnceLock` caches for the warm group.
            let mut scratch = AccessibilityDiffScratch::default();
            compute_accessibility_diff_into(Some(&prev), &next, &mut scratch);

            group.bench_function(format!("size_{size}_churn_{churn}_pct"), |b| {
                b.iter(|| compute_accessibility_diff(Some(black_box(&prev)), black_box(&next)));
            });
            group.bench_function(format!("size_{size}_churn_{churn}_pct_reuse"), |b| {
                b.iter(|| {
                    compute_accessibility_diff_into(
                        Some(black_box(&prev)),
                        black_box(&next),
                        &mut scratch,
                    );
                    black_box((
                        scratch.unchanged_indices().len(),
                        scratch.changed_indices().len(),
                        scratch.added_indices().len(),
                        scratch.removed_indices().len(),
                        scratch.order_changed,
                    ))
                });
            });
        }
    }

    group.finish();
}

criterion_group!(benches, bench_diff_cold, bench_diff_warm);
criterion_main!(benches);
