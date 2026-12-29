//! Deterministic decomposition of linear and quadratic cells.

// Rust guideline compliant 2026-10-09

use crate::{CellType, Cells, DataSet, Field, FieldData, MeshError};

/// Iterates tetrahedra covering linear or higher-order volume cells without allocating.
///
/// Linear hexahedra use six tetrahedra around the local 0–6 diagonal, wedges use
/// three, pyramids use two. `Tet10` uses an 8-sub-tetrahedron Bey refinement over
/// its 4 corners and 6 edge midpoints; `Pri18` splits into its 8 corner/midpoint
/// sub-wedges (24 conforming sub-tetrahedra) or falls back cleanly when node arity differs.
/// Neighboring cells need consistent face orientation for conforming shared diagonals.
///
/// # Examples
///
/// ```
/// use gpui_mesh::{CellType, tetrahedra};
/// let nodes = [0, 1, 2, 3, 4, 5, 6, 7];
/// assert_eq!(tetrahedra(CellType::Hexahedron, &nodes).len(), 6);
/// ```
#[inline]
pub fn tetrahedra(kind: CellType, nodes: &[u32]) -> impl ExactSizeIterator<Item = [u32; 4]> + '_ {
    const TET4: [[usize; 4]; 1] = [[0, 1, 2, 3]];
    const HEX8: [[usize; 4]; 6] = [
        [0, 1, 2, 6],
        [0, 2, 3, 6],
        [0, 3, 7, 6],
        [0, 7, 4, 6],
        [0, 4, 5, 6],
        [0, 5, 1, 6],
    ];
    const WEDGE6: [[usize; 4]; 3] = [[0, 1, 2, 3], [1, 2, 3, 4], [2, 3, 4, 5]];
    const PYRAMID5: [[usize; 4]; 2] = [[0, 1, 2, 4], [0, 2, 3, 4]];
    // Tet10 VTK ordering: [v0, v1, v2, v3, e01, e12, e20, e03, e13, e23]
    const TET10: [[usize; 4]; 8] = [
        [0, 4, 6, 7],
        [4, 1, 5, 8],
        [6, 5, 2, 9],
        [7, 8, 9, 3],
        [4, 5, 6, 8],
        [4, 6, 7, 8],
        [6, 5, 9, 8],
        [6, 7, 8, 9],
    ];
    // Pri18 8-sub-wedge conforming 24-tet decomposition covering bottom+top halves and central cores.
    // VTK ordering: 0..3 bottom corners, 3..6 top corners, 6..9 bottom edges, 9..12 top edges,
    // 12..15 vertical edges, 15..18 quad face centers.
    const PRI18: [[usize; 4]; 24] = [
        [0, 6, 8, 12],
        [6, 8, 12, 17],
        [6, 12, 15, 17],
        [1, 7, 6, 13],
        [7, 6, 13, 16],
        [6, 13, 16, 15],
        [2, 8, 7, 14],
        [8, 7, 14, 17],
        [7, 14, 17, 16],
        [6, 7, 8, 15],
        [7, 8, 15, 17],
        [7, 15, 16, 17],
        [12, 15, 17, 3],
        [15, 17, 3, 9],
        [17, 3, 9, 11],
        [13, 16, 15, 4],
        [16, 15, 4, 9],
        [16, 4, 10, 9],
        [14, 17, 16, 5],
        [17, 16, 5, 10],
        [17, 5, 11, 10],
        [15, 16, 17, 9],
        [16, 17, 9, 10],
        [17, 9, 10, 11],
    ];
    let patterns: &[[usize; 4]] = match kind {
        CellType::Tetra => &TET4,
        CellType::Hexahedron => &HEX8,
        CellType::Wedge => &WEDGE6,
        CellType::Pyramid => &PYRAMID5,
        CellType::Tet10 => &TET10,
        CellType::Pri18 => &PRI18,
        _ => &[],
    };
    let patterns = if nodes.len() == kind.node_count() {
        patterns
    } else {
        &[]
    };
    patterns
        .iter()
        .map(move |tet| (*tet).map(|index| nodes[index]))
}

