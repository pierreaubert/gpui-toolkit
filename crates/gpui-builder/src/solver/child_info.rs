use super::types::ChildInfo;
use crate::types::{Axis, LayoutNode, LayoutPreferences, Sizing, sanitize_ratio};

fn fractional_bounds(min: f32, max: f32) -> (f32, f32) {
    let min = if min.is_finite() { min.max(0.0) } else { 0.0 };
    let max = if max.is_nan() || max.is_sign_negative() {
        0.0
    } else if max.is_infinite() {
        f32::MAX
    } else {
        max
    };

    (min, max.max(min))
}

pub(super) fn allocate_main_axis(
    children: &mut [ChildInfo],
    nodes: &[LayoutNode<'_>],
    available: f32,
    divider_size: f32,
    axis: Axis,
    prefs: &LayoutPreferences<'_>,
) {
    // Pass A: Allocate non-collapsible Fixed and Text children unconditionally.
    // Collapsible Fixed/Text children participate in collapse logic below.
    let mut unconditional_fixed = 0.0_f32;
    for child in children.iter_mut() {
        if child.user_collapsed {
            continue;
        }
        let node = &nodes[child.node_index];
        if node.collapsible() {
            continue;
        }
        match node.sizing() {
            Sizing::Fixed(size) => {
                child.allocated_size = size;
                unconditional_fixed += size;
            }
            Sizing::Text { min, .. } => {
                let size = child.computed_text_size.unwrap_or(min);
                child.allocated_size = size;
                unconditional_fixed += size;
            }
            _ => {}
        }
    }

    // Count initially visible children for divider space
    let initial_visible = children.iter().filter(|c| !c.user_collapsed).count();
    let initial_divider_space = if initial_visible > 1 {
        divider_size * (initial_visible - 1) as f32
    } else {
        0.0
    };

    let space_after_fixed = (available - unconditional_fixed - initial_divider_space).max(0.0);

    // Pass B: Sum minimums of all non-unconditional-fixed visible children
    // (collapsible Fixed/Text + Fractional + Flex)
    let total_minimums: f32 = children
        .iter()
        .filter(|c| {
            !c.user_collapsed
                && (nodes[c.node_index].collapsible()
                    || !matches!(
                        nodes[c.node_index].sizing(),
                        Sizing::Fixed(_) | Sizing::Text { .. }
                    ))
        })
        .map(|c| nodes[c.node_index].sizing().min_size())
        .sum();

    // Pass C: Priority-based collapse if minimums exceed remaining
    if total_minimums > space_after_fixed {
        let mut current_minimums = total_minimums;
        let mut current_space = space_after_fixed;
        let mut visible_count = initial_visible;
        while current_minimums > current_space {
            // Select the next lowest-priority candidate in place. Typical UI
            // sibling counts are small, and this avoids allocating/sorting an
            // index vector in the resize hot path.
            let Some(idx) = children
                .iter()
                .enumerate()
                .filter(|(_, child)| {
                    !child.user_collapsed
                        && !child.solver_collapsed
                        && nodes[child.node_index].collapsible()
                })
                .min_by(|(a_index, a), (b_index, b)| {
                    nodes[a.node_index]
                        .priority()
                        .partial_cmp(&nodes[b.node_index].priority())
                        .unwrap_or(std::cmp::Ordering::Equal)
                        // Equal priorities preserve declaration order by
                        // overflowing later siblings first.
                        .then_with(|| b_index.cmp(a_index))
                })
                .map(|(idx, _)| idx)
            else {
                break;
            };
            children[idx].solver_collapsed = true;
            current_minimums -= nodes[children[idx].node_index].sizing().min_size();
            if visible_count > 1 {
                current_space += divider_size;
            }
            visible_count = visible_count.saturating_sub(1);
        }
    }

    // Recompute available after collapse (divider count may have changed)
    let visible_after = children
        .iter()
        .filter(|c| !c.user_collapsed && !c.solver_collapsed)
        .count();
    let divider_space_after = if visible_after > 1 {
        divider_size * (visible_after - 1) as f32
    } else {
        0.0
    };
    let remaining = (available - unconditional_fixed - divider_space_after).max(0.0);

    // Pass D: Distribute remaining among visible collapsible-Fixed + Fractional + Flex
    distribute_remaining(children, nodes, remaining, axis, prefs);
}

/// Small inline bitset / vec tracker for iterative Flexbox-style freeze loops
/// (zero heap allocation for typical containers with <= 64 children).
struct FreezeMask {
    inline: u64,
    spill: Vec<bool>,
}

impl FreezeMask {
    fn new(len: usize) -> Self {
        Self {
            inline: 0,
            spill: if len > 64 { vec![false; len] } else { Vec::new() },
        }
    }

    #[inline]
    fn is_frozen(&self, idx: usize) -> bool {
        if idx < 64 {
            (self.inline >> idx) & 1 != 0
        } else {
            self.spill[idx]
        }
    }

    #[inline]
    fn freeze(&mut self, idx: usize) {
        if idx < 64 {
            self.inline |= 1u64 << idx;
        } else {
            self.spill[idx] = true;
        }
    }
}

pub(super) fn distribute_remaining(
    children: &mut [ChildInfo],
    nodes: &[LayoutNode<'_>],
    remaining: f32,
    axis: Axis,
    prefs: &LayoutPreferences<'_>,
) {
    // Collapsible Fixed/Text nodes that survived collapse get their fixed/measured size
    let mut used_by_fixed = 0.0_f32;
    for child in children.iter_mut() {
        if child.user_collapsed || child.solver_collapsed {
            continue;
        }
        let node = &nodes[child.node_index];
        if !node.collapsible() {
            continue;
        }
        match node.sizing() {
            Sizing::Fixed(size) => {
                child.allocated_size = size;
                used_by_fixed += size;
            }
            Sizing::Text { min, .. } => {
                let size = child.computed_text_size.unwrap_or(min);
                child.allocated_size = size;
                used_by_fixed += size;
            }
            _ => {}
        }
    }

    let distributable = (remaining - used_by_fixed).max(0.0);

    // Phase 1: Iterative freeze loop for Fractional children so clamped Fractional
    // min/max bounds subtract cleanly from remaining space without overflowing `distributable`.
    let mut frac_min_sum = 0.0_f32;
    let mut has_fractional = false;
    for child in children.iter() {
        if child.user_collapsed || child.solver_collapsed {
            continue;
        }
        if let Sizing::Fractional { min, max, .. } = nodes[child.node_index].sizing() {
            has_fractional = true;
            let (min_b, _) = fractional_bounds(min, max);
            frac_min_sum += min_b;
        }
    }

    let mut used_by_fractional = 0.0_f32;
    if has_fractional {
        if frac_min_sum > distributable && frac_min_sum > 0.0 {
            // Even minimums exceed distributable space: scale minimums proportionally.
            for child in children.iter_mut() {
                if child.user_collapsed || child.solver_collapsed {
                    continue;
                }
                if let Sizing::Fractional { min, max, .. } = nodes[child.node_index].sizing() {
                    let (min_b, _) = fractional_bounds(min, max);
                    let alloc = distributable * (min_b / frac_min_sum);
                    child.allocated_size = alloc;
                    used_by_fractional += alloc;
                }
            }
        } else {
            let mut frozen = FreezeMask::new(children.len());
            let mut frac_pool = distributable;
            loop {
                let mut unfrozen_ratio = 0.0_f32;
                let mut unfrozen_count = 0usize;
                for (idx, child) in children.iter().enumerate() {
                    if child.user_collapsed || child.solver_collapsed || frozen.is_frozen(idx) {
                        continue;
                    }
                    let node = &nodes[child.node_index];
                    if let Sizing::Fractional { initial, .. } = node.sizing() {
                        let ratio =
                            sanitize_ratio(prefs.ratio_for(node.id(), axis).unwrap_or(initial));
                        unfrozen_ratio += ratio;
                        unfrozen_count += 1;
                    }
                }
                if unfrozen_count == 0 {
                    break;
                }
                let unfrozen_desired = unfrozen_ratio * distributable;
                let mut any_clamped = false;
                for (idx, child) in children.iter_mut().enumerate() {
                    if child.user_collapsed || child.solver_collapsed || frozen.is_frozen(idx) {
                        continue;
                    }
                    let node = &nodes[child.node_index];
                    if let Sizing::Fractional { initial, min, max } = node.sizing() {
                        let ratio =
                            sanitize_ratio(prefs.ratio_for(node.id(), axis).unwrap_or(initial));
                        let (min_b, max_b) = fractional_bounds(min, max);
                        let raw = if unfrozen_desired > frac_pool && unfrozen_ratio > 0.0 {
                            frac_pool * (ratio / unfrozen_ratio)
                        } else {
                            ratio * distributable
                        };
                        if raw < min_b {
                            child.allocated_size = min_b;
                            frozen.freeze(idx);
                            frac_pool = (frac_pool - min_b).max(0.0);
                            used_by_fractional += min_b;
                            any_clamped = true;
                        } else if raw > max_b {
                            child.allocated_size = max_b;
                            frozen.freeze(idx);
                            frac_pool = (frac_pool - max_b).max(0.0);
                            used_by_fractional += max_b;
                            any_clamped = true;
                        }
                    }
                }
                if !any_clamped {
                    for (idx, child) in children.iter_mut().enumerate() {
                        if child.user_collapsed || child.solver_collapsed || frozen.is_frozen(idx) {
                            continue;
                        }
                        let node = &nodes[child.node_index];
                        if let Sizing::Fractional { initial, .. } = node.sizing() {
                            let ratio =
                                sanitize_ratio(prefs.ratio_for(node.id(), axis).unwrap_or(initial));
                            let alloc = if unfrozen_desired > frac_pool && unfrozen_ratio > 0.0 {
                                frac_pool * (ratio / unfrozen_ratio)
                            } else {
                                ratio * distributable
                            };
                            child.allocated_size = alloc;
                            used_by_fractional += alloc;
                        }
                    }
                    break;
                }
            }
        }
    }

    // Phase 2: CSS-Flexbox-style iterative freeze loop for Flex children so Flex items
    // never violate `min` when `flex_remaining >= sum(flex_mins)`.
    let flex_remaining = (distributable - used_by_fractional).max(0.0);
    let mut flex_min_sum = 0.0_f32;
    let mut has_flex = false;
    for child in children.iter() {
        if child.user_collapsed || child.solver_collapsed {
            continue;
        }
        if let Sizing::Flex { min, .. } = nodes[child.node_index].sizing() {
            has_flex = true;
            let min_clean = if min.is_finite() { min.max(0.0) } else { 0.0 };
            flex_min_sum += min_clean;
        }
    }

    if !has_flex {
        return;
    }

    if flex_min_sum >= flex_remaining {
        for child in children.iter_mut() {
            if child.user_collapsed || child.solver_collapsed {
                continue;
            }
            if let Sizing::Flex { min, .. } = nodes[child.node_index].sizing() {
                let min_clean = if min.is_finite() { min.max(0.0) } else { 0.0 };
                child.allocated_size = if flex_min_sum > 0.0 {
                    flex_remaining * (min_clean / flex_min_sum)
                } else {
                    0.0
                };
            }
        }
        return;
    }

    let mut frozen = FreezeMask::new(children.len());
    let mut flex_pool = flex_remaining;

    // Zero-weight or non-finite-weight Flex items freeze immediately at their `min`.
    for (idx, child) in children.iter_mut().enumerate() {
        if child.user_collapsed || child.solver_collapsed {
            continue;
        }
        if let Sizing::Flex { min, weight } = nodes[child.node_index].sizing() {
            let min_clean = if min.is_finite() { min.max(0.0) } else { 0.0 };
            if !weight.is_finite() || weight <= 0.0 {
                child.allocated_size = min_clean;
                frozen.freeze(idx);
                flex_pool = (flex_pool - min_clean).max(0.0);
            }
        }
    }

    loop {
        let mut unfrozen_weight = 0.0_f32;
        let mut unfrozen_count = 0usize;
        for (idx, child) in children.iter().enumerate() {
            if child.user_collapsed || child.solver_collapsed || frozen.is_frozen(idx) {
                continue;
            }
            if let Sizing::Flex { weight, .. } = nodes[child.node_index].sizing() {
                unfrozen_weight += weight;
                unfrozen_count += 1;
            }
        }
        if unfrozen_count == 0 || unfrozen_weight <= 0.0 {
            break;
        }

        let mut any_clamped = false;
        for (idx, child) in children.iter_mut().enumerate() {
            if child.user_collapsed || child.solver_collapsed || frozen.is_frozen(idx) {
                continue;
            }
            if let Sizing::Flex { min, weight } = nodes[child.node_index].sizing() {
                let min_clean = if min.is_finite() { min.max(0.0) } else { 0.0 };
                let tentative = flex_pool * (weight / unfrozen_weight);
                if tentative < min_clean {
                    child.allocated_size = min_clean;
                    frozen.freeze(idx);
                    flex_pool = (flex_pool - min_clean).max(0.0);
                    any_clamped = true;
                }
            }
        }

        if !any_clamped {
            for (idx, child) in children.iter_mut().enumerate() {
                if child.user_collapsed || child.solver_collapsed || frozen.is_frozen(idx) {
                    continue;
                }
                if let Sizing::Flex { weight, .. } = nodes[child.node_index].sizing() {
                    child.allocated_size = flex_pool * (weight / unfrozen_weight);
                }
            }
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SlotNode;

    fn fixed(id: &str, size: f32) -> LayoutNode<'_> {
        LayoutNode::slot(id, Sizing::Fixed(size))
    }

    fn flex_slot(id: &str, min: f32, weight: f32) -> LayoutNode<'_> {
        LayoutNode::slot(id, Sizing::Flex { min, weight })
    }

    fn fractional_slot(id: &str, initial: f32, min: f32, max: f32) -> LayoutNode<'_> {
        LayoutNode::slot(id, Sizing::Fractional { initial, min, max })
    }

    fn collapsible_fixed(id: &str, size: f32, priority: f32) -> LayoutNode<'_> {
        LayoutNode::Slot(SlotNode {
            id,
            sizing: Sizing::Fixed(size),
            priority,
            collapsible: true,
            display_tiers: &[],
            collapse_label: None,
        })
    }

    fn infos(count: usize) -> Vec<ChildInfo> {
        (0..count)
            .map(|node_index| ChildInfo {
                node_index,
                user_collapsed: false,
                solver_collapsed: false,
                allocated_size: 0.0,
                computed_text_size: None,
            })
            .collect()
    }

    #[test]
    fn fixed_children_keep_exact_size_and_flex_takes_rest() {
        let nodes = [fixed("a", 20.0), flex_slot("b", 0.0, 1.0)];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        allocate_main_axis(&mut children, &nodes, 100.0, 0.0, Axis::Horizontal, &prefs);
        assert!(!children[0].solver_collapsed);
        assert!(!children[1].solver_collapsed);
        assert_eq!(children[0].allocated_size, 20.0);
        assert_eq!(children[1].allocated_size, 80.0);
    }

    #[test]
    fn lowest_priority_collapses_first() {
        let nodes = [
            collapsible_fixed("low", 60.0, 0.1),
            collapsible_fixed("high", 60.0, 0.9),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        allocate_main_axis(&mut children, &nodes, 100.0, 0.0, Axis::Horizontal, &prefs);
        assert!(children[0].solver_collapsed);
        assert!(!children[1].solver_collapsed);
        assert_eq!(children[1].allocated_size, 60.0);
    }

    #[test]
    fn equal_priority_collapses_later_siblings_first() {
        let nodes = [
            collapsible_fixed("a", 60.0, 0.5),
            collapsible_fixed("b", 60.0, 0.5),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        allocate_main_axis(&mut children, &nodes, 100.0, 0.0, Axis::Horizontal, &prefs);
        assert!(!children[0].solver_collapsed);
        assert!(children[1].solver_collapsed);
        assert_eq!(children[0].allocated_size, 60.0);
    }

    #[test]
    fn divider_space_is_reclaimed_after_collapse() {
        let nodes = [collapsible_fixed("a", 60.0, 0.1), fixed("b", 30.0)];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        // 80 - 30 fixed - 10 divider leaves 40 < 60 minimum, so "a" collapses
        // and the divider disappears with it.
        allocate_main_axis(&mut children, &nodes, 80.0, 10.0, Axis::Horizontal, &prefs);
        assert!(children[0].solver_collapsed);
        assert_eq!(children[1].allocated_size, 30.0);
    }

    #[test]
    fn user_collapsed_children_are_skipped() {
        let nodes = [fixed("a", 20.0), flex_slot("b", 0.0, 1.0)];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        children[0].user_collapsed = true;
        allocate_main_axis(&mut children, &nodes, 100.0, 0.0, Axis::Horizontal, &prefs);
        assert_eq!(children[1].allocated_size, 100.0);
    }

    #[test]
    fn distribute_remaining_scales_fractional_demand_over_full() {
        let nodes = [
            fractional_slot("a", 0.8, 0.0, f32::MAX),
            fractional_slot("b", 0.8, 0.0, f32::MAX),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        distribute_remaining(&mut children, &nodes, 100.0, Axis::Horizontal, &prefs);
        assert_eq!(children[0].allocated_size, 50.0);
        assert_eq!(children[1].allocated_size, 50.0);
    }

    #[test]
    fn distribute_remaining_splits_flex_by_weight() {
        let nodes = [flex_slot("a", 0.0, 1.0), flex_slot("b", 0.0, 3.0)];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        distribute_remaining(&mut children, &nodes, 100.0, Axis::Horizontal, &prefs);
        assert_eq!(children[0].allocated_size, 25.0);
        assert_eq!(children[1].allocated_size, 75.0);
    }

    #[test]
    fn distribute_remaining_applies_ratio_override_from_prefs() {
        let nodes = [fractional_slot("a", 0.5, 0.0, f32::MAX)];
        let mut prefs = LayoutPreferences::default();
        prefs.set_ratio("a", Axis::Horizontal, 0.25);
        let mut children = infos(1);
        distribute_remaining(&mut children, &nodes, 100.0, Axis::Horizontal, &prefs);
        assert_eq!(children[0].allocated_size, 25.0);
    }

    #[test]
    fn distribute_remaining_respects_fractional_min_clamp() {
        let nodes = [fractional_slot("a", 0.1, 40.0, f32::MAX)];
        let prefs = LayoutPreferences::default();
        let mut children = infos(1);
        distribute_remaining(&mut children, &nodes, 100.0, Axis::Horizontal, &prefs);
        assert_eq!(children[0].allocated_size, 40.0);
    }

    #[test]
    fn flex_freeze_loop_never_violates_min_when_space_permits() {
        // Previously, two-pass scaling gave "a" 50*(100/125) = 40.0 < min=50.0!
        let nodes = [
            flex_slot("a", 50.0, 1.0),
            flex_slot("b", 0.0, 3.0),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        distribute_remaining(&mut children, &nodes, 100.0, Axis::Horizontal, &prefs);
        assert!(
            (children[0].allocated_size - 50.0).abs() < 1e-5,
            "got {}",
            children[0].allocated_size
        );
        assert!(
            (children[1].allocated_size - 50.0).abs() < 1e-5,
            "got {}",
            children[1].allocated_size
        );

        // Cascading multi-step freeze: a freezes at 60, leaving 40 for b (w=1, min=25) + c (w=3, min=0);
        // then b's tentative 10 < 25 freezes b at 25, leaving 15 for c!
        let nodes3 = [
            flex_slot("a", 60.0, 1.0),
            flex_slot("b", 25.0, 1.0),
            flex_slot("c", 0.0, 3.0),
        ];
        let mut children3 = infos(3);
        distribute_remaining(&mut children3, &nodes3, 100.0, Axis::Horizontal, &prefs);
        assert!((children3[0].allocated_size - 60.0).abs() < 1e-5);
        assert!((children3[1].allocated_size - 25.0).abs() < 1e-5);
        assert!((children3[2].allocated_size - 15.0).abs() < 1e-5);
    }

    #[test]
    fn clamped_fractional_minimum_subtracts_cleanly_without_overflow() {
        // "a" clamps at min=60; "b" (0.9) must get the remaining 40 instead of overflowing to 90.
        let nodes = [
            fractional_slot("a", 0.1, 60.0, f32::MAX),
            fractional_slot("b", 0.9, 0.0, f32::MAX),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        distribute_remaining(&mut children, &nodes, 100.0, Axis::Horizontal, &prefs);
        assert!((children[0].allocated_size - 60.0).abs() < 1e-5);
        assert!((children[1].allocated_size - 40.0).abs() < 1e-5);
    }
}
