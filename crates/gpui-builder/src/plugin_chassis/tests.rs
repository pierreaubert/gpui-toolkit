use super::chassis_layout::ChassisLayout;
use super::row_spec::RowSpec;
use super::types::HeaderSpec;
use super::types::KnobSlot;
use super::types::SectionSpec;
use crate::compat::KnobSize;

fn knob(id: &str, param_idx: usize, label: &str) -> KnobSlot {
    KnobSlot {
        id: id.to_string(),
        param_idx,
        label: label.to_string(),
        size: KnobSize::Sm,
        bipolar: false,
    }
}

fn section(id: &str, title: &str, min: f32, pref: f32, priority: f32) -> SectionSpec {
    SectionSpec {
        id: id.to_string(),
        eyebrow: "01".to_string(),
        title: title.to_string(),
        caption: None,
        rows: vec![],
        min_width: min,
        preferred_width: pref,
        priority,
    }
}

fn loudness_chassis() -> ChassisLayout {
    ChassisLayout::new(
        HeaderSpec {
            brand_mark: "SOTF · Module 07".to_string(),
            title: "Loudness".to_string(),
            subtitle: "Equal-Loudness Compensation".to_string(),
        },
        vec![
            section("reference", "Reference", 240.0, 280.0, 0.9),
            section("low", "Low", 220.0, 240.0, 0.8),
            section("mid", "Mid", 280.0, 360.0, 1.0), // primary — never collapses
            section("high", "High", 220.0, 240.0, 0.7),
            section("output", "Output", 220.0, 240.0, 0.6),
        ],
    )
}

#[test]
fn lookup_section_by_id() {
    let chassis = loudness_chassis();
    assert_eq!(chassis.section("mid").unwrap().title, "Mid");
    assert!(chassis.section("nonexistent").is_none());
}

#[test]
fn wide_chassis_all_visible() {
    let solved = loudness_chassis().solve(1500.0);
    assert!(solved.sections.iter().all(|s| s.visible));
    assert_eq!(solved.visible().count(), 5);
    // Total width must not exceed available.
    assert!(solved.total_width <= 1500.0 + 0.01);
}

#[test]
fn solve_into_reuses_retained_sections() {
    let chassis = loudness_chassis();
    let mut solved = chassis.solve(1500.0);
    let sections_ptr = solved.sections.as_ptr();

    chassis.solve_into(1000.0, &mut solved);

    assert_eq!(solved.sections.as_ptr(), sections_ptr);
    assert_eq!(solved.sections.len(), chassis.sections.len());
    assert_eq!(solved.visible().count(), 4);
}

#[test]
fn wide_chassis_uses_full_width() {
    let solved = loudness_chassis().solve(1500.0);
    // With plenty of room, every section gets at least its preferred width
    // and the leftover lands on the highest-priority section ("mid").
    let mid = solved.section("mid").unwrap();
    assert!(
        mid.width >= 360.0,
        "mid should reach at least preferred (360), got {}",
        mid.width
    );
    // The total should equal available (no wasted space).
    assert!((solved.total_width - 1500.0).abs() < 0.5);
}

#[test]
fn narrow_chassis_drops_lowest_priority() {
    // Sum of min widths = 240+220+280+220+220 = 1180.
    // At 1000 available, we must drop one section. Lowest priority is
    // "output" (0.6).
    let solved = loudness_chassis().solve(1000.0);
    assert!(!solved.section("output").unwrap().visible);
    assert!(solved.section("mid").unwrap().visible);
    assert!(solved.section("reference").unwrap().visible);
}

#[test]
fn very_narrow_drops_in_priority_order() {
    // Drop one at a time from lowest priority up.
    // priorities: mid 1.0, reference 0.9, low 0.8, high 0.7, output 0.6
    // 1180 → drop output (0.6) → 960
    // 960 → drop high (0.7) → 740
    // 740 → drop low (0.8) → 520
    // 520 → drop reference (0.9) → 280
    let solved = loudness_chassis().solve(300.0);
    assert!(solved.section("mid").unwrap().visible);
    assert!(!solved.section("reference").unwrap().visible);
    assert!(!solved.section("low").unwrap().visible);
    assert!(!solved.section("high").unwrap().visible);
    assert!(!solved.section("output").unwrap().visible);
}

