//! Marching-tetrahedra isosurfaces over volume datasets.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use crate::interp::{Weights, interpolate_point_fields};
use gpui_mesh::{Association, Cells, DataSet};
use std::collections::HashMap;

use gpui_mesh::tetrahedra as tetrahedralize;

/// Upper bound on minted output points: at most 24 tets per volume cell
/// (`Pri18` decomposition; `Tet10` uses 8, `Hexahedron` uses 6) with at most
/// 6 crossed edges per tet.
fn max_output_points(volume_cells: usize) -> Option<usize> {
    volume_cells.checked_mul(144)
}

/// Canonical 6-edge vertex-pair table for a right-handed tetrahedron `[0, 1, 2, 3]`
/// with `det([p1 - p0, p2 - p0, p3 - p0]) > 0`.
const TET_EDGES: [[u8; 2]; 6] = [
    [0, 1], // 0: E01
    [0, 2], // 1: E02
    [0, 3], // 2: E03
    [1, 2], // 3: E12
    [1, 3], // 4: E13
    [2, 3], // 5: E23
];

/// Canonical 16-case Marching-Tetrahedra triangle table indexed by
/// `b0 | (b1 << 1) | (b2 << 2) | (b3 << 3)` where `b_i = 1` iff `scalar[i] >= value`.
/// Every emitted triangle has outward normal pointing toward `{scalar < value}`.
const MT_TRIANGLES: [([u8; 3], [u8; 3], u8); 16] = [
    ([0; 3], [0; 3], 0),       // 0000 (0)
    ([0, 1, 2], [0; 3], 1),    // 0001 (1):  +0
    ([0, 4, 3], [0; 3], 1),    // 0010 (2):  +1
    ([1, 2, 4], [1, 4, 3], 2), // 0011 (3):  +0,+1
    ([1, 3, 5], [0; 3], 1),    // 0100 (4):  +2
    ([0, 3, 5], [0, 5, 2], 2), // 0101 (5):  +0,+2
    ([0, 5, 1], [0, 4, 5], 2), // 0110 (6):  +1,+2
    ([2, 4, 5], [0; 3], 1),    // 0111 (7):  -3
    ([2, 5, 4], [0; 3], 1),    // 1000 (8):  +3
    ([0, 1, 5], [0, 5, 4], 2), // 1001 (9):  +0,+3
    ([0, 5, 3], [0, 2, 5], 2), // 1010 (10): +1,+3
    ([1, 5, 3], [0; 3], 1),    // 1011 (11): -2
    ([1, 4, 2], [1, 3, 4], 2), // 1100 (12): +2,+3
    ([0, 3, 4], [0; 3], 1),    // 1101 (13): -1
    ([0, 2, 1], [0; 3], 1),    // 1110 (14): -0
    ([0; 3], [0; 3], 0),       // 1111 (15)
];

struct IsoBuilder<'a> {
    dataset: &'a DataSet,
    scalars: &'a [f64],
    value: f64,
    positions: Vec<[f64; 3]>,
    weights: Vec<Weights>,
    triangles: Vec<[u32; 3]>,
    edge_points: HashMap<(u32, u32), u32>,
    /// Edge key per created point, for cross-builder merging.
    point_edges: Vec<(u32, u32)>,
}

