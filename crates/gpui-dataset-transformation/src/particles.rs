//! Time-dependent particle advection (pathlines) through a [`TimeSeries`].
//!
//! Seeds are integrated with the true velocity (midpoint RK2, physical
//! time steps), sampling the vector field of the two bracketing time steps
//! and blending in time. Each output frame holds a trail of the most
//! recent positions per particle as line cells, a vertex cell at the head,
//! and an `age` scalar field (0 at the head, 1 at the trail tail) so a
//! transfer function can fade old positions.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use crate::stencil::{StencilLocator, sample_values};
use gpui_mesh::{Association, CellType, Cells, DataSet, Field, TimeAxis, TimeSeries};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// Options for [`particle_frames`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleOptions {
    /// Physical time step between frames (and per integration step).
    pub dt: f64,
    /// Number of frames to emit, starting at the series' first time.
    pub frames: usize,
    /// Maximum trail points kept per particle, including the head.
    pub trail: usize,
}

struct ParticleCells {
    types: Vec<CellType>,
    offsets: Vec<u64>,
    connectivity: Vec<u32>,
}

impl ParticleCells {
    fn with_capacity(cell_count: usize, connectivity_count: usize) -> Self {
        let mut offsets = Vec::with_capacity(cell_count + 1);
        offsets.push(0);
        Self {
            types: Vec::with_capacity(cell_count),
            offsets,
            connectivity: Vec::with_capacity(connectivity_count),
        }
    }
    fn push(&mut self, kind: CellType, nodes: &[u32]) {
        self.types.push(kind);
        self.connectivity.extend_from_slice(nodes);
        self.offsets.push(self.connectivity.len() as u64);
    }
    fn finish(self) -> Cells {
        Cells {
            types: self.types.into(),
            offsets: self.offsets.into(),
            connectivity: self.connectivity.into(),
        }
    }
}

impl Default for ParticleOptions {
    fn default() -> Self {
        // 120 frames at 24 fps is the 5-second movie format used by the
        // demos; trails of 24 points read as comet tails at that rate.
        Self {
            dt: 1.0 / 24.0,
            frames: 120,
            trail: 24,
        }
    }
}

type GeoPtrKey = (
    *const [f64; 3],
    usize,
    *const CellType,
    usize,
    *const u64,
    usize,
    *const u32,
    usize,
);

fn geo_ptr_key(ds: &DataSet) -> GeoPtrKey {
    (
        ds.positions.as_ptr(),
        ds.positions.len(),
        ds.cells.types.as_ptr(),
        ds.cells.types.len(),
        ds.cells.offsets.as_ptr(),
        ds.cells.offsets.len(),
        ds.cells.connectivity.as_ptr(),
        ds.cells.connectivity.len(),
    )
}

fn same_geometry_values(a: &DataSet, b: &DataSet) -> bool {
    let same_pos = Arc::ptr_eq(&a.positions, &b.positions)
        || (a.positions.len() == b.positions.len()
            && a.positions.first() == b.positions.first()
            && a.positions.last() == b.positions.last()
            && a.positions.as_ref() == b.positions.as_ref());
    if !same_pos {
        return false;
    }
    let same_types = Arc::ptr_eq(&a.cells.types, &b.cells.types)
        || (a.cells.types.len() == b.cells.types.len()
            && a.cells.types.as_ref() == b.cells.types.as_ref());
    if !same_types {
        return false;
    }
    let same_offsets = Arc::ptr_eq(&a.cells.offsets, &b.cells.offsets)
        || (a.cells.offsets.len() == b.cells.offsets.len()
            && a.cells.offsets.as_ref() == b.cells.offsets.as_ref());
    if !same_offsets {
        return false;
    }
    Arc::ptr_eq(&a.cells.connectivity, &b.cells.connectivity)
        || (a.cells.connectivity.len() == b.cells.connectivity.len()
            && a.cells.connectivity.as_ref() == b.cells.connectivity.as_ref())
}

fn same_valid_mask(a: Option<&Arc<[bool]>>, b: Option<&Arc<[bool]>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref(),
        _ => false,
    }
}

struct TimeStep<'a> {
    locator_idx: usize,
    valid_id: usize,
    vectors: &'a [[f64; 3]],
    extra_valid: Option<&'a [bool]>,
    all_missing: bool,
}

