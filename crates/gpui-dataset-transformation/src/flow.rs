//! Flow diagnostics: velocity gradient, vorticity, Q-criterion, divergence.
//!
//! Gradients are computed per tetrahedron (constant over the element from
//! its shape functions) and averaged to points weighted by element volume.
//! Hexahedra, wedges, and pyramids are tetrahedralized consistently with
//! the isosurface filter, so all diagnostics share one decomposition.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use gpui_mesh::{Association, DataSet, Field};

use gpui_mesh::tetrahedra as tetrahedralize;

fn accumulate_cell_range(
    dataset: &DataSet,
    field: &Field,
    vectors: &[[f64; 3]],
    range: std::ops::Range<usize>,
    acc: &mut [([[f64; 3]; 3], f64)],
) {
    let has_mask = field.valid.is_some();
    for cell in range {
        let kind = dataset.cells.types[cell];
        if !kind.is_volume() {
            continue;
        }
        let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
        for tet in tetrahedralize(kind, nodes) {
            if has_mask && !tet.iter().all(|&node| field.is_valid(node as usize)) {
                continue;
            }
            let Some((jac, volume)) = tet_jacobian(dataset, vectors, tet) else {
                continue;
            };
            let weighted = jac.map(|row| row.map(|value| value * volume));
            for node in tet {
                let entry = &mut acc[node as usize];
                for (component, row) in weighted.iter().enumerate() {
                    for (axis, value) in row.iter().enumerate() {
                        entry.0[component][axis] += value;
                    }
                }
                entry.1 += volume;
            }
        }
    }
}

fn normalize_jacobian(mut jac: [[f64; 3]; 3], volume: f64) -> ([[f64; 3]; 3], f64) {
    if volume > 0.0 {
        let inverse = 1.0 / volume;
        for row in &mut jac {
            for value in row.iter_mut() {
                *value = if inverse.is_normal() {
                    *value * inverse
                } else {
                    *value / volume
                };
            }
        }
    }
    (jac, volume)
}

/// Per-point velocity Jacobian `J[component][axis]`, volume-weighted.
///
/// Returns `(jacobian, volume)` per point; volume is the accumulated
/// element weight and is zero for points outside every volume cell.
fn point_jacobian(
    dataset: &DataSet,
    field: &Field,
    vectors: &[[f64; 3]],
) -> Vec<([[f64; 3]; 3], f64)> {
    // Stream stencils in cell order. Scratch depends only on point count:
    // neither tetrahedra nor per-element gradients are materialized.
    let point_count = dataset.point_count();
    let cell_count = dataset.cell_count();
    if cell_count >= 4096 && point_count >= 256 {
        let mut partials = crate::parallel::parallel_reduce_ranges(
            cell_count,
            4096,
            || vec![([[0.0; 3]; 3], 0.0f64); point_count],
            |acc, range| accumulate_cell_range(dataset, field, vectors, range, acc),
        );
        if partials.len() == 1 {
            let mut acc = partials.pop().unwrap_or_default();
            for entry in &mut acc {
                *entry = normalize_jacobian(entry.0, entry.1);
            }
            return acc;
        }
        return crate::parallel::parallel_map(point_count, |point| {
            let mut jac = [[0.0; 3]; 3];
            let mut volume = 0.0f64;
            for partial in &partials {
                let (p_jac, p_vol) = &partial[point];
                if *p_vol == 0.0 {
                    continue;
                }
                for (dst_row, src_row) in jac.iter_mut().zip(p_jac.iter()) {
                    for (dst, &src) in dst_row.iter_mut().zip(src_row.iter()) {
                        *dst += src;
                    }
                }
                volume += *p_vol;
            }
            normalize_jacobian(jac, volume)
        });
    }

    let mut acc = vec![([[0.0; 3]; 3], 0.0f64); point_count];
    accumulate_cell_range(dataset, field, vectors, 0..cell_count, &mut acc);
    for entry in &mut acc {
        *entry = normalize_jacobian(entry.0, entry.1);
    }
    acc
}

