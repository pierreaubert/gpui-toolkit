//! Volume raycasting over tetrahedralized datasets.
//!
//! Rays are marched through the volume and composited front-to-back with
//! the actor transfer function. Scalar sampling uses the exact P1
//! (barycentric) interpolation inside the containing tetrahedron; a
//! uniform grid over tetrahedron bounds keeps sampling near-constant-time
//! on large meshes instead of scanning every element per step.

// Rust guideline compliant 2026-02-21

use crate::camera::Camera;
use crate::scene::ClipPlane;
use crate::transfer::TransferFunction;
use crate::{Frame, SceneError};
use gpui_mesh::{Association, DataSet, Field, FieldData};
use std::sync::Arc;

use gpui_mesh::tetrahedra as tetrahedralize;

/// Cached per-tetrahedron transform: inverse of the edge matrix
/// `[b-a, c-a, d-a]` (column-major), so barycentric weights at sample
/// time are one matrix-vector product instead of a determinant plus
/// three Cramer solves per sample.
type TetInverse = [[f64; 3]; 3];

fn tet_inverse(tet: [[f64; 3]; 4]) -> Option<TetInverse> {
    let (a, b, c, d) = (tet[0], tet[1], tet[2], tet[3]);
    let m = [
        [b[0] - a[0], c[0] - a[0], d[0] - a[0]],
        [b[1] - a[1], c[1] - a[1], d[1] - a[1]],
        [b[2] - a[2], c[2] - a[2], d[2] - a[2]],
    ];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if !det.is_finite() || det.abs() < 1e-300 {
        return None;
    }
    let inv_det = 1.0 / det;
    // Adjugate transpose (cofactor matrix) scaled by 1/det.
    let inverse = [
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det,
        ],
    ];
    inverse.iter().flatten().all(|v| v.is_finite()).then_some(inverse)
}

fn barycentric_with_inverse(a: [f64; 3], inverse: TetInverse, p: [f64; 3]) -> [f64; 4] {
    let rhs = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let w = [
        inverse[0][0] * rhs[0] + inverse[0][1] * rhs[1] + inverse[0][2] * rhs[2],
        inverse[1][0] * rhs[0] + inverse[1][1] * rhs[1] + inverse[1][2] * rhs[2],
        inverse[2][0] * rhs[0] + inverse[2][1] * rhs[1] + inverse[2][2] * rhs[2],
    ];
    [1.0 - w[0] - w[1] - w[2], w[0], w[1], w[2]]
}

/// Conservative check for whether tetrahedron `(corners, inverse)` can contain
/// any point inside axis-aligned box `[box_min, box_max]`.
///
/// Evaluates the exact maximum of each of the 4 linear barycentric functionals
/// over `[box_min, box_max]` plus the tetrahedron's tight AABB. If any
/// barycentric weight has maximum `< -1e-6` across the entire box, no point in
/// the box can satisfy `eval_tet`'s `w >= -1e-9` containment test.
fn tet_overlaps_box(
    corners: [[f64; 3]; 4],
    inverse: TetInverse,
    box_min: [f64; 3],
    box_max: [f64; 3],
) -> bool {
    for axis in 0..3 {
        let mut lo = corners[0][axis];
        let mut hi = lo;
        for c in &corners[1..] {
            lo = lo.min(c[axis]);
            hi = hi.max(c[axis]);
        }
        let pad = (box_max[axis] - box_min[axis]) * 1e-6 + 1e-9;
        if box_max[axis] + pad < lo || box_min[axis] - pad > hi {
            return false;
        }
    }
    let a = corners[0];
    let r0 = [
        box_min[0] - a[0] - (box_max[0] - box_min[0]) * 1e-6,
        box_min[1] - a[1] - (box_max[1] - box_min[1]) * 1e-6,
        box_min[2] - a[2] - (box_max[2] - box_min[2]) * 1e-6,
    ];
    let r1 = [
        box_max[0] - a[0] + (box_max[0] - box_min[0]) * 1e-6,
        box_max[1] - a[1] + (box_max[1] - box_min[1]) * 1e-6,
        box_max[2] - a[2] + (box_max[2] - box_min[2]) * 1e-6,
    ];
    for row in &inverse {
        let mut max_w = 0.0;
        for axis in 0..3 {
            max_w += row[axis] * if row[axis] >= 0.0 { r1[axis] } else { r0[axis] };
        }
        if max_w < -1e-6 {
            return false;
        }
    }
    let g0 = [
        -(inverse[0][0] + inverse[1][0] + inverse[2][0]),
        -(inverse[0][1] + inverse[1][1] + inverse[2][1]),
        -(inverse[0][2] + inverse[1][2] + inverse[2][2]),
    ];
    let mut max_w0 = 1.0;
    for axis in 0..3 {
        max_w0 += g0[axis] * if g0[axis] >= 0.0 { r1[axis] } else { r0[axis] };
    }
    max_w0 >= -1e-6
}

const MACRO_GRID_DIM: usize = 8;
const MACRO_BUCKET_COUNT: usize = MACRO_GRID_DIM * MACRO_GRID_DIM * MACRO_GRID_DIM;

/// Uniform grid indexing tetrahedra by their bounds, for fast sampling.
///
/// Buckets are packed CSR-style (`offsets` + flat `entries`) instead of
/// one `Vec` per cell, and each tetrahedron's inverse transform is
/// cached at build time.
#[derive(Debug)]
struct TetGrid {
    tets: Vec<[u32; 4]>,
    inverses: Vec<TetInverse>,
    origin: [f64; 3],
    cell: [f64; 3],
    dims: [usize; 3],
    offsets: Vec<u32>,
    entries: Vec<u32>,
    /// Tetrahedra whose bounds cover more than `MAX_BUCKETS_PER_TET`
    /// fine buckets. Indexed into an `8x8x8` (`512`-bucket) coarse macro-grid
    /// culled against each tetrahedron's 4 half-spaces so diagonal slivers
    /// and regional background elements neither blow up fine-grid memory nor
    /// disable empty-space skipping globally.
    oversized: Vec<u32>,
    macro_cell: [f64; 3],
    oversized_offsets: Vec<u32>,
    oversized_entries: Vec<u32>,
}

/// Bucket-replication cap per tetrahedron; wider tetrahedra go to
/// [`TetGrid::oversized`]. 512 = an 8x8x8 bucket span, far above what a
/// reasonably graded mesh needs at the chosen grid resolution.
const MAX_BUCKETS_PER_TET: usize = 512;