#[test]
fn primary_section_never_dropped_even_if_too_narrow() {
    // Available width below mid's min_width (280). Mid (priority 1.0)
    // must remain visible — clipping is preferred over dropping a
    // never-collapse section.
    let solved = loudness_chassis().solve(100.0);
    assert!(solved.section("mid").unwrap().visible);
}

#[test]
fn protected_sections_are_clipped_without_being_dropped() {
    let chassis = ChassisLayout::new(
        HeaderSpec {
            brand_mark: String::new(),
            title: String::new(),
            subtitle: String::new(),
        },
        vec![
            section("primary-a", "Primary A", 200.0, 200.0, 1.0),
            section("primary-b", "Primary B", 280.0, 280.0, 1.0),
        ],
    );

    let solved = chassis.solve(100.0);
    assert!(solved.section("primary-a").unwrap().visible);
    assert!(solved.section("primary-b").unwrap().visible);
    assert!((solved.total_width - 100.0).abs() < 0.01);
}

#[test]
fn empty_chassis_solves_to_empty() {
    let chassis = ChassisLayout::new(
        HeaderSpec {
            brand_mark: String::new(),
            title: String::new(),
            subtitle: String::new(),
        },
        vec![],
    );
    let solved = chassis.solve(800.0);
    assert!(solved.sections.is_empty());
    assert_eq!(solved.total_width, 0.0);
}

#[test]
fn knob_row_holds_param_indices() {
    let row = RowSpec::KnobRow {
        id: "freq-gain".to_string(),
        knobs: vec![knob("freq", 0, "Frequency"), knob("gain", 1, "Gain")],
    };
    match row {
        RowSpec::KnobRow { knobs, .. } => {
            assert_eq!(knobs.len(), 2);
            assert_eq!(knobs[0].param_idx, 0);
            assert_eq!(knobs[1].param_idx, 1);
        }
        _ => panic!("expected KnobRow"),
    }
}

#[test]
fn row_id_accessor_works_for_each_variant() {
    assert_eq!(
        RowSpec::KnobRow {
            id: "kr".to_string(),
            knobs: vec![]
        }
        .id(),
        "kr"
    );
    assert_eq!(
        RowSpec::BandToggle {
            id: "bt".to_string(),
            label: "x".to_string(),
            has_toggle: true,
        }
        .id(),
        "bt"
    );
    assert_eq!(
        RowSpec::ReadoutTile {
            id: "rt".to_string(),
            label: "x".to_string(),
        }
        .id(),
        "rt"
    );
    assert_eq!(
        RowSpec::ToggleGroup {
            id: "tg".to_string(),
            label: "x".to_string(),
        }
        .id(),
        "tg"
    );
}

#[test]
fn total_width_never_exceeds_available() {
    let chassis = loudness_chassis();
    for w in [200.0, 400.0, 800.0, 1000.0, 1500.0, 2400.0_f32] {
        let solved = chassis.solve(w);
        // Total of visible widths must fit in available unless a
        // priority-1.0 section has been clipped (when w < mid's min_width).
        if w >= 280.0 {
            assert!(
                solved.total_width <= w + 0.5,
                "width={w}: total={} exceeded",
                solved.total_width
            );
        }
    }
}

#[test]
fn ties_drop_later_index_first() {
    // Two sections with the same priority — the later one should drop first.
    let chassis = ChassisLayout::new(
        HeaderSpec {
            brand_mark: String::new(),
            title: String::new(),
            subtitle: String::new(),
        },
        vec![
            section("a", "A", 200.0, 200.0, 0.5),
            section("b", "B", 200.0, 200.0, 1.0), // primary
            section("c", "C", 200.0, 200.0, 0.5),
        ],
    );
    // Total min = 600; available 400 forces one drop.
    let solved = chassis.solve(400.0);
    assert!(solved.section("a").unwrap().visible);
    assert!(solved.section("b").unwrap().visible);
    assert!(!solved.section("c").unwrap().visible);
}