impl IsoBuilder<'_> {
    fn point(&mut self, a: u32, b: u32) -> u32 {
        let (a, b) = (a.min(b), a.max(b));
        let key = (a, b);
        if let Some(id) = self.edge_points.get(&key) {
            return *id;
        }
        let va = self.scalars[a as usize];
        let vb = self.scalars[b as usize];
        let span = vb - va;
        let t = if span == 0.0 {
            0.5
        } else if span.is_finite() {
            (self.value - va) / span
        } else {
            // Straddling finite endpoints can have an overflowing difference.
            // Halving preserves their interpolation ratio without infinities.
            (self.value * 0.5 - va * 0.5) / (vb * 0.5 - va * 0.5)
        };
        let pa = self.dataset.positions[a as usize];
        let pb = self.dataset.positions[b as usize];
        let p = std::array::from_fn(|axis| {
            let (a, b) = (pa[axis], pb[axis]);
            if a.is_sign_negative() == b.is_sign_negative() {
                if t <= 0.5 {
                    a + (b - a) * t
                } else {
                    b + (a - b) * (1.0 - t)
                }
            } else {
                a * (1.0 - t) + b * t
            }
        });
        let id = self.positions.len() as u32;
        self.positions.push(p);
        self.weights.push(smallvec::smallvec![(a, 1.0 - t), (b, t)]);
        self.edge_points.insert(key, id);
        self.point_edges.push(key);
        id
    }

    fn march_tet(&mut self, mut tet: [u32; 4]) {
        let b0 = u8::from(self.scalars[tet[0] as usize] >= self.value);
        let b1 = u8::from(self.scalars[tet[1] as usize] >= self.value);
        let b2 = u8::from(self.scalars[tet[2] as usize] >= self.value);
        let b3 = u8::from(self.scalars[tet[3] as usize] >= self.value);
        let mut mask = b0 | (b1 << 1) | (b2 << 2) | (b3 << 3);
        if mask == 0 || mask == 15 {
            return;
        }
        let p0 = self.dataset.positions[tet[0] as usize];
        let p1 = self.dataset.positions[tet[1] as usize];
        let p2 = self.dataset.positions[tet[2] as usize];
        let p3 = self.dataset.positions[tet[3] as usize];
        let e1 = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
        let e2 = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
        let e3 = [p3[0] - p0[0], p3[1] - p0[1], p3[2] - p0[2]];
        let det = e1[0] * (e2[1] * e3[2] - e2[2] * e3[1])
            - e1[1] * (e2[0] * e3[2] - e2[2] * e3[0])
            + e1[2] * (e2[0] * e3[1] - e2[1] * e3[0]);
        if det < 0.0 {
            tet.swap(2, 3);
            mask = b0 | (b1 << 1) | (b3 << 2) | (b2 << 3);
        }
        let (tri0, tri1, count) = MT_TRIANGLES[mask as usize];
        if count >= 1 {
            let [e0, e1, e2] = tri0;
            let [a0, b0] = TET_EDGES[e0 as usize];
            let [a1, b1] = TET_EDGES[e1 as usize];
            let [a2, b2] = TET_EDGES[e2 as usize];
            let v0 = self.point(tet[a0 as usize], tet[b0 as usize]);
            let v1 = self.point(tet[a1 as usize], tet[b1 as usize]);
            let v2 = self.point(tet[a2 as usize], tet[b2 as usize]);
            self.triangles.push([v0, v1, v2]);
        }
        if count == 2 {
            let [e0, e1, e2] = tri1;
            let [a0, b0] = TET_EDGES[e0 as usize];
            let [a1, b1] = TET_EDGES[e1 as usize];
            let [a2, b2] = TET_EDGES[e2 as usize];
            let v0 = self.point(tet[a0 as usize], tet[b0 as usize]);
            let v1 = self.point(tet[a1 as usize], tet[b1 as usize]);
            let v2 = self.point(tet[a2 as usize], tet[b2 as usize]);
            self.triangles.push([v0, v1, v2]);
        }
    }
}