impl TetGrid {
    fn build(
        dataset: &DataSet,
        field: &Field,
        bounds: gpui_mesh::Bounds,
    ) -> Result<Self, SceneError> {
        let mut tets = Vec::new();
        let mut inverses = Vec::new();
        for cell in 0..dataset.cell_count() {
            let kind = dataset.cells.types[cell];
            if kind.is_volume() {
                let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
                for tet in tetrahedralize(kind, nodes) {
                    if field.valid.is_some()
                        && !tet.iter().all(|&node| field.is_valid(node as usize))
                    {
                        continue;
                    }
                    let corners = tet.map(|node| dataset.positions[node as usize]);
                    if let Some(inverse) = tet_inverse(corners) {
                        tets.push(tet);
                        inverses.push(inverse);
                    }
                }
            }
        }
        // About 8 grid cells per axis per 1000 tets, clamped to sane sizes.
        let resolution = ((tets.len() as f64).cbrt().ceil() as usize).clamp(1, 64);
        let dims = [resolution, resolution, resolution];
        let mut cell = [0.0; 3];
        for axis in 0..3 {
            let extent = bounds.max[axis] - bounds.min[axis];
            cell[axis] = if extent > 0.0 {
                extent / dims[axis] as f64
            } else {
                1.0
            };
        }
        let cell_index = |axis: usize, p: [f64; 3]| {
            (((p[axis] - bounds.min[axis]) / cell[axis]) as usize).min(dims[axis] - 1)
        };
        let range_of = |tet: &[u32; 4]| {
            let mut lo = [usize::MAX; 3];
            let mut hi = [0usize; 3];
            for &node in tet {
                let p = dataset.positions[node as usize];
                for axis in 0..3 {
                    let c = cell_index(axis, p);
                    lo[axis] = lo[axis].min(c);
                    hi[axis] = hi[axis].max(c);
                }
            }
            (lo, hi)
        };
        if tets.len() > u32::MAX as usize {
            return Err(SceneError::ResourceLimit {
                resource: "volume grid tetrahedra",
                requested: tets.len() as u64,
                limit: u64::from(u32::MAX),
            });
        }
        // CSR counts + prefix sum + cursor fill. Counts accumulate in
        // u64 and the total is checked before narrowing to the u32 CSR
        // arrays; the old u32 counters wrapped silently once replicated
        // entries passed 2^32.
        let bucket_count = dims[0] * dims[1] * dims[2];
        let mut counts: Vec<u64> = vec![0; bucket_count + 1];
        let ranges: Vec<([usize; 3], [usize; 3])> = tets.iter().map(range_of).collect();
        let mut oversized: Vec<u32> = Vec::new();
        let spans: Vec<Option<([usize; 3], [usize; 3])>> = ranges
            .iter()
            .enumerate()
            .map(|(index, &(lo, hi))| {
                let span = (hi[0] - lo[0] + 1) * (hi[1] - lo[1] + 1) * (hi[2] - lo[2] + 1);
                if span > MAX_BUCKETS_PER_TET {
                    oversized.push(index as u32);
                    None
                } else {
                    for k in lo[2]..=hi[2] {
                        for j in lo[1]..=hi[1] {
                            for i in lo[0]..=hi[0] {
                                counts[k * dims[1] * dims[0] + j * dims[0] + i + 1] += 1;
                            }
                        }
                    }
                    Some((lo, hi))
                }
            })
            .collect();
        for bucket in 0..bucket_count {
            counts[bucket + 1] += counts[bucket];
        }
        let total_entries = counts[bucket_count];
        if total_entries > u64::from(u32::MAX) {
            return Err(SceneError::ResourceLimit {
                resource: "volume grid bucket entries",
                requested: total_entries,
                limit: u64::from(u32::MAX),
            });
        }
        let offsets: Vec<u32> = counts
            .iter()
            .map(|&count| u32::try_from(count).expect("total checked against u32::MAX"))
            .collect();
        let mut entries: Vec<u32> = vec![0; offsets[bucket_count] as usize];
        let mut cursors = offsets[..bucket_count].to_vec();
        for (index, span) in spans.iter().enumerate() {
            let Some((lo, hi)) = span else { continue };
            for k in lo[2]..=hi[2] {
                for j in lo[1]..=hi[1] {
                    for i in lo[0]..=hi[0] {
                        let bucket = k * dims[1] * dims[0] + j * dims[0] + i;
                        entries[cursors[bucket] as usize] = index as u32;
                        cursors[bucket] += 1;
                    }
                }
            }
        }

        let mut macro_cell = [0.0; 3];
        for axis in 0..3 {
            let extent = bounds.max[axis] - bounds.min[axis];
            macro_cell[axis] = if extent > 0.0 {
                extent / MACRO_GRID_DIM as f64
            } else {
                1.0
            };
        }

        let mut oversized_offsets = vec![0u32; MACRO_BUCKET_COUNT + 1];
        let mut oversized_entries = Vec::new();
        if !oversized.is_empty() {
            let mut macro_counts = vec![0u64; MACRO_BUCKET_COUNT + 1];
            let mut per_tet_macros: Vec<Vec<u16>> = Vec::with_capacity(oversized.len());
            for &tet_index in &oversized {
                let tet = tets[tet_index as usize];
                let corners = tet.map(|node| dataset.positions[node as usize]);
                let inverse = inverses[tet_index as usize];
                let mut mlo = [MACRO_GRID_DIM - 1; 3];
                let mut mhi = [0usize; 3];
                for c in &corners {
                    for axis in 0..3 {
                        let idx = (((c[axis] - bounds.min[axis]) / macro_cell[axis]) as usize)
                            .min(MACRO_GRID_DIM - 1);
                        mlo[axis] = mlo[axis].min(idx);
                        mhi[axis] = mhi[axis].max(idx);
                    }
                }
                let mut touched = Vec::new();
                for mk in mlo[2]..=mhi[2] {
                    let z0 = bounds.min[2] + mk as f64 * macro_cell[2];
                    let z1 = z0 + macro_cell[2];
                    for mj in mlo[1]..=mhi[1] {
                        let y0 = bounds.min[1] + mj as f64 * macro_cell[1];
                        let y1 = y0 + macro_cell[1];
                        for mi in mlo[0]..=mhi[0] {
                            let x0 = bounds.min[0] + mi as f64 * macro_cell[0];
                            let x1 = x0 + macro_cell[0];
                            if tet_overlaps_box(corners, inverse, [x0, y0, z0], [x1, y1, z1]) {
                                let mb = (mk * MACRO_GRID_DIM + mj) * MACRO_GRID_DIM + mi;
                                macro_counts[mb + 1] += 1;
                                touched.push(mb as u16);
                            }
                        }
                    }
                }
                per_tet_macros.push(touched);
            }
            for mb in 0..MACRO_BUCKET_COUNT {
                macro_counts[mb + 1] += macro_counts[mb];
            }
            let total_macro_entries = macro_counts[MACRO_BUCKET_COUNT];
            if total_macro_entries > u64::from(u32::MAX) {
                return Err(SceneError::ResourceLimit {
                    resource: "volume macro-grid bucket entries",
                    requested: total_macro_entries,
                    limit: u64::from(u32::MAX),
                });
            }
            oversized_offsets = macro_counts
                .iter()
                .map(|&c| u32::try_from(c).expect("macro total checked against u32::MAX"))
                .collect();
            oversized_entries = vec![0u32; oversized_offsets[MACRO_BUCKET_COUNT] as usize];
            let mut macro_cursors = oversized_offsets[..MACRO_BUCKET_COUNT].to_vec();
            for (&tet_index, touched) in oversized.iter().zip(per_tet_macros.iter()) {
                for &mb in touched {
                    let mb = mb as usize;
                    oversized_entries[macro_cursors[mb] as usize] = tet_index;
                    macro_cursors[mb] += 1;
                }
            }
        }

        Ok(Self {
            tets,
            inverses,
            origin: bounds.min,
            cell,
            dims,
            offsets,
            entries,
            oversized,
            macro_cell,
            oversized_offsets,
            oversized_entries,
        })
    }

    fn bucket_index(&self, point: [f64; 3]) -> Option<([usize; 3], usize)> {
        let mut grid_index = [0usize; 3];
        for axis in 0..3 {
            let c = ((point[axis] - self.origin[axis]) / self.cell[axis]).floor();
            if c < 0.0 || c >= self.dims[axis] as f64 {
                return None;
            }
            grid_index[axis] = c as usize;
        }
        let bucket = grid_index[2] * self.dims[1] * self.dims[0]
            + grid_index[1] * self.dims[0]
            + grid_index[0];
        Some((grid_index, bucket))
    }

