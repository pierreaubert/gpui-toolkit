//! Point-set geometry: 2D Delaunay triangulation and 3D convex hull.
//!
//! Delaunay triangulates the XY projection (points are expected roughly
//! in a z = const arrangement, like scanned surfaces) through the
//! `delaunator` kernel — the same crate Sonium's mesher builds on. The
//! convex hull is a small incremental filter with horizon
//! retriangulation; both emit triangle datasets over the input
//! positions. Meshing proper (tetrahedralization, refinement, quality,
//! meshlang) belongs to Sonium's mesher and is deliberately not
//! reimplemented here.

// Rust guideline compliant 2026-02-21

use crate::TransformError;
use gpui_mesh::{CellType, Cells, DataSet};
use std::collections::HashSet;

/// Delaunay-triangulates points by their XY projection.
///
/// Delegates to the `delaunator` crate — the same kernel Sonium's
/// mesher builds on — instead of an in-house Bowyer-Watson.
///
/// # Errors
///
/// Returns an error for fewer than 3 points or a degenerate (collinear)
/// set.
pub fn delaunay_2d(points: &[[f64; 3]]) -> Result<DataSet, TransformError> {
    if points.len() < 3 {
        return Err(TransformError::Degenerate(
            "Delaunay needs at least 3 points".into(),
        ));
    }
    let xy: Vec<delaunator::Point> = points
        .iter()
        .map(|p| delaunator::Point { x: p[0], y: p[1] })
        .collect();
    let triangulation = delaunator::triangulate(&xy);
    let cells: Vec<(CellType, Vec<u32>)> = triangulation
        .triangles
        .as_chunks::<3>()
        .0
        .iter()
        .map(|tri| {
            (
                CellType::Triangle,
                vec![tri[0] as u32, tri[1] as u32, tri[2] as u32],
            )
        })
        .collect();
    if cells.is_empty() {
        return Err(TransformError::Degenerate(
            "Delaunay produced no triangles (degenerate point set)".into(),
        ));
    }
    let refs: Vec<(CellType, &[u32])> = cells.iter().map(|(t, n)| (*t, n.as_slice())).collect();
    Ok(DataSet::new(
        "delaunay",
        points.to_vec(),
        Cells::from_cells(&refs),
    ))
}

/// Convex hull of a 3D point set (incremental, horizon retriangulation).
///
/// Costs O(points x hull faces): each point scans the current hull once.
/// That is quadratic on sphere-like sets where every point is a hull
/// vertex; very large point clouds belong in a dedicated mesher.
///
/// # Errors
///
/// Returns an error for fewer than 4 points or a coplanar set.
pub fn convex_hull(points: &[[f64; 3]]) -> Result<DataSet, TransformError> {
    if points.len() < 4 {
        return Err(TransformError::Degenerate(
            "convex hull needs at least 4 points".into(),
        ));
    }
    // Seed: first four non-coplanar points form a tetrahedron.
    let mut seed: Vec<usize> = vec![0];
    for (i, p) in points.iter().enumerate().skip(1) {
        if seed.len() == 1 && dist(*p, points[seed[0]]) > 1e-12 {
            seed.push(i);
        } else if seed.len() == 2 {
            let a = points[seed[0]];
            let b = points[seed[1]];
            let ab = sub(b, a);
            let ap = sub(*p, a);
            if norm(cross(ab, ap)) > 1e-12 {
                seed.push(i);
            }
        } else if seed.len() == 3 {
            let volume = orient(points[seed[0]], points[seed[1]], points[seed[2]], *p);
            if volume.abs() > 1e-12 {
                seed.push(i);
            }
        }
        if seed.len() == 4 {
            break;
        }
    }
    if seed.len() < 4 {
        return Err(TransformError::Degenerate(
            "point set is coplanar or collinear".into(),
        ));
    }
    let [a, b, c, d] = [seed[0], seed[1], seed[2], seed[3]];
    // Tetrahedron faces oriented outward.
    let mut faces: Vec<[usize; 3]> = Vec::new();
    let add_face = |faces: &mut Vec<[usize; 3]>, x: usize, y: usize, z: usize, opposite: usize| {
        if orient(points[x], points[y], points[z], points[opposite]) > 0.0 {
            faces.push([x, z, y]);
        } else {
            faces.push([x, y, z]);
        }
    };
    add_face(&mut faces, a, b, c, d);
    add_face(&mut faces, a, b, d, c);
    add_face(&mut faces, a, c, d, b);
    add_face(&mut faces, b, c, d, a);
    let inside: Vec<bool> = {
        let mut marks = vec![false; points.len()];
        for &s in &seed {
            marks[s] = true;
        }
        marks
    };
    let mut visible: Vec<bool> = Vec::with_capacity(points.len() * 2);
    let mut visible_edges: HashSet<(usize, usize)> = HashSet::new();
    let mut horizon: Vec<(usize, usize)> = Vec::new();
    for (index, point) in points.iter().enumerate() {
        if inside[index] {
            continue;
        }
        // Visible faces: point strictly outside their plane.
        visible.clear();
        let mut any_visible = false;
        for f in &faces {
            let is_vis = orient(points[f[0]], points[f[1]], points[f[2]], *point) > 1e-12;
            any_visible |= is_vis;
            visible.push(is_vis);
        }
        if !any_visible {
            continue; // interior point
        }
        // Horizon edges: directed edges of visible faces whose reverse
        // edge belongs to no visible face (the neighbour across them is
        // hidden).Scratch buffers are reused across iterations so sphere-like
        // inputs do not churn O(N^2) heap allocations.
        visible_edges.clear();
        for (fi, f) in faces.iter().enumerate() {
            if visible[fi] {
                for e in 0..3 {
                    visible_edges.insert((f[e], f[(e + 1) % 3]));
                }
            }
        }
        horizon.clear();
        for (fi, f) in faces.iter().enumerate() {
            if !visible[fi] {
                continue;
            }
            for e in 0..3 {
                let edge = (f[e], f[(e + 1) % 3]);
                if !visible_edges.contains(&(edge.1, edge.0)) {
                    horizon.push(edge);
                }
            }
        }
        let mut write = 0usize;
        for fi in 0..faces.len() {
            if !visible[fi] {
                faces[write] = faces[fi];
                write += 1;
            }
        }
        faces.truncate(write);
        for &(x, y) in &horizon {
            faces.push([x, y, index]);
        }
    }
    let face_count = faces.len();
    let types = vec![CellType::Triangle; face_count];
    let offsets: Vec<u64> = (0..=face_count).map(|i| (i * 3) as u64).collect();
    let mut connectivity = Vec::with_capacity(face_count * 3);
    for f in &faces {
        connectivity.push(f[0] as u32);
        connectivity.push(f[1] as u32);
        connectivity.push(f[2] as u32);
    }
    Ok(DataSet::new(
        "convex-hull",
        points.to_vec(),
        Cells {
            types: types.into(),
            offsets: offsets.into(),
            connectivity: connectivity.into(),
        },
    ))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    norm(sub(a, b))
}

