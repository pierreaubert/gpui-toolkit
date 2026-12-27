//! `MeshBvh` raycast picking, 1x1 GPU ID-buffer picking shader, and Virtual Mic Probes (Layer B10).

// Rust guideline compliant 2026-10-09

/// 1x1 GPU `R32Uint` ID-buffer picking shader encoding `leaf_face_id` / `triangle_id` (+1; 0 = background).
pub const PICKING_ID_WGSL: &str = r"
struct PickUniforms {
    view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> pick: PickUniforms;

struct PickVertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) @interpolate(flat) id_plus_one: u32,
};

@vertex
fn vs_pick(
    @location(0) position: vec3<f32>,
    @location(1) prim_id: u32,
) -> PickVertexOut {
    var out: PickVertexOut;
    out.clip_pos = pick.view_proj * vec4<f32>(position, 1.0);
    out.id_plus_one = prim_id + 1u;
    return out;
}

@fragment
fn fs_pick(input: PickVertexOut) -> @location(0) u32 {
    return input.id_plus_one;
}
";

/// Raycast hit record against a surface mesh BVH.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// Zero-based hit triangle index.
    pub triangle_index: usize,
    /// Optional CAD / solver `LeafFaceId` or boundary marker associated with the hit triangle.
    pub leaf_face_id: Option<u32>,
    /// Parametric distance along normalized ray direction.
    pub distance: f64,
    /// Hit barycentric coordinates `[w0, w1, w2]`.
    pub barycentric: [f64; 3],
    /// Exact 3D world-space intersection coordinates.
    pub position: [f64; 3],
}

/// Interactive Virtual Mic Probe anchored on a surface/slice/volume position.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualMicProbe {
    /// User-facing probe label (e.g., `"Mic 1"`).
    pub label: String,
    /// 3D coordinates in meters.
    pub position_m: [f64; 3],
    /// Optional hit face/boundary identifier.
    pub leaf_face_id: Option<u32>,
    /// Sampled frequency response magnitudes (dB SPL) when evaluated across frames.
    pub spl_spectrum_db: Vec<f64>,
    /// Sampled phase response (rad) across frames.
    pub phase_spectrum_rad: Vec<f64>,
}

#[derive(Debug, Clone)]
struct BvhNode {
    min: [f64; 3],
    max: [f64; 3],
    left: usize,
    right: usize,
    start: usize,
    count: usize,
}

/// Axis-aligned bounding volume hierarchy (`MeshBvh`) for fast triangle/face picking.
#[derive(Debug, Clone)]
pub struct MeshBvh {
    positions: Vec<[f64; 3]>,
    triangles: Vec<[u32; 3]>,
    leaf_face_ids: Vec<u32>,
    tri_order: Vec<usize>,
    nodes: Vec<BvhNode>,
}

const MAX_BVH_DEPTH: usize = 64;

impl MeshBvh {
    /// Construct a BVH over triangle surface `positions` and `triangles`.
    ///
    /// Triangles referencing out-of-range vertex indices are ignored so
    /// malformed caller input cannot trigger out-of-bounds panics.
    #[must_use]
    pub fn build(positions: &[[f64; 3]], triangles: &[[u32; 3]], leaf_face_ids: &[u32]) -> Self {
        let mut tri_order: Vec<usize> = triangles
            .iter()
            .enumerate()
            .filter_map(|(idx, tri)| {
                tri.iter()
                    .all(|&vi| (vi as usize) < positions.len())
                    .then_some(idx)
            })
            .collect();
        let mut nodes = Vec::new();
        if !tri_order.is_empty() {
            let valid_len = tri_order.len();
            Self::build_node(
                positions,
                triangles,
                &mut tri_order,
                0,
                valid_len,
                0,
                &mut nodes,
            );
        }
        Self {
            positions: positions.to_vec(),
            triangles: triangles.to_vec(),
            leaf_face_ids: leaf_face_ids.to_vec(),
            tri_order,
            nodes,
        }
    }

    /// Cast ray `(origin, dir)` and return the nearest triangle hit, if any.
    #[must_use]
    pub fn raycast(&self, origin: [f64; 3], dir: [f64; 3]) -> Option<RayHit> {
        if self.nodes.is_empty() {
            return None;
        }
        let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if len <= 1.0e-18 || !len.is_finite() {
            return None;
        }
        let d = [dir[0] / len, dir[1] / len, dir[2] / len];
        let mut best: Option<RayHit> = None;
        let mut best_t = f64::INFINITY;
        let mut stack = vec![0usize];
        while let Some(ni) = stack.pop() {
            let node = &self.nodes[ni];
            if !ray_aabb_intersect(origin, d, node.min, node.max, best_t) {
                continue;
            }
            if node.count > 0 {
                for &orig_idx in &self.tri_order[node.start..(node.start + node.count)] {
                    let tri = self.triangles[orig_idx];
                    let a = self.positions[tri[0] as usize];
                    let b = self.positions[tri[1] as usize];
                    let c = self.positions[tri[2] as usize];
                    if let Some((t, bary)) = moller_trumbore(origin, d, a, b, c)
                        && t < best_t
                    {
                        best_t = t;
                        let pos = [
                            origin[0] + t * d[0],
                            origin[1] + t * d[1],
                            origin[2] + t * d[2],
                        ];
                        best = Some(RayHit {
                            triangle_index: orig_idx,
                            leaf_face_id: self.leaf_face_ids.get(orig_idx).copied(),
                            distance: t,
                            barycentric: bary,
                            position: pos,
                        });
                    }
                }
            } else {
                stack.push(node.left);
                stack.push(node.right);
            }
        }
        best
    }