    fn bucket(&self, index: usize) -> &[u32] {
        &self.entries[self.offsets[index] as usize..self.offsets[index + 1] as usize]
    }

    fn macro_bucket_index(&self, point: [f64; 3]) -> Option<([usize; 3], usize)> {
        let mut idx = [0usize; 3];
        for axis in 0..3 {
            let c = ((point[axis] - self.origin[axis]) / self.macro_cell[axis]).floor();
            if c < 0.0 || c >= MACRO_GRID_DIM as f64 {
                return None;
            }
            idx[axis] = c as usize;
        }
        let mb = (idx[2] * MACRO_GRID_DIM + idx[1]) * MACRO_GRID_DIM + idx[0];
        Some((idx, mb))
    }

    fn oversized_bucket(&self, macro_index: usize) -> &[u32] {
        &self.oversized_entries
            [self.oversized_offsets[macro_index] as usize..self.oversized_offsets[macro_index + 1] as usize]
    }

    /// Distance along `dir` to exit the current empty region, when both
    /// the fine grid cell and (if oversized tets exist) the coarse macro-cell
    /// have zero candidates; `None` when the point is outside the grid or
    /// candidates exist.
    fn empty_exit(&self, point: [f64; 3], dir: [f64; 3]) -> Option<f64> {
        let (grid_index, bucket) = self.bucket_index(point)?;
        if !self.bucket(bucket).is_empty() {
            return None;
        }
        let macro_info = if self.oversized.is_empty() {
            None
        } else {
            let (macro_index, mb) = self.macro_bucket_index(point)?;
            if !self.oversized_bucket(mb).is_empty() {
                return None;
            }
            Some(macro_index)
        };
        let mut exit = f64::INFINITY;
        for axis in 0..3 {
            if dir[axis].abs() < 1e-300 {
                continue;
            }
            let boundary = if dir[axis] > 0.0 {
                self.origin[axis] + (grid_index[axis] + 1) as f64 * self.cell[axis]
            } else {
                self.origin[axis] + grid_index[axis] as f64 * self.cell[axis]
            };
            exit = exit.min((boundary - point[axis]) / dir[axis]);
            if let Some(macro_index) = macro_info {
                let macro_boundary = if dir[axis] > 0.0 {
                    self.origin[axis] + (macro_index[axis] + 1) as f64 * self.macro_cell[axis]
                } else {
                    self.origin[axis] + macro_index[axis] as f64 * self.macro_cell[axis]
                };
                exit = exit.min((macro_boundary - point[axis]) / dir[axis]);
            }
        }
        exit.is_finite().then_some(exit.max(0.0))
    }

    fn eval_tet(
        &self,
        tet_index: u32,
        positions: &[[f64; 3]],
        scalars: &[f64],
        point: [f64; 3],
    ) -> Option<f64> {
        let tet = self.tets[tet_index as usize];
        let w = barycentric_with_inverse(
            positions[tet[0] as usize],
            self.inverses[tet_index as usize],
            point,
        );
        if w.iter().all(|&x| x >= -1e-9) {
            let value: f64 = w
                .iter()
                .enumerate()
                .map(|(i, weight)| weight * scalars[tet[i] as usize])
                .sum();
            return value.is_finite().then_some(value);
        }
        None
    }

    fn sample_with_hint(
        &self,
        positions: &[[f64; 3]],
        scalars: &[f64],
        point: [f64; 3],
        last_tet: &mut Option<u32>,
    ) -> Option<f64> {
        if let Some(tet_index) = *last_tet
            && let Some(val) = self.eval_tet(tet_index, positions, scalars, point)
        {
            return Some(val);
        }
        let (_, bucket) = self.bucket_index(point)?;
        let oversized_candidates = if self.oversized.is_empty() {
            &[][..]
        } else if let Some((_, mb)) = self.macro_bucket_index(point) {
            self.oversized_bucket(mb)
        } else {
            &[][..]
        };
        for &tet_index in self.bucket(bucket).iter().chain(oversized_candidates) {
            if Some(tet_index) == *last_tet {
                continue;
            }
            if let Some(val) = self.eval_tet(tet_index, positions, scalars, point) {
                *last_tet = Some(tet_index);
                return Some(val);
            }
        }
        *last_tet = None;
        None
    }

    #[cfg(test)]
    fn sample(&self, positions: &[[f64; 3]], scalars: &[f64], point: [f64; 3]) -> Option<f64> {
        self.sample_with_hint(positions, scalars, point, &mut None)
    }
}

/// Hard cap on march iterations per ray. The step floor (diagonal /
/// 4096) bounds a bounds-clipped ray to 4096 steps in exact
/// arithmetic, so iterations past twice that mean `t += step`
/// stopped advancing `t` in floating point (camera vastly farther
/// than the step); breaking keeps the color accumulated so far
/// instead of hanging the render. Also scales the default sample
/// budget when [`VolumeOptions::sample_budget`] is `None`.
const MAX_MARCH_STEPS_PER_RAY: u32 = 8192;

/// Options for volume raycasting.
#[derive(Debug, Clone)]
pub struct VolumeOptions {
    /// Marching step as a fraction of the bounds diagonal (smaller is finer).
    pub step_fraction: f64,
    /// Planes that cut the volume away (positive side is kept).
    pub clip_planes: Vec<ClipPlane>,
    /// Background RGBA in `[0,1]`.
    pub background: [f32; 4],
    /// Optional total scalar-sample budget for the frame. Pixels past
    /// the budget render as background, bounding worst-case march cost
    /// (progressive refinement hosts raise it across frames). `None`
    /// applies a frame-scaled safety budget of
    /// `pixels * MAX_MARCH_STEPS_PER_RAY`, which a terminating march
    /// cannot reach (the step floor bounds steps per ray); it exists
    /// so a floating-point-stalled march ends instead of hanging.
    pub sample_budget: Option<u64>,
}

impl Default for VolumeOptions {
    fn default() -> Self {
        Self {
            step_fraction: 0.01,
            clip_planes: Vec::new(),
            background: [0.08, 0.09, 0.11, 1.0],
            sample_budget: None,
        }
    }
}

/// A raycaster with a retained tetrahedron grid for one dataset and field.
///
/// Building the grid is the expensive step; retaining it makes per-frame
/// raycasting (movies, interactive camera moves) pay only for marching.
/// Positions and selected scalars share immutable source storage; unrelated
/// fields are not retained. Only tetrahedra with four valid scalar nodes are
/// indexed, so wholly missing fields render as background.
#[derive(Debug)]
pub struct VolumeRenderer {
    positions: Arc<[[f64; 3]]>,
    scalars: Arc<[f64]>,
    /// Per-point validity the grid was built with (tet indexing filter).
    validity: Vec<bool>,
    /// Allocation identities of the cell arrays the grid was built from.
    cells_identity: (usize, usize, usize),
    bounds: gpui_mesh::Bounds,
    grid: TetGrid,
}