/// Six times the signed volume of tetrahedron (a, b, c, d).
fn orient(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> f64 {
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ad = sub(d, a);
    ab[0] * (ac[1] * ad[2] - ac[2] * ad[1]) - ab[1] * (ac[0] * ad[2] - ac[2] * ad[0])
        + ab[2] * (ac[0] * ad[1] - ac[1] * ad[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delaunay_covers_the_point_set() {
        let mut points = Vec::new();
        for j in 0..4 {
            for i in 0..4 {
                points.push([f64::from(i), f64::from(j), 0.0]);
            }
        }
        let out = delaunay_2d(&points).unwrap();
        // Total triangle area equals the 3x3 domain area.
        let area: f64 = (0..out.cell_count())
            .map(|cell| {
                let n = out.cells.cell(cell).unwrap();
                let (a, b, c) = (
                    out.positions[n[0] as usize],
                    out.positions[n[1] as usize],
                    out.positions[n[2] as usize],
                );
                0.5 * ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs()
            })
            .sum();
        assert!((area - 9.0).abs() < 1e-9, "area {area}");
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn hull_of_cube_corners_has_unit_volume() {
        let mut points = Vec::new();
        for i in 0..8 {
            points.push([
                f64::from(i & 1),
                f64::from((i >> 1) & 1),
                f64::from((i >> 2) & 1),
            ]);
        }
        points.push([0.5, 0.5, 0.5]); // interior: must not appear as vertex use
        let out = convex_hull(&points).unwrap();
        assert_eq!(out.cell_count(), 12);
        // Signed volume via the divergence theorem.
        let volume: f64 = (0..out.cell_count())
            .map(|cell| {
                let n = out.cells.cell(cell).unwrap();
                let (a, b, c) = (
                    out.positions[n[0] as usize],
                    out.positions[n[1] as usize],
                    out.positions[n[2] as usize],
                );
                orient([0.0; 3], a, b, c) / 6.0
            })
            .sum();
        assert!((volume.abs() - 1.0).abs() < 1e-9, "volume {volume}");
    }

    #[test]
    fn hull_of_sphere_points_scales_and_closes() {
        // Fibonacci sphere: every point is a hull vertex, the worst case
        // that made horizon detection cubic. 800 points stay fast with
        // the edge set and would take orders of magnitude longer with
        // per-edge face rescans.
        let n = 800;
        let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
        let points: Vec<[f64; 3]> = (0..n)
            .map(|i| {
                let y = 1.0 - (i as f64 / (n - 1) as f64) * 2.0;
                let radius = (1.0 - y * y).sqrt();
                let theta = golden * i as f64;
                [theta.cos() * radius, y, theta.sin() * radius]
            })
            .collect();
        let out = convex_hull(&points).unwrap();
        // Euler for a triangulated sphere with V = n: F = 2V - 4.
        assert_eq!(out.cell_count(), 2 * n - 4);
        // Volume approaches the unit sphere from inside.
        let volume: f64 = (0..out.cell_count())
            .map(|cell| {
                let idx = out.cells.cell(cell).unwrap();
                let (a, b, c) = (
                    out.positions[idx[0] as usize],
                    out.positions[idx[1] as usize],
                    out.positions[idx[2] as usize],
                );
                orient([0.0; 3], a, b, c) / 6.0
            })
            .sum();
        let sphere = 4.0 * std::f64::consts::PI / 3.0;
        assert!(
            volume > 0.98 * sphere && volume < sphere,
            "hull volume {volume} vs sphere {sphere}"
        );
        assert_eq!(out.validate(), Ok(()));
    }
}
