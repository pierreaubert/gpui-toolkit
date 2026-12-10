//! Steady-state allocation contract for force simulation ticks.
//!
//! The probe is process-global, so this file holds exactly one test and
//! CI runs it serially. A warmed tick rebuilds the many-body quadtree,
//! which allocates O(n) tree storage per tick; the contract pins that
//! traffic to a bounded budget so a per-tick regression (an extra node
//! clone, a retained buffer growing per tick) fails instead of landing
//! silently.

#![cfg(feature = "profiler")]

use d3rs::force::{ForceManyBody, Simulation, SimulationNode};
use gpui_profiler::{AllocProbe, AllocationBudget};
use std::hint::black_box;

const NODES: usize = 1_000;
const MEASURED_TICKS: usize = 50;

#[test]
fn warmed_force_ticks_stay_within_bounded_allocation_budget() {
    if std::env::var_os("CARGO_LLVM_COV").is_some() {
        return; // Coverage instrumentation allocates inside measured work.
    }
    let nodes: Vec<_> = (0..NODES)
        .map(|i| {
            let a = i as f64 * 2.399963; // golden-angle spiral
            let r = 10.0 * (i as f64).sqrt();
            SimulationNode::new(i, r * a.cos(), r * a.sin())
        })
        .collect();
    let mut sim = Simulation::new(nodes).force(Box::new(ForceManyBody::new()));
    for _ in 0..10 {
        sim.tick();
    }

    let mut probe = AllocProbe::new();
    probe.reset();
    for _ in 0..MEASURED_TICKS {
        sim.tick();
    }
    let sample = probe.sample("force-tick-50x1000");
    black_box(sample);
    eprintln!(
        "force-tick-50x1000 measured: count={} bytes={}",
        sample.count, sample.bytes
    );
    AllocationBudget::new("force-tick-50x1000", BUDGET_COUNT, BUDGET_BYTES).assert_contains(sample);
}

// Measured on this fixture: 26,625 allocations / 5,964,000 bytes for 50
// ticks (quadtree rebuild dominates). Budget is measured traffic + ~50%
// headroom for allocator and platform variance; a per-tick regression
// (extra node clones, retained growth) blows past it immediately.
const BUDGET_COUNT: usize = 40_000;
const BUDGET_BYTES: usize = 9_000_000;