/// Space-time velocity sampler over a series' steps.
///
/// Spatial sampling is barycentric inside each step's tetrahedralisation;
/// temporal sampling blends the two bracketing steps. Steps that share
/// identical mesh geometry reuse a single [`StencilLocator`], and temporal
/// blends across a static topology with matching validity perform one cell
/// lookup and evaluate both time steps with the cached weights.
pub(crate) struct TimeSampler<'a> {
    axis: TimeAxis<'a>,
    locators: Vec<StencilLocator<'a>>,
    steps: Vec<TimeStep<'a>>,
}

impl<'a> TimeSampler<'a> {
    pub(crate) fn new(series: &'a TimeSeries, field_name: &str) -> Result<Self, TransformError> {
        series.validate()?;
        struct RawStep<'a> {
            locator_idx: usize,
            vectors: &'a [[f64; 3]],
            valid: Option<&'a Arc<[bool]>>,
            all_missing: bool,
        }
        struct GeoGroup<'a> {
            rep: &'a DataSet,
            step_indices: Vec<usize>,
        }

        let mut raw_steps = Vec::with_capacity(series.len());
        let mut groups: Vec<GeoGroup<'a>> = Vec::new();
        let mut ptr_map: HashMap<GeoPtrKey, usize> = HashMap::new();
        let mut units = None::<&Option<Arc<str>>>;

        for (step_idx, step) in series.steps.iter().enumerate() {
            let field = step
                .field(Association::Point, field_name)
                .ok_or_else(|| TransformError::FieldNotFound(field_name.to_string()))?;
            let vectors = field
                .as_vector()
                .ok_or_else(|| TransformError::WrongFieldShape {
                    field: field_name.to_string(),
                    reason: "time sampling requires a 3-vector field".into(),
                })?;
            if units.is_some_and(|expected| expected != &field.unit) {
                return Err(TransformError::WrongFieldShape {
                    field: field_name.into(),
                    reason: "time sampling requires consistent velocity units".into(),
                });
            }
            units = Some(&field.unit);
            if !step.cells.types.iter().any(|kind| kind.is_volume()) {
                return Err(TransformError::Degenerate(
                    "time step holds no volume cells".into(),
                ));
            }
            let all_missing = field
                .valid
                .as_ref()
                .is_some_and(|mask| mask.iter().all(|v| !v));
            let eff_valid = field
                .valid
                .as_ref()
                .filter(|mask| !mask.iter().all(|v| *v));

            let key = geo_ptr_key(step);
            let locator_idx = if let Some(&idx) = ptr_map.get(&key) {
                idx
            } else if let Some(last_idx) = groups.len().checked_sub(1)
                && same_geometry_values(groups[last_idx].rep, step)
            {
                ptr_map.insert(key, last_idx);
                last_idx
            } else {
                let idx = groups.len();
                groups.push(GeoGroup {
                    rep: step,
                    step_indices: Vec::new(),
                });
                ptr_map.insert(key, idx);
                idx
            };
            groups[locator_idx].step_indices.push(step_idx);
            raw_steps.push(RawStep {
                locator_idx,
                vectors,
                valid: eff_valid,
                all_missing,
            });
        }

        let mut locators = Vec::with_capacity(groups.len());
        let mut steps: Vec<TimeStep<'a>> = raw_steps
            .iter()
            .map(|raw| TimeStep {
                locator_idx: raw.locator_idx,
                valid_id: 0,
                vectors: raw.vectors,
                extra_valid: None,
                all_missing: raw.all_missing,
            })
            .collect();

        for group in &groups {
            // Assign compact per-group validity ids so identical masks match in O(1).
            let mut active_masks: Vec<Option<&'a Arc<[bool]>>> = Vec::new();
            let mut first_all_missing: Option<&'a [bool]> = None;
            for &si in &group.step_indices {
                let raw = &raw_steps[si];
                if raw.all_missing {
                    if first_all_missing.is_none() {
                        first_all_missing = raw.valid.map(Arc::as_ref);
                    }
                    continue;
                }
                let vid = if let Some(pos) = active_masks
                    .iter()
                    .position(|&existing| same_valid_mask(existing, raw.valid))
                {
                    pos
                } else {
                    let pos = active_masks.len();
                    active_masks.push(raw.valid);
                    pos
                };
                steps[si].valid_id = vid;
            }
            match active_masks.len() {
                0 => {
                    // Every step in this geometry group is wholly missing; build an empty locator.
                    locators.push(StencilLocator::new(group.rep, first_all_missing));
                }
                1 => {
                    // Every active step in this geometry group shares one validity mask;
                    // bake it directly into the shared BVH so dead cells are pruned once.
                    let common = active_masks[0].map(Arc::as_ref);
                    locators.push(StencilLocator::new(group.rep, common));
                }
                _ => {
                    // Active steps share geometry with differing masks; build one unmasked
                    // shared BVH and apply each step's mask during queries.
                    locators.push(StencilLocator::new(group.rep, None));
                    for &si in &group.step_indices {
                        if !raw_steps[si].all_missing {
                            steps[si].extra_valid = raw_steps[si].valid.map(Arc::as_ref);
                        }
                    }
                }
            }
        }

        Ok(Self {
            axis: series.time_axis()?,
            locators,
            steps,
        })
    }

    #[cfg(test)]
    pub(crate) fn locator_count(&self) -> usize {
        self.locators.len()
    }

    fn sample_step(
        &self,
        step_idx: usize,
        p: [f64; 3],
        last_cell: &mut Option<usize>,
    ) -> Option<[f64; 3]> {
        let step = &self.steps[step_idx];
        if step.all_missing {
            return None;
        }
        let (nodes, weights) = self.locators[step.locator_idx].weights_with_hint_masked(
            p,
            step.extra_valid,
            last_cell,
        )?;
        sample_values(step.vectors, nodes, weights)
    }

    pub(crate) fn velocity_at_with_hint(
        &self,
        p: [f64; 3],
        time: f64,
        last_cell: &mut Option<usize>,
    ) -> Option<[f64; 3]> {
        if !time.is_finite() {
            return None;
        }
        let (lo, hi, frac) = self.axis.locate(time).ok()?;
        if frac == 1.0 {
            return self.sample_step(hi, p, last_cell);
        }
        if lo == hi || frac == 0.0 {
            return self.sample_step(lo, p, last_cell);
        }
        let step_lo = &self.steps[lo];
        let step_hi = &self.steps[hi];
        if step_lo.all_missing || step_hi.all_missing {
            return None;
        }
        if step_lo.locator_idx == step_hi.locator_idx && step_lo.valid_id == step_hi.valid_id {
            let (nodes, weights) = self.locators[step_lo.locator_idx].weights_with_hint_masked(
                p,
                step_lo.extra_valid,
                last_cell,
            )?;
            let v_lo = sample_values(step_lo.vectors, nodes, weights)?;
            let v_hi = sample_values(step_hi.vectors, nodes, weights)?;
            return Some([
                crate::convert::blend(v_lo[0], v_hi[0], frac),
                crate::convert::blend(v_lo[1], v_hi[1], frac),
                crate::convert::blend(v_lo[2], v_hi[2], frac),
            ]);
        }
        let v_lo = self.sample_step(lo, p, last_cell)?;
        let v_hi = self.sample_step(hi, p, last_cell)?;
        Some([
            crate::convert::blend(v_lo[0], v_hi[0], frac),
            crate::convert::blend(v_lo[1], v_hi[1], frac),
            crate::convert::blend(v_lo[2], v_hi[2], frac),
        ])
    }

    /// Midpoint-RK2 step of physical size `dt` from `start_time` to `end_time`,
    /// carrying `v_curr -> v_next` and spatial `last_cell` hint; `None` outside.
    pub(crate) fn rk2_step_to(
        &self,
        p: [f64; 3],
        v: [f64; 3],
        start_time: f64,
        dt: f64,
        end_time: f64,
        last_cell: &mut Option<usize>,
    ) -> Option<([f64; 3], [f64; 3])> {
        if !dt.is_finite() {
            return None;
        }
        let mid = [
            (0.5 * dt).mul_add(v[0], p[0]),
            (0.5 * dt).mul_add(v[1], p[1]),
            (0.5 * dt).mul_add(v[2], p[2]),
        ];
        let vm = self.velocity_at_with_hint(mid, start_time + 0.5 * dt, last_cell)?;
        let next = [
            dt.mul_add(vm[0], p[0]),
            dt.mul_add(vm[1], p[1]),
            dt.mul_add(vm[2], p[2]),
        ];
        let v_next = self.velocity_at_with_hint(next, end_time, last_cell)?;
        Some((next, v_next))
    }

    /// Midpoint-RK2 step of physical size `dt` at `time`, carrying `v_curr -> v_next`
    /// and spatial `last_cell` hint; `None` outside.
    pub(crate) fn rk2_from_velocity(
        &self,
        p: [f64; 3],
        v: [f64; 3],
        time: f64,
        dt: f64,
        last_cell: &mut Option<usize>,
    ) -> Option<([f64; 3], [f64; 3])> {
        self.rk2_step_to(p, v, time, dt, time + dt, last_cell)
    }
}

