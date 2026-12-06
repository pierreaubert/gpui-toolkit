//! Marching triangles on unstructured 2D-projected meshes (spec §7.1).
//!
//! Determinism contract:
//! - intersections are computed once per (unique edge, level) and cached;
//! - a vertex exactly on a level classifies as "above" (documented tie-break);
//! - masked triangles are skipped entirely and never emit geometry.
//!
//! Callers must validate the scalar field before construction. An unmasked
//! NaN is not a meaningful contour value and otherwise follows ordinary
//! floating-point comparisons (classified below); validation prevents that
//! sentinel from entering a render path.

use super::{
    CoordinateAxis, MeshTopology, MeshValidationError, ScalarAssociation, ScalarField,
    TriangleMesh, project_2d,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IsolineSegment {
    pub level: f64,
    pub start: [f64; 2],
    pub end: [f64; 2],
}

/// One filled band as an indexed triangle soup in view coordinates —
/// directly uploadable to the GPU fill pipeline (design §3).
#[derive(Debug, Clone, PartialEq)]
pub struct ContourBand {
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub positions: Vec<[f64; 2]>,
    pub triangles: Vec<[u32; 3]>,
}

pub struct MarchingTriangles<'m> {
    mesh: &'m TriangleMesh,
    values: &'m [f64],
    valid: Option<&'m [bool]>,
    topo: &'m MeshTopology,
    horizontal: CoordinateAxis,
    vertical: CoordinateAxis,
}

impl<'m> MarchingTriangles<'m> {
    pub fn new(
        mesh: &'m TriangleMesh,
        field: &'m ScalarField,
        topo: &'m MeshTopology,
        horizontal: CoordinateAxis,
        vertical: CoordinateAxis,
    ) -> Result<Self, MeshValidationError> {
        if field.association != ScalarAssociation::Vertex {
            return Err(MeshValidationError::ContoursRequireVertexField);
        }
        Ok(Self {
            mesh,
            values: &field.values,
            valid: field.valid.as_deref(),
            topo,
            horizontal,
            vertical,
        })
    }

    fn point(&self, v: u32) -> [f64; 2] {
        project_2d(
            self.horizontal,
            self.vertical,
            self.mesh.positions[v as usize],
        )
    }

    fn tri_masked(&self, tri: [u32; 3]) -> bool {
        match self.valid {
            Some(mask) => tri.iter().any(|&i| !mask[i as usize]),
            None => false,
        }
    }

    /// Deterministic intersection on unique edge `ei` at `level`.
    /// Because `topo.unique_edges[ei]` is stored in canonical `min_vertex < max_vertex`
    /// order, evaluating directly produces bitwise-identical points across all
    /// adjacent triangles without allocating an $O(E)$ cache per level.
    #[inline]
    fn edge_hit_canonical(&self, ei: u32, level: f64) -> Option<[f64; 2]> {
        let [a, b] = self.topo.unique_edges[ei as usize];
        let (va, vb) = (self.values[a as usize], self.values[b as usize]);
        // straddle test with documented tie-break: on-level counts as above
        if (va >= level) == (vb >= level) {
            return None;
        }
        let t = (level - va) / (vb - va);
        let pa = self.point(a);
        let pb = self.point(b);
        Some([pa[0] + t * (pb[0] - pa[0]), pa[1] + t * (pb[1] - pa[1])])
    }

    /// Canonical interpolation along mesh edge `(u, w)` ordered `min(u, w) -> max(u, w)`.
    #[inline]
    fn interpolate_canonical_edge(&self, u: u32, w: u32, level: f64) -> [f64; 2] {
        let (a, b) = if u <= w { (u, w) } else { (w, u) };
        let va = self.values[a as usize];
        let vb = self.values[b as usize];
        let denom = vb - va;
        if denom == 0.0 {
            return self.point(a);
        }
        let t = ((level - va) / denom).clamp(0.0, 1.0);
        let pa = self.point(a);
        let pb = self.point(b);
        [pa[0] + t * (pb[0] - pa[0]), pa[1] + t * (pb[1] - pa[1])]
    }

