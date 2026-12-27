use super::solved_chassis::SolvedChassis;
use super::types::FooterSpec;
use super::types::HeaderSpec;
use super::types::SectionSpec;
use super::types::SolvedSection;
use std::cell::RefCell;

/// Complete chassis layout for one plugin.
#[derive(Debug, Clone)]
pub struct ChassisLayout {
    pub header: HeaderSpec,
    pub sections: Vec<SectionSpec>,
    pub footer: Option<FooterSpec>,
}

/// Maximum element capacity retained per thread-local chassis scratch buffer.
/// Larger transient solves release their temporary storage on return so a
/// pathological section count cannot pin unbounded memory in TLS.
pub(super) const MAX_CHASSIS_SCRATCH_CAPACITY: usize = 1024;

// Thread-local scratch buffers for the temporary vectors used by
// [`ChassisLayout::solve`]. The function is not recursive, so a single buffer
// per type is sufficient; buffers are cleared, capped, and reused each call.
thread_local! {
    static CHASSIS_VISIBLE_SCRATCH: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
    static CHASSIS_WIDTHS_SCRATCH: RefCell<Vec<f32>> = const { RefCell::new(Vec::new()) };
    static CHASSIS_INDICES_SCRATCH: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

fn trim_scratch_vec<T>(vec: &mut Vec<T>) {
    vec.clear();
    if vec.capacity() > MAX_CHASSIS_SCRATCH_CAPACITY {
        *vec = Vec::new();
    }
}

#[cfg(test)]
pub(super) fn chassis_scratch_capacities() -> (usize, usize, usize) {
    let visible = CHASSIS_VISIBLE_SCRATCH.with(|cell| cell.borrow().capacity());
    let widths = CHASSIS_WIDTHS_SCRATCH.with(|cell| cell.borrow().capacity());
    let indices = CHASSIS_INDICES_SCRATCH.with(|cell| cell.borrow().capacity());
    (visible, widths, indices)
}

/// Run `f` with cleared, reusable scratch vectors sized for `n` sections.
fn with_chassis_scratch<R>(
    n: usize,
    f: impl FnOnce(&mut Vec<bool>, &mut Vec<f32>, &mut Vec<usize>) -> R,
) -> R {
    let mut visible = CHASSIS_VISIBLE_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let mut widths = CHASSIS_WIDTHS_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
    let mut indices = CHASSIS_INDICES_SCRATCH.with(|cell| std::mem::take(&mut *cell.borrow_mut()));

    visible.clear();
    visible.resize(n, true);
    widths.clear();
    widths.resize(n, 0.0);
    indices.clear();

    let result = f(&mut visible, &mut widths, &mut indices);

    trim_scratch_vec(&mut visible);
    trim_scratch_vec(&mut widths);
    trim_scratch_vec(&mut indices);

    if visible.capacity() > 0 {
        CHASSIS_VISIBLE_SCRATCH.with(|cell| *cell.borrow_mut() = visible);
    }
    if widths.capacity() > 0 {
        CHASSIS_WIDTHS_SCRATCH.with(|cell| *cell.borrow_mut() = widths);
    }
    if indices.capacity() > 0 {
        CHASSIS_INDICES_SCRATCH.with(|cell| *cell.borrow_mut() = indices);
    }

    result
}

impl ChassisLayout {
    /// Build a new chassis with the given header and sections (no footer).
    pub fn new(header: HeaderSpec, sections: Vec<SectionSpec>) -> Self {
        Self {
            header,
            sections,
            footer: None,
        }
    }

    /// Attach a footer strip.
    pub fn with_footer(mut self, footer: FooterSpec) -> Self {
        self.footer = Some(footer);
        self
    }

    /// Look up a section by id.
    pub fn section(&self, id: &str) -> Option<&SectionSpec> {
        self.sections.iter().find(|s| s.id == id)
    }

    /// Solve the section row for the given available width.
    ///
    /// Returns one [`SolvedSection`] per input section, in input order. Each
    /// solved section has a final `width` (≥ 0) and a `visible` flag. When
    /// there is not enough space, sections collapse in ascending `priority`
    /// order — lowest first.
    ///
    /// The algorithm:
    /// 1. Sum `min_width` across all sections.
    /// 2. While the sum exceeds `available_width`, drop the section with
    ///    the lowest `priority` (mark `visible = false`, contributes 0
    ///    width) and repeat.
    /// 3. Distribute remaining space proportionally to `preferred_width -
    ///    min_width` of visible sections (clamped at `preferred_width`).
    /// 4. Any leftover space flexes the highest-priority visible section.
    pub fn solve(&self, available_width: f32) -> SolvedChassis {
        let mut solved = SolvedChassis {
            sections: Vec::new(),
            total_width: 0.0,
        };
        self.solve_into(available_width, &mut solved);
        solved
    }

    /// Solve into a caller-retained result, reusing its section and id
    /// allocations across interactive layout updates.
    pub fn solve_into(&self, available_width: f32, solved: &mut SolvedChassis) {
        let available_width = if available_width.is_nan() || available_width <= 0.0 {
            0.0
        } else {
            available_width
        };
        let n = self.sections.len();

        if n == 0 {
            solved.sections.clear();
            solved.total_width = 0.0;
            return;
        }

        with_chassis_scratch(n, |visible, widths, visible_indices| {
            // Helper: normalize priority — NaN is treated as never-collapse (1.0).
            let effective_priority = |p: f32| if p.is_nan() { 1.0 } else { p };

            // Step 1+2: collapse lowest-priority sections until min-sum fits.
            // Priorities do not change while collapsing, so sorting collapsible
            // candidates once yields the exact drop order in O(N log N) instead
            // of O(N^2) rescans.
            let mut min_sum: f32 = self.sections.iter().map(|s| s.min_width).sum();
            if min_sum > available_width {
                visible_indices.extend(
                    (0..n).filter(|&i| effective_priority(self.sections[i].priority) < 1.0),
                );
                visible_indices.sort_unstable_by(|&a, &b| {
                    let pa = effective_priority(self.sections[a].priority);
                    let pb = effective_priority(self.sections[b].priority);
                    pa.partial_cmp(&pb)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| b.cmp(&a)) // tie-break: later index drops first
                });
                for &i in &*visible_indices {
                    if min_sum <= available_width {
                        break;
                    }
                    visible[i] = false;
                    min_sum -= self.sections[i].min_width;
                }
                visible_indices.clear();
            }

            // Step 3+4: distribute width across visible sections.
            let mut min_sum = 0.0_f32;
            let mut preferred_extra = 0.0_f32;
            for (i, section) in self.sections.iter().enumerate() {
                if visible[i] {
                    visible_indices.push(i);
                    min_sum += section.min_width;
                    preferred_extra += (section.preferred_width - section.min_width).max(0.0);
                }
            }

            let extra_space = (available_width - min_sum).max(0.0);
            let mut clipped = false;

            if preferred_extra <= 0.0 || visible_indices.is_empty() {
                // No section wants more than its min — give everyone min, leftover
                // accumulates on the highest-priority section if there is one.
                for &i in &*visible_indices {
                    widths[i] = self.sections[i].min_width;
                }
            } else {
                let factor = (extra_space / preferred_extra).min(1.0);
                let mut allocated = 0.0_f32;
                for &i in &*visible_indices {
                    let span =
                        (self.sections[i].preferred_width - self.sections[i].min_width).max(0.0);
                    let w = self.sections[i].min_width + span * factor;
                    widths[i] = w;
                    allocated += w;
                }

                // Distribute any leftover (when extra_space > preferred_extra) to
                // the highest-priority visible section.
                let leftover = available_width - allocated;
                if leftover > 0.0
                    && let Some(&i) = visible_indices.iter().max_by(|a, b| {
                        let pa = effective_priority(self.sections[**a].priority);
                        let pb = effective_priority(self.sections[**b].priority);
                        pa.partial_cmp(&pb).unwrap_or(std::cmp::Ordering::Equal)
                    })
                {
                    widths[i] += leftover;
                }
            }

            // If min_sum still exceeds available_width, clip proportionally.
            let final_min_sum: f32 = visible_indices.iter().map(|&i| widths[i]).sum();
            if final_min_sum > available_width && !visible_indices.is_empty() {
                clipped = true;
                let scale = available_width / final_min_sum;
                for &i in &*visible_indices {
                    widths[i] *= scale;
                }
            }

            let total_width: f32 = visible_indices.iter().map(|&i| widths[i]).sum();

            let reused_count = solved.sections.len().min(n);
            for i in 0..reused_count {
                let section = &mut solved.sections[i];
                if section.id != self.sections[i].id {
                    section.id.clone_from(&self.sections[i].id);
                }
                section.width = widths[i];
                section.visible = visible[i];
            }

            solved.sections.truncate(n);
            solved.sections.reserve(n.saturating_sub(reused_count));
            for i in reused_count..n {
                solved.sections.push(SolvedSection {
                    id: self.sections[i].id.clone(),
                    width: widths[i],
                    visible: visible[i],
                });
            }
            solved.total_width = if clipped {
                available_width
            } else {
                total_width
            };
        });
    }
}
