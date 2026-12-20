//! Streamline tracing through a vector point field.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use gpui_mesh::{Association, Cells, DataSet};

pub(crate) fn validate_seeds(seeds: &[[f64; 3]]) -> Result<(), TransformError> {
    if seeds.iter().flatten().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(TransformError::Degenerate(
            "trace seeds must be finite".into(),
        ))
    }
}

pub(crate) fn unit_direction(vector: [f64; 3]) -> Option<[f64; 3]> {
    let norm = crate::calculator::magnitude(vector);
    if norm.is_normal() {
        return Some(vector.map(|v| v / norm));
    }
    let scale = vector.iter().map(|v| v.abs()).fold(0.0, f64::max);
    if !scale.is_finite() || scale == 0.0 || vector.iter().any(|v| !v.is_finite()) {
        return None;
    }
    let scaled = vector.map(|v| v / scale);
    let norm = crate::calculator::magnitude(scaled);
    Some(scaled.map(|v| v / norm))
}

pub(crate) struct Tracer<'a> {
    locator: crate::stencil::StencilLocator<'a>,
    vectors: &'a [[f64; 3]],
}

impl<'a> Tracer<'a> {
    pub(crate) fn new(
        dataset: &'a DataSet,
        vectors: &'a [[f64; 3]],
        valid: Option<&'a [bool]>,
    ) -> Self {
        Self {
            locator: crate::stencil::StencilLocator::new(dataset, valid),
            vectors,
        }
    }
    pub(crate) fn has_volume(&self) -> bool {
        self.locator.has_volume()
    }
    pub(crate) fn velocity_with_hint(
        &self,
        p: [f64; 3],
        last_cell: &mut Option<usize>,
    ) -> Option<[f64; 3]> {
        let (nodes, weights) = self.locator.weights_with_hint(p, last_cell)?;
        crate::stencil::sample_values(self.vectors, nodes, weights)
    }
}

/// Hard cap on total traced output points. `seeds * directions *
/// max_steps` is caller-controlled (Python included), so the worst
/// case is rejected up front instead of allocating without bound.
pub const MAX_STREAMLINE_POINTS: usize = 4_000_000;

pub(crate) fn check_point_budget(seed_count: usize, max_steps: usize) -> Result<(), TransformError> {
    let worst_case = seed_count
        .checked_mul(2)
        .and_then(|directions| directions.checked_mul(max_steps.saturating_add(1)))
        .ok_or_else(|| {
            TransformError::Degenerate("streamline point budget overflow".into())
        })?;
    if worst_case > MAX_STREAMLINE_POINTS {
        return Err(TransformError::Degenerate(format!(
            "streamlines would trace up to {worst_case} points, exceeding the {MAX_STREAMLINE_POINTS}-point budget; reduce seeds or max_steps"
        )));
    }
    Ok(())
}

fn trace_streamline_seed(
    tracer: &Tracer<'_>,
    seed: [f64; 3],
    step: f64,
    max_steps: usize,
) -> [Vec<[f64; 3]>; 2] {
    let mut seed_cell = None;
    let Some(v_seed) = tracer.velocity_with_hint(seed, &mut seed_cell) else {
        return [Vec::new(), Vec::new()];
    };
    let mut pair = [Vec::new(), Vec::new()];
    for (dir_idx, direction) in [1.0, -1.0].into_iter().enumerate() {
        let mut line: Vec<[f64; 3]> = vec![seed];
        let mut p = seed;
        let mut v_curr = v_seed;
        let mut last_cell = seed_cell;
        for _ in 0..max_steps {
            let Some(dir) = unit_direction(v_curr) else {
                break;
            };
            let mid = [
                p[0] + 0.5 * step * direction * dir[0],
                p[1] + 0.5 * step * direction * dir[1],
                p[2] + 0.5 * step * direction * dir[2],
            ];
            let Some(vm) = tracer.velocity_with_hint(mid, &mut last_cell) else {
                break;
            };
            let Some(dir) = unit_direction(vm) else {
                break;
            };
            let next = [
                p[0] + step * direction * dir[0],
                p[1] + step * direction * dir[1],
                p[2] + step * direction * dir[2],
            ];
            // Stop at the boundary instead of emitting an outside point.
            if next == p {
                break;
            }
            let Some(v_next) = tracer.velocity_with_hint(next, &mut last_cell) else {
                break;
            };
            p = next;
            v_curr = v_next;
            line.push(p);
        }
        if direction < 0.0 {
            line.reverse();
        }
        if line.len() >= 2 {
            pair[dir_idx] = line;
        }
    }
    pair
}

