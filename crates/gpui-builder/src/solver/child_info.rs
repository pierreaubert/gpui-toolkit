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

/// Pre-resolved metadata for one visible fractional child in the freeze loop.
///
/// Resolving `prefs.ratio_for` and `fractional_bounds` once up front turns
/// O(F^2) per-round `HashMap` lookups into O(F) and keeps freeze flags in a
/// contiguous flat slice.
#[derive(Clone, Copy, Default)]
struct FractionalParticipant {
    child_idx: usize,
    ratio: f32,
    min_b: f32,
    max_b: f32,
    frozen: bool,
}

/// Inline storage for fractional participants (zero heap allocation for
/// typical containers with <= 64 fractional children), spilling to a Vec only
/// for wide containers.
struct FractionalList {
    inline: [FractionalParticipant; 64],
    len: usize,
    spill: Vec<FractionalParticipant>,
}

impl FractionalList {
    fn new() -> Self {
        Self {
            inline: [FractionalParticipant::default(); 64],
            len: 0,
            spill: Vec::new(),
        }
    }

    fn push(&mut self, item: FractionalParticipant) {
        if self.spill.is_empty() && self.len < 64 {
            self.inline[self.len] = item;
        } else {
            if self.spill.is_empty() {
                self.spill.extend_from_slice(&self.inline[..self.len]);
            }
            self.spill.push(item);
        }
        self.len += 1;
    }

    fn as_mut_slice(&mut self) -> &mut [FractionalParticipant] {
        if self.spill.is_empty() {
            &mut self.inline[..self.len]
        } else {
            &mut self.spill
        }
    }
}

/// Candidate-index storage with the same contract as `FreezeMask`:
/// inline for typical containers (<= 64 entries, zero heap allocation
/// in the steady-state resize path), spilling to a Vec only for wide
/// containers.
struct IndexList {
    inline: [usize; 64],
    len: usize,
    spill: Vec<usize>,
}

impl IndexList {
    fn new() -> Self {
        Self {
            inline: [0; 64],
            len: 0,
            spill: Vec::new(),
        }
    }

    fn push(&mut self, idx: usize) {
        if self.spill.is_empty() && self.len < 64 {
            self.inline[self.len] = idx;
        } else {
            if self.spill.is_empty() {
                self.spill.extend_from_slice(&self.inline[..self.len]);
            }
            self.spill.push(idx);
        }
        self.len += 1;
    }

    fn as_slice(&self) -> &[usize] {
        if self.spill.is_empty() {
            &self.inline[..self.len]
        } else {
            &self.spill
        }
    }

    fn as_mut_slice(&mut self) -> &mut [usize] {
        if self.spill.is_empty() {
            &mut self.inline[..self.len]
        } else {
            &mut self.spill
        }
    }
}