/// Gradient and volume of one tetrahedron; `None` when degenerate.
fn tet_jacobian(
    dataset: &DataSet,
    vectors: &[[f64; 3]],
    tet: [u32; 4],
) -> Option<([[f64; 3]; 3], f64)> {
    let p = [
        dataset.positions[tet[0] as usize],
        dataset.positions[tet[1] as usize],
        dataset.positions[tet[2] as usize],
        dataset.positions[tet[3] as usize],
    ];
    // Edge matrix columns are p_i - p_0; its determinant is 6*volume.
    let m = [
        [p[1][0] - p[0][0], p[2][0] - p[0][0], p[3][0] - p[0][0]],
        [p[1][1] - p[0][1], p[2][1] - p[0][1], p[3][1] - p[0][1]],
        [p[1][2] - p[0][2], p[2][2] - p[0][2], p[3][2] - p[0][2]],
    ];
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    let volume = det.abs() / 6.0;
    if !volume.is_finite() || volume < 1e-300 {
        return None;
    }
    let edges = [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    // Reuse the adjugate for all three velocity components. Dividing the
    // final numerator avoids an overflowing inverse determinant on tiny cells.
    let cofactors = [
        cross(edges[1], edges[2]),
        cross(edges[2], edges[0]),
        cross(edges[0], edges[1]),
    ];
    let mut jac = [[0.0; 3]; 3];
    for component in 0..3 {
        let v0 = vectors[tet[0] as usize][component];
        let dv = [
            vectors[tet[1] as usize][component] - v0,
            vectors[tet[2] as usize][component] - v0,
            vectors[tet[3] as usize][component] - v0,
        ];
        for axis in 0..3 {
            jac[component][axis] = (cofactors[0][axis] * dv[0]
                + cofactors[1][axis] * dv[1]
                + cofactors[2][axis] * dv[2])
                / det;
        }
    }
    jac.iter()
        .flatten()
        .all(|v| v.is_finite())
        .then_some((jac, volume))
}

fn velocity_field<'a>(
    dataset: &'a DataSet,
    field_name: &str,
) -> Result<(&'a Field, &'a [[f64; 3]]), TransformError> {
    dataset.validate()?;
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| TransformError::FieldNotFound(field_name.to_string()))?;
    field
        .as_vector()
        .map(|vectors| (field, vectors))
        .ok_or_else(|| TransformError::WrongFieldShape {
            field: field_name.to_string(),
            reason: "flow diagnostics require a 3-vector field".into(),
        })
}

fn finish_diagnostic(field: Field, jacobian: &[([[f64; 3]; 3], f64)]) -> Field {
    crate::validity::finish(field, |index| {
        let (jac, volume) = &jacobian[index];
        *volume > 0.0 && volume.is_finite() && jac.iter().flatten().all(|v| v.is_finite())
    })
}

pub(crate) fn curl(j: &[[f64; 3]; 3]) -> [f64; 3] {
    [j[2][1] - j[1][2], j[0][2] - j[2][0], j[1][0] - j[0][1]]
}

pub(crate) fn q_value(j: &[[f64; 3]; 3]) -> f64 {
    let mut omega2 = 0.0;
    let mut strain2 = 0.0;
    for (a, row) in j.iter().enumerate() {
        for (b, &jab) in row.iter().enumerate() {
            let omega = 0.5 * jab - 0.5 * j[b][a];
            let strain = f64::midpoint(jab, j[b][a]);
            omega2 += omega * omega;
            strain2 += strain * strain;
        }
    }
    0.5 * (omega2 - strain2)
}

/// Appends vorticity, Q-criterion and divergence using one CPU Jacobian pass.
///
/// All four tetrahedral velocity samples must be valid. Supported incident
/// tetrahedra contribute by volume; points without support receive masked NaNs.
/// Existing diagnostic output names are replaced. Units assume velocity in
/// length units per second and positions in the corresponding length units.
///
/// # Errors
///
/// Returns an error for invalid input, a missing field or a non-vector field.
pub fn flow_diagnostics(dataset: &DataSet, field_name: &str) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let fields = [
        (
            Field::vector(
                "vorticity",
                crate::parallel::parallel_map(jacobian.len(), |i| curl(&jacobian[i].0)),
            ),
            "Vorticity",
            "1/s",
        ),
        (
            Field::scalar(
                "q_criterion",
                crate::parallel::parallel_map(jacobian.len(), |i| q_value(&jacobian[i].0)),
            ),
            "Q-criterion",
            "1/s^2",
        ),
        (
            Field::scalar(
                "divergence",
                crate::parallel::parallel_map(jacobian.len(), |i| {
                    let j = &jacobian[i].0;
                    j[0][0] + j[1][1] + j[2][2]
                }),
            ),
            "Divergence",
            "1/s",
        ),
    ];
    let mut result = dataset.clone();
    for (mut field, label, unit) in fields {
        field.label = label.into();
        field.unit = Some(unit.into());
        let field = finish_diagnostic(field, &jacobian);
        result
            .point_data
            .retain(|existing| existing.name != field.name);
        result.point_data.push(field);
    }
    Ok(result)
}