pub(crate) type StitchedLines = (Vec<[f64; 3]>, Vec<[u32; 2]>);

pub(crate) fn stitch_seed_lines(
    seed_lines: Vec<[Vec<[f64; 3]>; 2]>,
) -> Result<StitchedLines, TransformError> {
    let mut total_points = 0usize;
    let mut total_cells = 0usize;
    for pair in &seed_lines {
        for line in pair {
            if line.len() >= 2 {
                total_points += line.len();
                total_cells += line.len() - 1;
            }
        }
    }
    if total_points > 0 {
        crate::geometry::output_base(0, total_points)?;
    }
    let mut positions = Vec::with_capacity(total_points);
    let mut cells = Vec::with_capacity(total_cells);
    for pair in seed_lines {
        for line in pair {
            if line.len() < 2 {
                continue;
            }
            let base = crate::geometry::output_base(positions.len(), line.len())?;
            positions.extend(line.iter().copied());
            for i in 0..line.len() - 1 {
                cells.push([base + i as u32, base + i as u32 + 1]);
            }
        }
    }
    Ok((positions, cells))
}

/// Traces streamlines from seed points through a vector point field.
///
/// Integration is midpoint (RK2) with fixed arc-length-style steps of
/// `step` in dataset units, at most `max_steps` per direction. Tracing
/// stops when a point leaves the volume or the velocity vanishes.
/// Every contributing tetrahedron requires four valid samples. Missing regions
/// stop paths; wholly missing fields produce an empty dataset.
///
/// # Errors
///
/// Returns an error for invalid input/seeds, a nonfinite/non-positive step,
/// missing/non-vector fields, no volume cells or excessive output point indices.
pub fn streamlines(
    dataset: &DataSet,
    field_name: &str,
    seeds: &[[f64; 3]],
    step: f64,
    max_steps: usize,
) -> Result<DataSet, TransformError> {
    if !step.is_finite() || step <= 0.0 {
        return Err(TransformError::Degenerate(
            "streamline step must be finite and positive".into(),
        ));
    }
    validate_seeds(seeds)?;
    check_point_budget(seeds.len(), max_steps)?;
    dataset.validate()?;
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| TransformError::FieldNotFound(field_name.to_string()))?;
    let vectors = field
        .as_vector()
        .ok_or_else(|| TransformError::WrongFieldShape {
            field: field_name.to_string(),
            reason: "streamlines require a 3-vector field".into(),
        })?;
    let tracer = Tracer::new(dataset, vectors, field.valid.as_deref());
    if !tracer.has_volume() {
        return Err(TransformError::Degenerate(
            "dataset holds no volume cells".into(),
        ));
    }
    let (positions, cells) = if seeds.len() >= 4 {
        let traced = crate::parallel::parallel_map_with_min(seeds.len(), 4, |i| {
            trace_streamline_seed(&tracer, seeds[i], step, max_steps)
        });
        stitch_seed_lines(traced)?
    } else {
        let mut positions: Vec<[f64; 3]> = Vec::new();
        let mut cells = Vec::new();
        for &seed in seeds {
            for line in trace_streamline_seed(&tracer, seed, step, max_steps) {
                if line.len() < 2 {
                    continue;
                }
                let base = crate::geometry::output_base(positions.len(), line.len())?;
                positions.extend(line.iter().copied());
                for i in 0..line.len() - 1 {
                    cells.push([base + i as u32, base + i as u32 + 1]);
                }
            }
        }
        (positions, cells)
    };
    Ok(DataSet::new(
        format!("{}-streamlines", dataset.id),
        positions,
        Cells::lines(&cells),
    ))
}