/// Extracts the isosurface of a scalar point field at `value`.
///
/// Volume cells are tetrahedralized and processed with marching
/// tetrahedra. Interpolated points are deduplicated per edge, so the
/// output is a watertight indexed triangle surface for a closed, fully valid
/// input. Tetrahedra with any missing scalar node are omitted; missing regions
/// may therefore leave open boundaries.
///
/// # Errors
///
/// Returns an error for a nonfinite level, invalid dataset, missing/non-scalar
/// field, or a dataset with no volume cells.
pub fn isosurface(
    dataset: &DataSet,
    field_name: &str,
    value: f64,
) -> Result<DataSet, TransformError> {
    if !value.is_finite() {
        return Err(TransformError::Degenerate(
            "isosurface value must be finite".into(),
        ));
    }
    dataset.validate()?;
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| TransformError::FieldNotFound(field_name.to_string()))?;
    let scalars = field
        .as_scalar()
        .ok_or_else(|| TransformError::WrongFieldShape {
            field: field_name.to_string(),
            reason: "isosurface requires a scalar field".into(),
        })?;
    // March each volume cell in parallel with a local builder, then
    // merge by edge key so the surface stays watertight and indexed
    // exactly like the sequential result.
    let volume_cells: Vec<usize> = (0..dataset.cell_count())
        .filter(|&cell| dataset.cells.types[cell].is_volume())
        .collect();
    // Output points are unique crossed tet edges. Builders mint u32 ids
    // from `positions.len()`, so prove the total fits before marching
    // instead of letting ids wrap on huge inputs.
    if volume_cells.is_empty() {
        return Err(TransformError::Degenerate(
            "dataset holds no volume cells".into(),
        ));
    }
    let bound = max_output_points(volume_cells.len()).ok_or_else(|| {
        TransformError::Degenerate("output exceeds u32 point indices".into())
    })?;
    crate::geometry::output_base(0, bound)?;
    let locals = crate::parallel::parallel_ranges(volume_cells.len(), |range| {
        let mut builder = IsoBuilder {
            dataset,
            scalars,
            value,
            positions: Vec::new(),
            weights: Vec::new(),
            triangles: Vec::new(),
            edge_points: HashMap::new(),
            point_edges: Vec::new(),
        };
        for index in range {
            let cell = volume_cells[index];
            let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
            // Skip cells whose vertices all fall on one side of `value`
            // before decomposing into tetrahedra.
            let mut any_above = false;
            let mut any_below = false;
            for &node in nodes {
                if scalars[node as usize] >= value {
                    any_above = true;
                } else {
                    any_below = true;
                }
            }
            if !(any_above && any_below) {
                continue;
            }
            for tet in tetrahedralize(dataset.cells.types[cell], nodes) {
                if field.valid.is_none() || tet.iter().all(|&node| field.is_valid(node as usize)) {
                    builder.march_tet(tet);
                }
            }
        }
        builder
    });
    let builder = if locals.len() == 1 {
        locals.into_iter().next().unwrap()
    } else {
        let mut merged = IsoBuilder {
            dataset,
            scalars,
            value,
            positions: Vec::new(),
            weights: Vec::new(),
            triangles: Vec::new(),
            edge_points: HashMap::new(),
            point_edges: Vec::new(),
        };
        let mut remap: Vec<u32> = Vec::new();
        for local in locals {
            if local.triangles.is_empty() {
                continue;
            }
            remap.clear();
            remap.reserve(local.positions.len());
            for ((position, weights), key) in local
                .positions
                .into_iter()
                .zip(local.weights)
                .zip(local.point_edges)
            {
                let global = if let Some(&id) = merged.edge_points.get(&key) {
                    id
                } else {
                    let id = merged.positions.len() as u32;
                    merged.positions.push(position);
                    merged.weights.push(weights);
                    merged.edge_points.insert(key, id);
                    id
                };
                remap.push(global);
            }
            for tri in local.triangles {
                merged.triangles.push([
                    remap[tri[0] as usize],
                    remap[tri[1] as usize],
                    remap[tri[2] as usize],
                ]);
            }
        }
        merged
    };
    let fields = interpolate_point_fields(dataset, &builder.weights);
    let cells = Cells::triangles(&builder.triangles);
    let mut result = DataSet::new(format!("{}-iso-{value}", dataset.id), builder.positions, cells);
    result.point_data = fields;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_mesh::{CellType, Field};
    use std::collections::HashSet;

    #[test]
    fn all_14_active_masks_emit_consistent_outward_normals_toward_lower_scalar() {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        // Test both right-handed [0, 1, 2, 3] and inverted left-handed [0, 1, 3, 2] tets.
        for conn in [[0u32, 1, 2, 3], [0u32, 1, 3, 2]] {
            for mask in 1u8..=14 {
                let s: Vec<f64> = (0..4)
                    .map(|bit| if (mask >> bit) & 1 == 1 { 1.0 } else { 0.0 })
                    .collect();
                // On the reference tet [0,1,2,3], linear field s(x,y,z) = s0 + (s1-s0)x + (s2-s0)y + (s3-s0)z
                // has gradient (s1-s0, s2-s0, s3-s0), so outward direction toward {scalar < value} is -grad(s).
                let neg_grad = [s[0] - s[1], s[0] - s[2], s[0] - s[3]];
                let ds = DataSet::new(
                    "tet",
                    positions.clone(),
                    Cells::from_cells(&[(CellType::Tetra, conn.as_slice())]),
                )
                .with_field(Field::scalar("s", s));
                let iso = isosurface(&ds, "s", 0.5).unwrap();
                let expected = if mask.count_ones() == 2 { 2 } else { 1 };
                assert_eq!(iso.cell_count(), expected, "mask {mask:#06b}");
                for cell in 0..iso.cell_count() {
                    let tri = iso.cells.cell(cell).unwrap();
                    let a = iso.positions[tri[0] as usize];
                    let b = iso.positions[tri[1] as usize];
                    let c = iso.positions[tri[2] as usize];
                    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                    let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
                    let normal = [
                        ab[1] * ac[2] - ab[2] * ac[1],
                        ab[2] * ac[0] - ab[0] * ac[2],
                        ab[0] * ac[1] - ab[1] * ac[0],
                    ];
                    let dot =
                        normal[0] * neg_grad[0] + normal[1] * neg_grad[1] + normal[2] * neg_grad[2];
                    assert!(
                        dot > 0.0,
                        "mask {mask:#06b} conn {conn:?} cell {cell}: dot={dot}, normal={normal:?}, neg_grad={neg_grad:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn sphere_isosurface_is_closed_and_consistently_oriented() {
        let mut ds = DataSet::structured_grid("grid", [6, 6, 6], [-1.0; 3], [0.4; 3]).unwrap();
        let values: Vec<f64> = ds
            .positions
            .iter()
            .map(|p| (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt())
            .collect();
        ds.point_data
            .push(Field::scalar("radius", values).labelled("Radius", "m"));
        let iso = isosurface(&ds, "radius", 0.8).unwrap();
        assert!(iso.cell_count() > 20, "got {} triangles", iso.cell_count());
        assert_eq!(iso.validate(), Ok(()));
        let mut half_edges: HashSet<(u32, u32)> = HashSet::new();
        for cell in 0..iso.cell_count() {
            let tri = iso.cells.cell(cell).unwrap();
            for i in 0..3 {
                let a = tri[i];
                let b = tri[(i + 1) % 3];
                assert!(
                    half_edges.insert((a, b)),
                    "duplicate directed half-edge ({a}, {b}) indicates flipped adjacent triangle!"
                );
            }
            // For radius = ||x||, {scalar < 0.8} is the origin, so every triangle normal
            // must point inward toward the origin (dot(normal, centroid) < 0).
            let p0 = iso.positions[tri[0] as usize];
            let p1 = iso.positions[tri[1] as usize];
            let p2 = iso.positions[tri[2] as usize];
            let centroid = [
                (p0[0] + p1[0] + p2[0]) / 3.0,
                (p0[1] + p1[1] + p2[1]) / 3.0,
                (p0[2] + p1[2] + p2[2]) / 3.0,
            ];
            let ab = [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]];
            let ac = [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]];
            let normal = [
                ab[1] * ac[2] - ab[2] * ac[1],
                ab[2] * ac[0] - ab[0] * ac[2],
                ab[0] * ac[1] - ab[1] * ac[0],
            ];
            let dot =
                normal[0] * centroid[0] + normal[1] * centroid[1] + normal[2] * centroid[2];
            assert!(dot < 0.0, "expected inward normal toward {{radius < 0.8}}, got dot={dot}");
        }
        // Every directed half-edge (a, b) must have its opposite twin (b, a).
        for &(a, b) in &half_edges {
            assert!(
                half_edges.contains(&(b, a)),
                "open boundary edge ({a}, {b})"
            );
        }
    }

    #[test]
    fn max_output_points_bounds_tet_edges_without_overflowing() {
        assert_eq!(max_output_points(0), Some(0));
        assert_eq!(max_output_points(1), Some(144));
        assert_eq!(max_output_points(usize::MAX), None);
        // A bound past u32 ids is rejected by the shared output_base gate:
        // (2^32 / 144) + 1 Pri18 cells can mint more points than u32 holds.
        let huge = max_output_points((u32::MAX as usize / 144) + 1).expect("fits usize");
        crate::geometry::output_base(0, huge).expect_err("bound past u32 ids must be rejected");
    }

    #[test]
    fn non_crossing_levels_and_masked_nan_cells_emit_empty_surface() {
        let mut ds = DataSet::structured_grid("grid", [5, 5, 5], [0.0; 3], [1.0; 3]).unwrap();
        let n = ds.point_count();
        let mut vals = vec![2.0; n];
        vals[0] = f64::NAN;
        let mut valid = vec![true; n];
        valid[0] = false;
        let mut field = Field::scalar("s", vals);
        field.valid = Some(valid.into());
        ds.point_data.push(field);

        for level in [-10.0, 2.0, 10.0] {
            let iso = isosurface(&ds, "s", level).unwrap();
            assert_eq!(iso.cell_count(), 0, "level {level} should emit no triangles");
            assert_eq!(iso.point_count(), 0);
            assert_eq!(iso.validate(), Ok(()));
        }
    }
}
