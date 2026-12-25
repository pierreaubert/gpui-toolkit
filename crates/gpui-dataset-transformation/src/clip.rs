//! Half-space clipping and plane slicing.

// Rust guideline compliant 2026-02-21

use crate::interp::{Weights, blend, interpolate_point_fields, single};
use crate::{Plane, TransformError};
use gpui_mesh::{CellType, Cells, DataSet};
use smallvec::SmallVec;
use std::collections::HashMap;

/// Upper bound on minted output points: every original node plus edge
/// crossings. Crossings sit on node pairs of one cell; supported cells
/// have at most 8 nodes (28 pairs), and surface cells cross only their
/// boundary edges, so 4 per connectivity entry bounds every kind.
fn point_bound(points: usize, connectivity: usize) -> Option<usize> {
    points.checked_add(connectivity.checked_mul(4)?)
}

/// Builders mint u32 ids from `positions.len()`; prove the total fits
/// before clipping instead of letting ids wrap on huge inputs.
fn check_point_bound(dataset: &DataSet) -> Result<(), TransformError> {
    let bound = point_bound(dataset.point_count(), dataset.cells.connectivity.len())
        .ok_or_else(|| TransformError::Degenerate("output exceeds u32 point indices".into()))?;
    if bound > 0 {
        crate::geometry::output_base(0, bound)?;
    }
    Ok(())
}

/// Canonical vertex identity for topological deduplication without float-bit cracks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum VertexKey {
    /// Original mesh node index.
    Node(u32),
    /// Canonical sorted mesh edge `(min_node, max_node)`.
    Edge(u32, u32),
}

/// A geometry vertex carrying topological identity and interpolation provenance.
#[derive(Debug, Clone)]
struct V {
    key: VertexKey,
    pos: [f64; 3],
    weights: Weights,
}

impl V {
    fn from_node(dataset: &DataSet, node: u32) -> Self {
        Self {
            key: VertexKey::Node(node),
            pos: dataset.positions[node as usize],
            weights: single(node),
        }
    }
}

/// Interpolates canonically along `(min_node -> max_node)` so IEEE-754 rounding
/// is 100% symmetric regardless of face/edge traversal order and `-0.0`/`+0.0` never cracks.
fn cross_edge(a: &V, da_raw: f64, b: &V, db_raw: f64) -> V {
    if let (VertexKey::Node(na), VertexKey::Node(nb)) = (a.key, b.key) {
        if na == nb {
            return a.clone();
        }
        let (lo, v_lo, d_lo, hi, v_hi, d_hi) = if na < nb {
            (na, a, da_raw, nb, b, db_raw)
        } else {
            (nb, b, db_raw, na, a, da_raw)
        };
        let t = Plane::crossing(d_lo, d_hi);
        if t <= 0.0 {
            v_lo.clone()
        } else if t >= 1.0 {
            v_hi.clone()
        } else {
            V {
                key: VertexKey::Edge(lo, hi),
                pos: Plane::lerp(v_lo.pos, v_hi.pos, t),
                weights: blend(&v_lo.weights, &v_hi.weights, t),
            }
        }
    } else {
        let t = Plane::crossing(da_raw, db_raw);
        V {
            key: a.key,
            pos: Plane::lerp(a.pos, b.pos, t),
            weights: blend(&a.weights, &b.weights, t),
        }
    }
}

/// Builder that deduplicates output points by canonical node/edge identity.
struct Builder {
    positions: Vec<[f64; 3]>,
    weights: Vec<Weights>,
    index: HashMap<VertexKey, u32>,
    cells: Vec<(CellType, SmallVec<[u32; 4]>)>,
}

impl Builder {
    fn new() -> Self {
        Self {
            positions: Vec::new(),
            weights: Vec::new(),
            index: HashMap::new(),
            cells: Vec::new(),
        }
    }

    fn point(&mut self, v: &V) -> u32 {
        if let Some(id) = self.index.get(&v.key) {
            return *id;
        }
        let id = self.positions.len() as u32;
        self.positions.push(v.pos);
        self.weights.push(v.weights.clone());
        self.index.insert(v.key, id);
        id
    }

    fn node_point(&mut self, dataset: &DataSet, node: u32) -> u32 {
        let key = VertexKey::Node(node);
        if let Some(id) = self.index.get(&key) {
            return *id;
        }
        let id = self.positions.len() as u32;
        self.positions.push(dataset.positions[node as usize]);
        self.weights.push(single(node));
        self.index.insert(key, id);
        id
    }

