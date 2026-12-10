//! Scalar probing through compact volume stencils or nearest surface points.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use crate::stencil::StencilLocator;
use gpui_mesh::{Association, DataSet, Field};
use std::cmp::Ordering;

/// Interpolates a scalar point field at arbitrary finite probe points.
///
/// Volume interpolation requires all four tetrahedron nodes to be valid. A
/// compact cell index preserves original-cell selection priority. Outside a
/// volume or missing support yields `None`. Surface data uses the nearest point,
/// including its validity, without substituting a more distant valid sample.
/// Nonfinite queries/results yield `None`.
///
/// # Errors
///
/// Returns an error for invalid datasets or missing/non-scalar fields.
pub fn probe(
    dataset: &DataSet,
    field_name: &str,
    points: &[[f64; 3]],
) -> Result<Vec<Option<f64>>, TransformError> {
    dataset.validate()?;
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| TransformError::FieldNotFound(field_name.into()))?;
    if field.as_scalar().is_none() {
        return Err(TransformError::WrongFieldShape {
            field: field_name.into(),
            reason: "probe requires a scalar field".into(),
        });
    }
    Ok(samples(dataset, field, points).collect())
}

#[derive(Clone, Copy)]
struct KdNode {
    pos: [f64; 3],
    index: u32,
    axis: u8,
    left: u32,
    right: u32,
}

/// Compact flat-arena 3D median-split k-d tree for surface nearest-point queries.
struct SurfaceKdTree {
    nodes: Vec<KdNode>,
    ordinary_bounds: bool,
}

impl SurfaceKdTree {
    fn new(positions: &[[f64; 3]]) -> Option<Self> {
        let mut indices: Vec<u32> = (0..positions.len())
            .filter(|&i| positions[i].iter().all(|v| v.is_finite()))
            .filter_map(|i| u32::try_from(i).ok())
            .collect();
        if indices.is_empty() {
            return None;
        }
        let ordinary_bounds = indices
            .iter()
            .all(|&i| positions[i as usize].iter().all(|v| v.abs() <= 1e150));
        let mut tree = Self {
            nodes: Vec::with_capacity(indices.len()),
            ordinary_bounds,
        };
        let _ = tree.build(positions, &mut indices);
        Some(tree)
    }

    fn build(&mut self, positions: &[[f64; 3]], indices: &mut [u32]) -> u32 {
        if indices.is_empty() {
            return u32::MAX;
        }
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for &idx in indices.iter() {
            let p = positions[idx as usize];
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
        }
        let axis = (0..3)
            .max_by(|&a, &b| (max[a] - min[a]).total_cmp(&(max[b] - min[b])))
            .unwrap_or(0);
        let mid = indices.len() / 2;
        let _ = indices.select_nth_unstable_by(mid, |&a, &b| {
            positions[a as usize][axis]
                .total_cmp(&positions[b as usize][axis])
                .then_with(|| a.cmp(&b))
        });
        let point_idx = indices[mid];
        let node_id = self.nodes.len() as u32;
        self.nodes.push(KdNode {
            pos: positions[point_idx as usize],
            index: point_idx,
            axis: axis as u8,
            left: u32::MAX,
            right: u32::MAX,
        });
        let left = self.build(positions, &mut indices[..mid]);
        let right = self.build(positions, &mut indices[mid + 1..]);
        self.nodes[node_id as usize].left = left;
        self.nodes[node_id as usize].right = right;
        node_id
    }

    fn nearest(&self, positions: &[[f64; 3]], point: [f64; 3]) -> Option<usize> {
        if self.nodes.is_empty() {
            return None;
        }
        if !self.ordinary_bounds || point.iter().any(|v| v.abs() > 1e150) {
            return positions
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| compare_distance(**a, **b, point))
                .map(|(index, _)| index);
        }
        let root = self.nodes[0];
        let mut best_index = root.index;
        let mut best_pos = root.pos;
        let mut best_dist2 = squared_dist(root.pos, point);

        // Median splits bound depth to <= 32 for u32-indexed arenas; stack holds (node_id, min_plane_dist2).
        let mut stack = [(0u32, 0.0f64); 64];
        let mut len = 1usize;
        while len > 0 {
            len -= 1;
            let (node_id, plane_dist2) = stack[len];
            if plane_dist2 > best_dist2 && (best_dist2.is_normal() || plane_dist2.is_normal()) {
                continue;
            }
            let node = self.nodes[node_id as usize];
            let d2 = squared_dist(node.pos, point);
            if d2 < best_dist2 && d2.is_normal() && best_dist2.is_normal() {
                best_index = node.index;
                best_pos = node.pos;
                best_dist2 = d2;
            } else if d2 <= best_dist2 || !best_dist2.is_normal() {
                let ord = compare_distance(node.pos, best_pos, point)
                    .then_with(|| node.index.cmp(&best_index));
                if ord == Ordering::Less {
                    best_index = node.index;
                    best_pos = node.pos;
                    best_dist2 = d2;
                }
            }
            let axis = node.axis as usize;
            let delta = point[axis] - node.pos[axis];
            let split_dist2 = delta * delta;
            let (near, far) = if delta <= 0.0 {
                (node.left, node.right)
            } else {
                (node.right, node.left)
            };
            if far != u32::MAX
                && !(split_dist2 > best_dist2 && (best_dist2.is_normal() || split_dist2.is_normal()))
            {
                stack[len] = (far, split_dist2);
                len += 1;
            }
            if near != u32::MAX {
                stack[len] = (near, 0.0);
                len += 1;
            }
        }
        Some(best_index as usize)
    }
}