    pub fn isolines(&self, levels: &[f64]) -> Vec<IsolineSegment> {
        if levels.is_empty() || self.mesh.triangles.is_empty() {
            return Vec::new();
        }

        let sorted = levels.windows(2).all(|w| w[0] <= w[1]);
        if sorted {
            let mut per_level: Vec<Vec<IsolineSegment>> = vec![Vec::new(); levels.len()];
            for (t, tri) in self.mesh.triangles.iter().enumerate() {
                if self.tri_masked(*tri) {
                    continue;
                }
                let v0 = self.values[tri[0] as usize];
                let v1 = self.values[tri[1] as usize];
                let v2 = self.values[tri[2] as usize];
                let v_min = v0.min(v1).min(v2);
                let v_max = v0.max(v1).max(v2);
                if !(v_min.is_finite() && v_max.is_finite()) || v_min >= v_max {
                    continue;
                }
                // An edge straddles `level` iff one endpoint `< level` and the other `>= level`,
                // i.e. `v_min < level <= v_max`.
                let lo_idx = levels.partition_point(|&l| l <= v_min);
                let hi_idx = levels.partition_point(|&l| l <= v_max);
                let tri_edges = self.topo.triangle_edges[t];
                for (li, &level) in levels[lo_idx..hi_idx].iter().enumerate() {
                    let mut hits = [[0.0_f64; 2]; 2];
                    let mut count = 0usize;
                    for &ei in &tri_edges {
                        if let Some(p) = self.edge_hit_canonical(ei, level) {
                            if count < 2 {
                                hits[count] = p;
                            }
                            count += 1;
                        }
                    }
                    if count == 2 {
                        per_level[lo_idx + li].push(IsolineSegment {
                            level,
                            start: hits[0],
                            end: hits[1],
                        });
                    }
                }
            }
            let total: usize = per_level.iter().map(Vec::len).sum();
            let mut out = Vec::with_capacity(total);
            for mut segs in per_level {
                out.append(&mut segs);
            }
            return out;
        }

        // Unsorted fallback: still zero inner-loop heap allocations.
        let mut out = Vec::new();
        for &level in levels {
            for (t, tri) in self.mesh.triangles.iter().enumerate() {
                if self.tri_masked(*tri) {
                    continue;
                }
                let mut hits = [[0.0_f64; 2]; 2];
                let mut count = 0usize;
                for &ei in &self.topo.triangle_edges[t] {
                    if let Some(p) = self.edge_hit_canonical(ei, level) {
                        if count < 2 {
                            hits[count] = p;
                        }
                        count += 1;
                    }
                }
                if count == 2 {
                    out.push(IsolineSegment {
                        level,
                        start: hits[0],
                        end: hits[1],
                    });
                }
            }
        }
        out
    }