impl VolumeRenderer {
    /// Builds the retained grid for a scalar point field.
    ///
    /// # Errors
    ///
    /// Returns an error for an invalid dataset, a missing/non-scalar field,
    /// or a dataset without volume cells.
    pub fn new(dataset: &DataSet, field_name: &str) -> Result<Self, SceneError> {
        dataset.validate()?;
        let field = dataset
            .field(Association::Point, field_name)
            .ok_or_else(|| SceneError::FieldNotFound(field_name.to_string()))?;
        let FieldData::Scalar(scalars) = &field.data else {
            return Err(SceneError::FieldNotFound(field_name.to_string()));
        };
        let bounds = dataset
            .bounds()
            .ok_or_else(|| SceneError::FieldNotFound(field_name.to_string()))?;
        if !dataset.cells.types.iter().any(|kind| kind.is_volume()) {
            return Err(SceneError::FieldNotFound(format!(
                "dataset '{}' holds no volume cells",
                dataset.id
            )));
        }
        let validity = (0..dataset.point_count())
            .map(|point| field.is_valid(point))
            .collect();
        let grid = TetGrid::build(dataset, field, bounds)?;
        Ok(Self {
            positions: dataset.positions.clone(),
            scalars: scalars.clone(),
            validity,
            cells_identity: (
                Arc::as_ptr(&dataset.cells.types).cast::<gpui_mesh::CellType>() as usize,
                Arc::as_ptr(&dataset.cells.offsets).cast::<u64>() as usize,
                Arc::as_ptr(&dataset.cells.connectivity).cast::<u32>() as usize,
            ),
            bounds,
            grid,
        })
    }

    /// Replace the scalar field, reusing the retained grid when the
    /// dataset geometry (positions and cells allocations) and the
    /// field's validity pattern are unchanged.
    ///
    /// Returns `true` when only scalars were swapped. Otherwise the
    /// grid (and cached tet transforms) are rebuilt for the new field.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`new`](Self::new).
    pub fn update_field(
        &mut self,
        dataset: &DataSet,
        field_name: &str,
    ) -> Result<bool, SceneError> {
        dataset.validate()?;
        let field = dataset
            .field(Association::Point, field_name)
            .ok_or_else(|| SceneError::FieldNotFound(field_name.to_string()))?;
        let FieldData::Scalar(scalars) = &field.data else {
            return Err(SceneError::FieldNotFound(field_name.to_string()));
        };
        let same_geometry = Arc::ptr_eq(&dataset.positions, &self.positions)
            && dataset.bounds() == Some(self.bounds)
            && self.cells_identity
                == (
                    Arc::as_ptr(&dataset.cells.types).cast::<gpui_mesh::CellType>() as usize,
                    Arc::as_ptr(&dataset.cells.offsets).cast::<u64>() as usize,
                    Arc::as_ptr(&dataset.cells.connectivity).cast::<u32>() as usize,
                );
        if same_geometry
            && scalars.len() == self.scalars.len()
            && (0..dataset.point_count()).all(|point| field.is_valid(point) == self.validity[point])
        {
            self.scalars = scalars.clone();
            return Ok(true);
        }
        *self = Self::new(dataset, field_name)?;
        Ok(false)
    }

    /// Raycasts one frame from a camera.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid dimensions, exceeded default memory limits,
    /// allocation failure, or a singular camera matrix.
    pub fn render(
        &self,
        transfer: &TransferFunction,
        camera: &Camera,
        width: u32,
        height: u32,
        options: &VolumeOptions,
    ) -> Result<Frame, SceneError> {
        self.render_with_limits(
            transfer,
            camera,
            width,
            height,
            options,
            crate::RenderLimits::default(),
        )
    }

    /// Raycasts a frame within explicit working-memory limits.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid dimensions, exceeded limits, allocation
    /// failure, or a singular camera matrix.
    pub fn render_with_limits(
        &self,
        transfer: &TransferFunction,
        camera: &Camera,
        width: u32,
        height: u32,
        options: &VolumeOptions,
        limits: crate::RenderLimits,
    ) -> Result<Frame, SceneError> {
        self.render_inner(transfer, camera, width, height, options, limits, None)
    }