    fn node_triangle(&mut self, dataset: &DataSet, nodes: [u32; 3]) {
        let positions = [
            dataset.positions[nodes[0] as usize],
            dataset.positions[nodes[1] as usize],
            dataset.positions[nodes[2] as usize],
        ];
        if signed_area2(positions) <= 1e-30 {
            return;
        }
        let ids = [
            self.node_point(dataset, nodes[0]),
            self.node_point(dataset, nodes[1]),
            self.node_point(dataset, nodes[2]),
        ];
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
            self.cells
                .push((CellType::Triangle, smallvec::smallvec![ids[0], ids[1], ids[2]]));
        }
    }

    fn triangle(&mut self, tri: [&V; 3]) {
        let positions = [tri[0].pos, tri[1].pos, tri[2].pos];
        if signed_area2(positions) <= 1e-30 {
            return;
        }
        let ids = [self.point(tri[0]), self.point(tri[1]), self.point(tri[2])];
        if ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2] {
            self.cells
                .push((CellType::Triangle, smallvec::smallvec![ids[0], ids[1], ids[2]]));
        }
    }

    fn finish(self, dataset: &DataSet, id: &str) -> DataSet {
        let fields = interpolate_point_fields(dataset, &self.weights);
        let refs: Vec<(CellType, &[u32])> =
            self.cells.iter().map(|(t, n)| (*t, n.as_slice())).collect();
        let mut result = DataSet::new(id, self.positions, Cells::from_cells(&refs));
        result.point_data = fields;
        result
    }
}

fn signed_area2(tri: [[f64; 3]; 3]) -> f64 {
    let ab = [
        tri[1][0] - tri[0][0],
        tri[1][1] - tri[0][1],
        tri[1][2] - tri[0][2],
    ];
    let ac = [
        tri[2][0] - tri[0][0],
        tri[2][1] - tri[0][1],
        tri[2][2] - tri[0][2],
    ];
    let n = [
        ab[1] * ac[2] - ab[2] * ac[1],
        ab[2] * ac[0] - ab[0] * ac[2],
        ab[0] * ac[1] - ab[1] * ac[0],
    ];
    n[0] * n[0] + n[1] * n[1] + n[2] * n[2]
}

/// Clips a polygon (vertices in order) to the kept half-space.
fn clip_polygon(poly: &[V], dists: &[f64], keep_positive: bool) -> SmallVec<[V; 6]> {
    if poly.is_empty() {
        return SmallVec::new();
    }
    let sign = if keep_positive { 1.0 } else { -1.0 };
    let mut out: SmallVec<[V; 6]> = SmallVec::new();
    for i in 0..poly.len() {
        let j = (i + 1) % poly.len();
        let a = &poly[i];
        let b = &poly[j];
        let da_raw = dists[i];
        let db_raw = dists[j];
        let da = sign * da_raw;
        let db = sign * db_raw;
        if da >= 0.0 {
            out.push(a.clone());
        }
        if (da >= 0.0) != (db >= 0.0) {
            out.push(cross_edge(a, da_raw, b, db_raw));
        }
    }
    out
}

fn emit_polygon(builder: &mut Builder, poly: &[V]) {
    if poly.len() < 3 {
        return;
    }
    for i in 1..poly.len() - 1 {
        builder.triangle([&poly[0], &poly[i], &poly[i + 1]]);
    }
}

/// Faces of a tetrahedron as oriented triples of local indices.
const TET_FACE_SLICE: &[&[usize]] = &[&[0, 2, 1], &[0, 1, 3], &[1, 2, 3], &[2, 0, 3]];
const HEX_FACE_SLICE: &[&[usize]] = &[
    &[0, 3, 2, 1],
    &[4, 5, 6, 7],
    &[0, 1, 5, 4],
    &[1, 2, 6, 5],
    &[2, 3, 7, 6],
    &[3, 0, 4, 7],
];
const WEDGE_FACE_SLICE: &[&[usize]] = &[
    &[0, 2, 1],
    &[3, 4, 5],
    &[0, 1, 4, 3],
    &[1, 2, 5, 4],
    &[2, 0, 3, 5],
];
const PYRAMID_FACE_SLICE: &[&[usize]] = &[
    &[0, 3, 2, 1],
    &[0, 1, 4],
    &[1, 2, 4],
    &[2, 3, 4],
    &[3, 0, 4],
];