struct ParticleState {
    history: VecDeque<[f64; 3]>,
    v_curr: [f64; 3],
    last_cell: Option<usize>,
    alive: bool,
}

/// Advects seed particles through a time series.
///
/// Particles that leave the volume freeze in place and stop growing their
/// trail. Times beyond the series end sample the last step (the series
/// clamps), so `frames * dt` may exceed the series span for hold-end
/// playback.
/// Missing spatial/temporal support freezes an existing trail. Seeds without
/// initial support are omitted. New positions require supported RK2 endpoints.
///
/// # Errors
///
/// Returns an error when the field is missing or not a vector field in any
/// step, when a step holds no volume cells, input/seeds are invalid, options or
/// frame times are nonfinite, or output point indices exceed the representation.
pub fn particle_frames(
    series: &TimeSeries,
    field_name: &str,
    seeds: &[[f64; 3]],
    options: ParticleOptions,
) -> Result<Vec<DataSet>, TransformError> {
    if !options.dt.is_finite() || options.dt <= 0.0 || options.frames == 0 || options.trail == 0 {
        return Err(TransformError::Degenerate(
            "particle options require dt > 0, frames > 0, trail > 0".into(),
        ));
    }
    crate::streamline::validate_seeds(seeds)?;
    let sampler = TimeSampler::new(series, field_name)?;

    let t0 = series.times[0];
    if !options
        .dt
        .mul_add((options.frames - 1) as f64, t0)
        .is_finite()
    {
        return Err(TransformError::Degenerate(
            "particle frame time is not representable".into(),
        ));
    }
    let trail_cap = options.trail.min(options.frames);
    let mut particles: Vec<ParticleState> = Vec::with_capacity(seeds.len());
    for &seed in seeds {
        let mut last_cell = None;
        if let Some(v_curr) = sampler.velocity_at_with_hint(seed, t0, &mut last_cell) {
            let mut history = VecDeque::with_capacity(trail_cap);
            history.push_back(seed);
            particles.push(ParticleState {
                history,
                v_curr,
                last_cell,
                alive: true,
            });
        }
    }
    let mut frames = Vec::with_capacity(options.frames);
    for frame in 0..options.frames {
        if frame > 0 {
            let start_time = options.dt.mul_add((frame - 1) as f64, t0);
            let end_time = options.dt.mul_add(frame as f64, t0);
            for particle in &mut particles {
                if !particle.alive {
                    continue;
                }
                let p = *particle.history.back().unwrap_or(&[0.0; 3]);
                let Some((next, v_next)) = sampler.rk2_step_to(
                    p,
                    particle.v_curr,
                    start_time,
                    options.dt,
                    end_time,
                    &mut particle.last_cell,
                ) else {
                    particle.alive = false;
                    continue;
                };
                particle.v_curr = v_next;
                if particle.history.len() == options.trail {
                    particle.history.pop_front();
                }
                particle.history.push_back(next);
            }
        }
        frames.push(frame_dataset(series, frame, &particles)?);
    }
    Ok(frames)
}