#[test]
fn nan_priority_treated_as_never_collapse() {
    // NaN priority should be treated as 1.0 (never collapse).
    let chassis = ChassisLayout::new(
        HeaderSpec {
            brand_mark: String::new(),
            title: String::new(),
            subtitle: String::new(),
        },
        vec![
            section("a", "A", 200.0, 200.0, 0.5),
            section("b", "B", 200.0, 200.0, f32::NAN), // should behave like primary
        ],
    );
    // Total min = 400; available 300 forces a drop.
    let solved = chassis.solve(300.0);
    assert!(
        solved.section("b").unwrap().visible,
        "NaN priority section should remain visible"
    );
    assert!(
        !solved.section("a").unwrap().visible,
        "lower-priority section should be dropped"
    );
}

#[test]
fn clipped_total_width_never_exceeds_available() {
    // One protected section remains visible but its min_width exceeds available_width.
    let chassis = ChassisLayout::new(
        HeaderSpec {
            brand_mark: String::new(),
            title: String::new(),
            subtitle: String::new(),
        },
        vec![
            section("a", "A", 200.0, 200.0, 0.5), // collapsible
            section("b", "B", 280.0, 280.0, 1.0), // primary, never collapse
        ],
    );
    // Total min = 480; available 100 → a drops, b stays but min_sum > available.
    let solved = chassis.solve(100.0);
    assert!(!solved.section("a").unwrap().visible);
    assert!(solved.section("b").unwrap().visible);
    assert!(
        solved.total_width <= 100.0 + 0.01,
        "total_width={} exceeded available 100.0",
        solved.total_width
    );
    let sum: f32 = solved.visible().map(|s| s.width).sum();
    assert!(
        (sum - solved.total_width).abs() < 0.01,
        "total_width should equal sum of visible widths"
    );
}

#[test]
fn negative_and_nan_available_width_clamp_to_zero() {
    let chassis = loudness_chassis();
    for width in [-100.0_f32, -0.0, f32::NEG_INFINITY, f32::NAN] {
        let solved = chassis.solve(width);
        assert_eq!(solved.total_width, 0.0, "width={width}");
        assert!(solved.section("mid").unwrap().visible);
        assert!(!solved.section("output").unwrap().visible);
        for s in &solved.sections {
            assert!(
                s.width.is_finite() && s.width >= 0.0,
                "invalid section width {} for available_width={width}",
                s.width
            );
            assert_eq!(s.width, 0.0);
        }
    }
}

#[test]
fn chassis_scratch_buffers_are_trimmed_after_oversized_solve() {
    use super::chassis_layout::{MAX_CHASSIS_SCRATCH_CAPACITY, chassis_scratch_capacities};

    let section_count = MAX_CHASSIS_SCRATCH_CAPACITY + 512;
    let sections = (0..section_count)
        .map(|i| section(&format!("s{i}"), "S", 10.0, 20.0, 0.5))
        .collect();
    let chassis = ChassisLayout::new(
        HeaderSpec {
            brand_mark: String::new(),
            title: String::new(),
            subtitle: String::new(),
        },
        sections,
    );
    let solved = chassis.solve(500.0);
    assert_eq!(solved.sections.len(), section_count);

    let (vis_cap, width_cap, idx_cap) = chassis_scratch_capacities();
    assert!(vis_cap <= MAX_CHASSIS_SCRATCH_CAPACITY, "vis_cap={vis_cap}");
    assert!(
        width_cap <= MAX_CHASSIS_SCRATCH_CAPACITY,
        "width_cap={width_cap}"
    );
    assert!(idx_cap <= MAX_CHASSIS_SCRATCH_CAPACITY, "idx_cap={idx_cap}");
}