/// Clips a dataset to one side of a plane.
///
/// Surface triangles, quads, and polygons are polygon-clipped. Volume cells
/// (`Tetra`, `Hexahedron`, `Wedge`, `Pyramid`) are clipped as polyhedra with
/// shared interior faces cancelled so the output forms the exterior boundary
/// plus planar cut cap. Point fields are interpolated onto created points;
/// cell fields do not survive.
///
/// Validity: geometry is position-only — masked field values never move
/// or drop vertices. An output point's field value is valid only when
/// every nonzero-weight contributor is valid (see `interp`); a created
/// point interpolated from a masked endpoint is a masked NaN, while an
/// unmodified valid vertex keeps its exact value.
///
/// # Errors
///
/// Returns an error when the input is invalid or exceeds output index bounds.
pub fn clip_halfspace(
    dataset: &DataSet,
    plane: &Plane,
    keep_positive: bool,
) -> Result<DataSet, TransformError> {
    #[derive(Clone, Copy)]
    struct ClipFaceRecord {
        key: [u32; 5],
        cell: usize,
        face: u8,
    }

    fn canonical_face_key(nodes: &[u32], local_face: &[usize]) -> Option<[u32; 5]> {
        let len = local_face.len();
        if !(3..=4).contains(&len) {
            return None;
        }
        let mut key = [0u32; 5];
        key[0] = len as u32;
        for (slot, &local_idx) in key[1..=len].iter_mut().zip(local_face.iter()) {
            *slot = *nodes.get(local_idx)?;
        }
        key[1..=len].sort_unstable();
        for w in key[1..=len].windows(2) {
            if w[0] == w[1] {
                return None;
            }
        }
        Some(key)
    }

    dataset.validate()?;
    check_point_bound(dataset)?;
    let mut builder = Builder::new();
    let mut face_records: Vec<ClipFaceRecord> = Vec::new();
    let mut straddling_volume_cells: Vec<usize> = Vec::new();

    for cell in 0..dataset.cell_count() {
        let kind = dataset.cells.types[cell];
        match kind {
            CellType::Vertex | CellType::Line => {}
            CellType::Tri6 => {
                let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
                for t in [[0, 3, 5], [3, 1, 4], [5, 4, 2], [3, 4, 5]] {
                    clip_surface_cell(dataset, &[nodes[t[0]], nodes[t[1]], nodes[t[2]]], plane, keep_positive, &mut builder);
                }
            }
            CellType::Quad8 => {
                let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
                for t in [
                    [0, 4, 7],
                    [4, 1, 5],
                    [5, 2, 6],
                    [6, 3, 7],
                    [4, 5, 7],
                    [5, 6, 7],
                ] {
                    clip_surface_cell(dataset, &[nodes[t[0]], nodes[t[1]], nodes[t[2]]], plane, keep_positive, &mut builder);
                }
            }
            CellType::Quad9 => {
                let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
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
                    clip_surface_cell(dataset, &[nodes[t[0]], nodes[t[1]], nodes[t[2]]], plane, keep_positive, &mut builder);
                }
            }
            CellType::Triangle | CellType::Quad | CellType::Polygon => {
                let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
                clip_surface_cell(dataset, nodes, plane, keep_positive, &mut builder);
            }
            CellType::Tetra
            | CellType::Hexahedron
            | CellType::Wedge
            | CellType::Pyramid
            | CellType::Tet10
            | CellType::Pri18 => {
                let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
                let dists: SmallVec<[f64; 8]> = nodes
                    .iter()
                    .map(|&n| plane.distance(dataset.positions[n as usize]))
                    .collect();
                let all_pos = dists.iter().all(|&d| d > 0.0);
                let all_neg = dists.iter().all(|&d| d < 0.0);
                if (keep_positive && all_neg) || (!keep_positive && all_pos) {
                    continue;
                }
                for (face_idx, face) in volume_face_list(kind).iter().enumerate() {
                    let face_all_pos = face.iter().all(|&li| dists[li] > 0.0);
                    let face_all_neg = face.iter().all(|&li| dists[li] < 0.0);
                    if (keep_positive && face_all_neg) || (!keep_positive && face_all_pos) {
                        continue;
                    }
                    if let Some(key) = canonical_face_key(nodes, face) {
                        face_records.push(ClipFaceRecord {
                            key,
                            cell,
                            face: face_idx as u8,
                        });
                    }
                }
                if !(all_pos || all_neg) {
                    straddling_volume_cells.push(cell);
                }
            }
        }
    }

    if !face_records.is_empty() {
        face_records.sort_unstable_by_key(|r| r.key);
        let mut cursor = 0usize;
        while cursor < face_records.len() {
            let key = face_records[cursor].key;
            let mut end = cursor + 1;
            while end < face_records.len() && face_records[end].key == key {
                end += 1;
            }
            if end - cursor == 1 {
                let rec = face_records[cursor];
                let kind = dataset.cells.types[rec.cell];
                let nodes = dataset.cells.cell(rec.cell).unwrap_or(&[]);
                let local_face = volume_face_list(kind)[rec.face as usize];
                let face_dists: SmallVec<[f64; 4]> = local_face
                    .iter()
                    .map(|&li| plane.distance(dataset.positions[nodes[li] as usize]))
                    .collect();
                let face_all_pos = face_dists.iter().all(|&d| d > 0.0);
                let face_all_neg = face_dists.iter().all(|&d| d < 0.0);
                if (keep_positive && face_all_pos) || (!keep_positive && face_all_neg) {
                    let n0 = nodes[local_face[0]];
                    for i in 1..local_face.len() - 1 {
                        builder.node_triangle(
                            dataset,
                            [n0, nodes[local_face[i]], nodes[local_face[i + 1]]],
                        );
                    }
                } else {
                    let poly: SmallVec<[V; 4]> = local_face
                        .iter()
                        .map(|&li| V::from_node(dataset, nodes[li]))
                        .collect();
                    let clipped = clip_polygon(&poly, &face_dists, keep_positive);
                    emit_polygon(&mut builder, &clipped);
                }
            }
            cursor = end;
        }
    }

    for cell in straddling_volume_cells {
        let kind = dataset.cells.types[cell];
        let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
        let dists: SmallVec<[f64; 8]> = nodes
            .iter()
            .map(|&n| plane.distance(dataset.positions[n as usize]))
            .collect();
        let pts: SmallVec<[V; 8]> = nodes.iter().map(|&n| V::from_node(dataset, n)).collect();
        emit_volume_cap(&mut builder, &pts, &dists, kind, plane, keep_positive);
    }

    Ok(builder.finish(dataset, &format!("{}-clipped", dataset.id)))
}