    pub fn filled_bands(&self, levels: &[f64]) -> Vec<ContourBand> {
        let mut bands: Vec<ContourBand> = levels
            .windows(2)
            .map(|w| ContourBand {
                lower: Some(w[0]),
                upper: Some(w[1]),
                positions: Vec::new(),
                triangles: Vec::new(),
            })
            .collect();
        if bands.is_empty() || self.mesh.triangles.is_empty() {
            return bands;
        }

        let band_count = bands.len();
        let sorted = levels.windows(2).all(|w| w[0] <= w[1]);

        for tri in self.mesh.triangles.iter() {
            if self.tri_masked(*tri) {
                continue;
            }
            let v0 = self.values[tri[0] as usize];
            let v1 = self.values[tri[1] as usize];
            let v2 = self.values[tri[2] as usize];
            if !(v0.is_finite() && v1.is_finite() && v2.is_finite()) {
                continue;
            }
            let p0 = self.point(tri[0]);
            let p1 = self.point(tri[1]);
            let p2 = self.point(tri[2]);
            let v_min = v0.min(v1).min(v2);
            let v_max = v0.max(v1).max(v2);

            // Coplanar plateau handling: half-open `[lo, hi)` on interior bands,
            // closed `[lo, hi]` on the final top band so `v == level` plateaus
            // are emitted at most once instead of duplicated across adjacent bands.
            if v_min == v_max {
                let v = v_min;
                if sorted {
                    if v < levels[0] || v > levels[band_count] {
                        continue;
                    }
                    let target_band = if v == levels[band_count] {
                        band_count - 1
                    } else {
                        let idx = levels.partition_point(|&l| l <= v);
                        if idx == 0 {
                            continue;
                        }
                        (idx - 1).min(band_count - 1)
                    };
                    let band = &mut bands[target_band];
                    if let (Some(lo), Some(hi)) = (band.lower, band.upper) {
                        let in_band = if target_band + 1 == band_count {
                            v >= lo && v <= hi
                        } else {
                            v >= lo && v < hi
                        };
                        if in_band {
                            let base = band.positions.len() as u32;
                            band.positions.extend_from_slice(&[p0, p1, p2]);
                            band.triangles.push([base, base + 1, base + 2]);
                        }
                    }
                } else {
                    for (bi, band) in bands.iter_mut().enumerate() {
                        let (Some(lo), Some(hi)) = (band.lower, band.upper) else {
                            continue;
                        };
                        let in_band = if bi + 1 == band_count {
                            v >= lo && v <= hi
                        } else {
                            v >= lo && v < hi
                        };
                        if in_band {
                            let base = band.positions.len() as u32;
                            band.positions.extend_from_slice(&[p0, p1, p2]);
                            band.triangles.push([base, base + 1, base + 2]);
                            break;
                        }
                    }
                }
                continue;
            }

            let seed = [
                ClipVertex {
                    pos: p0,
                    val: v0,
                    orig_a: tri[0],
                    orig_b: tri[0],
                },
                ClipVertex {
                    pos: p1,
                    val: v1,
                    orig_a: tri[1],
                    orig_b: tri[1],
                },
                ClipVertex {
                    pos: p2,
                    val: v2,
                    orig_a: tri[2],
                    orig_b: tri[2],
                },
            ];

            let (b_start, b_end) = if sorted {
                if v_max <= levels[0] || v_min >= levels[band_count] {
                    continue;
                }
                let start = levels[1..].partition_point(|&u| u <= v_min);
                let end = levels[..band_count].partition_point(|&l| l < v_max);
                (start, end)
            } else {
                (0, band_count)
            };

            for band in &mut bands[b_start..b_end] {
                let (Some(lo), Some(hi)) = (band.lower, band.upper) else {
                    continue;
                };
                if lo == hi {
                    continue;
                }
                let (poly, poly_len) = self.clip_band_stack(&seed, lo, hi);
                if poly_len >= 3 {
                    let base = band.positions.len() as u32;
                    for item in &poly[..poly_len] {
                        band.positions.push(item.pos);
                    }
                    for i in 1..poly_len as u32 - 1 {
                        band.triangles.push([base, base + i, base + i + 1]);
                    }
                }
            }
        }
        bands
    }

    /// Clip a triangle to `lo <= v <= hi` in fixed stack buffers (`[ClipVertex; 8]`),
    /// using canonical `min_vertex -> max_vertex` mesh-edge interpolation so shared
    /// edges across adjacent triangles and bands agree to the last bit.
    #[inline]
    fn clip_band_stack(
        &self,
        tri: &[ClipVertex; 3],
        lo: f64,
        hi: f64,
    ) -> ([ClipVertex; 8], usize) {
        let mut stage1 = [ClipVertex::EMPTY; 8];
        let stage1_len = self.clip_against_stack(tri, true, lo, &mut stage1);
        let mut stage2 = [ClipVertex::EMPTY; 8];
        let stage2_len = self.clip_against_stack(&stage1[..stage1_len], false, hi, &mut stage2);
        (stage2, stage2_len)
    }

    #[inline]
    fn clip_against_stack(
        &self,
        input: &[ClipVertex],
        keep_above: bool,
        level: f64,
        out: &mut [ClipVertex; 8],
    ) -> usize {
        if input.is_empty() {
            return 0;
        }
        let mut len = 0usize;
        let inside = |v: f64| if keep_above { v >= level } else { v <= level };
        let mut prev = input[input.len() - 1];
        let mut prev_in = inside(prev.val);
        for &cur in input {
            let cur_in = inside(cur.val);
            if cur_in != prev_in {
                let cut = if let Some((u, w)) = shared_mesh_edge(prev, cur) {
                    ClipVertex {
                        pos: self.interpolate_canonical_edge(u, w, level),
                        val: level,
                        orig_a: u.min(w),
                        orig_b: u.max(w),
                    }
                } else {
                    let (a, b) = if prev.val <= cur.val {
                        (prev, cur)
                    } else {
                        (cur, prev)
                    };
                    let t = ((level - a.val) / (b.val - a.val)).clamp(0.0, 1.0);
                    ClipVertex {
                        pos: [
                            a.pos[0] + t * (b.pos[0] - a.pos[0]),
                            a.pos[1] + t * (b.pos[1] - a.pos[1]),
                        ],
                        val: level,
                        orig_a: u32::MAX,
                        orig_b: u32::MAX,
                    }
                };
                if len < 8 {
                    out[len] = cut;
                    len += 1;
                }
            }
            if cur_in && len < 8 {
                out[len] = cur;
                len += 1;
            }
            prev = cur;
            prev_in = cur_in;
        }
        len
    }
}

