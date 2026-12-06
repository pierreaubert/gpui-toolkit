//! Bounds, 2D projection, barycentric hit testing, and a uniform-grid
//! spatial index for triangle picking.
//!
//! Barycentric tie-break: `barycentric_2d` treats points within 1e-12 of an
//! edge as inside, so a point lying exactly on a shared edge deterministically
//! counts as inside both adjacent triangles; callers resolve ties (e.g. by
//! depth or first hit).

/// Which mesh coordinate feeds a 2D plot axis (spec §5, `MeshPlotView`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CoordinateAxis {
    X,
    Y,
    Z,
}

impl CoordinateAxis {
    pub fn component(self, p: [f64; 3]) -> f64 {
        match self {
            Self::X => p[0],
            Self::Y => p[1],
            Self::Z => p[2],
        }
    }
}

/// Project a 3D position to 2D plot coordinates.
pub fn project_2d(horizontal: CoordinateAxis, vertical: CoordinateAxis, p: [f64; 3]) -> [f64; 2] {
    [horizontal.component(p), vertical.component(p)]
}

/// Axis-aligned bounds in mesh coordinates, with the double-precision
/// origin used for f32 GPU rebasing (design §3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeshBounds {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl MeshBounds {
    pub fn from_positions(positions: &[[f64; 3]]) -> Self {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for p in positions {
            for i in 0..3 {
                min[i] = min[i].min(p[i]);
                max[i] = max[i].max(p[i]);
            }
        }
        Self { min, max }
    }

    pub fn origin(&self) -> [f64; 3] {
        [
            f64::midpoint(self.min[0], self.max[0]),
            f64::midpoint(self.min[1], self.max[1]),
            f64::midpoint(self.min[2], self.max[2]),
        ]
    }
}