fn append(dataset: &DataSet, field: Field) -> DataSet {
    let mut result = dataset.clone();
    result.point_data.retain(|f| f.name != field.name);
    result.point_data.push(field);
    result
}

/// Appends vorticity `curl(v)` as a vector point field.
///
/// # Errors
///
/// Returns an error when the dataset is invalid or the field is missing/not a vector.
pub fn vorticity(
    dataset: &DataSet,
    field_name: &str,
    out_name: &str,
) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let values: Vec<[f64; 3]> =
        crate::parallel::parallel_map(jacobian.len(), |i| curl(&jacobian[i].0));
    let mut field = Field::vector(out_name.to_string(), values);
    field.label = "Vorticity".into();
    field.unit = Some("1/s".into());
    Ok(append(dataset, finish_diagnostic(field, &jacobian)))
}

/// Appends divergence `tr(J)` as a scalar point field.
///
/// # Errors
///
/// Returns an error when the field is missing or not a vector field.
pub fn divergence(
    dataset: &DataSet,
    field_name: &str,
    out_name: &str,
) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let values: Vec<f64> = crate::parallel::parallel_map(jacobian.len(), |i| {
        let j = &jacobian[i].0;
        j[0][0] + j[1][1] + j[2][2]
    });
    let mut field = Field::scalar(out_name.to_string(), values);
    field.label = "Divergence".into();
    field.unit = Some("1/s".into());
    Ok(append(dataset, finish_diagnostic(field, &jacobian)))
}

/// Appends the Q-criterion `0.5*(||Omega||^2 - ||S||^2)` as a scalar field.
///
/// Positive Q marks rotation-dominated regions (vortex cores), which is
/// the standard field for Navier-Stokes vortex movies.
///
/// # Errors
///
/// Returns an error when the field is missing or not a vector field.
pub fn q_criterion(
    dataset: &DataSet,
    field_name: &str,
    out_name: &str,
) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let values: Vec<f64> =
        crate::parallel::parallel_map(jacobian.len(), |i| q_value(&jacobian[i].0));
    let mut field = Field::scalar(out_name.to_string(), values);
    field.label = "Q-criterion".into();
    field.unit = Some("1/s^2".into());
    Ok(append(dataset, finish_diagnostic(field, &jacobian)))
}

/// Appends the lambda-2 vortex criterion as a scalar field.
///
/// Lambda-2 is the middle eigenvalue of `S^2 + Omega^2` (Jeong & Hussain
/// 1995). Vortex cores are the connected regions where it is negative, so
/// extracting a core is `isosurface(lambda2, 0)` — or a small negative
/// value to shrink noise. Unlike Q it rejects pure shear layers.
///
/// # Errors
///
/// Returns an error when the field is missing or not a vector field.
pub fn lambda2(
    dataset: &DataSet,
    field_name: &str,
    out_name: &str,
) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let values: Vec<f64> = crate::parallel::parallel_map_with_min(jacobian.len(), 1024, |i| {
        let j = &jacobian[i].0;
        // M = S^2 + Omega^2 is symmetric: build it directly.
        let s = [
            [
                j[0][0],
                f64::midpoint(j[0][1], j[1][0]),
                f64::midpoint(j[0][2], j[2][0]),
            ],
            [
                f64::midpoint(j[1][0], j[0][1]),
                j[1][1],
                f64::midpoint(j[1][2], j[2][1]),
            ],
            [
                f64::midpoint(j[2][0], j[0][2]),
                f64::midpoint(j[2][1], j[1][2]),
                j[2][2],
            ],
        ];
        let o = [
            [0.0, 0.5 * (j[0][1] - j[1][0]), 0.5 * (j[0][2] - j[2][0])],
            [0.5 * (j[1][0] - j[0][1]), 0.0, 0.5 * (j[1][2] - j[2][1])],
            [0.5 * (j[2][0] - j[0][2]), 0.5 * (j[2][1] - j[1][2]), 0.0],
        ];
        let mut m = [[0.0; 3]; 3];
        for (a, row) in m.iter_mut().enumerate() {
            for (b, value) in row.iter_mut().enumerate() {
                *value = (0..3).map(|k| s[a][k] * s[k][b] + o[a][k] * o[k][b]).sum();
            }
        }
        let (mut eigenvalues, _) = crate::eigen::symmetric_eigen(m);
        eigenvalues.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        eigenvalues[1]
    });
    let mut field = Field::scalar(out_name.to_string(), values);
    field.label = "Lambda-2".into();
    field.unit = Some("1/s^2".into());
    Ok(append(dataset, finish_diagnostic(field, &jacobian)))
}