fn emit_volume_cap(
    builder: &mut Builder,
    pts: &[V],
    dists: &[f64],
    kind: CellType,
    plane: &Plane,
    keep_positive: bool,
) {
    let faces = volume_face_list(kind);
    let sign = if keep_positive { 1.0 } else { -1.0 };
    let mut cap: SmallVec<[V; 6]> = SmallVec::new();
    let mut seen: SmallVec<[(usize, usize); 12]> = SmallVec::new();
    for face in faces {
        for i in 0..face.len() {
            let ia = face[i];
            let ib = face[(i + 1) % face.len()];
            let edge_key = (ia.min(ib), ia.max(ib));
            if seen.contains(&edge_key) {
                continue;
            }
            seen.push(edge_key);
            let da_raw = dists[ia];
            let db_raw = dists[ib];
            let da = sign * da_raw;
            let db = sign * db_raw;
            if (da >= 0.0) != (db >= 0.0) {
                let v = cross_edge(&pts[ia], da_raw, &pts[ib], db_raw);
                if !cap.iter().any(|existing| existing.key == v.key) {
                    cap.push(v);
                }
            }
        }
    }
    if cap.len() >= 3 {
        let positions: SmallVec<[[f64; 3]; 6]> = cap.iter().map(|v| v.pos).collect();
        let centre = centroid(&positions);
        let u = plane_basis(plane.normal);
        let v = cross(plane.normal, u);
        cap.sort_by(|a, b| {
            angle(a.pos, centre, u, v)
                .partial_cmp(&angle(b.pos, centre, u, v))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        // Sorting by atan2 in (u, v = normal x u) winds triangles with +plane.normal.
        // When keep_positive == true, +plane.normal points into the kept solid, so
        // reverse the fan winding so cap normals always point outward from the kept solid.
        if keep_positive {
            for i in 1..cap.len() - 1 {
                builder.triangle([&cap[0], &cap[i + 1], &cap[i]]);
            }
        } else {
            emit_polygon(builder, &cap);
        }
    }
}

fn centroid(points: &[[f64; 3]]) -> [f64; 3] {
    let mut c = [0.0; 3];
    for p in points {
        c[0] += p[0];
        c[1] += p[1];
        c[2] += p[2];
    }
    let n = points.len() as f64;
    [c[0] / n, c[1] / n, c[2] / n]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn plane_basis(normal: [f64; 3]) -> [f64; 3] {
    let a = if normal[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let c = cross(normal, a);
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    [c[0] / len, c[1] / len, c[2] / len]
}

fn angle(p: [f64; 3], centre: [f64; 3], u: [f64; 3], v: [f64; 3]) -> f64 {
    let d = [p[0] - centre[0], p[1] - centre[1], p[2] - centre[2]];
    let x = d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
    let y = d[0] * v[0] + d[1] * v[1] + d[2] * v[2];
    y.atan2(x)
}

/// Intersects a dataset with a plane (a VTK-style cut).
///
/// Volume cells produce filled cut polygons triangulated as triangles;
/// surface cells produce line segments. Point fields are interpolated
/// onto the cut, so a slice can be coloured by pressure directly; cell
/// fields do not survive.
///
/// Validity: same contract as [`clip_halfspace`] — geometry is
/// position-only, and a cut point interpolated from any masked endpoint
/// carries a masked NaN instead of a blended placeholder.
///
/// # Errors
///
/// Returns an error when the input is invalid or holds unsupported cells.
pub fn slice(dataset: &DataSet, plane: &Plane) -> Result<DataSet, TransformError> {
    dataset.validate()?;
    check_point_bound(dataset)?;
    let mut builder = Builder::new();
    let mut lines: Vec<(CellType, SmallVec<[u32; 4]>)> = Vec::new();
    for cell in 0..dataset.cell_count() {
        let kind = dataset.cells.types[cell];
        if matches!(kind, CellType::Vertex | CellType::Line) {
            continue;
        }
        let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
        let dists: SmallVec<[f64; 8]> = nodes
            .iter()
            .map(|&n| plane.distance(dataset.positions[n as usize]))
            .collect();
        if dists.iter().all(|&d| d >= 0.0) || dists.iter().all(|&d| d < 0.0) {
            continue;
        }
        let pts: SmallVec<[V; 8]> = nodes.iter().map(|&n| V::from_node(dataset, n)).collect();
        match kind {
            CellType::Tetra
            | CellType::Hexahedron
            | CellType::Wedge
            | CellType::Pyramid
            | CellType::Tet10
            | CellType::Pri18 => {
                slice_volume_cell(&mut builder, &pts, &dists, kind, plane);
            }
            CellType::Triangle
            | CellType::Quad
            | CellType::Polygon
            | CellType::Tri6
            | CellType::Quad8
            | CellType::Quad9 => {
                let poly_len = kind.corner_count();
                let mut hits: SmallVec<[V; 4]> = SmallVec::new();
                for i in 0..poly_len {
                    let j = (i + 1) % poly_len;
                    let da = dists[i];
                    let db = dists[j];
                    if (da >= 0.0) != (db >= 0.0) {
                        hits.push(cross_edge(&pts[i], da, &pts[j], db));
                    }
                }
                if hits.len() == 2 {
                    let a = builder.point(&hits[0]);
                    let b = builder.point(&hits[1]);
                    lines.push((CellType::Line, smallvec::smallvec![a, b]));
                }
            }
            CellType::Vertex | CellType::Line => {}
        }
    }
    builder.cells.extend(lines);
    Ok(builder.finish(dataset, &format!("{}-slice", dataset.id)))
}

fn slice_volume_cell(
    builder: &mut Builder,
    pts: &[V],
    dists: &[f64],
    kind: CellType,
    plane: &Plane,
) {
    let faces = volume_face_list(kind);
    let mut hits: SmallVec<[V; 6]> = SmallVec::new();
    let mut seen: SmallVec<[(usize, usize); 12]> = SmallVec::new();
    for face in faces {
        for i in 0..face.len() {
            let ia = face[i];
            let ib = face[(i + 1) % face.len()];
            let edge_key = (ia.min(ib), ia.max(ib));
            if seen.contains(&edge_key) {
                continue;
            }
            seen.push(edge_key);
            let da = dists[ia];
            let db = dists[ib];
            if (da >= 0.0) != (db >= 0.0) {
                hits.push(cross_edge(&pts[ia], da, &pts[ib], db));
            }
        }
    }
    if hits.len() < 3 {
        return;
    }
    let positions: SmallVec<[[f64; 3]; 6]> = hits.iter().map(|v| v.pos).collect();
    let centre = centroid(&positions);
    let u = plane_basis(plane.normal);
    let v = cross(plane.normal, u);
    hits.sort_by(|a, b| {
        angle(a.pos, centre, u, v)
            .partial_cmp(&angle(b.pos, centre, u, v))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    emit_polygon(builder, &hits);
}

/// Face node lists per volume kind, in dataset node ordering.
fn volume_face_list(kind: CellType) -> &'static [&'static [usize]] {
    match kind {
        CellType::Tetra | CellType::Tet10 => TET_FACE_SLICE,
        CellType::Hexahedron => HEX_FACE_SLICE,
        CellType::Wedge | CellType::Pri18 => WEDGE_FACE_SLICE,
        CellType::Pyramid => PYRAMID_FACE_SLICE,
        _ => &[],
    }
}

fn clip_surface_cell(
    dataset: &DataSet,
    nodes: &[u32],
    plane: &Plane,
    keep_positive: bool,
    builder: &mut Builder,
) {
    let dists: SmallVec<[f64; 8]> = nodes
        .iter()
        .map(|&n| plane.distance(dataset.positions[n as usize]))
        .collect();
    let all_pos = dists.iter().all(|&d| d > 0.0);
    let all_neg = dists.iter().all(|&d| d < 0.0);
    if (keep_positive && all_neg) || (!keep_positive && all_pos) {
        return;
    }
    if (keep_positive && all_pos) || (!keep_positive && all_neg) {
        if nodes.len() >= 3 {
            for i in 1..nodes.len() - 1 {
                builder.node_triangle(dataset, [nodes[0], nodes[i], nodes[i + 1]]);
            }
        }
        return;
    }
    let pts: SmallVec<[V; 8]> = nodes.iter().map(|&n| V::from_node(dataset, n)).collect();
    emit_polygon(builder, &clip_polygon(&pts, &dists, keep_positive));
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_mesh::Association;
    use gpui_mesh::{Cells, Field};

    fn tet_dataset() -> DataSet {
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        DataSet::new(
            "tet",
            positions,
            Cells::from_cells(&[(CellType::Tetra, &[0, 1, 2, 3][..])]),
        )
        .with_field(Field::scalar("p", vec![0.0, 0.0, 0.0, 10.0]))
    }

    #[test]
    fn slicing_a_tet_at_mid_height_gives_one_triangle() {
        let out = slice(&tet_dataset(), &Plane::axis(2, 0.5).unwrap()).unwrap();
        assert_eq!(out.cell_count(), 1);
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn slice_interpolates_point_fields() {
        let out = slice(&tet_dataset(), &Plane::axis(2, 0.5).unwrap()).unwrap();
        let values = out
            .field(Association::Point, "p")
            .unwrap()
            .as_scalar()
            .unwrap()
            .to_vec();
        // Every cut point lies halfway to the apex value of 10 or on the base.
        assert!(values.iter().all(|v| *v == 5.0), "got {values:?}");
    }

    #[test]
    fn slicing_a_cube_gives_a_quad_as_two_triangles() {
        let cube = DataSet::structured_grid("cube", [2, 2, 2], [0.0; 3], [1.0; 3]).unwrap();
        let out = slice(&cube, &Plane::axis(2, 0.5).unwrap()).unwrap();
        assert_eq!(out.cell_count(), 2);
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn clipping_a_triangle_keeps_the_positive_part() {
        let ds = DataSet::surface(
            "tri",
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        );
        let out = clip_halfspace(&ds, &Plane::axis(0, 0.5).unwrap(), true).unwrap();
        assert_eq!(out.cell_count(), 1);
        assert!(out.positions.iter().all(|p| p[0] >= 0.5 - 1e-12));
        assert_eq!(out.validate(), Ok(()));
    }

    fn masked_tet_dataset() -> DataSet {
        let mut dataset = tet_dataset();
        // Apex value 10 becomes a masked placeholder.
        dataset.point_data[0].valid = Some(vec![true, true, true, false].into());
        dataset
    }

    #[test]
    fn slice_from_masked_endpoint_is_masked_nan_not_blended_placeholder() {
        let out = slice(&masked_tet_dataset(), &Plane::axis(2, 0.5).unwrap()).unwrap();
        assert_eq!(out.cell_count(), 1, "geometry is position-only");
        let field = out.field(Association::Point, "p").unwrap();
        // Every cut point interpolates toward the masked apex.
        assert!(
            (0..out.point_count()).all(|index| !field.is_valid(index)),
            "cut values must be missing, got {:?}",
            field.as_scalar().unwrap()
        );
        assert!(field.as_scalar().unwrap().iter().all(|v| v.is_nan()));
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn clip_keeps_exact_valid_vertices_and_masks_created_points() {
        let out =
            clip_halfspace(&masked_tet_dataset(), &Plane::axis(2, 0.5).unwrap(), false).unwrap();
        let field = out.field(Association::Point, "p").unwrap();
        let values = field.as_scalar().unwrap();
        for (index, position) in out.positions.iter().enumerate() {
            if position[2] == 0.0 {
                assert!(field.is_valid(index), "base vertices stay exact");
                assert_eq!(values[index], 0.0);
            } else {
                assert!(
                    !field.is_valid(index),
                    "points created toward the masked apex stay missing at {position:?}"
                );
            }
        }
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn clipping_a_tet_produces_a_closed_piece() {
        let out = clip_halfspace(&tet_dataset(), &Plane::axis(2, 0.5).unwrap(), true).unwrap();
        assert!(out.cell_count() >= 1);
        assert!(out.positions.iter().all(|p| p[2] >= 0.5 - 1e-12));
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn clip_tetra_cap_normals_point_outward_and_form_watertight_manifold() {
        use std::collections::HashSet;

        // Test both triangular cap (z = 0.5) and quadrilateral cap (x + y - z = 0.5).
        let planes = [
            Plane::axis(2, 0.5).unwrap(),
            Plane::new([0.25, 0.25, 0.25], [1.0, 1.0, -1.0]).unwrap(),
        ];
        for plane in &planes {
            for keep_positive in [true, false] {
                let out = clip_halfspace(&tet_dataset(), plane, keep_positive).unwrap();
                assert_eq!(out.validate(), Ok(()));
                assert!(out.cell_count() >= 4);

                // Compute solid centroid to verify every face normal points outward,
                // and verify directed half-edges form a closed 2-manifold without cracks!
                let solid_centroid = centroid(&out.positions);
                let mut half_edges = HashSet::new();
                let mut cap_triangles = 0usize;

                for cell in 0..out.cell_count() {
                    let tri = out.cells.cell(cell).unwrap();
                    for i in 0..3 {
                        let a = tri[i];
                        let b = tri[(i + 1) % 3];
                        assert!(
                            half_edges.insert((a, b)),
                            "duplicate directed half-edge ({a}, {b}) for keep_positive={keep_positive}"
                        );
                    }
                    let p0 = out.positions[tri[0] as usize];
                    let p1 = out.positions[tri[1] as usize];
                    let p2 = out.positions[tri[2] as usize];
                    let n = cross(
                        [p1[0] - p0[0], p1[1] - p0[1], p1[2] - p0[2]],
                        [p2[0] - p0[0], p2[1] - p0[1], p2[2] - p0[2]],
                    );
                    let face_c = centroid(&[p0, p1, p2]);
                    let outward = [
                        face_c[0] - solid_centroid[0],
                        face_c[1] - solid_centroid[1],
                        face_c[2] - solid_centroid[2],
                    ];
                    let dot_outward = n[0] * outward[0] + n[1] * outward[1] + n[2] * outward[2];
                    assert!(
                        dot_outward > 0.0,
                        "face normal points inward for keep_positive={keep_positive}: dot={dot_outward}"
                    );
                    if [p0, p1, p2].iter().all(|&p| plane.distance(p).abs() < 1e-12) {
                        cap_triangles += 1;
                        let expected_cap_dir = if keep_positive {
                            [-plane.normal[0], -plane.normal[1], -plane.normal[2]]
                        } else {
                            plane.normal
                        };
                        let dot_cap = n[0] * expected_cap_dir[0]
                            + n[1] * expected_cap_dir[1]
                            + n[2] * expected_cap_dir[2];
                        assert!(
                            dot_cap > 0.0,
                            "cap normal wrong for keep_positive={keep_positive}: dot_cap={dot_cap}"
                        );
                    }
                }
                assert!(cap_triangles >= 1);
                for &(a, b) in &half_edges {
                    assert!(
                        half_edges.contains(&(b, a)),
                        "unpaired half-edge ({a}, {b}) indicates crack or flipped cap!"
                    );
                }
            }
        }
    }

    #[test]
    fn point_bound_covers_nodes_and_crossings_without_overflowing() {
        assert_eq!(point_bound(0, 0), Some(0));
        // Tetrahedron: 4 nodes, 6 possible crossings, bound must cover both.
        assert_eq!(point_bound(4, 4), Some(20));
        assert_eq!(point_bound(usize::MAX, 1), None);
        assert_eq!(point_bound(0, usize::MAX), None);
        // A bound past u32 ids is rejected by the shared output_base gate.
        let huge = point_bound(u32::MAX as usize, 1).expect("fits usize");
        crate::geometry::output_base(0, huge).expect_err("bound past u32 ids must be rejected");
    }

    #[test]
    fn clip_multi_hex_grid_cancels_interior_faces_and_forms_watertight_manifold() {
        use std::collections::HashSet;

        let grid = DataSet::structured_grid("hex_block", [3, 3, 4], [0.0; 3], [1.0; 3])
            .unwrap()
            .with_field(Field::scalar(
                "z_field",
                (0..36).map(f64::from).collect::<Vec<_>>(),
            ));
        let plane = Plane::new([1.0, 1.0, 1.4], [0.3, 0.2, 1.0]).unwrap();

        for keep_positive in [true, false] {
            let out = clip_halfspace(&grid, &plane, keep_positive).unwrap();
            assert_eq!(out.validate(), Ok(()));
            assert!(out.cell_count() >= 12);

            let mut half_edges = HashSet::new();
            for cell in 0..out.cell_count() {
                let tri = out.cells.cell(cell).unwrap();
                for i in 0..3 {
                    let a = tri[i];
                    let b = tri[(i + 1) % 3];
                    assert!(
                        half_edges.insert((a, b)),
                        "duplicate half-edge ({a}, {b}) indicates uncancelled interior face!"
                    );
                }
            }
            for &(a, b) in &half_edges {
                assert!(
                    half_edges.contains(&(b, a)),
                    "unpaired half-edge ({a}, {b}) in clipped hex mesh for keep_positive={keep_positive}"
                );
            }
        }
    }

    #[test]
    fn clip_with_overflowing_distances_emits_finite_geometry() {
        // Finite positions near +-1e308 pass DataSet::validate (finiteness
        // only), but the dot product in `distance` overflows to +-inf. The
        // bare `crossing` then returned NaN for the straddling edge, `lerp`
        // smeared NaN into vertex positions, and the `signed_area2 <=
        // 1e-30` guard is false for NaN, so NaN triangles reached the output.
        let scale = 1.6e308_f64;
        let ds = DataSet::surface(
            "extreme",
            vec![
                [scale, scale, 0.0], // distance overflows to +inf
                [-1.0, 0.0, 0.0],    // finite negative distance
                [1.0, -0.5, 0.0],    // finite positive distance
            ],
            &[[0, 1, 2]],
        );
        let plane = Plane::new([0.0; 3], [1.0, 1.0, 1.0]).unwrap();
        let out = clip_halfspace(&ds, &plane, true).unwrap();
        // Positive control: the clip must still emit the kept geometry.
        assert!(!out.positions.is_empty(), "clip emitted no geometry");
        assert_eq!(out.cell_count(), 2);
        assert!(
            out.positions.iter().flatten().all(|c| c.is_finite()),
            "no NaN/inf coordinate may reach the output: {:?}",
            out.positions
        );
        assert_eq!(out.validate(), Ok(()));
    }

    #[test]
    fn clip_with_opposite_sign_extreme_vertices_lerps_finitely() {
        // Opposite-sign finite coordinates near ±1e308 overflow `(b - a)` in a
        // naive `a + (b - a) * t` lerp even when `Plane::crossing` returns 0.5.
        let scale = 1.6e308_f64;
        let ds = DataSet::surface(
            "opposite-extreme",
            vec![
                [scale, 0.0, 0.0],
                [-scale, 0.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            &[[0, 1, 2]],
        );
        let plane = Plane::axis(0, 0.0).unwrap();
        let out = clip_halfspace(&ds, &plane, true).unwrap();
        assert!(!out.positions.is_empty(), "clip emitted no geometry");
        assert!(
            out.positions.iter().flatten().all(|c| c.is_finite()),
            "lerp overflow emitted non-finite position: {:?}",
            out.positions
        );
        assert_eq!(out.validate(), Ok(()));
    }
}
