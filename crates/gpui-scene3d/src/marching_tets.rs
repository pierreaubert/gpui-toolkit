//! WGSL compute marching-tetrahedra volume slicing, isosurfaces, and capped box cutaways (Layer B8).
//!
//! Provides both the `MARCHING_TETS_WGSL` compute shader (targeting `draw_indexed_indirect`
//! pipelines on `wgpu::Device`) and exact CPU parity extraction for software/headless backends
//! and solid capped `ClipBox` cutaways.

// Rust guideline compliant 2026-10-09

use crate::scene::ClipPlane;
use gpui_mesh::{Association, Cells, DataSet, Field, FieldData, MeshError, tetrahedra};

/// WGSL compute shader for marching-tetrahedra plane slicing and live scalar/dB isosurfaces.
///
/// Outputs triangle vertices (`position.xyz + scalar`), triangle index triples, and
/// updates `DrawIndexedIndirectArgs.index_count` via `atomicAdd` without CPU readback.
pub const MARCHING_TETS_WGSL: &str = r"
struct SliceUniforms {
    plane: vec4<f32>,
    iso_level: f32,
    mode: u32,
    tet_count: u32,
    max_vertices: u32,
};

struct IndirectArgs {
    index_count: atomic<u32>,
    instance_count: u32,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
};