/// Appends swirling strength (lambda-ci) as a scalar field.
///
/// The imaginary part of the Jacobian's complex eigenvalue pair: the local
/// swirling rate, zero in strain- and shear-dominated regions. Vortex
/// cores are high-value regions; it complements [`lambda2`].
///
/// # Errors
///
/// Returns an error when the field is missing or not a vector field.
pub fn swirling_strength(
    dataset: &DataSet,
    field_name: &str,
    out_name: &str,
) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let values: Vec<f64> = crate::parallel::parallel_map_with_min(jacobian.len(), 1024, |i| {
        crate::eigen::swirling_strength(jacobian[i].0)
    });
    let mut field = Field::scalar(out_name.to_string(), values);
    field.label = "Swirling strength".into();
    field.unit = Some("1/s".into());
    Ok(append(dataset, finish_diagnostic(field, &jacobian)))
}

/// Appends vorticity magnitude directly, without a temporary vector field.
///
/// # Errors
///
/// Returns an error when the field is missing or not a vector field.
pub fn vorticity_magnitude(
    dataset: &DataSet,
    field_name: &str,
    out_name: &str,
) -> Result<DataSet, TransformError> {
    let (source, vectors) = velocity_field(dataset, field_name)?;
    let jacobian = point_jacobian(dataset, source, vectors);
    let values: Vec<f64> = crate::parallel::parallel_map(jacobian.len(), |i| {
        crate::calculator::magnitude(curl(&jacobian[i].0))
    });
    let mut field = Field::scalar(out_name.to_string(), values);
    field.label = "Vorticity magnitude".into();
    field.unit = Some("1/s".into());
    Ok(append(dataset, finish_diagnostic(field, &jacobian)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Solid-body rotation v = Omega x r with Omega = (0,0,2):
    /// vorticity is exactly (0,0,4), divergence 0, Q = |Omega|^2 = 4...
    /// For v = (-2y, 2x, 0): J = [[0,-2,0],[2,0,0],[0,0,0]], Omega tensor
    /// equals J antisymmetric part, ||Omega||^2 = 8, S = 0, so Q = 4.
    fn rotating() -> DataSet {
        let mut ds = DataSet::structured_grid("g", [4, 4, 4], [-1.0; 3], [0.5; 3]).unwrap();
        let velocity: Vec<[f64; 3]> = ds
            .positions
            .iter()
            .map(|p| [-2.0 * p[1], 2.0 * p[0], 0.0])
            .collect();
        ds.point_data.push(Field::vector("velocity", velocity));
        ds
    }

    #[test]
    fn lambda2_and_swirling_mark_rotation_not_strain() {
        let ds = rotating();
        let centre = ds
            .positions
            .iter()
            .position(|p| *p == [0.0, 0.0, 0.0])
            .unwrap();
        // Rotation omega = 2: lambda2 = -omega^2 = -4, lambda-ci = 2.
        let l2 = lambda2(&ds, "velocity", "l2").unwrap();
        let l2v = l2
            .field(Association::Point, "l2")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert!((l2v[centre] + 4.0).abs() < 1e-9, "got {}", l2v[centre]);
        let sw = swirling_strength(&ds, "velocity", "sw").unwrap();
        let swv = sw
            .field(Association::Point, "sw")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert!((swv[centre] - 2.0).abs() < 1e-9, "got {}", swv[centre]);

        // Pure strain v = (x, -y, 0): no vortex by either criterion.
        let mut strained = DataSet::structured_grid("g", [4, 4, 4], [-1.0; 3], [0.5; 3]).unwrap();
        let velocity: Vec<[f64; 3]> = strained
            .positions
            .iter()
            .map(|p| [p[0], -p[1], 0.0])
            .collect();
        strained
            .point_data
            .push(Field::vector("velocity", velocity));
        let l2 = lambda2(&strained, "velocity", "l2").unwrap();
        let l2v = l2
            .field(Association::Point, "l2")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert!(l2v.iter().all(|v| *v > 0.0), "strain must not be a core");
        let sw = swirling_strength(&strained, "velocity", "sw").unwrap();
        let swv = sw
            .field(Association::Point, "sw")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert!(swv.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn solid_rotation_has_exact_vorticity_and_q() {
        let ds = rotating();
        let out = vorticity(&ds, "velocity", "vorticity").unwrap();
        let values = out
            .field(Association::Point, "vorticity")
            .unwrap()
            .as_vector()
            .unwrap();
        // Interior points average symmetric tets; check the centre point.
        let centre = ds
            .positions
            .iter()
            .position(|p| *p == [0.0, 0.0, 0.0])
            .unwrap();
        assert!(
            (values[centre][2] - 4.0).abs() < 1e-9,
            "got {:?}",
            values[centre]
        );
        assert!(
            values
                .iter()
                .all(|v| v[2] > 3.5 && v[0].abs() < 0.6 && v[1].abs() < 0.6)
        );

        let q = q_criterion(&ds, "velocity", "q").unwrap();
        let qv = q
            .field(Association::Point, "q")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert!((qv[centre] - 4.0).abs() < 1e-9, "got {}", qv[centre]);

        let div = divergence(&ds, "velocity", "div").unwrap();
        let dv = div
            .field(Association::Point, "div")
            .unwrap()
            .as_scalar()
            .unwrap();
        assert!(dv.iter().all(|v| v.abs() < 1e-9));
    }

    #[test]
    fn pure_strain_has_negative_q() {
        // v = (2x, -2y, 0): strain only, Q = -||S||^2 /... = -4.
        let mut ds = DataSet::structured_grid("g", [4, 4, 4], [-1.0; 3], [0.5; 3]).unwrap();
        let velocity: Vec<[f64; 3]> = ds
            .positions
            .iter()
            .map(|p| [2.0 * p[0], -2.0 * p[1], 0.0])
            .collect();
        ds.point_data.push(Field::vector("velocity", velocity));
        let q = q_criterion(&ds, "velocity", "q").unwrap();
        let qv = q
            .field(Association::Point, "q")
            .unwrap()
            .as_scalar()
            .unwrap();
        let centre = ds
            .positions
            .iter()
            .position(|p| *p == [0.0, 0.0, 0.0])
            .unwrap();
        assert!((qv[centre] + 4.0).abs() < 1e-9, "got {}", qv[centre]);
    }

    #[test]
    fn parallel_flow_diagnostics_match_analytic_values_above_threshold() {
        // 18x18x18 = 5,832 points and 4,913 hex cells (> 4096 parallel threshold).
        let mut ds = DataSet::structured_grid("large", [18, 18, 18], [-1.0; 3], [0.125; 3]).unwrap();
        let velocity: Vec<[f64; 3]> = ds
            .positions
            .iter()
            .map(|p| [-2.0 * p[1], 2.0 * p[0], 0.0])
            .collect();
        ds.point_data.push(Field::vector("velocity", velocity));
        let diag = flow_diagnostics(&ds, "velocity").unwrap();
        let vort = diag
            .field(Association::Point, "vorticity")
            .unwrap()
            .as_vector()
            .unwrap();
        let q = diag
            .field(Association::Point, "q_criterion")
            .unwrap()
            .as_scalar()
            .unwrap();
        let div = diag
            .field(Association::Point, "divergence")
            .unwrap()
            .as_scalar()
            .unwrap();
        let l2 = lambda2(&ds, "velocity", "l2").unwrap();
        let l2v = l2
            .field(Association::Point, "l2")
            .unwrap()
            .as_scalar()
            .unwrap();
        let sw = swirling_strength(&ds, "velocity", "sw").unwrap();
        let swv = sw
            .field(Association::Point, "sw")
            .unwrap()
            .as_scalar()
            .unwrap();
        for i in 0..ds.point_count() {
            assert!((vort[i][0]).abs() < 1e-9, "point {i}: {:?}", vort[i]);
            assert!((vort[i][1]).abs() < 1e-9, "point {i}: {:?}", vort[i]);
            assert!((vort[i][2] - 4.0).abs() < 1e-9, "point {i}: {:?}", vort[i]);
            assert!((q[i] - 4.0).abs() < 1e-9, "point {i}: {}", q[i]);
            assert!(div[i].abs() < 1e-9, "point {i}: {}", div[i]);
            assert!((l2v[i] + 4.0).abs() < 1e-9, "point {i}: {}", l2v[i]);
            assert!((swv[i] - 2.0).abs() < 1e-9, "point {i}: {}", swv[i]);
        }
    }
}
