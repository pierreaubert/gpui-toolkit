use gpui_builder::{Axis, ContainerNode, LayoutNode, LayoutPreferences, Sizing, SlotNode, solve};

fn ref_fractional_rescan(specs: &[(f32, f32, f32)], distributable: f32) -> Vec<f32> {
    fn sanitize_ratio(r: f32) -> f32 {
        if r.is_finite() && r > 0.0 { r } else { 0.0 }
    }
    fn frac_bounds(min: f32, max: f32) -> (f32, f32) {
        let min_b = if min.is_finite() { min.max(0.0) } else { 0.0 };
        let max_b = if max.is_finite() {
            max.max(min_b)
        } else if max.is_sign_negative() {
            min_b
        } else {
            f32::MAX
        };
        (min_b, max_b)
    }

    let n = specs.len();
    let mut allocs = vec![0.0_f32; n];
    let mut frac_min_sum = 0.0_f32;
    let mut participants = Vec::with_capacity(n);
    for (idx, &(raw_r, min, max)) in specs.iter().enumerate() {
        let (min_b, max_b) = frac_bounds(min, max);
        frac_min_sum += min_b;
        participants.push((idx, sanitize_ratio(raw_r), min_b, max_b, false));
    }

    if frac_min_sum > distributable && frac_min_sum > 0.0 {
        for &(idx, _, min_b, _, _) in &participants {
            allocs[idx] = distributable * (min_b / frac_min_sum);
        }
        return allocs;
    }

    let mut frac_pool = distributable;
    loop {
        let mut unfrozen_ratio = 0.0_f32;
        let mut unfrozen_count = 0usize;
        for &(_, r, _, _, frozen) in &participants {
            if !frozen {
                unfrozen_ratio += r;
                unfrozen_count += 1;
            }
        }
        if unfrozen_count == 0 {
            break;
        }
        let round_pool = frac_pool;
        let unfrozen_desired = unfrozen_ratio * distributable;
        let scale_to_pool = unfrozen_desired > round_pool && unfrozen_ratio > 0.0;
        let mut min_clamped = false;
        for p in &mut participants {
            if p.4 {
                continue;
            }
            let raw = if scale_to_pool {
                round_pool * (p.1 / unfrozen_ratio)
            } else {
                p.1 * distributable
            };
            if raw < p.2 {
                allocs[p.0] = p.2;
                p.4 = true;
                frac_pool = (frac_pool - p.2).max(0.0);
                min_clamped = true;
            }
        }
        if min_clamped {
            continue;
        }
        let mut max_clamped = false;
        for p in &mut participants {
            if p.4 {
                continue;
            }
            let raw = if scale_to_pool {
                round_pool * (p.1 / unfrozen_ratio)
            } else {
                p.1 * distributable
            };
            if raw > p.3 {
                allocs[p.0] = p.3;
                p.4 = true;
                frac_pool = (frac_pool - p.3).max(0.0);
                max_clamped = true;
            }
        }
        if !max_clamped {
            for &(idx, r, _, _, frozen) in &participants {
                if !frozen {
                    allocs[idx] = if scale_to_pool {
                        frac_pool * (r / unfrozen_ratio)
                    } else {
                        r * distributable
                    };
                }
            }
            break;
        }
    }
    allocs
}

fn solve_fractional_specs(specs: &[(f32, f32, f32)], distributable: f32) -> Vec<f32> {
    let ids: Vec<String> = (0..specs.len()).map(|i| format!("c{i}")).collect();
    let children: Vec<LayoutNode<'_>> = specs
        .iter()
        .zip(&ids)
        .map(|(&(initial, min, max), id)| {
            LayoutNode::Slot(SlotNode {
                id,
                sizing: Sizing::Fractional { initial, min, max },
                priority: 1.0,
                collapsible: false,
                display_tiers: &[],
                collapse_label: None,
            })
        })
        .collect();
    let root = LayoutNode::Container(ContainerNode {
        id: "root",
        axis: Axis::Horizontal,
        auto_axis: None,
        sizing: Sizing::flex(0.0),
        children: &children,
        divider_size: 0.0,
    });
    let solved = solve(&root, distributable, 100.0, &LayoutPreferences::default());
    ids.iter().map(|id| solved.find(id).unwrap().width).collect()
}