/// Evaluate quadratic surface basis functions at `(u, v)` and adaptively sub-tessellate
/// curvilinear cells (`Tri6`, `Quad8`, `Quad9`) into smooth linear triangles while
/// preserving existing linear cells and interpolating attached `Point` fields.
///
/// `subdivisions` controls how many intervals split each quadratic edge (`>= 1`).
///
/// # Errors
///
/// Returns [`MeshError`] if `dataset` fails validation.
pub fn subdivide_curvilinear_surface(
    dataset: &DataSet,
    subdivisions: usize,
) -> Result<DataSet, MeshError> {
    dataset.validate()?;
    let n_sub = subdivisions.max(1);
    let has_quad_surface = dataset
        .cells
        .types
        .iter()
        .any(|k| matches!(k, CellType::Tri6 | CellType::Quad8 | CellType::Quad9));
    if !has_quad_surface || n_sub == 1 {
        // Return a clean linear-triangle representation preserving linear cells and fields.
        let mut out_cells: Vec<(CellType, Vec<u32>)> = Vec::new();
        let mut parent_cells: Vec<usize> = Vec::new();
        for cell in 0..dataset.cell_count() {
            let kind = dataset.cells.types[cell];
            let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
            match kind {
                CellType::Tri6 => {
                    for t in [[0, 3, 5], [3, 1, 4], [5, 4, 2], [3, 4, 5]] {
                        out_cells.push((CellType::Triangle, t.map(|i| nodes[i]).to_vec()));
                        parent_cells.push(cell);
                    }
                }
                CellType::Quad8 => {
                    for t in [
                        [0, 4, 7],
                        [4, 1, 5],
                        [5, 2, 6],
                        [6, 3, 7],
                        [4, 5, 7],
                        [5, 6, 7],
                    ] {
                        out_cells.push((CellType::Triangle, t.map(|i| nodes[i]).to_vec()));
                        parent_cells.push(cell);
                    }
                }
                CellType::Quad9 => {
                    for t in [
                        [0, 4, 8],
                        [4, 1, 5],
                        [4, 5, 8],
                        [8, 5, 2],
                        [8, 2, 6],
                        [7, 8, 6],
                        [7, 6, 3],
                        [0, 8, 7],
                    ] {
                        out_cells.push((CellType::Triangle, t.map(|i| nodes[i]).to_vec()));
                        parent_cells.push(cell);
                    }
                }
                _ => {
                    out_cells.push((kind, nodes.to_vec()));
                    parent_cells.push(cell);
                }
            }
        }
        let cell_refs: Vec<(CellType, &[u32])> =
            out_cells.iter().map(|(k, v)| (*k, v.as_slice())).collect();
        let mut out = DataSet::new(
            dataset.id.clone(),
            dataset.positions.to_vec(),
            Cells::from_cells(&cell_refs),
        );
        for field in &dataset.point_data {
            out = out.with_field(field.clone());
        }
        for field in &dataset.cell_data {
            out = out.with_field(remap_cell_field(field, &parent_cells));
        }
        return Ok(out);
    }

    let mut positions = dataset.positions.to_vec();
    let point_fields: &[Field] = &dataset.point_data;
    let mut point_buffers: Vec<Vec<f64>> = point_fields
        .iter()
        .map(|f| match &f.data {
            FieldData::Scalar(v) => v.to_vec(),
            FieldData::Vector(v) => v.iter().flat_map(|c| c.iter().copied()).collect(),
            FieldData::Tensor(v) => v.iter().flat_map(|c| c.iter().copied()).collect(),
            FieldData::Complex(v) => v.iter().flat_map(|c| c.iter().copied()).collect(),
        })
        .collect();
    let mut point_valid_buffers: Vec<Option<Vec<bool>>> = point_fields
        .iter()
        .map(|f| f.valid.as_ref().map(|mask| mask.to_vec()))
        .collect();

    let append_interpolated = |weights: &[f64],
                               nodes: &[u32],
                               positions: &mut Vec<[f64; 3]>,
                               point_buffers: &mut [Vec<f64>],
                               point_valid_buffers: &mut [Option<Vec<bool>>]|
     -> Result<u32, MeshError> {
        let new_idx = u32::try_from(positions.len()).map_err(|_| MeshError::ResourceLimit {
            resource: "subdivided vertex count",
            requested: positions.len() as u64,
            limit: u64::from(u32::MAX),
        })?;
        let mut pos = [0.0_f64; 3];
        for (&w, &ni) in weights.iter().zip(nodes) {
            let p = dataset.positions[ni as usize];
            pos[0] += w * p[0];
            pos[1] += w * p[1];
            pos[2] += w * p[2];
        }
        positions.push(pos);
        for (fi, field) in point_fields.iter().enumerate() {
            let entry_valid = if let Some(valid_buf) = &mut point_valid_buffers[fi] {
                let ok = weights
                    .iter()
                    .zip(nodes)
                    .all(|(&w, &ni)| w == 0.0 || field.is_valid(ni as usize));
                valid_buf.push(ok);
                ok
            } else {
                true
            };
            match &field.data {
                FieldData::Scalar(vals) => {
                    let s = if entry_valid {
                        weights
                            .iter()
                            .zip(nodes)
                            .filter(|&(&w, _)| w != 0.0)
                            .map(|(&w, &ni)| w * vals[ni as usize])
                            .sum()
                    } else {
                        f64::NAN
                    };
                    point_buffers[fi].push(s);
                }
                FieldData::Vector(vals) => {
                    let v = if entry_valid {
                        let mut acc = [0.0_f64; 3];
                        for (&w, &ni) in weights.iter().zip(nodes) {
                            if w == 0.0 {
                                continue;
                            }
                            let c = vals[ni as usize];
                            acc[0] += w * c[0];
                            acc[1] += w * c[1];
                            acc[2] += w * c[2];
                        }
                        acc
                    } else {
                        [f64::NAN; 3]
                    };
                    point_buffers[fi].extend_from_slice(&v);
                }
                FieldData::Tensor(vals) => {
                    let t = if entry_valid {
                        let mut acc = [0.0_f64; 6];
                        for (&w, &ni) in weights.iter().zip(nodes) {
                            if w == 0.0 {
                                continue;
                            }
                            let c = vals[ni as usize];
                            for k in 0..6 {
                                acc[k] += w * c[k];
                            }
                        }
                        acc
                    } else {
                        [f64::NAN; 6]
                    };
                    point_buffers[fi].extend_from_slice(&t);
                }
                FieldData::Complex(vals) => {
                    let c_out = if entry_valid {
                        let mut acc = [0.0_f64; 2];
                        for (&w, &ni) in weights.iter().zip(nodes) {
                            if w == 0.0 {
                                continue;
                            }
                            let c = vals[ni as usize];
                            acc[0] += w * c[0];
                            acc[1] += w * c[1];
                        }
                        acc
                    } else {
                        [f64::NAN; 2]
                    };
                    point_buffers[fi].extend_from_slice(&c_out);
                }
            }
        }
        Ok(new_idx)
    };

    let mut out_cells: Vec<(CellType, Vec<u32>)> = Vec::new();
    let mut parent_cells: Vec<usize> = Vec::new();
    for cell in 0..dataset.cell_count() {
        let kind = dataset.cells.types[cell];
        let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
        match kind {
            CellType::Tri6 => {
                let mut grid = vec![vec![0u32; n_sub + 1]; n_sub + 1];
                for (i, row) in grid.iter_mut().enumerate().take(n_sub + 1) {
                    for (j, cell_node) in row.iter_mut().enumerate().take((n_sub - i) + 1) {
                        let xi = i as f64 / n_sub as f64;
                        let eta = j as f64 / n_sub as f64;
                        let l0 = 1.0 - xi - eta;
                        let w = [
                            l0 * (2.0 * l0 - 1.0),
                            xi * (2.0 * xi - 1.0),
                            eta * (2.0 * eta - 1.0),
                            4.0 * l0 * xi,
                            4.0 * xi * eta,
                            4.0 * eta * l0,
                        ];
                        *cell_node = append_interpolated(
                            &w,
                            nodes,
                            &mut positions,
                            &mut point_buffers,
                            &mut point_valid_buffers,
                        )?;
                    }
                }
                for i in 0..n_sub {
                    for j in 0..(n_sub - i) {
                        out_cells.push((
                            CellType::Triangle,
                            vec![grid[i][j], grid[i + 1][j], grid[i][j + 1]],
                        ));
                        parent_cells.push(cell);
                        if i + j + 1 < n_sub {
                            out_cells.push((
                                CellType::Triangle,
                                vec![grid[i + 1][j], grid[i + 1][j + 1], grid[i][j + 1]],
                            ));
                            parent_cells.push(cell);
                        }
                    }
                }
            }
            CellType::Quad8 | CellType::Quad9 => {
                let is_quad9 = kind == CellType::Quad9;
                let mut grid = vec![vec![0u32; n_sub + 1]; n_sub + 1];
                for (i, row) in grid.iter_mut().enumerate().take(n_sub + 1) {
                    let xi = -1.0 + 2.0 * (i as f64 / n_sub as f64);
                    for (j, cell_node) in row.iter_mut().enumerate().take(n_sub + 1) {
                        let eta = -1.0 + 2.0 * (j as f64 / n_sub as f64);
                        let w = if is_quad9 {
                            let lx = [0.5 * xi * (xi - 1.0), 1.0 - xi * xi, 0.5 * xi * (xi + 1.0)];
                            let ly = [0.5 * eta * (eta - 1.0), 1.0 - eta * eta, 0.5 * eta * (eta + 1.0)];
                            vec![
                                lx[0] * ly[0],
                                lx[2] * ly[0],
                                lx[2] * ly[2],
                                lx[0] * ly[2],
                                lx[1] * ly[0],
                                lx[2] * ly[1],
                                lx[1] * ly[2],
                                lx[0] * ly[1],
                                lx[1] * ly[1],
                            ]
                        } else {
                            // 8-node serendipity shape functions.
                            vec![
                                0.25 * (1.0 - xi) * (1.0 - eta) * (-xi - eta - 1.0),
                                0.25 * (1.0 + xi) * (1.0 - eta) * (xi - eta - 1.0),
                                0.25 * (1.0 + xi) * (1.0 + eta) * (xi + eta - 1.0),
                                0.25 * (1.0 - xi) * (1.0 + eta) * (-xi + eta - 1.0),
                                0.5 * (1.0 - xi * xi) * (1.0 - eta),
                                f64::midpoint(1.0, xi) * (1.0 - eta * eta),
                                0.5 * (1.0 - xi * xi) * (1.0 + eta),
                                0.5 * (1.0 - xi) * (1.0 - eta * eta),
                            ]
                        };
                        *cell_node = append_interpolated(
                            &w,
                            nodes,
                            &mut positions,
                            &mut point_buffers,
                            &mut point_valid_buffers,
                        )?;
                    }
                }
                for i in 0..n_sub {
                    for j in 0..n_sub {
                        out_cells.push((
                            CellType::Triangle,
                            vec![grid[i][j], grid[i + 1][j], grid[i + 1][j + 1]],
                        ));
                        parent_cells.push(cell);
                        out_cells.push((
                            CellType::Triangle,
                            vec![grid[i][j], grid[i + 1][j + 1], grid[i][j + 1]],
                        ));
                        parent_cells.push(cell);
                    }
                }
            }
            _ => {
                out_cells.push((kind, nodes.to_vec()));
                parent_cells.push(cell);
            }
        }
    }

    let cell_refs: Vec<(CellType, &[u32])> =
        out_cells.iter().map(|(k, v)| (*k, v.as_slice())).collect();
    let mut out = DataSet::new(dataset.id.clone(), positions, Cells::from_cells(&cell_refs));
    for (fi, orig_field) in point_fields.iter().enumerate() {
        let mut f = match &orig_field.data {
            FieldData::Scalar(_) => Field::scalar(orig_field.name.clone(), point_buffers[fi].clone()),
            FieldData::Vector(_) => {
                let vecs: Vec<[f64; 3]> = point_buffers[fi]
                    .as_chunks::<3>()
                    .0
                    .to_vec();
                Field::vector(orig_field.name.clone(), vecs)
            }
            FieldData::Tensor(_) => {
                let mats: Vec<[f64; 6]> = point_buffers[fi]
                    .as_chunks::<6>()
                    .0
                    .to_vec();
                Field::tensor(orig_field.name.clone(), mats)
            }
            FieldData::Complex(_) => {
                let cplx: Vec<[f64; 2]> = point_buffers[fi]
                    .as_chunks::<2>()
                    .0
                    .to_vec();
                Field::complex(orig_field.name.clone(), cplx)
            }
        };
        f.unit.clone_from(&orig_field.unit);
        f.label = orig_field.label.clone();
        f.valid = point_valid_buffers[fi].take().map(Into::into);
        out = out.with_field(f);
    }
    for field in &dataset.cell_data {
        out = out.with_field(remap_cell_field(field, &parent_cells));
    }
    Ok(out)
}

