//! A1 non-regression: `HeatmapData` must share an already-`Arc`'d values
//! buffer instead of copying it. `HeatmapChart::build()` used to deep-copy
//! the shared `Arc<[f64]>` grid via `to_vec()` on every build, defeating
//! the `z_arc()`/`with_shared_z()` zero-copy API; `values` is now
//! `Arc<[f64]>` and `new` accepts any owned buffer (`Vec` callers keep
//! working via `From<Vec<T>> for Arc<[T]>`).
//!
//! Lives in `tests/` (not the in-crate `heatmap_tests` module, which is
//! pre-existing dead code: its `cached_quads()` method references are
//! stale) so the pin compiles and runs against the public API only.

use std::sync::Arc;

use d3rs::shape::HeatmapData;

#[test]
fn heatmap_data_shares_arc_values_without_copying() {
    let z: Arc<[f64]> = Arc::from(vec![0.0, 1.0, 2.0, 3.0]);
    let data = HeatmapData::new(vec![0.0, 1.0], vec![0.0, 1.0], z.clone());

    // The buffer is shared, not copied: same allocation, refcount bumped.
    assert!(Arc::ptr_eq(&data.values, &z));
    assert_eq!(Arc::strong_count(&z), 2);

    // Control: owned `Vec` callers still work unchanged (source compat).
    let owned = HeatmapData::new(vec![0.0], vec![0.0], vec![9.0]);
    assert_eq!(owned.get(0, 0), Some(9.0));
}