    fn build_node(
        positions: &[[f64; 3]],
        triangles: &[[u32; 3]],
        tri_order: &mut [usize],
        start: usize,
        end: usize,
        depth: usize,
        nodes: &mut Vec<BvhNode>,
    ) -> usize {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for &ti in &tri_order[start..end] {
            for &vi in &triangles[ti] {
                let Some(&p) = positions.get(vi as usize) else {
                    continue;
                };
                for axis in 0..3 {
                    min[axis] = min[axis].min(p[axis]);
                    max[axis] = max[axis].max(p[axis]);
                }
            }
        }
        let count = end - start;
        let idx = nodes.len();
        nodes.push(BvhNode {
            min,
            max,
            left: 0,
            right: 0,
            start,
            count,
        });
        if count <= 4 || depth >= MAX_BVH_DEPTH {
            return idx;
        }
        let extents = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
        let axis = if extents[0] >= extents[1] && extents[0] >= extents[2] {
            0
        } else if extents[1] >= extents[2] {
            1
        } else {
            2
        };
        let half = count / 2;
        let slice = &mut tri_order[start..end];
        slice.select_nth_unstable_by(half, |&a, &b| {
            let ca = tri_center_axis(positions, triangles[a], axis);
            let cb = tri_center_axis(positions, triangles[b], axis);
            ca.total_cmp(&cb)
        });
        let mid = start + half;
        nodes[idx].count = 0;
        let left = Self::build_node(
            positions,
            triangles,
            tri_order,
            start,
            mid,
            depth + 1,
            nodes,
        );
        let right = Self::build_node(
            positions,
            triangles,
            tri_order,
            mid,
            end,
            depth + 1,
            nodes,
        );
        nodes[idx].left = left;
        nodes[idx].right = right;
        idx
    }
}

fn tri_center_axis(positions: &[[f64; 3]], tri: [u32; 3], axis: usize) -> f64 {
    (positions[tri[0] as usize][axis]
        + positions[tri[1] as usize][axis]
        + positions[tri[2] as usize][axis])
        / 3.0
}

fn ray_aabb_intersect(
    origin: [f64; 3],
    dir: [f64; 3],
    min: [f64; 3],
    max: [f64; 3],
    max_t: f64,
) -> bool {
    let mut tmin = 0.0_f64;
    let mut tmax = max_t;
    for axis in 0..3 {
        if dir[axis].abs() < 1.0e-15 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return false;
            }
        } else {
            let inv = 1.0 / dir[axis];
            let mut t0 = (min[axis] - origin[axis]) * inv;
            let mut t1 = (max[axis] - origin[axis]) * inv;
            if t0 > t1 {
                std::mem::swap(&mut t0, &mut t1);
            }
            tmin = tmin.max(t0);
            tmax = tmax.min(t1);
            if tmax < tmin {
                return false;
            }
        }
    }
    true
}

fn moller_trumbore(
    orig: [f64; 3],
    dir: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
) -> Option<(f64, [f64; 3])> {
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let h = [
        dir[1] * e2[2] - dir[2] * e2[1],
        dir[2] * e2[0] - dir[0] * e2[2],
        dir[0] * e2[1] - dir[1] * e2[0],
    ];
    let det = e1[0] * h[0] + e1[1] * h[1] + e1[2] * h[2];
    if det.abs() < 1.0e-14 {
        return None;
    }
    let inv = 1.0 / det;
    let s = [orig[0] - a[0], orig[1] - a[1], orig[2] - a[2]];
    let u = inv * (s[0] * h[0] + s[1] * h[1] + s[2] * h[2]);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = [
        s[1] * e1[2] - s[2] * e1[1],
        s[2] * e1[0] - s[0] * e1[2],
        s[0] * e1[1] - s[1] * e1[0],
    ];
    let v = inv * (dir[0] * q[0] + dir[1] * q[1] + dir[2] * q[2]);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = inv * (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]);
    (t > 1.0e-9).then_some((t, [1.0 - u - v, u, v]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bvh_raycast_picks_frontmost_triangle_and_leaf_face_id() {
        let pos = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        let tris = vec![[0, 1, 2], [3, 4, 5]];
        let leaf_ids = vec![10, 20];
        let bvh = MeshBvh::build(&pos, &tris, &leaf_ids);
        let hit = bvh
            .raycast([0.2, 0.2, 3.0], [0.0, 0.0, -1.0])
            .expect("hits front triangle");
        assert_eq!(hit.triangle_index, 1);
        assert_eq!(hit.leaf_face_id, Some(20));
        assert!((hit.distance - 2.0).abs() < 1e-9);
    }

    #[cfg(all(feature = "gpu", not(target_family = "wasm")))]
    #[test]
    fn picking_id_wgsl_compiles_on_real_wgpu_device() {
        let instance = wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default())).ok()
        else {
            return;
        };
        let (device, _) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let _ = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("picking_id"),
            source: wgpu::ShaderSource::Wgsl(PICKING_ID_WGSL.into()),
        });
    }
}