    /// Raycasts a frame that stops early when `cancel` is set (checked
    /// per row). Cancelled rows keep the background, so callers get a
    /// usable partial frame instead of waiting for a full march.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`render_with_limits`](Self::render_with_limits).
    pub fn render_cancellable(
        &self,
        transfer: &TransferFunction,
        camera: &Camera,
        width: u32,
        height: u32,
        options: &VolumeOptions,
        limits: crate::RenderLimits,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Frame, SceneError> {
        self.render_inner(
            transfer,
            camera,
            width,
            height,
            options,
            limits,
            Some(cancel),
        )
    }

    fn render_inner(
        &self,
        transfer: &TransferFunction,
        camera: &Camera,
        width: u32,
        height: u32,
        options: &VolumeOptions,
        limits: crate::RenderLimits,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> Result<Frame, SceneError> {
        let transfer = transfer.prepare()?;
        crate::scene::validate_rgba(options.background)?;
        let pixels = limits.pixel_count(width, height, 4)?;
        let positions = &self.positions;
        let scalars: &[f64] = &self.scalars;
        let bounds = self.bounds;
        let grid = &self.grid;
        let aspect = width as f32 / height as f32;
        let origin = bounds.center();
        let rays = camera.ray_grid_relative_to(origin, aspect)?;
        let local_bounds = gpui_mesh::Bounds {
            min: std::array::from_fn(|axis| bounds.min[axis] - origin[axis]),
            max: std::array::from_fn(|axis| bounds.max[axis] - origin[axis]),
        };
        let planes = crate::scene::local_planes(&options.clip_planes, origin)?;
        let diagonal = bounds.diagonal();
        // The step floor bounds a bounds-clipped ray to at most 4096
        // steps; MAX_MARCH_STEPS_PER_RAY doubles that as the hard
        // iteration cap.
        let step = (diagonal * options.step_fraction).max(diagonal / 4096.0);
        let bg = options.background;

        let mut rgba = crate::limits::frame_buffer(pixels * 4, 0u8)?;
        if grid.tets.is_empty() || options.sample_budget == Some(0) {
            for index in (0..rgba.len()).step_by(4) {
                write_pixel(&mut rgba, index, bg);
            }
            return Ok(Frame {
                width,
                height,
                rgba,
            });
        }
        let opacity_lut: [f32; 256] =
            std::array::from_fn(|i| step_opacity(i as f64 / 255.0, step, diagonal));
        // When `options.sample_budget` is `None`, each ray is already bounded by
        // `MAX_MARCH_STEPS_PER_RAY`, so avoid touching any shared atomic counter.
        // When a budget is set, batch ray-local counts into `samples_used` every
        // `SAMPLE_BUDGET_BATCH` samples and at ray end to avoid per-step RMWs.
        const SAMPLE_BUDGET_BATCH: u64 = 64;
        let sample_budget = options.sample_budget;
        let samples_used = std::sync::atomic::AtomicU64::new(0);
        let row_stride = width as usize * 4;

        let render_rows = |y_start: u32, out_slice: &mut [u8]| {
            let row_count = (out_slice.len() / row_stride) as u32;
            for local_y in 0..row_count {
                let y = y_start + local_y;
                if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
                    for index in (local_y as usize * row_stride..out_slice.len()).step_by(4) {
                        write_pixel(out_slice, index, bg);
                    }
                    break;
                }
                for x in 0..width {
                    let idx = (local_y as usize * width as usize + x as usize) * 4;
                    let mut ray_remaining = if let Some(budget) = sample_budget {
                        let used = samples_used.load(std::sync::atomic::Ordering::Relaxed);
                        if used >= budget {
                            write_pixel(out_slice, idx, bg);
                            continue;
                        }
                        budget - used
                    } else {
                        u64::MAX
                    };
                    // Analytic near/far-plane rays preserve both orthographic
                    // projection and local precision, without per-pixel inversion.
                    let ndc_x = (x as f32 + 0.5) / width as f32 * 2.0 - 1.0;
                    let ndc_y = 1.0 - (y as f32 + 0.5) / height as f32 * 2.0;
                    let [near_point, far_point] = rays.segment([ndc_x, ndc_y]);
                    let mut dir =
                        std::array::from_fn::<_, 3, _>(|axis| far_point[axis] - near_point[axis]);
                    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
                    if len < 1e-300 {
                        write_pixel(out_slice, idx, bg);
                        continue;
                    }
                    dir = [dir[0] / len, dir[1] / len, dir[2] / len];
                    let Some((t_enter, t_exit)) = ray_bounds(near_point, dir, local_bounds) else {
                        write_pixel(out_slice, idx, bg);
                        continue;
                    };
                    let t_exit = t_exit.min(len);
                    // Front-to-back compositing with early termination.
                    let mut accumulated = [0.0f32; 4];
                    let mut last_tet: Option<u32> = None;
                    let mut t = t_enter;
                    let mut steps = 0u32;
                    let mut ray_samples = 0u64;
                    while t < t_exit && accumulated[3] < 0.98 {
                        steps += 1;
                        if steps > MAX_MARCH_STEPS_PER_RAY {
                            break;
                        }
                        let point = [
                            near_point[0] + dir[0] * t,
                            near_point[1] + dir[1] * t,
                            near_point[2] + dir[2] * t,
                        ];
                        let dataset_point = std::array::from_fn(|axis| point[axis] + origin[axis]);
                        // Empty-space skipping: jump over grid cells with no
                        // candidate tetrahedra instead of stepping through.
                        if last_tet.is_none()
                            && let Some(exit) = grid.empty_exit(dataset_point, dir)
                        {
                            t += exit.max(step);
                            continue;
                        }
                        t += step;
                        if planes.iter().any(|plane| plane.distance(point) < 0.0) {
                            continue;
                        }
                        if let Some(budget) = sample_budget {
                            if ray_remaining == 0 {
                                break;
                            }
                            if ray_samples >= SAMPLE_BUDGET_BATCH {
                                let total = samples_used
                                    .fetch_add(ray_samples, std::sync::atomic::Ordering::Relaxed)
                                    .saturating_add(ray_samples);
                                ray_samples = 0;
                                if total >= budget {
                                    break;
                                }
                                ray_remaining = budget - total;
                            }
                            ray_samples += 1;
                            ray_remaining -= 1;
                        }
                        let Some(value) = grid.sample_with_hint(
                            positions,
                            scalars,
                            dataset_point,
                            &mut last_tet,
                        ) else {
                            continue;
                        };
                        let colour = transfer.map(value);
                        if colour[3] <= 0.0 {
                            continue;
                        }
                        let alpha = lookup_step_opacity(&opacity_lut, colour[3]);
                        let weight = (1.0 - accumulated[3]) * alpha;
                        accumulated[0] += weight * colour[0];
                        accumulated[1] += weight * colour[1];
                        accumulated[2] += weight * colour[2];
                        accumulated[3] += weight;
                    }
                    if ray_samples > 0 {
                        samples_used.fetch_add(ray_samples, std::sync::atomic::Ordering::Relaxed);
                    }
                    let remaining = 1.0 - accumulated[3];
                    let alpha = accumulated[3] + remaining * bg[3];
                    let mut out = [0.0; 4];
                    if alpha > 0.0 {
                        for channel in 0..3 {
                            out[channel] =
                                (accumulated[channel] + remaining * bg[channel] * bg[3]) / alpha;
                        }
                    }
                    out[3] = alpha;
                    write_pixel(out_slice, idx, out);
                }
            }
        };

        #[cfg(target_family = "wasm")]
        render_rows(0, &mut rgba);

        #[cfg(not(target_family = "wasm"))]
        {
            let threads = std::thread::available_parallelism()
                .map_or(1, std::num::NonZero::get)
                .min(height as usize);
            if threads <= 1 || height < 8 || pixels < 256 {
                render_rows(0, &mut rgba);
            } else {
                let rows_per_worker = (height as usize).div_ceil(threads);
                let chunk_bytes = rows_per_worker * row_stride;
                std::thread::scope(|scope| {
                    for (worker_idx, slice) in rgba.chunks_mut(chunk_bytes).enumerate() {
                        let y_start = (worker_idx * rows_per_worker) as u32;
                        let render_fn = &render_rows;
                        scope.spawn(move || render_fn(y_start, slice));
                    }
                });
            }
        }
        Ok(Frame {
            width,
            height,
            rgba,
        })
    }
}

/// Raycasts a volume dataset coloured by a scalar point field.
///
/// One-shot convenience over [`VolumeRenderer`]; retain a renderer when
/// raycasting more than one frame of the same dataset.
///
/// # Errors
///
/// Returns an error for a missing or non-scalar field, a zero size, or a
/// dataset without volume cells.
pub fn raycast_volume(
    dataset: &DataSet,
    field_name: &str,
    transfer: &TransferFunction,
    camera: &Camera,
    width: u32,
    height: u32,
    options: &VolumeOptions,
) -> Result<Frame, SceneError> {
    VolumeRenderer::new(dataset, field_name)?.render(transfer, camera, width, height, options)
}

/// Exponential step-length opacity correction.
///
/// The transfer alpha is defined per reference step
/// (`diagonal / 64`, the historical step the linear correction was
/// calibrated at); a march step of length `step` absorbs
/// `1 - (1 - alpha)^(step / reference)`, so a homogeneous slab renders
/// (nearly) step-size independent instead of only converging as the
/// step shrinks.
fn step_opacity(alpha: f64, step: f64, diagonal: f64) -> f32 {
    let reference = diagonal / 64.0;
    if reference.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) || alpha <= 0.0 {
        return 0.0;
    }
    if alpha >= 1.0 {
        return 1.0;
    }
    (1.0 - (1.0 - alpha).powf(step / reference)).clamp(0.0, 1.0) as f32
}

#[inline]
fn lookup_step_opacity(lut: &[f32; 256], alpha: f32) -> f32 {
    if alpha <= 0.0 {
        return 0.0;
    }
    if alpha >= 1.0 {
        return lut[255];
    }
    let scaled = alpha * 255.0;
    let idx = (scaled as usize).min(254);
    let frac = scaled - idx as f32;
    lut[idx] + (lut[idx + 1] - lut[idx]) * frac
}

fn write_pixel(rgba: &mut [u8], idx: usize, colour: [f32; 4]) {
    rgba[idx] = (colour[0].clamp(0.0, 1.0) * 255.0) as u8;
    rgba[idx + 1] = (colour[1].clamp(0.0, 1.0) * 255.0) as u8;
    rgba[idx + 2] = (colour[2].clamp(0.0, 1.0) * 255.0) as u8;
    rgba[idx + 3] = (colour[3].clamp(0.0, 1.0) * 255.0) as u8;
}

/// Slab intersection of a ray with the dataset bounds.
fn ray_bounds(origin: [f64; 3], dir: [f64; 3], bounds: gpui_mesh::Bounds) -> Option<(f64, f64)> {
    let mut t_min = 0.0f64;
    let mut t_max = f64::INFINITY;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-300 {
            if origin[axis] < bounds.min[axis] || origin[axis] > bounds.max[axis] {
                return None;
            }
            continue;
        }
        let mut t1 = (bounds.min[axis] - origin[axis]) / dir[axis];
        let mut t2 = (bounds.max[axis] - origin[axis]) / dir[axis];
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        t_min = t_min.max(t1);
        t_max = t_max.min(t2);
        if t_min > t_max {
            return None;
        }
    }
    Some((t_min, t_max))
}