/// Query count above which building a locator/k-d tree beats linear
/// scans: about log2(searchable), clamped so trivial batches never
/// pay construction and huge ones always index.
fn index_threshold(searchable: usize) -> usize {
    searchable.bit_width().clamp(4, 64) as usize
}

#[inline]
fn squared_dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

/// Borrows a validated scalar field and streams samples without an output array.
pub(crate) fn samples<'a>(
    dataset: &'a DataSet,
    field: &'a Field,
    points: &'a [[f64; 3]],
) -> impl Iterator<Item = Option<f64>> + 'a {
    let values = field.as_scalar().expect("validated scalar probe field");
    // Index construction costs O(P log P) against O(queries * P) linear
    // scans, so break-even sits near log2(P) queries (measured ~20 at
    // 200k surface points: 0.9 ms/query linear vs ~18 ms flat indexed).
    // A fixed 64-query cutoff left mid-size batches on huge datasets
    // paying full scans (64 queries took 3x the indexed time there).
    // Bounded paired probes exercise both sides of this threshold.
    let all_missing = field
        .valid
        .as_ref()
        .is_some_and(|mask| mask.iter().all(|v| !v));
    let has_volume = dataset.cells.types.iter().any(|kind| kind.is_volume());
    let searchable = if has_volume {
        dataset.cell_count()
    } else {
        dataset.positions.len()
    };
    let use_index = !all_missing && points.len() > index_threshold(searchable);
    let locator = (has_volume && use_index)
        .then(|| StencilLocator::new(dataset, field.valid.as_deref()));
    let surface_kdtree = (!has_volume && use_index)
        .then(|| SurfaceKdTree::new(&dataset.positions))
        .flatten();
    points.iter().map(move |&point| {
        if all_missing || !point.iter().all(|v| v.is_finite()) {
            return None;
        }
        if has_volume {
            let (nodes, weights) = match &locator {
                Some(locator) => locator.weights(point),
                None => crate::stencil::linear_weights(dataset, field.valid.as_deref(), point),
            }?;
            crate::stencil::sample_values(values.as_chunks::<1>().0, nodes, weights)
                .map(|value| value[0])
        } else if let Some(kdtree) = &surface_kdtree {
            kdtree
                .nearest(&dataset.positions, point)
                .and_then(|index| field.is_valid(index).then_some(values[index]))
        } else {
            dataset
                .positions
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| compare_distance(**a, **b, point))
                .and_then(|(index, _)| field.is_valid(index).then_some(values[index]))
        }
    })
}