#[allow(clippy::too_many_arguments)]
fn trace_adaptive_seed(
    tracer: &Tracer<'_>,
    seed: [f64; 3],
    initial_step: f64,
    min_step: f64,
    max_step: f64,
    tolerance: f64,
    max_steps: usize,
) -> [Vec<[f64; 3]>; 2] {
    // One normalised RK2 step of arc length h in `direction` given pre-sampled `v_p`.
    let step_from_v = |p: [f64; 3],
                       v_p: [f64; 3],
                       direction: f64,
                       h: f64,
                       last_cell: &mut Option<usize>|
     -> Option<[f64; 3]> {
        let dir = unit_direction(v_p)?;
        let mid = [
            p[0] + 0.5 * h * direction * dir[0],
            p[1] + 0.5 * h * direction * dir[1],
            p[2] + 0.5 * h * direction * dir[2],
        ];
        let vm = tracer.velocity_with_hint(mid, last_cell)?;
        let dir = unit_direction(vm)?;
        Some([
            p[0] + h * direction * dir[0],
            p[1] + h * direction * dir[1],
            p[2] + h * direction * dir[2],
        ])
    };
    let mut seed_cell = None;
    let Some(v_seed) = tracer.velocity_with_hint(seed, &mut seed_cell) else {
        return [Vec::new(), Vec::new()];
    };
    let mut pair = [Vec::new(), Vec::new()];
    for (dir_idx, direction) in [1.0, -1.0].into_iter().enumerate() {
        let mut line: Vec<[f64; 3]> = vec![seed];
        let mut p = seed;
        let mut v_curr = v_seed;
        let mut last_cell = seed_cell;
        let mut h = initial_step.clamp(min_step, max_step);
        for _ in 0..max_steps {
            // Step doubling: full step vs two half steps.
            let (_full, half) = loop {
                let Some(full) = step_from_v(p, v_curr, direction, h, &mut last_cell) else {
                    break (None, None);
                };
                let Some(mid) = step_from_v(p, v_curr, direction, h * 0.5, &mut last_cell) else {
                    break (None, None);
                };
                let Some(v_mid) = tracer.velocity_with_hint(mid, &mut last_cell) else {
                    break (None, None);
                };
                let Some(half) = step_from_v(mid, v_mid, direction, h * 0.5, &mut last_cell) else {
                    break (None, None);
                };
                let error = ((full[0] - half[0]).powi(2)
                    + (full[1] - half[1]).powi(2)
                    + (full[2] - half[2]).powi(2))
                .sqrt();
                if error <= tolerance || h <= min_step {
                    break (Some(full), Some(half));
                }
                h = (h * 0.5).max(min_step);
            };
            let Some(next) = half else { break };
            if next == p {
                break;
            }
            let Some(v_next) = tracer.velocity_with_hint(next, &mut last_cell) else {
                break;
            };
            p = next;
            v_curr = v_next;
            line.push(p);
            // Grow cautiously after an accepted step.
            h = (h * 1.3).min(max_step);
        }
        if direction < 0.0 {
            line.reverse();
        }
        if line.len() >= 2 {
            pair[dir_idx] = line;
        }
    }
    pair
}