/// Inverts a column-major 4x4 matrix; `None` when singular.
#[must_use]
pub fn invert4(m: [f32; 16]) -> Option<[f32; 16]> {
    // Augment with identity and Gauss-Jordan eliminate in f64.
    let mut a = [[0.0f64; 8]; 4];
    for row in 0..4 {
        for col in 0..4 {
            a[row][col] = f64::from(m[col * 4 + row]);
        }
        a[row][4 + row] = 1.0;
    }
    for col in 0..4 {
        let pivot = (col..4).max_by(|&r1, &r2| {
            a[r1][col]
                .abs()
                .partial_cmp(&a[r2][col].abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        })?;
        if a[pivot][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, pivot);
        let divisor = a[col][col];
        for value in &mut a[col] {
            *value /= divisor;
        }
        for row in 0..4 {
            if row != col {
                let factor = a[row][col];
                let pivot_row = a[col];
                for (j, value) in a[row].iter_mut().enumerate() {
                    *value -= factor * pivot_row[j];
                }
            }
        }
    }
    let mut out = [0.0f32; 16];
    for row in 0..4 {
        for col in 0..4 {
            out[col * 4 + row] = a[row][4 + col] as f32;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::multiply;
    use gpui_mesh::Field;

    fn constant_volume() -> (DataSet, VolumeRenderer) {
        let dataset = DataSet::structured_grid("slab", [3, 3, 3], [0.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", vec![0.5; 27]));
        let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
        (dataset, renderer)
    }

    #[test]
    fn domain_spanning_tet_goes_oversized_and_still_samples() {
        // A 10x10x10 grid (thousands of tets, 16^3 buckets) plus one
        // tetrahedron spanning the whole domain. Replicating the big
        // tet into every bucket it touches is the unbounded case; it
        // must land on the oversized list and still be sampled.
        let grid = DataSet::structured_grid("g", [10, 10, 10], [0.0; 3], [1.0; 3]).unwrap();
        let mut positions: Vec<[f64; 3]> = grid.positions.to_vec();
        let big_base = positions.len() as u32;
        positions.extend_from_slice(&[
            [0.0, 0.0, 0.0],
            [30.0, 0.0, 0.0],
            [0.0, 30.0, 0.0],
            [0.0, 0.0, 30.0],
        ]);
        let mut cells: Vec<(gpui_mesh::CellType, Vec<u32>)> = (0..grid.cell_count())
            .map(|cell| {
                (
                    grid.cells.types[cell],
                    grid.cells.cell(cell).unwrap().to_vec(),
                )
            })
            .collect();
        cells.push((
            gpui_mesh::CellType::Tetra,
            vec![big_base, big_base + 1, big_base + 2, big_base + 3],
        ));
        let refs: Vec<(gpui_mesh::CellType, &[u32])> =
            cells.iter().map(|(t, n)| (*t, n.as_slice())).collect();
        let mut scalars = vec![0.5; grid.point_count()];
        scalars.extend_from_slice(&[3.0; 4]);
        let dataset = DataSet::new("mixed", positions, gpui_mesh::Cells::from_cells(&refs))
            .with_field(Field::scalar("p", scalars.clone()));
        let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
        let grid_ref = &renderer.grid;
        assert_eq!(grid_ref.oversized.len(), 1);
        assert!(
            grid_ref.entries.len() <= grid_ref.tets.len() * MAX_BUCKETS_PER_TET,
            "entries {} for {} tets",
            grid_ref.entries.len(),
            grid_ref.tets.len()
        );
        // Inside the big tet, outside the grid: only the oversized
        // scan can find it.
        let outside = grid_ref.sample(&dataset.positions, &scalars, [15.0, 1.0, 1.0]);
        assert_eq!(outside, Some(3.0));
        // Inside the grid the bucket tet wins (checked first).
        let inside = grid_ref.sample(&dataset.positions, &scalars, [4.5, 4.5, 4.5]);
        assert_eq!(inside, Some(0.5));
    }

    #[test]
    fn step_opacity_is_exponential_and_step_independent() {
        // Doubling the step must compose to the same absorption.
        let one = step_opacity(0.5, 0.02, 1.0);
        let two = step_opacity(0.5, 0.01, 1.0);
        let composed = 1.0 - (1.0 - two) * (1.0 - two);
        assert!((f64::from(one) - f64::from(composed)).abs() < 1e-6);
    }

    #[test]
    fn tet_inverse_rejects_nan_and_overflowing_inverses() {
        assert!(tet_inverse([[f64::NAN; 3]; 4]).is_none());
        // Near-singular tet whose det >= 1e-300 overflows cofactor * inv_det to Inf.
        let extreme = [
            [0.0, 0.0, 0.0],
            [1e150, 0.0, 0.0],
            [0.0, 1e150, 0.0],
            [0.0, 0.0, 1e-590],
        ];
        assert!(tet_inverse(extreme).is_none());
        let overflow_cofactor = [
            [0.0, 0.0, 0.0],
            [1e100, 0.0, 0.0],
            [0.0, 1e100, 0.0],
            [1e100, 1e100, 1e-495],
        ];
        assert!(tet_inverse(overflow_cofactor).is_none());
    }

    #[test]
    fn homogeneous_slab_render_converges_across_step_sizes() {
        let (dataset, renderer) = constant_volume();
        let camera = Camera::fitted(dataset.bounds().unwrap());
        let center = |frame: &Frame| -> [u8; 4] {
            let idx = ((frame.height / 2 * frame.width + frame.width / 2) * 4) as usize;
            frame.rgba[idx..idx + 4].try_into().unwrap()
        };
        let render_at = |step_fraction: f64| {
            renderer
                .render(
                    &TransferFunction::viridis([0.0, 1.0]),
                    &camera,
                    16,
                    16,
                    &VolumeOptions {
                        step_fraction,
                        ..Default::default()
                    },
                )
                .unwrap()
        };
        let coarse = center(&render_at(0.04));
        let mid = center(&render_at(0.01));
        let fine = center(&render_at(0.0025));
        let drift = |a: [u8; 4], b: [u8; 4]| {
            (0..3)
                .map(|c| (i32::from(a[c]) - i32::from(b[c])).unsigned_abs())
                .max()
                .unwrap()
        };
        // Exponential correction: refinement changes shrink and the
        // coarse render is already close to the fine limit.
        assert!(
            drift(mid, fine) <= drift(coarse, mid),
            "not converging: {coarse:?} {mid:?} {fine:?}"
        );
        assert!(
            drift(coarse, fine) <= 6,
            "step dependence too large: {coarse:?} vs {fine:?}"
        );
    }

    #[test]
    fn field_update_reuses_grid_only_for_same_validity_pattern() {
        let (mut dataset, mut renderer) = constant_volume();
        dataset.point_data[0] = Field::scalar("p", vec![0.9; 27]);
        assert!(renderer.update_field(&dataset, "p").unwrap());
        // Masking changes which tets are indexed: full rebuild.
        dataset.point_data[0].valid = Some(vec![false; 27].into());
        assert!(!renderer.update_field(&dataset, "p").unwrap());
        assert!(renderer.grid.tets.is_empty());
    }

    #[test]
    fn default_budget_never_cuts_a_legitimate_march() {
        let (dataset, renderer) = constant_volume();
        let camera = Camera::fitted(dataset.bounds().unwrap());
        let render_with = |sample_budget: Option<u64>| {
            renderer
                .render(
                    &TransferFunction::viridis([0.0, 1.0]),
                    &camera,
                    16,
                    16,
                    &VolumeOptions {
                        // Finest allowed march: clamps to the 4096-step floor.
                        step_fraction: 1e-12,
                        sample_budget,
                        ..Default::default()
                    },
                )
                .unwrap()
        };
        let defaulted = render_with(None);
        let unbounded = render_with(Some(u64::MAX));
        assert_eq!(defaulted.rgba, unbounded.rgba);
    }

    #[test]
    fn sample_budget_and_cancellation_bound_the_march() {
        let (dataset, renderer) = constant_volume();
        let camera = Camera::fitted(dataset.bounds().unwrap());
        let background = [0.2, 0.4, 0.6, 1.0];
        let frame = renderer
            .render(
                &TransferFunction::viridis([0.0, 1.0]),
                &camera,
                16,
                16,
                &VolumeOptions {
                    background,
                    sample_budget: Some(0),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(
            frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [51, 102, 153, 255])
        );
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let frame = renderer
            .render_cancellable(
                &TransferFunction::viridis([0.0, 1.0]),
                &camera,
                16,
                16,
                &VolumeOptions {
                    background,
                    ..Default::default()
                },
                crate::RenderLimits::default(),
                &cancel,
            )
            .unwrap();
        assert!(
            frame
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [51, 102, 153, 255])
        );
        // A small positive budget (smaller than a full frame's samples) must
        // stop marching early and leave remaining pixels at background.
        let full = renderer
            .render(
                &TransferFunction::viridis([0.0, 1.0]),
                &camera,
                16,
                16,
                &VolumeOptions {
                    background,
                    ..Default::default()
                },
            )
            .unwrap();
        let budgeted = renderer
            .render(
                &TransferFunction::viridis([0.0, 1.0]),
                &camera,
                16,
                16,
                &VolumeOptions {
                    background,
                    sample_budget: Some(32),
                    ..Default::default()
                },
            )
            .unwrap();
        let bg_pixel = [51, 102, 153, 255];
        let full_lit = full
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p != bg_pixel)
            .count();
        let budgeted_lit = budgeted
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| **p != bg_pixel)
            .count();
        assert!(
            budgeted_lit < full_lit,
            "budgeted render ({budgeted_lit} lit) should march fewer pixels than full ({full_lit} lit)"
        );
    }

    #[test]
    fn missing_volume_support_excludes_finite_placeholders_and_masked_nans() {
        let malformed = DataSet::structured_grid("short", [2; 3], [0.0; 3], [1.0; 3])
            .unwrap()
            .with_field(gpui_mesh::Field::scalar("p", vec![0.5; 7]));
        assert!(matches!(
            VolumeRenderer::new(&malformed, "p"),
            Err(SceneError::Mesh(
                gpui_mesh::MeshError::FieldLengthMismatch { .. }
            ))
        ));
        for placeholder in [123.0, f64::NAN] {
            let mut field = gpui_mesh::Field::scalar("p", vec![placeholder; 8]);
            field.valid = Some(vec![false; 8].into());
            let dataset = DataSet::structured_grid("missing", [2; 3], [0.0; 3], [1.0; 3])
                .unwrap()
                .with_field(field);
            let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
            assert!(renderer.grid.tets.is_empty());
            let options = VolumeOptions {
                background: [0.2, 0.4, 0.6, 1.0],
                ..Default::default()
            };
            let frame = renderer
                .render(
                    &TransferFunction::viridis([0.0, 1.0]),
                    &Camera::fitted(dataset.bounds().unwrap()),
                    24,
                    24,
                    &options,
                )
                .unwrap();
            assert!(
                frame
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| *pixel == [51, 102, 153, 255])
            );
        }
        let mut field = gpui_mesh::Field::scalar("p", vec![0.5; 8]);
        field.valid = Some(vec![true, false, true, true, true, true, true, true].into());
        let dataset = DataSet::structured_grid("partial", [2; 3], [0.0; 3], [1.0; 3])
            .unwrap()
            .with_field(field);
        let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
        assert_eq!(renderer.grid.tets.len(), 4);
        assert_eq!(
            renderer
                .grid
                .sample(&renderer.positions, &renderer.scalars, [0.9, 0.1, 0.1]),
            None
        );
        assert!(
            renderer
                .grid
                .sample(&renderer.positions, &renderer.scalars, [0.1, 0.9, 0.5])
                .is_some()
        );
    }

    #[test]
    fn retained_volume_shares_geometry_and_scalars_without_retaining_other_fields() {
        let dataset = DataSet::structured_grid("shared", [2; 3], [0.0; 3], [1.0; 3])
            .unwrap()
            .with_field(gpui_mesh::Field::scalar("p", vec![0.5; 8]))
            .with_field(gpui_mesh::Field::vector("unrelated", vec![[1.0; 3]; 8]));
        let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
        let FieldData::Scalar(scalars) = &dataset.point_data[0].data else {
            unreachable!()
        };
        let FieldData::Vector(unrelated) = &dataset.point_data[1].data else {
            unreachable!()
        };
        assert!(Arc::ptr_eq(&renderer.positions, &dataset.positions));
        assert!(Arc::ptr_eq(&renderer.scalars, scalars));
        let weak_selected = Arc::downgrade(scalars);
        let weak_unrelated = Arc::downgrade(unrelated);
        drop(dataset);
        assert!(weak_selected.upgrade().is_some());
        assert!(weak_unrelated.upgrade().is_none());
        drop(renderer);
        assert!(weak_selected.upgrade().is_none());
    }

    fn gaussian_room() -> DataSet {
        let mut ds = DataSet::structured_grid("room", [10, 10, 10], [-1.0; 3], [0.2; 3]).unwrap();
        let values: Vec<f64> = ds
            .positions
            .iter()
            .map(|p| {
                let d2 = p[0] * p[0] + p[1] * p[1] + p[2] * p[2];
                (-2.0 * d2).exp()
            })
            .collect();
        ds.point_data.push(Field::scalar("pressure", values));
        ds
    }

    #[test]
    fn raycast_sees_the_gaussian_core() {
        let ds = gaussian_room();
        // Transfer: transparent at 0, opaque white-ish at 1 via viridis alpha 1.
        let transfer = TransferFunction::viridis([0.0, 1.0]);
        let camera = Camera::fitted(ds.bounds().unwrap());
        let frame = raycast_volume(
            &ds,
            "pressure",
            &transfer,
            &camera,
            48,
            48,
            &VolumeOptions::default(),
        )
        .unwrap();
        // Centre pixel accumulated far more than a corner pixel.
        let centre = ((24 * 48 + 24) * 4) as usize;
        let corner = 0usize;
        assert!(
            frame.rgba[centre] > frame.rgba[corner],
            "centre {} vs corner {}",
            frame.rgba[centre],
            frame.rgba[corner]
        );
    }

    #[test]
    fn clipping_half_the_volume_darkens_the_centre_ray() {
        let ds = gaussian_room();
        let transfer = TransferFunction::viridis([0.0, 1.0]);
        let camera = Camera::fitted(ds.bounds().unwrap());
        let full = raycast_volume(
            &ds,
            "pressure",
            &transfer,
            &camera,
            32,
            32,
            &VolumeOptions::default(),
        )
        .unwrap();
        let clipped = raycast_volume(
            &ds,
            "pressure",
            &transfer,
            &camera,
            32,
            32,
            &VolumeOptions {
                clip_planes: vec![ClipPlane {
                    origin: [0.0, 0.0, 0.0],
                    normal: [-1.0, 0.0, 0.0],
                }],
                ..VolumeOptions::default()
            },
        )
        .unwrap();
        let sum = |f: &Frame| -> u64 { f.rgba.iter().map(|b| u64::from(*b)).sum() };
        assert_ne!(sum(&clipped), sum(&full));
    }

    #[test]
    fn volume_plane_equations_ignore_normal_scale_and_tangential_origins() {
        let ds = gaussian_room();
        let renderer = VolumeRenderer::new(&ds, "pressure").unwrap();
        let camera = Camera::fitted(ds.bounds().unwrap());
        let transfer = TransferFunction::viridis([0.0, 1.0]);
        let mut options = VolumeOptions {
            clip_planes: vec![ClipPlane {
                origin: [0.125, 0.0, 0.0],
                normal: [1.0, 1.0, 0.0],
            }],
            ..VolumeOptions::default()
        };
        let reference = renderer
            .render(&transfer, &camera, 24, 24, &options)
            .unwrap();
        for magnitude in [1e-300, 1e300] {
            options.clip_planes[0] = ClipPlane {
                origin: [1e12 + 0.125, -1e12, 1e250],
                normal: [magnitude, magnitude, 0.0],
            };
            assert_eq!(
                reference.rgba,
                renderer
                    .render(&transfer, &camera, 24, 24, &options)
                    .unwrap()
                    .rgba
            );
        }
        options.clip_planes[0].normal[0] = f64::NAN;
        assert!(matches!(
            renderer.render(&transfer, &camera, 24, 24, &options),
            Err(SceneError::InvalidClipPlane(_))
        ));
    }

    #[test]
    fn invert_round_trips() {
        let camera = Camera::default();
        let m = camera.view_projection(1.5);
        let inverse = invert4(m).unwrap();
        let product = multiply(inverse, m);
        for i in 0..4 {
            assert!(
                (product[i * 4 + i] - 1.0).abs() < 1e-4,
                "diag {i}: {}",
                product[i * 4 + i]
            );
        }
    }

    #[test]
    fn orthographic_volume_size_is_distance_invariant_and_obeys_near_far() {
        let dataset = DataSet::structured_grid("box", [3; 3], [-1.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", vec![0.5; 27]));
        let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
        let transfer = TransferFunction::from_stops([0.0, 1.0], &[(0.0, [1.0, 0.0, 0.0, 0.2])]);
        let options = VolumeOptions {
            background: [0.0, 0.0, 0.0, 1.0],
            ..VolumeOptions::default()
        };
        let camera = Camera {
            azimuth: 0.0,
            elevation: 0.0,
            distance: 2.5,
            near: 0.1,
            far: 8.0,
            projection: crate::Projection::Orthographic { half_height: 1.5 },
            ..Camera::default()
        };
        let draw = |camera: &Camera| {
            renderer
                .render(&transfer, camera, 24, 24, &options)
                .unwrap()
        };
        let reference = draw(&camera);
        assert!(
            reference
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[0] > 10)
                .count()
                > 100
        );
        assert_eq!(
            reference.rgba,
            draw(&Camera {
                distance: 5.5,
                ..camera
            })
            .rgba
        );
        for clipped in [
            Camera {
                distance: 3.0,
                far: 1.5,
                ..camera
            },
            Camera {
                distance: 3.0,
                near: 4.5,
                ..camera
            },
        ] {
            assert!(
                draw(&clipped)
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|pixel| *pixel == [0, 0, 0, 255])
            );
        }
    }

    #[test]
    fn volume_compositing_retains_background_and_sample_alpha() {
        let dataset = DataSet::structured_grid("alpha", [3; 3], [-1.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar("p", vec![0.5; 27]));
        let renderer = VolumeRenderer::new(&dataset, "p").unwrap();
        let camera = Camera {
            azimuth: 0.0,
            elevation: 0.0,
            distance: 3.0,
            projection: crate::Projection::Orthographic { half_height: 1.5 },
            ..Camera::default()
        };
        let transfer =
            |alpha| TransferFunction::from_stops([0.0, 1.0], &[(0.0, [1.0, 0.0, 0.0, alpha])]);
        let options = |background| VolumeOptions {
            background,
            ..VolumeOptions::default()
        };
        let clear = renderer
            .render(
                &transfer(0.0),
                &camera,
                24,
                24,
                &options([0.2, 0.4, 0.6, 0.25]),
            )
            .unwrap();
        assert!(
            clear
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [51, 102, 153, 63])
        );
        let red = renderer
            .render(
                &transfer(0.01),
                &camera,
                24,
                24,
                &options([0.0, 0.0, 1.0, 0.0]),
            )
            .unwrap();
        let center = &red.rgba[((12 * 24 + 12) * 4) as usize..][..4];
        assert_eq!(&center[..3], &[255, 0, 0]);
        assert!(center[3] > 0 && center[3] < 255);
        let mixed = renderer
            .render(
                &transfer(0.01),
                &camera,
                24,
                24,
                &options([0.0, 0.0, 1.0, 0.5]),
            )
            .unwrap();
        let center = &mixed.rgba[((12 * 24 + 12) * 4) as usize..][..4];
        assert!(center[0] > 0 && center[2] > 0 && center[3] > 127 && center[3] < 255);
        assert!((u16::from(center[0]) + u16::from(center[2])).abs_diff(255) <= 2);
    }

    #[test]
    fn invalid_volume_materials_fail_instead_of_entering_the_ray_loop() {
        let ds = gaussian_room();
        let renderer = VolumeRenderer::new(&ds, "pressure").unwrap();
        let camera = Camera::fitted(ds.bounds().unwrap());
        assert!(matches!(
            renderer.render(
                &TransferFunction::viridis([f64::NAN, 1.0]),
                &camera,
                16,
                16,
                &VolumeOptions::default()
            ),
            Err(SceneError::InvalidMaterial(_))
        ));
        let options = VolumeOptions {
            background: [f32::NAN; 4],
            ..VolumeOptions::default()
        };
        assert!(matches!(
            renderer.render(
                &TransferFunction::viridis([0.0, 1.0]),
                &camera,
                16,
                16,
                &options
            ),
            Err(SceneError::InvalidMaterial(_))
        ));
    }

    #[test]
    fn volume_rays_preserve_coverage_after_large_fractional_translation() {
        let transfer = TransferFunction::from_stops([0.0, 1.0], &[(0.0, [1.0, 0.0, 0.0, 0.2])]);
        let options = VolumeOptions {
            background: [0.0, 0.0, 0.0, 1.0],
            ..VolumeOptions::default()
        };
        let mut reference: Option<Vec<u8>> = None;
        for offset in [0.0, 1e9 + 0.125, 1e12 + 0.125] {
            let dataset =
                DataSet::structured_grid("translated", [3; 3], [offset - 1.0; 3], [1.0; 3])
                    .unwrap()
                    .with_field(Field::scalar("p", vec![0.5; 27]));
            let camera = Camera::fitted(dataset.bounds().unwrap());
            let frame = VolumeRenderer::new(&dataset, "p")
                .unwrap()
                .render(&transfer, &camera, 24, 24, &options)
                .unwrap();
            if let Some(reference) = &reference {
                let error: usize = reference
                    .iter()
                    .zip(&frame.rgba)
                    .map(|(a, b)| usize::from(a.abs_diff(*b)))
                    .sum();
                assert!(
                    error <= frame.rgba.len(),
                    "mean byte error <= 1, offset {offset}, error {error}"
                );
                assert_eq!(
                    reference
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[0] > 0)
                        .count(),
                    frame
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| p[0] > 0)
                        .count()
                );
            } else {
                reference = Some(frame.rgba);
            }
        }
    }
}