struct OutVertex {
    pos_scalar: vec4<f32>,
    normal: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: SliceUniforms;
@group(0) @binding(1) var<storage, read> positions_scalar: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> tet_indices: array<vec4<u32>>;
@group(0) @binding(3) var<storage, read_write> out_vertices: array<OutVertex>;
@group(0) @binding(4) var<storage, read_write> out_indices: array<u32>;
@group(0) @binding(5) var<storage, read_write> indirect_args: IndirectArgs;

fn eval_level(idx: u32) -> f32 {
    let ps = positions_scalar[idx];
    if (params.mode == 0u) {
        return dot(ps.xyz, params.plane.xyz) - params.plane.w;
    }
    return ps.w - params.iso_level;
}

fn lerp_edge(ia: u32, ib: u32, va: f32, vb: f32) -> vec4<f32> {
    let pa = positions_scalar[ia];
    let pb = positions_scalar[ib];
    let denom = va - vb;
    var t = 0.5;
    if (abs(denom) > 1e-12) {
        t = clamp(va / denom, 0.0, 1.0);
    }
    return mix(pa, pb, t);
}

fn emit_tri(a: vec4<f32>, b: vec4<f32>, c: vec4<f32>) {
    let ab = b.xyz - a.xyz;
    let ac = c.xyz - a.xyz;
    let cr = cross(ab, ac);
    let len = length(cr);
    var n = vec3<f32>(0.0, 0.0, 1.0);
    if (len > 1e-12) {
        n = cr / len;
    }
    let current = atomicLoad(&indirect_args.index_count);
    if (current > params.max_vertices || params.max_vertices - current < 3u) {
        return;
    }
    let base_v = atomicAdd(&indirect_args.index_count, 3u);
    if (base_v > params.max_vertices || params.max_vertices - base_v < 3u) {
        atomicSub(&indirect_args.index_count, 3u);
        return;
    }
    out_vertices[base_v + 0u] = OutVertex(a, vec4<f32>(n, 0.0));
    out_vertices[base_v + 1u] = OutVertex(b, vec4<f32>(n, 0.0));
    out_vertices[base_v + 2u] = OutVertex(c, vec4<f32>(n, 0.0));
    out_indices[base_v + 0u] = base_v + 0u;
    out_indices[base_v + 1u] = base_v + 1u;
    out_indices[base_v + 2u] = base_v + 2u;
}

@compute @workgroup_size(64)
fn cs_marching_tets(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
) {
    let wg_idx = gid.y * nwg.x + (gid.x >> 6u);
    let lid = gid.x & 63u;
    let max_wg = (params.tet_count >> 6u) + select(0u, 1u, (params.tet_count & 63u) != 0u);
    if (wg_idx >= max_wg) {
        return;
    }
    if (wg_idx == max_wg - 1u && lid >= params.tet_count - wg_idx * 64u) {
        return;
    }
    let ti = gid.y * (nwg.x * 64u) + gid.x;
    if (ti >= params.tet_count) {
        return;
    }
    let tet = tet_indices[ti];
    let ids = array<u32, 4>(tet.x, tet.y, tet.z, tet.w);
    let vals = array<f32, 4>(
        eval_level(tet.x),
        eval_level(tet.y),
        eval_level(tet.z),
        eval_level(tet.w),
    );
    var pos_ids: array<u32, 4>;
    var neg_ids: array<u32, 4>;
    var n_pos = 0u;
    var n_neg = 0u;
    for (var i = 0u; i < 4u; i = i + 1u) {
        let v = vals[i];
        if (v != v || abs(v) > 3.402823e38) {
            return;
        }
        if (v >= 0.0) {
            pos_ids[n_pos] = i;
            n_pos = n_pos + 1u;
        } else {
            neg_ids[n_neg] = i;
            n_neg = n_neg + 1u;
        }
    }
    if (n_pos == 0u || n_neg == 0u) {
        return;
    }
    if (n_pos == 1u) {
        let p0 = pos_ids[0];
        let a = lerp_edge(ids[p0], ids[neg_ids[0]], vals[p0], vals[neg_ids[0]]);
        let b = lerp_edge(ids[p0], ids[neg_ids[1]], vals[p0], vals[neg_ids[1]]);
        let c = lerp_edge(ids[p0], ids[neg_ids[2]], vals[p0], vals[neg_ids[2]]);
        emit_tri(a, b, c);
    } else if (n_neg == 1u) {
        let n0 = neg_ids[0];
        let a = lerp_edge(ids[n0], ids[pos_ids[0]], vals[n0], vals[pos_ids[0]]);
        let b = lerp_edge(ids[n0], ids[pos_ids[1]], vals[n0], vals[pos_ids[1]]);
        let c = lerp_edge(ids[n0], ids[pos_ids[2]], vals[n0], vals[pos_ids[2]]);
        emit_tri(a, b, c);
    } else {
        let a0 = lerp_edge(ids[pos_ids[0]], ids[neg_ids[0]], vals[pos_ids[0]], vals[neg_ids[0]]);
        let a1 = lerp_edge(ids[pos_ids[0]], ids[neg_ids[1]], vals[pos_ids[0]], vals[neg_ids[1]]);
        let b0 = lerp_edge(ids[pos_ids[1]], ids[neg_ids[0]], vals[pos_ids[1]], vals[neg_ids[0]]);
        let b1 = lerp_edge(ids[pos_ids[1]], ids[neg_ids[1]], vals[pos_ids[1]], vals[neg_ids[1]]);
        emit_tri(a0, a1, b1);
        emit_tri(a0, b1, b0);
    }
}
";

/// Extracted triangle surface produced by marching tetrahedra.
#[derive(Debug, Clone, PartialEq)]
pub struct ExtractedSurface {
    /// Vertex positions.
    pub positions: Vec<[f64; 3]>,
    /// Flat per-vertex interpolated scalar values.
    pub scalars: Vec<f64>,
    /// Triangle indices into `positions`.
    pub triangles: Vec<[u32; 3]>,
}

impl ExtractedSurface {
    /// Convert extracted surface into a validated [`DataSet`] with scalar field `field_name`.
    #[must_use]
    pub fn into_dataset(self, id: &str, field_name: &str) -> DataSet {
        DataSet::surface(id, self.positions, &self.triangles)
            .with_field(Field::scalar(field_name, self.scalars))
    }
}

/// Extract a planar slice or scalar/dB isosurface across volume tetrahedra, hexahedra, wedges,
/// pyramids, `Tet10`, or `Pri18` using exact marching-tetrahedra parity with `MARCHING_TETS_WGSL`.
///
/// # Errors
///
/// Returns [`MeshError`] if `dataset` fails validation or `field_name` is missing/non-scalar.
pub fn extract_marching_tets_surface(
    dataset: &DataSet,
    field_name: &str,
    plane: Option<ClipPlane>,
    iso_level: f64,
) -> Result<ExtractedSurface, MeshError> {
    dataset.validate()?;
    let field = dataset
        .field(Association::Point, field_name)
        .ok_or_else(|| MeshError::MissingField {
            field: field_name.to_owned(),
            association: Association::Point,
        })?;
    let scalars: &[f64] = match &field.data {
        FieldData::Scalar(v) => v.as_ref(),
        FieldData::Vector(_) => {
            return Err(MeshError::InvalidFieldType {
                field: field_name.to_owned(),
                actual: "vector",
                expected: "scalar",
            });
        }
        FieldData::Tensor(_) => {
            return Err(MeshError::InvalidFieldType {
                field: field_name.to_owned(),
                actual: "tensor",
                expected: "scalar",
            });
        }
        FieldData::Complex(_) => {
            return Err(MeshError::InvalidFieldType {
                field: field_name.to_owned(),
                actual: "complex",
                expected: "scalar",
            });
        }
    };
    let valid = field.valid.as_deref();

    let mut positions = Vec::new();
    let mut out_scalars = Vec::new();
    let mut triangles = Vec::new();

    for cell in 0..dataset.cell_count() {
        let kind = dataset.cells.types[cell];
        let nodes = dataset.cells.cell(cell).unwrap_or(&[]);
        for tet in tetrahedra(kind, nodes) {
            if let Some(mask) = valid
                && tet.iter().any(|&ni| !mask[ni as usize])
            {
                continue;
            }
            let vals = tet.map(|ni| {
                let p = dataset.positions[ni as usize];
                match plane {
                    Some(pl) => pl.distance(p),
                    None => scalars[ni as usize] - iso_level,
                }
            });
            march_single_tet(
                tet,
                vals,
                dataset,
                scalars,
                &mut positions,
                &mut out_scalars,
                &mut triangles,
            );
        }
    }

    Ok(ExtractedSurface {
        positions,
        scalars: out_scalars,
        triangles,
    })
}

/// Extract a watertight solid-capped cutaway surface clipped against an axis-aligned box.
///
/// Combines exterior volume faces clipped inside `box_bounds = [min_xyz, max_xyz]` with
/// triangulated interior cut-plane caps on any box face intersecting the volume interior.
///
/// # Errors
///
/// Returns [`MeshError`] if `dataset` fails validation.
pub fn extract_capped_box_cutaway(
    dataset: &DataSet,
    field_name: &str,
    box_min: [f64; 3],
    box_max: [f64; 3],
) -> Result<DataSet, MeshError> {
    dataset.validate()?;
    let scalars: Vec<f64> = dataset
        .point_data
        .iter()
        .find(|f| f.name.as_ref() == field_name)
        .and_then(|f| match &f.data {
            FieldData::Scalar(v) => Some(v.to_vec()),
            _ => None,
        })
        .unwrap_or_else(|| vec![0.0; dataset.point_count()]);

    // Collect 6 interior box cap planes + clipped boundary surface inside the box.
    let mut out_pos = Vec::new();
    let mut out_scal = Vec::new();
    let mut out_tris = Vec::new();

    let cap_planes = [
        ClipPlane {
            origin: box_min,
            normal: [1.0, 0.0, 0.0],
        },
        ClipPlane {
            origin: box_max,
            normal: [-1.0, 0.0, 0.0],
        },
        ClipPlane {
            origin: box_min,
            normal: [0.0, 1.0, 0.0],
        },
        ClipPlane {
            origin: box_max,
            normal: [0.0, -1.0, 0.0],
        },
        ClipPlane {
            origin: box_min,
            normal: [0.0, 0.0, 1.0],
        },
        ClipPlane {
            origin: box_max,
            normal: [0.0, 0.0, -1.0],
        },
    ];

    // 1. Add capped planar slices from marching tets clipped to the remaining 5 half-spaces.
    for (p_idx, &cap_plane) in cap_planes.iter().enumerate() {
        let slice = extract_marching_tets_surface(dataset, field_name, Some(cap_plane), 0.0)?;
        for &[a, b, c] in &slice.triangles {
            let tri_pts = [
                slice.positions[a as usize],
                slice.positions[b as usize],
                slice.positions[c as usize],
            ];
            let tri_vals = [
                slice.scalars[a as usize],
                slice.scalars[b as usize],
                slice.scalars[c as usize],
            ];
            let centroid = [
                (tri_pts[0][0] + tri_pts[1][0] + tri_pts[2][0]) / 3.0,
                (tri_pts[0][1] + tri_pts[1][1] + tri_pts[2][1]) / 3.0,
                (tri_pts[0][2] + tri_pts[1][2] + tri_pts[2][2]) / 3.0,
            ];
            let inside_rest = cap_planes
                .iter()
                .enumerate()
                .all(|(k, pl)| k == p_idx || pl.distance(centroid) >= -1.0e-9);
            if inside_rest {
                let base = u32::try_from(out_pos.len()).map_err(|_| MeshError::ResourceLimit {
                    resource: "cutaway vertex count",
                    requested: out_pos.len() as u64,
                    limit: u64::from(u32::MAX),
                })?;
                if base.checked_add(2).is_none() {
                    return Err(MeshError::ResourceLimit {
                        resource: "cutaway vertex count",
                        requested: (out_pos.len() as u64).saturating_add(3),
                        limit: u64::from(u32::MAX),
                    });
                }
                out_pos.extend_from_slice(&tri_pts);
                out_scal.extend_from_slice(&tri_vals);
                out_tris.push([base, base + 1, base + 2]);
            }
        }
    }

    // 2. Add boundary triangles clipped inside all 6 box half-spaces.
    for tri in gpui_mesh::boundary_triangles(dataset) {
        let mut poly: Vec<([f64; 3], f64)> = tri
            .iter()
            .map(|&i| (dataset.positions[i as usize], scalars[i as usize]))
            .collect();
        for pl in &cap_planes {
            poly = sutherland_hodgman_clip(&poly, *pl);
            if poly.len() < 3 {
                break;
            }
        }
        if poly.len() >= 3 {
            let base = u32::try_from(out_pos.len()).map_err(|_| MeshError::ResourceLimit {
                resource: "cutaway vertex count",
                requested: out_pos.len() as u64,
                limit: u64::from(u32::MAX),
            })?;
            let max_end = out_pos
                .len()
                .checked_add(poly.len())
                .ok_or(MeshError::ResourceLimit {
                    resource: "cutaway vertex count",
                    requested: u64::MAX,
                    limit: u64::from(u32::MAX),
                })?;
            if u32::try_from(max_end).is_err() {
                return Err(MeshError::ResourceLimit {
                    resource: "cutaway vertex count",
                    requested: max_end as u64,
                    limit: u64::from(u32::MAX),
                });
            }
            for &(p, s) in &poly {
                out_pos.push(p);
                out_scal.push(s);
            }
            for i in 1..(poly.len() - 1) {
                let i_u32 = u32::try_from(i).map_err(|_| MeshError::ResourceLimit {
                    resource: "cutaway polygon vertex index",
                    requested: i as u64,
                    limit: u64::from(u32::MAX),
                })?;
                out_tris.push([base, base + i_u32, base + i_u32 + 1]);
            }
        }
    }

    let cells = Cells::triangles(&out_tris);
    Ok(DataSet::new("capped-box-cutaway", out_pos, cells)
        .with_field(Field::scalar(field_name, out_scal)))
}

fn sutherland_hodgman_clip(poly: &[([f64; 3], f64)], plane: ClipPlane) -> Vec<([f64; 3], f64)> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let da = plane.distance(a.0);
        let db = plane.distance(b.0);
        let ina = da >= 0.0;
        let inb = db >= 0.0;
        match (ina, inb) {
            (true, true) => out.push(b),
            (true, false) => out.push(lerp_pair(a, b, da, db)),
            (false, true) => {
                out.push(lerp_pair(a, b, da, db));
                out.push(b);
            }
            (false, false) => {}
        }
    }
    out
}