fn compare_distance(a: [f64; 3], b: [f64; 3], point: [f64; 3]) -> Ordering {
    let mut da = std::array::from_fn::<_, 3, _>(|i| a[i] - point[i]);
    let mut db = std::array::from_fn::<_, 3, _>(|i| b[i] - point[i]);
    let squared = |delta: [f64; 3]| delta.iter().map(|v| v * v).sum::<f64>();
    let sa = squared(da);
    let sb = squared(db);
    let ordinary =
        |value: f64, delta: [f64; 3]| value.is_normal() || (value == 0.0 && delta == [0.0; 3]);
    if ordinary(sa, da) && ordinary(sb, db) {
        return sa.total_cmp(&sb);
    }
    // Normalize both candidates together. Only an overflowing subtraction needs
    // half scaling; ordinary/subnormal coordinate differences retain precision.
    if da.iter().chain(&db).any(|v| !v.is_finite()) {
        da = std::array::from_fn(|i| a[i] * 0.5 - point[i] * 0.5);
        db = std::array::from_fn(|i| b[i] * 0.5 - point[i] * 0.5);
    }
    let scale = da
        .iter()
        .chain(&db)
        .fold(0.0_f64, |scale, v| scale.max(v.abs()));
    if scale == 0.0 {
        return Ordering::Equal;
    }
    let norm = |delta: [f64; 3]| {
        delta
            .into_iter()
            .fold(0.0_f64, |length, v| length.hypot(v / scale))
    };
    norm(da).total_cmp(&norm(db))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_mesh::Field;

    #[test]
    fn probes_a_linear_field_exactly() {
        let mut ds = DataSet::structured_grid("g", [3, 3, 3], [0.0; 3], [1.0; 3]).unwrap();
        let values: Vec<f64> = ds.positions.iter().map(|p| p[0] + 2.0 * p[1]).collect();
        ds.point_data.push(Field::scalar("f", values));
        let out = probe(&ds, "f", &[[0.5, 0.5, 0.5], [9.0, 9.0, 9.0]]).unwrap();
        assert_eq!(out[0], Some(1.5));
        assert_eq!(out[1], None);
    }

    #[test]
    fn mid_band_queries_use_index_and_match_linear() {
        // 1600 searchable points -> threshold 11, so a 32-query batch
        // takes the k-d tree while single probes stay linear; results
        // must agree query by query (the band the size-based cutoff
        // newly covers).
        let side = 40u32;
        let mut positions = Vec::new();
        let mut tris = Vec::new();
        for j in 0..side {
            for i in 0..side {
                positions.push([f64::from(i) * 0.3, f64::from(j) * 0.3, 0.0]);
                if i + 1 < side && j + 1 < side {
                    let p0 = j * side + i;
                    tris.push([p0, p0 + 1, p0 + side]);
                    tris.push([p0 + 1, p0 + side + 1, p0 + side]);
                }
            }
        }
        let values: Vec<f64> = positions.iter().map(|p| p[0] - p[1]).collect();
        let ds = DataSet::surface("s", positions, &tris).with_field(Field::scalar("f", values));
        assert_eq!(index_threshold(ds.positions.len()), 11);
        let queries: Vec<[f64; 3]> = (0..32)
            .map(|i| [f64::from(i % 10), f64::from(i % 7) * 0.5, 0.25])
            .collect();
        let batch = probe(&ds, "f", &queries).unwrap();
        for (idx, &q) in queries.iter().enumerate() {
            assert_eq!(batch[idx], probe(&ds, "f", &[q]).unwrap()[0], "query {idx}");
        }
    }

    #[test]
    fn surface_kdtree_matches_linear_scan_with_ties_and_masks() {
        let mut positions = Vec::new();
        let mut tris = Vec::new();
        // Build a 12x12 wavy surface mesh plus duplicate/equidistant points.
        for j in 0..12u32 {
            for i in 0..12u32 {
                let x = f64::from(i) * 0.35;
                let y = f64::from(j) * 0.35;
                let z = (x * 1.3).sin() * (y * 0.9).cos();
                positions.push([x, y, z]);
                if i + 1 < 12 && j + 1 < 12 {
                    let p0 = j * 12 + i;
                    let p1 = p0 + 1;
                    let p2 = p0 + 12;
                    let p3 = p2 + 1;
                    tris.push([p0, p1, p2]);
                    tris.push([p1, p3, p2]);
                }
            }
        }
        // Add an exact duplicate position to exercise tie-breaking by lowest index.
        positions.push(positions[17]);

        let mut field = Field::scalar(
            "s",
            (0..positions.len())
                .map(|i| (i as f64) * 1.25 - 3.0)
                .collect::<Vec<_>>(),
        );
        field.valid = Some(
            (0..positions.len())
                .map(|i| i % 5 != 0)
                .collect::<Vec<_>>()
                .into(),
        );
        let ds = DataSet::surface("surf", positions, &tris).with_field(field);

        // Construct > 64 diverse queries (exact vertices, midpoints, equidistant ties, far, NaN).
        let mut queries = Vec::with_capacity(200);
        for k in 0..180u64 {
            let h1 = k.wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(17);
            let h2 = h1.wrapping_mul(0xBF58_476D_1CE4_E5B9).rotate_left(23);
            let h3 = h2.wrapping_mul(0x94D0_49BB_1331_11EB).rotate_left(31);
            let map = |h: u64| ((h >> 11) as f64 / (1u64 << 53) as f64) * 6.0 - 1.0;
            queries.push([map(h1), map(h2), map(h3)]);
        }
        queries.push(ds.positions[0]); // masked exact vertex
        queries.push(ds.positions[17]); // tied duplicate vertex
        queries.push([0.175, 0.175, 0.0]); // cell midpoint
        queries.push([f64::NAN, 0.0, 0.0]);
        queries.push([f64::INFINITY, 1.0, 2.0]);

        let kd_results = probe(&ds, "s", &queries).unwrap();
        // Compare each query individually against a single-point probe (which takes the linear path).
        for (idx, &q) in queries.iter().enumerate() {
            let linear = probe(&ds, "s", &[q]).unwrap()[0];
            assert_eq!(kd_results[idx], linear, "mismatch at query {idx}: {q:?}");
        }
    }
}