/// Barycentric weights of `p` in triangle (a,b,c); None when outside.
/// Edge tie-break is documented in the module-level docs.
pub fn barycentric_2d(p: [f64; 2], a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> Option<[f64; 3]> {
    let v0 = [b[0] - a[0], b[1] - a[1]];
    let v1 = [c[0] - a[0], c[1] - a[1]];
    let v2 = [p[0] - a[0], p[1] - a[1]];
    let d00 = v0[0] * v0[0] + v0[1] * v0[1];
    let d01 = v0[0] * v1[0] + v0[1] * v1[1];
    let d11 = v1[0] * v1[0] + v1[1] * v1[1];
    let d20 = v2[0] * v0[0] + v2[1] * v0[1];
    let d21 = v2[0] * v1[0] + v2[1] * v1[1];
    let denom = d00 * d11 - d01 * d01;
    if denom.abs() < f64::EPSILON {
        return None;
    }
    let v = (d11 * d20 - d01 * d21) / denom;
    let w = (d00 * d21 - d01 * d20) / denom;
    let u = 1.0 - v - w;
    const TOL: f64 = -1e-12;
    (u > TOL && v > TOL && w > TOL).then_some([u, v, w])
}

/// Uniform-grid spatial index over 2D-projected triangles for picking.
/// Grid resolution n = `sqrt(triangle_count).clamp(8`, 128) cells per axis;
/// cell size = domain extent / n. Stored in flat CSR `(offsets, entries)` layout
/// in natural ascending `0..T` insertion order.
#[derive(Debug, Clone)]
pub struct TriGridIndex {
    min: [f64; 2],
    inv_cell: [f64; 2],
    dims: [usize; 2],
    offsets: Vec<u32>,
    entries: Vec<u32>,
}

impl TriGridIndex {
    pub fn build(positions: &[[f64; 2]], triangles: &[[u32; 3]]) -> Self {
        let mut min = [f64::INFINITY; 2];
        let mut max = [f64::NEG_INFINITY; 2];
        for p in positions {
            min[0] = min[0].min(p[0]);
            min[1] = min[1].min(p[1]);
            max[0] = max[0].max(p[0]);
            max[1] = max[1].max(p[1]);
        }
        let extent = [(max[0] - min[0]).max(1e-12), (max[1] - min[1]).max(1e-12)];
        let n = (triangles.len() as f64).sqrt().clamp(8.0, 128.0);
        let dims = [n as usize, n as usize];
        let num_cells = dims[0] * dims[1];
        if positions.is_empty() || triangles.is_empty() || !min[0].is_finite() || !min[1].is_finite() {
            return Self {
                min: [0.0, 0.0],
                inv_cell: [1.0, 1.0],
                dims,
                offsets: vec![0; num_cells + 1],
                entries: Vec::new(),
            };
        }
        let cell = [extent[0] / dims[0] as f64, extent[1] / dims[1] as f64];
        let inv_cell = [1.0 / cell[0], 1.0 / cell[1]];

        let tri_cell_bounds = |tri: &[u32; 3]| -> ([usize; 2], [usize; 2]) {
            let pts = [
                positions[tri[0] as usize],
                positions[tri[1] as usize],
                positions[tri[2] as usize],
            ];
            let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
            for p in pts {
                lo[0] = lo[0].min(p[0]);
                lo[1] = lo[1].min(p[1]);
                hi[0] = hi[0].max(p[0]);
                hi[1] = hi[1].max(p[1]);
            }
            let c0 = [
                (((lo[0] - min[0]) * inv_cell[0]).max(0.0) as usize).min(dims[0] - 1),
                (((lo[1] - min[1]) * inv_cell[1]).max(0.0) as usize).min(dims[1] - 1),
            ];
            let c1 = [
                (((hi[0] - min[0]) * inv_cell[0]).max(0.0) as usize).min(dims[0] - 1),
                (((hi[1] - min[1]) * inv_cell[1]).max(0.0) as usize).min(dims[1] - 1),
            ];
            (c0, c1)
        };

        let mut counts = vec![0u32; num_cells];
        for tri in triangles {
            let (c0, c1) = tri_cell_bounds(tri);
            for cy in c0[1]..=c1[1] {
                let row = cy * dims[0];
                for cx in c0[0]..=c1[0] {
                    counts[row + cx] += 1;
                }
            }
        }

        let mut offsets = Vec::with_capacity(num_cells + 1);
        offsets.push(0);
        let mut total = 0u32;
        for &count in &counts {
            total = total.saturating_add(count);
            offsets.push(total);
        }

        let mut entries = vec![0u32; total as usize];
        let mut write_heads = offsets[..num_cells].to_vec();
        for (t, tri) in triangles.iter().enumerate() {
            let (c0, c1) = tri_cell_bounds(tri);
            for cy in c0[1]..=c1[1] {
                let row = cy * dims[0];
                for cx in c0[0]..=c1[0] {
                    let cell_idx = row + cx;
                    let dst = write_heads[cell_idx] as usize;
                    entries[dst] = t as u32;
                    write_heads[cell_idx] += 1;
                }
            }
        }

        Self {
            min,
            inv_cell,
            dims,
            offsets,
            entries,
        }
    }

    /// Zero-allocation slice of candidate triangles under `p`, already sorted in
    /// ascending `0..T` order.
    #[inline]
    pub fn query_slice(&self, p: [f64; 2]) -> &[u32] {
        if !p[0].is_finite() || !p[1].is_finite() || self.entries.is_empty() {
            return &[];
        }
        let fx = (p[0] - self.min[0]) * self.inv_cell[0];
        let fy = (p[1] - self.min[1]) * self.inv_cell[1];
        if fx < 0.0
            || fy < 0.0
            || fx > self.dims[0] as f64 + 1.0
            || fy > self.dims[1] as f64 + 1.0
        {
            return &[];
        }
        let cx = fx as isize;
        let cy = fy as isize;
        if cx < 0 || cy < 0 || cx > self.dims[0] as isize || cy > self.dims[1] as isize {
            return &[];
        }
        // Mirror the build-side clamp: a point exactly on the max domain
        // boundary (or FP-rounded just past it) maps to the last cell,
        // where boundary-touching triangles were inserted.
        let cx = (cx as usize).min(self.dims[0] - 1);
        let cy = (cy as usize).min(self.dims[1] - 1);
        let cell_idx = cy * self.dims[0] + cx;
        let start = self.offsets[cell_idx] as usize;
        let end = self.offsets[cell_idx + 1] as usize;
        &self.entries[start..end]
    }

    /// Candidate triangles under `p`, sorted in ascending `0..T` order.
    pub fn query(&self, p: [f64; 2]) -> Vec<u32> {
        self.query_slice(p).to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_and_origin() {
        let b = MeshBounds::from_positions(&[[-2.0, 0.0, 1.0], [4.0, 6.0, -3.0]]);
        assert_eq!(b.min, [-2.0, 0.0, -3.0]);
        assert_eq!(b.max, [4.0, 6.0, 1.0]);
        assert_eq!(b.origin(), [1.0, 3.0, -1.0]);
    }

    #[test]
    fn barycentric_inside_triangle() {
        let w = barycentric_2d([0.25, 0.25], [0.0, 0.0], [1.0, 0.0], [0.0, 1.0]).unwrap();
        assert!(
            (w[0] - 0.5).abs() < 1e-12
                && (w[1] - 0.25).abs() < 1e-12
                && (w[2] - 0.25).abs() < 1e-12
        );
    }

    #[test]
    fn barycentric_outside_returns_none() {
        assert!(barycentric_2d([1.5, 1.5], [0.0, 0.0], [1.0, 0.0], [0.0, 1.0]).is_none());
    }

    #[test]
    fn grid_index_finds_known_triangle() {
        let positions: Vec<[f64; 2]> = vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [10.0, 10.0],
            [11.0, 10.0],
            [10.0, 11.0],
        ];
        let triangles: Vec<[u32; 3]> = vec![[0, 1, 2], [3, 4, 5]];
        let idx = TriGridIndex::build(&positions, &triangles);
        let hit = idx.query([0.2, 0.2]);
        assert_eq!(hit, vec![0]);
        let far = idx.query([10.5, 10.5]);
        assert_eq!(far, vec![1]);
    }

    #[test]
    fn grid_index_query_at_max_domain_boundary() {
        // Regression: a query exactly on the max domain boundary must hit
        // triangles whose AABB touches that boundary (build clamps them into
        // the last cell; query must mirror that clamp).
        let positions: Vec<[f64; 2]> = vec![
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [10.0, 10.0],
            [11.0, 10.0],
            [10.0, 11.0],
        ];
        let triangles: Vec<[u32; 3]> = vec![[0, 1, 2], [3, 4, 5]];
        let idx = TriGridIndex::build(&positions, &triangles);
        // [11.0, 11.0] is the domain max corner and the AABB max of tri 1.
        assert_eq!(idx.query([11.0, 11.0]), vec![1]);
        assert_eq!(idx.query_slice([11.0, 11.0]), &[1]);
        // Still out of range well past the domain.
        assert!(idx.query([20.0, 20.0]).is_empty());
        assert!(idx.query_slice([20.0, 20.0]).is_empty());
    }

    #[test]
    fn projection_picks_axes() {
        let p = [1.0, 2.0, 3.0];
        assert_eq!(
            project_2d(CoordinateAxis::X, CoordinateAxis::Y, p),
            [1.0, 2.0]
        );
        assert_eq!(
            project_2d(CoordinateAxis::Z, CoordinateAxis::X, p),
            [3.0, 1.0]
        );
    }
}