/// Traces streamlines with adaptive step-doubling RK2.
///
/// Each step is taken once at `h` and twice at `h/2`; the distance
/// between the results estimates the local error. Steps grow or shrink
/// within `[min_step, max_step]` to keep the error near `tolerance`.
/// This is the tracer to use for fields with strong scale separation
/// (fan tips vs. far field), where fixed steps either waste points or
/// cut corners.
/// Missing stencils stop paths, using the same validity rule as [`streamlines`].
///
/// # Errors
///
/// Returns an error when the field is missing, not a vector field, the
/// dataset holds no volume cells, input/seeds are invalid, step bounds are
/// nonfinite/invalid, or output point indices exceed the model representation.
#[allow(clippy::too_many_arguments)]
pub fn streamlines_adaptive(
    dataset: &DataSet,
    field_name: &str,
    seeds: &[[f64; 3]],
    initial_step: f64,
    min_step: f64,
    max_step: f64,
    tolerance: f64,
    max_steps: usize,
) -> Result<DataSet, TransformError> {
    if ![initial_step, min_step, max_step, tolerance]
        .iter()
        .all(|v| v.is_finite())
        || initial_step <= 0.0
        || min_step <= 0.0
        || max_step < min_step
        || tolerance <= 0.0
    {
        return Err(TransformError::Degenerate(
            "adaptive tracing requires 0 < min_step <= max_step and tolerance > 0".into(),
        ));
    }
    validate_seeds(seeds)?;
    check_point_budget(seeds.len(), max_steps)?;
    dataset.validate()?;
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| TransformError::FieldNotFound(field_name.to_string()))?;
    let vectors = field
        .as_vector()
        .ok_or_else(|| TransformError::WrongFieldShape {
            field: field_name.to_string(),
            reason: "streamlines require a 3-vector field".into(),
        })?;
    let tracer = Tracer::new(dataset, vectors, field.valid.as_deref());
    if !tracer.has_volume() {
        return Err(TransformError::Degenerate(
            "dataset holds no volume cells".into(),
        ));
    }
    let (positions, cells) = if seeds.len() >= 4 {
        let traced = crate::parallel::parallel_map_with_min(seeds.len(), 4, |i| {
            trace_adaptive_seed(
                &tracer,
                seeds[i],
                initial_step,
                min_step,
                max_step,
                tolerance,
                max_steps,
            )
        });
        stitch_seed_lines(traced)?
    } else {
        let mut positions: Vec<[f64; 3]> = Vec::new();
        let mut cells = Vec::new();
        for &seed in seeds {
            for line in trace_adaptive_seed(
                &tracer,
                seed,
                initial_step,
                min_step,
                max_step,
                tolerance,
                max_steps,
            ) {
                if line.len() < 2 {
                    continue;
                }
                let base = crate::geometry::output_base(positions.len(), line.len())?;
                positions.extend(line.iter().copied());
                for i in 0..line.len() - 1 {
                    cells.push([base + i as u32, base + i as u32 + 1]);
                }
            }
        }
        (positions, cells)
    };
    Ok(DataSet::new(
        format!("{}-streamlines-adaptive", dataset.id),
        positions,
        Cells::lines(&cells),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_mesh::Field;

    #[test]
    fn rejects_seed_step_products_over_the_point_budget() {
        let mut ds = DataSet::structured_grid("g", [2, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        let n = ds.point_count();
        ds.point_data
            .push(Field::vector("velocity", vec![[1.0, 0.0, 0.0]; n]));
        let seeds = vec![[0.5, 0.5, 0.5]; 8];
        let error = streamlines(&ds, "velocity", &seeds, 0.1, MAX_STREAMLINE_POINTS)
            .unwrap_err();
        assert!(
            error.to_string().contains("budget"),
            "unexpected error: {error}"
        );
        let error = streamlines_adaptive(
            &ds,
            "velocity",
            &seeds,
            0.1,
            0.01,
            1.0,
            0.01,
            MAX_STREAMLINE_POINTS,
        )
        .unwrap_err();
        assert!(
            error.to_string().contains("budget"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn traces_through_uniform_flow() {
        let mut ds = DataSet::structured_grid("g", [4, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        let n = ds.point_count();
        ds.point_data
            .push(Field::vector("velocity", vec![[1.0, 0.0, 0.0]; n]));
        let out = streamlines(&ds, "velocity", &[[0.1, 0.5, 0.5]], 0.25, 100).unwrap();
        assert!(out.cell_count() > 4);
        assert_eq!(out.validate(), Ok(()));
        assert!(
            out.positions
                .iter()
                .all(|p| p[0] >= 0.0 && p[0] <= 3.0 + 1e-9)
        );
    }

    #[test]
    fn parallel_multi_seed_matches_single_seed_order_and_positions() {
        let mut ds = DataSet::structured_grid("rot", [6, 6, 3], [-1.0; 3], [0.4; 3]).unwrap();
        let velocity: Vec<[f64; 3]> = ds
            .positions
            .iter()
            .map(|p| [-p[1], p[0], 0.1])
            .collect();
        ds.point_data.push(Field::vector("v", velocity));

        // Mix of interior, near-boundary, and outside seeds (uneven work).
        let seeds: Vec<[f64; 3]> = (0..24)
            .map(|i| {
                if i % 5 == 0 {
                    [10.0, 10.0, 10.0] // outside
                } else {
                    let t = f64::from(i) / 24.0;
                    [-0.6 + 1.2 * t, -0.5 + 1.0 * (f64::from(i * 7 % 24) / 24.0), -0.5]
                }
            })
            .collect();

        let batch = streamlines(&ds, "v", &seeds, 0.1, 30).unwrap();
        let mut expected_positions = Vec::new();
        for &seed in &seeds {
            let single = streamlines(&ds, "v", &[seed], 0.1, 30).unwrap();
            expected_positions.extend(single.positions.iter().copied());
        }
        assert_eq!(batch.positions.as_ref(), expected_positions.as_slice());

        let batch_adapt =
            streamlines_adaptive(&ds, "v", &seeds, 0.1, 0.02, 0.25, 1e-3, 30).unwrap();
        let mut expected_adapt = Vec::new();
        for &seed in &seeds {
            let single =
                streamlines_adaptive(&ds, "v", &[seed], 0.1, 0.02, 0.25, 1e-3, 30).unwrap();
            expected_adapt.extend(single.positions.iter().copied());
        }
        assert_eq!(batch_adapt.positions.as_ref(), expected_adapt.as_slice());
    }
}