fn remap_cell_field(field: &Field, parent_cells: &[usize]) -> Field {
    let mut remapped = match &field.data {
        FieldData::Scalar(vals) => {
            Field::scalar(field.name.clone(), parent_cells.iter().map(|&c| vals[c]).collect::<Vec<_>>())
        }
        FieldData::Vector(vals) => {
            Field::vector(field.name.clone(), parent_cells.iter().map(|&c| vals[c]).collect::<Vec<_>>())
        }
        FieldData::Tensor(vals) => {
            Field::tensor(field.name.clone(), parent_cells.iter().map(|&c| vals[c]).collect::<Vec<_>>())
        }
        FieldData::Complex(vals) => {
            Field::complex(field.name.clone(), parent_cells.iter().map(|&c| vals[c]).collect::<Vec<_>>())
        }
    }
    .on_cells();
    remapped.unit.clone_from(&field.unit);
    remapped.label = field.label.clone();
    remapped.valid = field
        .valid
        .as_ref()
        .map(|mask| parent_cells.iter().map(|&c| mask[c]).collect::<Vec<_>>().into());
    remapped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(points: [[f64; 3]; 4]) -> f64 {
        let [a, b, c, d] = points;
        let x = std::array::from_fn::<_, 3, _>(|axis| b[axis] - a[axis]);
        let y = std::array::from_fn::<_, 3, _>(|axis| c[axis] - a[axis]);
        let z = std::array::from_fn::<_, 3, _>(|axis| d[axis] - a[axis]);
        (x[0] * (y[1] * z[2] - y[2] * z[1]) - x[1] * (y[0] * z[2] - y[2] * z[0])
            + x[2] * (y[0] * z[1] - y[1] * z[0]))
            .abs()
            / 6.0
    }

    #[test]
    fn decomposition_preserves_simple_cell_volumes_and_rejects_wrong_arities() {
        let cases = [
            (
                CellType::Tetra,
                vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                1,
                1.0 / 6.0,
            ),
            (
                CellType::Hexahedron,
                vec![
                    [0.0; 3],
                    [1.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 1.0],
                    [1.0; 3],
                    [0.0, 1.0, 1.0],
                ],
                6,
                1.0,
            ),
            (
                CellType::Wedge,
                vec![
                    [0.0; 3],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                    [1.0, 0.0, 1.0],
                    [0.0, 1.0, 1.0],
                ],
                3,
                0.5,
            ),
            (
                CellType::Pyramid,
                vec![
                    [0.0; 3],
                    [1.0, 0.0, 0.0],
                    [1.0, 1.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.5, 0.5, 1.0],
                ],
                2,
                1.0 / 3.0,
            ),
        ];
        for (kind, points, count, expected) in cases {
            let nodes: Vec<_> = (0..points.len() as u32).collect();
            assert_eq!(tetrahedra(kind, &nodes).len(), count);
            let actual: f64 = tetrahedra(kind, &nodes)
                .map(|tet| volume(tet.map(|node| points[node as usize])))
                .sum();
            assert!((actual - expected).abs() < 1e-14);
            assert_eq!(tetrahedra(kind, &nodes[..nodes.len() - 1]).len(), 0);
        }
        assert_eq!(tetrahedra(CellType::Triangle, &[0, 1, 2]).len(), 0);
        assert_eq!(
            tetrahedra(CellType::Tetra, &[7, 11, 13, 17]).next(),
            Some([7, 11, 13, 17])
        );
    }

    #[test]
    fn quadratic_tets_and_curvilinear_tri6_subdivide_cleanly() {
        let tet10_nodes: [u32; 10] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(tetrahedra(CellType::Tet10, &tet10_nodes).len(), 8);
        let tet10_pts = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.5, 0.0, 0.0],
            [0.5, 0.5, 0.0],
            [0.0, 0.5, 0.0],
            [0.0, 0.0, 0.5],
            [0.5, 0.0, 0.5],
            [0.0, 0.5, 0.5],
        ];
        let v_tet10: f64 = tetrahedra(CellType::Tet10, &tet10_nodes)
            .map(|tet| volume(tet.map(|n| tet10_pts[n as usize])))
            .sum();
        assert!((v_tet10 - 1.0 / 6.0).abs() < 1e-12);

        let pri18_nodes: [u32; 18] = std::array::from_fn(|i| i as u32);
        let pri18_pts: [[f64; 3]; 18] = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
            [0.5, 0.0, 0.0],
            [0.5, 0.5, 0.0],
            [0.0, 0.5, 0.0],
            [0.5, 0.0, 1.0],
            [0.5, 0.5, 1.0],
            [0.0, 0.5, 1.0],
            [0.0, 0.0, 0.5],
            [1.0, 0.0, 0.5],
            [0.0, 1.0, 0.5],
            [0.5, 0.0, 0.5],
            [0.5, 0.5, 0.5],
            [0.0, 0.5, 0.5],
        ];
        let pri18_tets: Vec<[u32; 4]> = tetrahedra(CellType::Pri18, &pri18_nodes).collect();
        assert_eq!(pri18_tets.len(), 24);
        let mut v_pri18 = 0.0_f64;
        for tet in &pri18_tets {
            let v = volume(tet.map(|n| pri18_pts[n as usize]));
            assert!((v - 1.0 / 48.0).abs() < 1e-12, "bad Pri18 sub-tet vol: {v}");
            v_pri18 += v;
        }
        assert!(
            (v_pri18 - 0.5).abs() < 1e-12,
            "Pri18 unit prism volume must equal 0.5, got {v_pri18}"
        );

        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.0, 0.2],
            [0.5, 0.5, 0.2],
            [0.0, 0.5, 0.2],
        ];
        let ds = DataSet::new(
            "curved_tri6",
            positions,
            Cells::from_cells(&[(CellType::Tri6, &[0, 1, 2, 3, 4, 5][..])]),
        )
        .with_field(Field::scalar("spl", vec![90.0, 92.0, 94.0, 91.0, 93.0, 92.0]))
        .with_field(Field::scalar("cell_tag", vec![42.0]).on_cells());
        let fine = subdivide_curvilinear_surface(&ds, 4).unwrap();
        assert_eq!(fine.cell_count(), 16);
        assert!(fine.positions.iter().any(|p| p[2] > 0.1));
        assert_eq!(fine.point_data[0].data.len(), fine.point_count());
        assert_eq!(fine.cell_data[0].data.len(), 16);
    }
}