#[test]
fn wide_fractional_sorted_does_not_overallocate_when_min_clamp_lowers_k() {
    // 64 min-clamped items (ratio=0.01, min=1.0, max=100.0) followed by 1 item
    // (ratio=1.0, min=0.0, max=40.0) with distributable=82.0.
    // Initial k = 82.0 / 1.64 = 50.0 > max_thresh(40.0), but after the 64 min items
    // freeze (consuming 64.0 of the 82.0 pool), remaining pool is 18.0 (< 40.0).
    let mut specs = vec![(0.01_f32, 1.0_f32, 100.0_f32); 64];
    specs.push((1.0_f32, 0.0_f32, 40.0_f32));

    let distributable = 82.0_f32;
    let actual = solve_fractional_specs(&specs, distributable);
    let expected = ref_fractional_rescan(&specs, distributable);

    let total: f32 = actual.iter().sum();
    assert!(
        total <= distributable + 1e-3,
        "wide fractional path overallocated: total={total} > distributable={distributable}"
    );
    for (i, (&got, &want)) in actual.iter().zip(&expected).enumerate() {
        assert!(
            (got - want).abs() < 1e-3,
            "child {i} mismatch: got={got}, expected={want}"
        );
    }
}

#[test]
fn wide_fractional_sorted_updates_k_when_scale_to_pool_flips_mid_round() {
    // Total ratio = 0.864 <= 1.0, so scale_to_pool starts false (k = 100.0).
    // The 64 min-clamped items consume 96.0 of the 100.0 pool, flipping
    // scale_to_pool to true with remaining pool 4.0. Item 64 (max=50.0, ratio=0.8)
    // has max_thresh = 62.5 < 100.0 and must NOT be clamped to 50.0.
    let mut specs = vec![(0.001_f32, 1.5_f32, 100.0_f32); 64];
    specs.push((0.8_f32, 0.0_f32, 50.0_f32));

    let distributable = 100.0_f32;
    let actual = solve_fractional_specs(&specs, distributable);
    let expected = ref_fractional_rescan(&specs, distributable);

    let total: f32 = actual.iter().sum();
    assert!(
        total <= distributable + 1e-3,
        "wide fractional path overallocated: total={total} > distributable={distributable}"
    );
    for (i, (&got, &want)) in actual.iter().zip(&expected).enumerate() {
        assert!(
            (got - want).abs() < 1e-3,
            "child {i} mismatch: got={got}, expected={want}"
        );
    }
}

#[test]
fn wide_fractional_sorted_matches_rescan_across_mixed_randomized_cases() {
    struct XorShift64(u64);
    impl XorShift64 {
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn next_usize(&mut self, bound: usize) -> usize {
            (self.next_u64() % (bound as u64)) as usize
        }
        fn next_f32(&mut self) -> f32 {
            ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
        }
    }

    let mut rng = XorShift64(0xdead_beef_cafe_1234);
    for case in 0..64 {
        let n = 65 + rng.next_usize(136);
        let mut specs = Vec::with_capacity(n);
        for _ in 0..n {
            let ratio = match rng.next_usize(8) {
                0 => 0.0,
                1 => -0.05,
                2 => f32::NAN,
                3 => 0.001 + rng.next_f32() * 0.05,
                _ => 0.0005 + rng.next_f32() * 0.02,
            };
            let min = if rng.next_usize(3) == 0 {
                0.0
            } else {
                rng.next_f32() * 20.0
            };
            let max = if rng.next_usize(3) == 0 {
                f32::INFINITY
            } else {
                min + rng.next_f32() * 80.0
            };
            specs.push((ratio, min, max));
        }
        let distributable = match case % 4 {
            0 => 0.0,
            1 => 500.0 + rng.next_f32() * 1500.0,
            2 => 2000.0 + rng.next_f32() * 5000.0,
            _ => 20_000.0,
        };

        let actual = solve_fractional_specs(&specs, distributable);
        let expected = ref_fractional_rescan(&specs, distributable);
        for (i, (&got, &want)) in actual.iter().zip(&expected).enumerate() {
            assert!(
                (got - want).abs() < 1e-2,
                "case {case} (n={n}, distributable={distributable}) child {i} mismatch: got={got}, expected={want}"
            );
        }
    }
}