fn frame_dataset(
    series: &TimeSeries,
    frame: usize,
    particles: &[ParticleState],
) -> Result<DataSet, TransformError> {
    let total_points: usize = particles.iter().map(|p| p.history.len()).sum();
    let total_cells = total_points; // (n - 1) lines + 1 vertex = n cells per non-empty particle
    let total_conn: usize = particles
        .iter()
        .map(|p| {
            let n = p.history.len();
            if n == 0 { 0 } else { 2 * (n - 1) + 1 }
        })
        .sum();
    let mut positions: Vec<[f64; 3]> = Vec::with_capacity(total_points);
    let mut ages: Vec<f64> = Vec::with_capacity(total_points);
    let mut cells = ParticleCells::with_capacity(total_cells, total_conn);
    for particle in particles {
        let history = &particle.history;
        if history.is_empty() {
            continue;
        }
        let base = crate::geometry::output_base(positions.len(), history.len())?;
        let n = history.len();
        for (i, point) in history.iter().enumerate() {
            positions.push(*point);
            // Head (last point) has age 0, the oldest kept point age 1.
            ages.push(if n == 1 {
                0.0
            } else {
                1.0 - i as f64 / (n - 1) as f64
            });
        }
        for i in 0..n - 1 {
            cells.push(CellType::Line, &[base + i as u32, base + i as u32 + 1]);
        }
        cells.push(CellType::Vertex, &[base + (n - 1) as u32]);
    }
    Ok(DataSet::new(
        format!("{}-particles-{frame}", series.steps[0].id),
        positions,
        cells.finish(),
    )
    .with_field(Field::scalar("age", ages)))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn uniform_series(frames: usize) -> TimeSeries {
        let mut steps = Vec::new();
        for _ in 0..frames {
            let ds = DataSet::structured_grid("g", [4, 4, 4], [0.0; 3], [1.0, 1.0, 1.0]).unwrap();
            let count = ds.point_count();
            steps.push(ds.with_field(Field::vector("v", vec![[1.0, 0.0, 0.0]; count])));
        }
        let times: Vec<f64> = (0..frames).map(|i| i as f64).collect();
        TimeSeries::new(steps, times).unwrap()
    }

    #[test]
    fn uniform_flow_moves_particles_at_unit_speed() {
        let series = uniform_series(2);
        let frames = particle_frames(
            &series,
            "v",
            &[[0.5, 1.5, 1.5]],
            ParticleOptions {
                dt: 0.5,
                frames: 3,
                trail: 8,
            },
        )
        .unwrap();
        assert_eq!(frames.len(), 3);
        // After two steps of dt=0.5 at speed 1, the head is at x = 1.5.
        let last = frames[2].positions.last().copied().unwrap();
        assert!((last[0] - 1.5).abs() < 1e-9, "head at {last:?}");
        let age = frames[2]
            .field(Association::Point, "age")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert_eq!(age[0], 1.0);
        assert_eq!(*age.last().unwrap(), 0.0);
        assert_eq!(frames[2].validate(), Ok(()));
    }

    #[test]
    fn rotation_keeps_particles_on_their_circle() {
        // v = (-y, x, 0) around (1.5, 1.5): a particle at radius 1 keeps
        // its radius under RK2 to integration accuracy.
        let mut steps = Vec::new();
        for _ in 0..2 {
            let ds = DataSet::structured_grid("g", [7, 7, 3], [0.0; 3], [0.5, 0.5, 0.5]).unwrap();
            let vectors: Vec<[f64; 3]> = ds
                .positions
                .iter()
                .map(|p| [-(p[1] - 1.5), p[0] - 1.5, 0.0])
                .collect();
            steps.push(ds.with_field(Field::vector("v", vectors)));
        }
        let series = TimeSeries::new(steps, vec![0.0, 10.0]).unwrap();
        let frames = particle_frames(
            &series,
            "v",
            &[[2.5, 1.5, 0.5]],
            ParticleOptions {
                dt: 0.05,
                frames: 21,
                trail: 4,
            },
        )
        .unwrap();
        let head = frames[20].positions.last().copied().unwrap();
        let radius = ((head[0] - 1.5).powi(2) + (head[1] - 1.5).powi(2)).sqrt();
        assert!((radius - 1.0).abs() < 0.02, "radius {radius}");
        // Trail is capped at 4 points.
        assert_eq!(frames[20].point_count(), 4);
    }

    #[test]
    fn bad_options_and_missing_field_are_errors() {
        let series = uniform_series(1);
        assert!(
            particle_frames(
                &series,
                "v",
                &[[0.0; 3]],
                ParticleOptions {
                    dt: 0.0,
                    frames: 1,
                    trail: 1
                }
            )
            .unwrap_err()
            .to_string()
            .contains("dt > 0")
        );
        assert!(
            particle_frames(&series, "nope", &[[0.0; 3]], ParticleOptions::default())
                .unwrap_err()
                .to_string()
                .contains("nope")
        );
    }

    #[test]
    fn time_sampler_shares_bvh_on_static_topology_and_preserves_masks() {
        // 1. Shared-Arc static topology across 5 steps -> 1 shared StencilLocator.
        let base = DataSet::structured_grid("static", [4, 4, 4], [0.0; 3], [1.0; 3]).unwrap();
        let n = base.point_count();
        let shared_steps: Vec<DataSet> = (0..5)
            .map(|k| {
                base.clone().with_field(Field::vector(
                    "v",
                    vec![[f64::from(k) + 1.0, 2.0 * f64::from(k), -0.5]; n],
                ))
            })
            .collect();
        let shared_series =
            TimeSeries::new(shared_steps, vec![0.0, 1.0, 2.0, 3.0, 4.0]).unwrap();
        let sampler = TimeSampler::new(&shared_series, "v").unwrap();
        assert_eq!(sampler.locator_count(), 1);
        let mut cell = None;
        let v = sampler
            .velocity_at_with_hint([1.3, 1.7, 0.4], 1.25, &mut cell)
            .unwrap();
        assert!((v[0] - 2.25).abs() < 1e-12);
        assert!((v[1] - 2.5).abs() < 1e-12);
        assert!((v[2] + 0.5).abs() < 1e-12);

        // 2. Independently-constructed identical grids -> 1 shared StencilLocator.
        let cloned_series = uniform_series(4);
        let cloned_sampler = TimeSampler::new(&cloned_series, "v").unwrap();
        assert_eq!(cloned_sampler.locator_count(), 1);

        // 3. Moving mesh (distinct origins) -> 1 StencilLocator per distinct mesh.
        let moving_steps: Vec<DataSet> = (0..3)
            .map(|k| {
                let ds = DataSet::structured_grid(
                    "moving",
                    [3, 3, 3],
                    [f64::from(k) * 0.5, 0.0, 0.0],
                    [1.0; 3],
                )
                .unwrap();
                let count = ds.point_count();
                ds.with_field(Field::vector("v", vec![[f64::from(k), 0.0, 0.0]; count]))
            })
            .collect();
        let moving_series = TimeSeries::new(moving_steps, vec![0.0, 1.0, 2.0]).unwrap();
        let moving_sampler = TimeSampler::new(&moving_series, "v").unwrap();
        assert_eq!(moving_sampler.locator_count(), 3);

        // 4. Static topology with differing per-step validity masks -> 1 shared BVH,
        //    respecting each step's mask accurately.
        let mut s0 = base
            .clone()
            .with_field(Field::vector("v", vec![[1.0, 0.0, 0.0]; n]));
        let mut s1 = base
            .clone()
            .with_field(Field::vector("v", vec![[3.0, 0.0, 0.0]; n]));
        let mut mask1 = vec![true; n];
        mask1[0] = false;
        s0.point_data[0].valid = None;
        s1.point_data[0].valid = Some(mask1.into());
        let masked_series = TimeSeries::new(vec![s0, s1], vec![0.0, 1.0]).unwrap();
        let masked_sampler = TimeSampler::new(&masked_series, "v").unwrap();
        assert_eq!(masked_sampler.locator_count(), 1);
        let mut hint = None;
        // Near vertex 0 (invalid in step 1): t=0 works, t=0.5 is unsupported.
        assert!(
            masked_sampler
                .velocity_at_with_hint([0.1, 0.1, 0.1], 0.0, &mut hint)
                .is_some()
        );
        assert!(
            masked_sampler
                .velocity_at_with_hint([0.1, 0.1, 0.1], 0.5, &mut hint)
                .is_none()
        );
        // Far from vertex 0 (valid in both steps): blends cleanly to 2.0.
        let far = masked_sampler
            .velocity_at_with_hint([2.5, 2.5, 2.5], 0.5, &mut hint)
            .unwrap();
        assert!((far[0] - 2.0).abs() < 1e-12);
    }
}