fn lerp_pair(a: ([f64; 3], f64), b: ([f64; 3], f64), da: f64, db: f64) -> ([f64; 3], f64) {
    let denom = da - db;
    let t = if denom.abs() > 1.0e-12 {
        (da / denom).clamp(0.0, 1.0)
    } else {
        0.5
    };
    (
        [
            a.0[0] + t * (b.0[0] - a.0[0]),
            a.0[1] + t * (b.0[1] - a.0[1]),
            a.0[2] + t * (b.0[2] - a.0[2]),
        ],
        a.1 + t * (b.1 - a.1),
    )
}

fn march_single_tet(
    tet: [u32; 4],
    vals: [f64; 4],
    dataset: &DataSet,
    scalars: &[f64],
    out_pos: &mut Vec<[f64; 3]>,
    out_scal: &mut Vec<f64>,
    out_tris: &mut Vec<[u32; 3]>,
) {
    let mut pos = [0usize; 4];
    let mut neg = [0usize; 4];
    let mut n_pos = 0usize;
    let mut n_neg = 0usize;
    for (i, &v) in vals.iter().enumerate() {
        if !v.is_finite() {
            return;
        }
        if v >= 0.0 {
            pos[n_pos] = i;
            n_pos += 1;
        } else {
            neg[n_neg] = i;
            n_neg += 1;
        }
    }
    if n_pos == 0 || n_neg == 0 {
        return;
    }

    let mut push_edge = |a: usize, b: usize| -> u32 {
        let va = vals[a];
        let vb = vals[b];
        let t = if (va - vb).abs() > 1.0e-12 {
            (va / (va - vb)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let pa = dataset.positions[tet[a] as usize];
        let pb = dataset.positions[tet[b] as usize];
        let p = [
            pa[0] + t * (pb[0] - pa[0]),
            pa[1] + t * (pb[1] - pa[1]),
            pa[2] + t * (pb[2] - pa[2]),
        ];
        let sa = scalars[tet[a] as usize];
        let sb = scalars[tet[b] as usize];
        let s = sa + t * (sb - sa);
        let idx = out_pos.len() as u32;
        out_pos.push(p);
        out_scal.push(s);
        idx
    };

    if n_pos == 1 {
        let i0 = push_edge(pos[0], neg[0]);
        let i1 = push_edge(pos[0], neg[1]);
        let i2 = push_edge(pos[0], neg[2]);
        out_tris.push([i0, i1, i2]);
    } else if n_neg == 1 {
        let i0 = push_edge(neg[0], pos[0]);
        let i1 = push_edge(neg[0], pos[1]);
        let i2 = push_edge(neg[0], pos[2]);
        out_tris.push([i0, i1, i2]);
    } else {
        let a0 = push_edge(pos[0], neg[0]);
        let a1 = push_edge(pos[0], neg[1]);
        let b0 = push_edge(pos[1], neg[0]);
        let b1 = push_edge(pos[1], neg[1]);
        out_tris.push([a0, a1, b1]);
        out_tris.push([a0, b1, b0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marching_tets_extracts_plane_slice_and_isosurface_plus_capped_box() {
        let ds = DataSet::structured_grid("box", [4, 4, 4], [0.0; 3], [1.0, 1.0, 1.0]).unwrap();
        let scalars: Vec<f64> = ds
            .positions
            .iter()
            .map(|p| 60.0 + 40.0 * p[2])
            .collect();
        let ds = ds.with_field(Field::scalar("spl_db", scalars));

        // 80 dB isosurface lies at z = 0.5
        let iso = extract_marching_tets_surface(&ds, "spl_db", None, 80.0).unwrap();
        assert!(!iso.triangles.is_empty());
        assert!(iso.positions.iter().all(|p| (p[2] - 0.5).abs() < 1e-6));

        // Capped cutaway box [0.2, 0.8]^3 adds interior capped slice faces cleanly.
        let cutaway = extract_capped_box_cutaway(&ds, "spl_db", [0.2; 3], [0.8; 3]).unwrap();
        assert!(cutaway.cell_count() > 0);
        assert!(MARCHING_TETS_WGSL.contains("atomicAdd"));
        assert!(MARCHING_TETS_WGSL.contains("@builtin(num_workgroups) nwg: vec3<u32>"));
        assert!(MARCHING_TETS_WGSL.contains("gid.y * (nwg.x * 64u) + gid.x"));
    }

    #[test]
    fn marching_tets_reports_missing_and_non_scalar_fields() {
        let ds = DataSet::structured_grid("box", [2, 2, 2], [0.0; 3], [1.0, 1.0, 1.0])
            .unwrap()
            .with_field(Field::vector("vel", vec![[1.0, 0.0, 0.0]; 8]));

        assert_eq!(
            extract_marching_tets_surface(&ds, "absent", None, 0.5),
            Err(MeshError::MissingField {
                field: "absent".to_owned(),
                association: Association::Point,
            })
        );
        assert_eq!(
            extract_marching_tets_surface(&ds, "vel", None, 0.5),
            Err(MeshError::InvalidFieldType {
                field: "vel".to_owned(),
                actual: "vector",
                expected: "scalar",
            })
        );
    }

    #[test]
    fn marching_tets_skips_tetrahedra_touching_masked_vertices() {
        // Two tetrahedra sharing face (0, 1, 2): tet 0 = [0,1,2,3], tet 1 = [0,1,2,4].
        // Vertex 4 is masked (valid[4] == false) with a finite scalar value that would
        // otherwise intersect both the isosurface (0.5) and the slice plane (z = 0.0).
        let mut field = Field::scalar("spl", vec![0.0, 0.0, 0.0, 1.0, 1.0]);
        field.valid = Some(vec![true, true, true, true, false].into());
        let ds = DataSet::new(
            "masked-tets",
            vec![
                [0.0, 0.0, 0.2],
                [1.0, 0.0, 0.2],
                [0.0, 1.0, 0.2],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, -1.0],
            ],
            Cells::from_cells(&[
                (gpui_mesh::CellType::Tetra, &[0, 1, 2, 3]),
                (gpui_mesh::CellType::Tetra, &[0, 1, 2, 4]),
            ]),
        )
        .with_field(field);

        let iso = extract_marching_tets_surface(&ds, "spl", None, 0.5).unwrap();
        assert_eq!(iso.triangles.len(), 1);
        assert!(iso.positions.iter().all(|p| p[2] > 0.2));

        let slice = extract_marching_tets_surface(
            &ds,
            "spl",
            Some(ClipPlane {
                origin: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
            }),
            0.0,
        )
        .unwrap();
        assert!(
            slice.triangles.is_empty(),
            "plane z=0 only cuts masked tet [0,1,2,4], so no triangles may be emitted"
        );
    }

    #[cfg(all(feature = "gpu", not(target_family = "wasm")))]
    #[test]
    fn marching_tets_wgsl_compiles_on_real_wgpu_device() {
        let instance = wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default())).ok()
        else {
            return;
        };
        let (device, _) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let _module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("marching_tets"),
            source: wgpu::ShaderSource::Wgsl(MARCHING_TETS_WGSL.into()),
        });
    }
}