fn child_min_size(child: &ChildInfo, node: &LayoutNode<'_>) -> f32 {
    match node.sizing() {
        Sizing::Text { min, .. } => child.computed_text_size.unwrap_or(min),
        sizing => sizing.min_size(),
    }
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

    let unclamped_space = available - unconditional_fixed - initial_divider_space;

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
        .map(|c| child_min_size(c, &nodes[c.node_index]))
        .sum();

    // Pass C: Priority-based collapse if minimums exceed remaining.
    // Keep `current_space` unclamped during collapse so an initial deficit
    // (`unconditional_fixed + initial_divider_space > available`) is not
    // masked by `.max(0.0)` when reclaimed dividers are added back.
    if total_minimums > unclamped_space {
        // Order candidates once by the collapse key (priority ascending,
        // later siblings first on ties). Priorities do not change while
        // collapsing, so one sort yields the identical sequence that
        // repeatedly rescanning for the minimum produced, in O(s log s)
        // instead of O(s) per collapsed child.
        let mut candidates = IndexList::new();
        for (idx, child) in children.iter().enumerate() {
            if !child.user_collapsed
                && !child.solver_collapsed
                && nodes[child.node_index].collapsible()
            {
                candidates.push(idx);
            }
        }
        candidates.as_mut_slice().sort_by(|&a, &b| {
            nodes[children[a].node_index]
                .priority()
                .partial_cmp(&nodes[children[b].node_index].priority())
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.cmp(&a))
        });
        let mut current_minimums = total_minimums;
        let mut current_space = unclamped_space;
        let mut visible_count = initial_visible;
        for &idx in candidates.as_slice() {
            if current_minimums <= current_space {
                break;
            }
            children[idx].solver_collapsed = true;
            current_minimums -= child_min_size(&children[idx], &nodes[children[idx].node_index]);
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
            // Collect fractional participants once up front (in child order so
            // every sum and scan keeps its exact float behaviour). Resolving
            // `prefs.ratio_for` and bounds here eliminates O(F^2) HashMap
            // lookups across freeze rounds, and storing `frozen` inline avoids
            // separate mask indexing.
            let mut participants = FractionalList::new();
            let has_ratio_prefs = !prefs.ratios().is_empty();
            for (idx, child) in children.iter().enumerate() {
                if child.user_collapsed || child.solver_collapsed {
                    continue;
                }
                let node = &nodes[child.node_index];
                if let Sizing::Fractional { initial, min, max } = node.sizing() {
                    let raw_ratio = if has_ratio_prefs {
                        prefs.ratio_for(node.id(), axis).unwrap_or(initial)
                    } else {
                        initial
                    };
                    let (min_b, max_b) = fractional_bounds(min, max);
                    participants.push(FractionalParticipant {
                        child_idx: idx,
                        ratio: sanitize_ratio(raw_ratio),
                        min_b,
                        max_b,
                        frozen: false,
                    });
                }
            }
            let participants = participants.as_mut_slice();
            if participants.len() > 64 {
                used_by_fractional =
                    distribute_fractional_sorted(children, participants, distributable);
            } else {
                let mut frac_pool = distributable;
                loop {
                    let mut unfrozen_ratio = 0.0_f32;
                    let mut unfrozen_count = 0usize;
                    for p in participants.iter() {
                        if !p.frozen {
                            unfrozen_ratio += p.ratio;
                            unfrozen_count += 1;
                        }
                    }
                    if unfrozen_count == 0 {
                        break;
                    }
                    let unfrozen_desired = unfrozen_ratio * distributable;
                    let scale_to_pool = unfrozen_desired > frac_pool && unfrozen_ratio > 0.0;
                    let mut any_clamped = false;
                    for p in participants.iter_mut() {
                        if p.frozen {
                            continue;
                        }
                        let raw = if scale_to_pool {
                            frac_pool * (p.ratio / unfrozen_ratio)
                        } else {
                            p.ratio * distributable
                        };
                        if raw < p.min_b {
                            children[p.child_idx].allocated_size = p.min_b;
                            p.frozen = true;
                            frac_pool = (frac_pool - p.min_b).max(0.0);
                            used_by_fractional += p.min_b;
                            any_clamped = true;
                        } else if raw > p.max_b {
                            children[p.child_idx].allocated_size = p.max_b;
                            p.frozen = true;
                            frac_pool = (frac_pool - p.max_b).max(0.0);
                            used_by_fractional += p.max_b;
                            any_clamped = true;
                        }
                    }
                    if !any_clamped {
                        for p in participants.iter() {
                            if p.frozen {
                                continue;
                            }
                            let alloc = if scale_to_pool {
                                frac_pool * (p.ratio / unfrozen_ratio)
                            } else {
                                p.ratio * distributable
                            };
                            children[p.child_idx].allocated_size = alloc;
                            used_by_fractional += alloc;
                        }
                        break;
                    }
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

    // Wide containers take the sorted path: the freeze loop below
    // rescans every child per round, which is quadratic when many
    // items clamp in cascade. The threshold matches the FreezeMask
    // inline capacity, so typical containers keep the exact loop (and
    // its bit-identical float behaviour) and zero allocation.
    let flex_count = children
        .iter()
        .filter(|child| {
            !child.user_collapsed
                && !child.solver_collapsed
                && matches!(nodes[child.node_index].sizing(), Sizing::Flex { .. })
        })
        .count();
    if flex_count > 64 {
        distribute_flex_sorted(children, nodes, flex_remaining);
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

/// Fractional distribution for wide containers (> 64 fractional children).
///
/// Mirrors the iterative freeze loop (`raw < min_b` or `raw > max_b`) in
/// O(F log F) time by sorting participants once along the two monotone clamp
/// threshold orders (`min_b / ratio` descending and `max_b / ratio` ascending)
/// and advancing two monotone cursors across freeze rounds.
fn distribute_fractional_sorted(
    children: &mut [ChildInfo],
    participants: &mut [FractionalParticipant],
    distributable: f32,
) -> f32 {
    let mut frac_pool = distributable;
    let mut used_by_fractional = 0.0_f32;
    let mut unfrozen_ratio = 0.0_f32;
    let mut unfrozen_count = 0usize;

    let mut min_order: Vec<(f64, usize)> = Vec::with_capacity(participants.len());
    let mut max_order: Vec<(f64, usize)> = Vec::with_capacity(participants.len());

    for (pi, p) in participants.iter().enumerate() {
        unfrozen_ratio += p.ratio;
        unfrozen_count += 1;
        if p.ratio <= 0.0 {
            if p.min_b > 0.0 {
                min_order.push((f64::INFINITY, pi));
            }
        } else {
            let ratio64 = f64::from(p.ratio);
            if p.min_b > 0.0 {
                min_order.push((f64::from(p.min_b) / ratio64, pi));
            }
            if p.max_b < f32::MAX {
                let thresh = f64::from(p.max_b) / ratio64;
                if thresh.is_finite() {
                    max_order.push((thresh, pi));
                }
            }
        }
    }

    min_order.sort_by(|a, b| b.0.total_cmp(&a.0));
    max_order.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut min_cursor = 0usize;
    let mut max_cursor = 0usize;

    while unfrozen_count > 0 {
        let unfrozen_desired = unfrozen_ratio * distributable;
        let scale_to_pool = unfrozen_desired > frac_pool && unfrozen_ratio > 0.0;
        let k64 = if scale_to_pool {
            f64::from(frac_pool) / f64::from(unfrozen_ratio)
        } else {
            f64::from(distributable)
        };

        let mut any_clamped = false;

        while min_cursor < min_order.len() {
            let (thresh, pi) = min_order[min_cursor];
            if participants[pi].frozen {
                min_cursor += 1;
                continue;
            }
            if thresh <= k64 {
                break;
            }
            let p = &mut participants[pi];
            children[p.child_idx].allocated_size = p.min_b;
            p.frozen = true;
            frac_pool = (frac_pool - p.min_b).max(0.0);
            used_by_fractional += p.min_b;
            unfrozen_ratio -= p.ratio;
            unfrozen_count -= 1;
            any_clamped = true;
            min_cursor += 1;
        }

        if any_clamped {
            if unfrozen_count > 0 && unfrozen_ratio <= 0.0 {
                unfrozen_ratio = participants
                    .iter()
                    .filter(|p| !p.frozen)
                    .map(|p| p.ratio)
                    .sum();
            }
            continue;
        }

        while max_cursor < max_order.len() {
            let (thresh, pi) = max_order[max_cursor];
            if participants[pi].frozen {
                max_cursor += 1;
                continue;
            }
            if thresh >= k64 {
                break;
            }
            let p = &mut participants[pi];
            children[p.child_idx].allocated_size = p.max_b;
            p.frozen = true;
            frac_pool = (frac_pool - p.max_b).max(0.0);
            used_by_fractional += p.max_b;
            unfrozen_ratio -= p.ratio;
            unfrozen_count -= 1;
            any_clamped = true;
            max_cursor += 1;
        }

        if !any_clamped {
            for p in participants.iter() {
                if p.frozen {
                    continue;
                }
                let alloc = if scale_to_pool {
                    frac_pool * (p.ratio / unfrozen_ratio)
                } else {
                    p.ratio * distributable
                };
                children[p.child_idx].allocated_size = alloc;
                used_by_fractional += alloc;
            }
            break;
        }

        if unfrozen_count > 0 && unfrozen_ratio <= 0.0 {
            unfrozen_ratio = participants
                .iter()
                .filter(|p| !p.frozen)
                .map(|p| p.ratio)
                .sum();
        }
    }

    used_by_fractional
}

/// Flex distribution for wide containers (> 64 flex children).
///
/// Freezing condition for an item is `pool * (weight / total_weight)
/// < min`, i.e. `weight / min < total_weight / pool`. Sorting by
/// `weight / min` ascending turns the freeze cascade into one walk:
/// freezing an item only raises the threshold, so once an item does
/// not clamp, no later one does either. O(f log f) overall instead of
/// a full rescan per freeze round. Pool arithmetic subtracts in
/// threshold order rather than child order, so results can differ
/// from the rescan loop by float rounding, never more.
fn distribute_flex_sorted(children: &mut [ChildInfo], nodes: &[LayoutNode<'_>], flex_remaining: f32) {
    struct Candidate {
        idx: usize,
        min: f32,
        weight: f32,
    }
    let mut flex_pool = flex_remaining;
    let mut candidates: Vec<Candidate> = Vec::new();
    for (idx, child) in children.iter_mut().enumerate() {
        if child.user_collapsed || child.solver_collapsed {
            continue;
        }
        if let Sizing::Flex { min, weight } = nodes[child.node_index].sizing() {
            let min_clean = if min.is_finite() { min.max(0.0) } else { 0.0 };
            if !weight.is_finite() || weight <= 0.0 {
                child.allocated_size = min_clean;
                flex_pool = (flex_pool - min_clean).max(0.0);
            } else {
                candidates.push(Candidate {
                    idx,
                    min: min_clean,
                    weight,
                });
            }
        }
    }
    // Sum in child order before sorting, matching the rescan loop's
    // first-round total.
    let mut unfrozen_weight: f32 = candidates.iter().map(|c| c.weight).sum();
    candidates.sort_by(|a, b| (a.weight / a.min).total_cmp(&(b.weight / b.min)));

    let mut split = candidates.len();
    for (pos, candidate) in candidates.iter().enumerate() {
        if unfrozen_weight <= 0.0 {
            split = pos;
            break;
        }
        let tentative = flex_pool * (candidate.weight / unfrozen_weight);
        if tentative < candidate.min {
            children[candidate.idx].allocated_size = candidate.min;
            flex_pool = (flex_pool - candidate.min).max(0.0);
            unfrozen_weight -= candidate.weight;
        } else {
            split = pos;
            break;
        }
    }
    if unfrozen_weight > 0.0 {
        for candidate in &candidates[split..] {
            children[candidate.idx].allocated_size =
                flex_pool * (candidate.weight / unfrozen_weight);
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
    fn collapse_at_scale_collapses_lowest_priorities() {
        // 300 collapsible children, priorities descending with index so
        // the tail is least important; room for exactly 100. The sorted
        // single pass must reproduce the repeated-minimum sequence.
        let n = 300usize;
        let ids: Vec<String> = (0..n).map(|i| format!("c{i}")).collect();
        let nodes: Vec<LayoutNode<'_>> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| collapsible_fixed(id, 10.0, (n - i) as f32))
            .collect();
        let prefs = LayoutPreferences::default();
        let mut children = infos(n);
        allocate_main_axis(&mut children, &nodes, 1000.0, 0.0, Axis::Horizontal, &prefs);
        for (i, child) in children.iter().enumerate() {
            assert_eq!(child.solver_collapsed, i >= 100, "child {i} collapsed state");
            if i < 100 {
                assert_eq!(child.allocated_size, 10.0);
            }
        }
    }

    #[test]
    fn wide_flex_freezes_minimums_in_sorted_path() {
        // 500 flex children (> 64 sorted-path threshold): half need
        // min 10, half min 0, pool 3000. Equal split would give 6, so
        // the min-10 half freezes at 10 and the rest share what is left.
        let n = 500usize;
        let ids: Vec<String> = (0..n).map(|i| format!("f{i}")).collect();
        let nodes: Vec<LayoutNode<'_>> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| flex_slot(id, if i < n / 2 { 10.0 } else { 0.0 }, 1.0))
            .collect();
        let prefs = LayoutPreferences::default();
        let mut children = infos(n);
        distribute_remaining(&mut children, &nodes, 3000.0, Axis::Horizontal, &prefs);
        let mut total = 0.0f32;
        for (i, child) in children.iter().enumerate() {
            total += child.allocated_size;
            if i < n / 2 {
                assert!(
                    (child.allocated_size - 10.0).abs() < 1e-3,
                    "child {i} should freeze at min, got {}",
                    child.allocated_size
                );
            } else {
                assert!(
                    (child.allocated_size - 2.0).abs() < 1e-3,
                    "child {i} should share the pool, got {}",
                    child.allocated_size
                );
            }
        }
        assert!((total - 3000.0).abs() < 0.5, "total {total}");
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

    #[test]
    fn collapsible_text_uses_computed_text_size_for_collapse_budget() {
        struct DummyMeasure;
        impl gpui_pretext::TextMeasure for DummyMeasure {
            fn measure_width(&self, text: &str) -> f64 {
                text.len() as f64 * 10.0
            }
        }
        static MEASURE: DummyMeasure = DummyMeasure;

        let nodes = [
            fixed("anchor", 80.0),
            LayoutNode::Slot(SlotNode {
                id: "label",
                sizing: Sizing::Text {
                    text: "abcdef",
                    measure: &MEASURE,
                    line_height: 20.0,
                    min: 0.0,
                },
                priority: 0.2,
                collapsible: true,
                display_tiers: &[],
                collapse_label: Some("Label"),
            }),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(2);
        children[1].computed_text_size = Some(60.0);

        // 100 - 80 fixed = 20 remaining < 60 measured text width, so the
        // collapsible text node must collapse instead of overflowing.
        allocate_main_axis(&mut children, &nodes, 100.0, 0.0, Axis::Horizontal, &prefs);
        assert!(!children[0].solver_collapsed);
        assert!(children[1].solver_collapsed);
        assert_eq!(children[0].allocated_size, 80.0);
        assert_eq!(children[1].allocated_size, 0.0);
    }

    #[test]
    fn collapse_tracks_unclamped_deficit_before_clamping_remaining() {
        // 100 available - 100 unconditional fixed - 40 initial dividers = -40.
        // Collapsing only `low` reclaims 20 divider space (still -20), so
        // `mid` must also collapse rather than surviving on a false +20
        // space caused by clamping `-40` to `0` before Pass C.
        let nodes = [
            fixed("anchor", 100.0),
            collapsible_fixed("mid", 10.0, 0.5),
            collapsible_fixed("low", 10.0, 0.2),
        ];
        let prefs = LayoutPreferences::default();
        let mut children = infos(3);
        allocate_main_axis(&mut children, &nodes, 100.0, 20.0, Axis::Horizontal, &prefs);
        assert!(!children[0].solver_collapsed);
        assert!(children[1].solver_collapsed);
        assert!(children[2].solver_collapsed);
    }

    #[test]
    fn wide_fractional_freezes_min_and_max_in_sorted_path() {
        // 500 fractional children (> 64 sorted-path threshold) combining
        // lower-bound (`min_b`) clamping, upper-bound (`max_b`) clamping,
        // zero-ratio items, and free interior items across both scaled and
        // unscaled regimes, compared against the rescan reference loop.
        let n = 500usize;
        let ids: Vec<String> = (0..n).map(|i| format!("frac-{i}")).collect();
        let nodes: Vec<LayoutNode<'_>> = ids
            .iter()
            .enumerate()
            .map(|(i, id)| match i % 5 {
                0 => fractional_slot(id, 0.001, 12.0, 100.0), // min-clamped
                1 => fractional_slot(id, 0.01, 0.0, 5.0),     // max-clamped
                2 => fractional_slot(id, 0.0, 4.0, 20.0),     // zero-ratio with min
                3 => fractional_slot(id, 0.004, 1.0, 9.0),    // cascading max-clamped
                _ => fractional_slot(id, 0.003, 0.5, 50.0),   // interior
            })
            .collect();

        for &distributable in &[3_000.0_f32, 6_000.0, 12_000.0] {
            let prefs = LayoutPreferences::default();
            let mut sorted_children = infos(n);
            distribute_remaining(
                &mut sorted_children,
                &nodes,
                distributable,
                Axis::Horizontal,
                &prefs,
            );

            // Reference rescan loop matching the <= 64 path.
            let mut ref_children = infos(n);
            let mut ref_participants: Vec<FractionalParticipant> = nodes
                .iter()
                .enumerate()
                .map(|(idx, node)| match node.sizing() {
                    Sizing::Fractional { initial, min, max } => {
                        let (min_b, max_b) = fractional_bounds(min, max);
                        FractionalParticipant {
                            child_idx: idx,
                            ratio: sanitize_ratio(initial),
                            min_b,
                            max_b,
                            frozen: false,
                        }
                    }
                    _ => unreachable!(),
                })
                .collect();
            let mut frac_pool = distributable;
            loop {
                let mut unfrozen_ratio = 0.0_f32;
                let mut unfrozen_count = 0usize;
                for p in &ref_participants {
                    if !p.frozen {
                        unfrozen_ratio += p.ratio;
                        unfrozen_count += 1;
                    }
                }
                if unfrozen_count == 0 {
                    break;
                }
                let unfrozen_desired = unfrozen_ratio * distributable;
                let scale_to_pool = unfrozen_desired > frac_pool && unfrozen_ratio > 0.0;
                let mut any_clamped = false;
                for p in &mut ref_participants {
                    if p.frozen {
                        continue;
                    }
                    let raw = if scale_to_pool {
                        frac_pool * (p.ratio / unfrozen_ratio)
                    } else {
                        p.ratio * distributable
                    };
                    if raw < p.min_b {
                        ref_children[p.child_idx].allocated_size = p.min_b;
                        p.frozen = true;
                        frac_pool = (frac_pool - p.min_b).max(0.0);
                        any_clamped = true;
                    } else if raw > p.max_b {
                        ref_children[p.child_idx].allocated_size = p.max_b;
                        p.frozen = true;
                        frac_pool = (frac_pool - p.max_b).max(0.0);
                        any_clamped = true;
                    }
                }
                if !any_clamped {
                    for p in &ref_participants {
                        if !p.frozen {
                            ref_children[p.child_idx].allocated_size = if scale_to_pool {
                                frac_pool * (p.ratio / unfrozen_ratio)
                            } else {
                                p.ratio * distributable
                            };
                        }
                    }
                    break;
                }
            }

            for i in 0..n {
                let diff = (sorted_children[i].allocated_size - ref_children[i].allocated_size).abs();
                assert!(
                    diff < 1e-3,
                    "distributable={distributable} child {i} mismatch: sorted={}, ref={}, diff={diff}",
                    sorted_children[i].allocated_size,
                    ref_children[i].allocated_size
                );
            }
        }
    }

    #[test]
    fn wide_fractional_sorted_300_randomized_cases_never_overallocate_and_match_reference() {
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

        let mut rng = XorShift64(0x9e37_79b9_7f4a_7c15);
        for case in 0..300 {
            let n = 65 + rng.next_usize(180);
            let ids: Vec<String> = (0..n).map(|i| format!("r{i}")).collect();
            let nodes: Vec<LayoutNode<'_>> = ids
                .iter()
                .map(|id| {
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
                    fractional_slot(id, ratio, min, max)
                })
                .collect();
            let distributable = match case % 4 {
                0 => 0.0,
                1 => 500.0 + rng.next_f32() * 1500.0,
                2 => 2000.0 + rng.next_f32() * 5000.0,
                _ => 20_000.0,
            };

            let prefs = LayoutPreferences::default();
            let mut sorted_children = infos(n);
            distribute_remaining(
                &mut sorted_children,
                &nodes,
                distributable,
                Axis::Horizontal,
                &prefs,
            );

            // Reference: round-consistent min-cascade then max-check rescan.
            let mut ref_children = infos(n);
            let mut frac_min_sum = 0.0_f32;
            let mut ref_participants: Vec<FractionalParticipant> = nodes
                .iter()
                .enumerate()
                .map(|(idx, node)| match node.sizing() {
                    Sizing::Fractional { initial, min, max } => {
                        let (min_b, max_b) = fractional_bounds(min, max);
                        frac_min_sum += min_b;
                        FractionalParticipant {
                            child_idx: idx,
                            ratio: sanitize_ratio(initial),
                            min_b,
                            max_b,
                            frozen: false,
                        }
                    }
                    _ => unreachable!(),
                })
                .collect();

            if frac_min_sum > distributable && frac_min_sum > 0.0 {
                for p in &ref_participants {
                    ref_children[p.child_idx].allocated_size =
                        distributable * (p.min_b / frac_min_sum);
                }
            } else {
                let mut frac_pool = distributable;
                loop {
                    let mut unfrozen_ratio = 0.0_f32;
                    let mut unfrozen_count = 0usize;
                    for p in &ref_participants {
                        if !p.frozen {
                            unfrozen_ratio += p.ratio;
                            unfrozen_count += 1;
                        }
                    }
                    if unfrozen_count == 0 {
                        break;
                    }
                    let unfrozen_desired = unfrozen_ratio * distributable;
                    let scale_to_pool = unfrozen_desired > frac_pool && unfrozen_ratio > 0.0;
                    let round_pool = frac_pool;
                    let mut min_clamped = false;
                    for p in &mut ref_participants {
                        if p.frozen {
                            continue;
                        }
                        let raw = if scale_to_pool {
                            round_pool * (p.ratio / unfrozen_ratio)
                        } else {
                            p.ratio * distributable
                        };
                        if raw < p.min_b {
                            ref_children[p.child_idx].allocated_size = p.min_b;
                            p.frozen = true;
                            frac_pool = (frac_pool - p.min_b).max(0.0);
                            min_clamped = true;
                        }
                    }
                    if min_clamped {
                        continue;
                    }
                    let mut max_clamped = false;
                    for p in &mut ref_participants {
                        if p.frozen {
                            continue;
                        }
                        let raw = if scale_to_pool {
                            round_pool * (p.ratio / unfrozen_ratio)
                        } else {
                            p.ratio * distributable
                        };
                        if raw > p.max_b {
                            ref_children[p.child_idx].allocated_size = p.max_b;
                            p.frozen = true;
                            frac_pool = (frac_pool - p.max_b).max(0.0);
                            max_clamped = true;
                        }
                    }
                    if !max_clamped {
                        for p in &ref_participants {
                            if !p.frozen {
                                ref_children[p.child_idx].allocated_size = if scale_to_pool {
                                    frac_pool * (p.ratio / unfrozen_ratio)
                                } else {
                                    p.ratio * distributable
                                };
                            }
                        }
                        break;
                    }
                }
            }

            let total: f32 = sorted_children.iter().map(|c| c.allocated_size).sum();
            assert!(
                total <= distributable + 1e-2,
                "case {case}: total={total} > distributable={distributable}"
            );
            for i in 0..n {
                let diff = (sorted_children[i].allocated_size - ref_children[i].allocated_size).abs();
                assert!(
                    diff < 1e-3,
                    "case {case} (n={n}, distributable={distributable}) child {i} mismatch: sorted={}, ref={}, diff={diff}",
                    sorted_children[i].allocated_size,
                    ref_children[i].allocated_size
                );
            }
        }
    }
}