#[derive(Clone, Copy)]
struct ClipVertex {
    pos: [f64; 2],
    val: f64,
    orig_a: u32,
    orig_b: u32,
}

impl ClipVertex {
    const EMPTY: Self = Self {
        pos: [0.0; 2],
        val: 0.0,
        orig_a: u32::MAX,
        orig_b: u32::MAX,
    };
}

/// Recover the original mesh edge `(u, w)` when `prev` and `cur` both lie on it.
#[inline]
fn shared_mesh_edge(prev: ClipVertex, cur: ClipVertex) -> Option<(u32, u32)> {
    if prev.orig_a == u32::MAX || cur.orig_a == u32::MAX {
        return None;
    }
    if prev.orig_a == prev.orig_b && cur.orig_a == cur.orig_b {
        return (prev.orig_a != cur.orig_a).then_some((prev.orig_a, cur.orig_a));
    }
    if prev.orig_a == prev.orig_b {
        let v = prev.orig_a;
        if cur.orig_a == v || cur.orig_b == v {
            return Some((cur.orig_a, cur.orig_b));
        }
    } else if cur.orig_a == cur.orig_b {
        let v = cur.orig_a;
        if prev.orig_a == v || prev.orig_b == v {
            return Some((prev.orig_a, prev.orig_b));
        }
    } else if prev.orig_a == cur.orig_a && prev.orig_b == cur.orig_b {
        return Some((prev.orig_a, prev.orig_b));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh_of(positions: &[[f64; 3]], triangles: &[[u32; 3]]) -> TriangleMesh {
        TriangleMesh {
            id: "m".into(),
            positions: positions.to_vec().into(),
            triangles: triangles.to_vec().into(),
            vertex_ids: None,
            cell_ids: None,
        }
    }

    fn field_of(values: &[f64]) -> ScalarField {
        ScalarField {
            id: "f".into(),
            label: "f".into(),
            unit: None,
            values: values.to_vec().into(),
            association: ScalarAssociation::Vertex,
            valid: None,
        }
    }

    fn with_topo(
        mesh: TriangleMesh,
        field: ScalarField,
    ) -> (TriangleMesh, ScalarField, MeshTopology) {
        let topo = MeshTopology::build(&mesh.triangles);
        (mesh, field, topo)
    }

    /// Single triangle (0,0),(1,0),(0,1) with v = x -> values [0.0, 1.0, 0.0].
    fn single_tri_fixture() -> (TriangleMesh, ScalarField, MeshTopology) {
        let mesh = mesh_of(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        );
        with_topo(mesh, field_of(&[0.0, 1.0, 0.0]))
    }

    /// Unit square, triangles [0,1,2] and [1,3,2], linear field v = x.
    fn square_fixture_linear() -> (TriangleMesh, ScalarField, MeshTopology) {
        let mesh = mesh_of(
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
            &[[0, 1, 2], [1, 3, 2]],
        );
        with_topo(mesh, field_of(&[0.0, 1.0, 0.0, 1.0]))
    }

    /// Single triangle with caller-supplied vertex values.
    fn fixture_with_values(values: &[f64]) -> (TriangleMesh, ScalarField, MeshTopology) {
        let mesh = mesh_of(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        );
        with_topo(mesh, field_of(values))
    }

    // Unit: single triangle, linear field v = x → isoline at 0.5 is the segment x=0.5
    #[test]
    fn single_triangle_linear_field_isoline() {
        let (mesh, field, topo) = single_tri_fixture(); // (0,0),(1,0),(0,1); v = [0.0, 1.0, 0.0]
        let mt = MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
            .unwrap();
        let segs = mt.isolines(&[0.5]);
        assert_eq!(segs.len(), 1);
        let s = segs[0];
        for p in [s.start, s.end] {
            assert!((p[0] - 0.5).abs() < 1e-12, "x must be 0.5, got {p:?}");
        }
        // endpoints lie on the two straddling edges
        let ys = [s.start[1], s.end[1]];
        assert!(ys.iter().any(|&y| (y - 0.0).abs() < 1e-12));
        assert!(ys.iter().any(|&y| (y - 0.5).abs() < 1e-12));
    }

    #[test]
    fn shared_edge_no_cracks() {
        // two triangles sharing an edge; the intersection point on the shared edge
        // must appear exactly once in the cache → both triangles agree bitwise
        let (mesh, field, topo) = square_fixture_linear(); // v = x over unit square, tris [0,1,2],[1,3,2]
        let mt = MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
            .unwrap();
        let segs = mt.isolines(&[0.5]);
        assert_eq!(segs.len(), 2);
        // the two segments share an endpoint bitwise (computed once per unique edge)
        let pts: Vec<[f64; 2]> = segs.iter().flat_map(|s| [s.start, s.end]).collect();
        let shared = pts
            .iter()
            .filter(|p| (p[0] - 0.5).abs() < 1e-15 && (p[1] - 0.5).abs() < 1e-15)
            .count();
        assert_eq!(
            shared, 2,
            "both segments must reference the same shared-edge point"
        );
    }

    #[test]
    fn exact_on_level_vertex_tiebreak() {
        // v = [0.5, 0.0, 1.0], level 0.5: vertex 0 is exactly on level → treated as above
        let (mesh, field, topo) = fixture_with_values(&[0.5, 0.0, 1.0]);
        let mt = MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
            .unwrap();
        let segs = mt.isolines(&[0.5]);
        assert_eq!(
            segs.len(),
            1,
            "documented tie-break must yield exactly one segment"
        );
    }

    #[test]
    fn masked_triangle_excluded() {
        let (mesh, mut field, topo) = square_fixture_linear();
        field.valid = Some(vec![true, false, true, true].into()); // vertex 1 masked → both tris touch it
        let mt = MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
            .unwrap();
        assert!(mt.isolines(&[0.5]).is_empty());
    }

    #[test]
    fn filled_band_triangle_count_matches_area() {
        // v = x on unit square, band [0.25, 0.75): covered area = 0.5
        let (mesh, field, topo) = square_fixture_linear();
        let mt = MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
            .unwrap();
        let bands = mt.filled_bands(&[0.25, 0.75]);
        assert_eq!(bands.len(), 1);
        let area: f64 = bands[0]
            .triangles
            .iter()
            .map(|t| {
                let p = |i: u32| bands[0].positions[i as usize];
                let [a, b, c] = [p(t[0]), p(t[1]), p(t[2])];
                ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0
            })
            .sum();
        assert!(
            (area - 0.5).abs() < 1e-9,
            "band area must be 0.5, got {area}"
        );
    }

    #[test]
    fn cell_field_contours_rejected() {
        let (mesh, mut field, topo) = square_fixture_linear();
        field.association = ScalarAssociation::Cell;
        field.values = vec![0.2, 0.8].into();
        let err =
            MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
                .err()
                .unwrap();
        assert_eq!(err, MeshValidationError::ContoursRequireVertexField);
    }

    #[test]
    fn coplanar_on_level_plateau_emitted_once_not_duplicated() {
        let (mesh, field, topo) = fixture_with_values(&[0.5, 0.5, 0.5]);
        let mt = MarchingTriangles::new(&mesh, &field, &topo, CoordinateAxis::X, CoordinateAxis::Y)
            .unwrap();
        let bands = mt.filled_bands(&[0.0, 0.5, 1.0]);
        assert_eq!(bands.len(), 2);
        assert_eq!(bands[0].triangles.len(), 0, "half-open [0.0, 0.5) skips 0.5 plateau");
        assert_eq!(bands[1].triangles.len(), 1, "[0.5, 1.0] claims 0.5 plateau once");

        let top_bands = mt.filled_bands(&[0.0, 0.25, 0.5]);
        assert_eq!(top_bands[0].triangles.len(), 0);
        assert_eq!(top_bands[1].triangles.len(), 1, "top band [0.25, 0.5] is closed");
    }
}