/// Options for [`streak_frames`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StreakOptions {
    /// Physical time step between frames.
    pub dt: f64,
    /// Number of frames to emit.
    pub frames: usize,
    /// Release a new particle at each seed every this many frames.
    pub release_every: usize,
}

/// Computes streaklines: particles released continuously from each seed.
///
/// At every frame, the particles released from one seed form a line
/// ordered by release time — the dye line of the classic streakline
/// visualisation. An `age` scalar (seconds since release) is attached.
/// Newly released particles stay at their seed until the next frame. Missing
/// space/time support removes a particle; unsupported releases are omitted.
///
/// # Errors
///
/// Returns an error when the field is missing, a step has no volume
/// cells, input/seeds/options are invalid, frame times are nonfinite, or output
/// point indices exceed the model representation.
pub fn streak_frames(
    series: &TimeSeries,
    field_name: &str,
    seeds: &[[f64; 3]],
    options: StreakOptions,
) -> Result<Vec<DataSet>, TransformError> {
    if !options.dt.is_finite()
        || options.dt <= 0.0
        || options.frames == 0
        || options.release_every == 0
    {
        return Err(TransformError::Degenerate(
            "streak options require dt > 0, frames > 0, release_every > 0".into(),
        ));
    }
    crate::streamline::validate_seeds(seeds)?;
    let sampler = TimeSampler::new(series, field_name)?;
    let t0 = series.times[0];
    if !options
        .dt
        .mul_add((options.frames - 1) as f64, t0)
        .is_finite()
    {
        return Err(TransformError::Degenerate(
            "streak frame time is not representable".into(),
        ));
    }
    struct StreakParticle {
        release: usize,
        pos: [f64; 3],
        v_curr: [f64; 3],
        last_cell: Option<usize>,
    }

    // Per-seed particle chains in chronological release order (O(frames * S) total).
    let mut chains: Vec<Vec<StreakParticle>> = (0..seeds.len()).map(|_| Vec::new()).collect();
    let mut frames = Vec::with_capacity(options.frames);
    for frame in 0..options.frames {
        let time = options.dt.mul_add(frame as f64, t0);
        let start_time = options.dt.mul_add(frame.saturating_sub(1) as f64, t0);
        if frame > 0 {
            for chain in &mut chains {
                chain.retain_mut(|particle| {
                    match sampler.rk2_step_to(
                        particle.pos,
                        particle.v_curr,
                        start_time,
                        options.dt,
                        time,
                        &mut particle.last_cell,
                    ) {
                        Some((next, v_next)) => {
                            particle.pos = next;
                            particle.v_curr = v_next;
                            true
                        }
                        None => false,
                    }
                });
            }
        }
        if frame % options.release_every == 0 {
            for (chain, &position) in chains.iter_mut().zip(seeds.iter()) {
                let mut last_cell = None;
                if let Some(v_curr) = sampler.velocity_at_with_hint(position, time, &mut last_cell)
                {
                    chain.push(StreakParticle {
                        release: frame,
                        pos: position,
                        v_curr,
                        last_cell,
                    });
                }
            }
        }
        // Build one polyline per seed, oldest release first.
        let total_points: usize = chains.iter().map(Vec::len).sum();
        let total_lines: usize = chains.iter().map(|c| c.len().saturating_sub(1)).sum();
        let mut positions: Vec<[f64; 3]> = Vec::with_capacity(total_points);
        let mut ages: Vec<f64> = Vec::with_capacity(total_points);
        let mut cells = ParticleCells::with_capacity(total_lines, total_lines * 2);
        for chain in &chains {
            for (i, particle) in chain.iter().enumerate() {
                let id = crate::geometry::output_base(positions.len(), 1)?;
                positions.push(particle.pos);
                ages.push((frame - particle.release) as f64 * options.dt);
                if i > 0 {
                    cells.push(CellType::Line, &[id - 1, id]);
                }
            }
        }
        let mut age = Field::scalar("age", ages);
        age.unit = Some("s".into());
        let age = crate::validity::finish(age, |_| true);
        frames.push(
            DataSet::new(
                format!("{}-streak-{frame}", series.steps[0].id),
                positions,
                cells.finish(),
            )
            .with_field(age),
        );
    }
    Ok(frames)
}

#[cfg(test)]
mod streak_tests {
    use super::*;

    #[test]
    fn streakline_in_uniform_flow_is_a_growing_line() {
        let series = super::tests::uniform_series(2);
        let frames = streak_frames(
            &series,
            "v",
            &[[0.2, 1.5, 1.5]],
            StreakOptions {
                dt: 0.25,
                frames: 5,
                release_every: 1,
            },
        )
        .unwrap();
        let last = &frames[4];
        // Five releases, all still inside the [0,3]^3 domain.
        assert_eq!(last.point_count(), 5);
        assert_eq!(last.cell_count(), 4);
        // Oldest particle travelled 4 * 0.25 * 1 = 1.0 in +x.
        let oldest_x = last.positions.iter().map(|p| p[0]).fold(0.0, f64::max);
        assert!((oldest_x - 1.2).abs() < 1e-9, "oldest at {oldest_x}");
    }
}
