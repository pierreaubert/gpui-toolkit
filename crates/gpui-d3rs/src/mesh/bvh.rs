//! Feature-independent acceleration structure for 3D mesh picking.
//!
//! The tree is built with a 16-bin centroid split and traversed iteratively.
//! All intersection arithmetic remains in `f64`, including the returned ray
//! parameter and barycentric coordinates.

use super::{MeshValidationError, TriangleMesh};
use std::sync::Arc;

const BIN_COUNT: usize = 16;
const LEAF_SIZE: usize = 4;
const MAX_BVH_DEPTH: usize = 48;
const MAX_BVH_STACK: usize = 128;
const EPSILON: f64 = 1e-12;

#[derive(Debug, Clone, Copy)]
struct Aabb {
    min: [f64; 3],
    max: [f64; 3],
}

impl Aabb {
    fn empty() -> Self {
        Self {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        }
    }

    #[inline]
    fn include_point(&mut self, point: [f64; 3]) {
        for (axis, coordinate) in point.into_iter().enumerate() {
            self.min[axis] = self.min[axis].min(coordinate);
            self.max[axis] = self.max[axis].max(coordinate);
        }
    }

    #[inline]
    fn union_with(&mut self, other: &Self) {
        for axis in 0..3 {
            self.min[axis] = self.min[axis].min(other.min[axis]);
            self.max[axis] = self.max[axis].max(other.max[axis]);
        }
    }

    #[inline]
    fn extent(&self) -> [f64; 3] {
        [
            self.max[0] - self.min[0],
            self.max[1] - self.min[1],
            self.max[2] - self.min[2],
        ]
    }

    #[inline]
    fn half_area(&self) -> f64 {
        let dx = (self.max[0] - self.min[0]).max(0.0);
        let dy = (self.max[1] - self.min[1]).max(0.0);
        let dz = (self.max[2] - self.min[2]).max(0.0);
        let area = dx * dy + dy * dz + dz * dx;
        if area.is_finite() { area } else { 0.0 }
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    bounds: Aabb,
    left: u32,
    right: u32,
    start: u32,
    count: u32,
}

impl Node {
    fn leaf(bounds: Aabb, start: usize, count: usize) -> Self {
        Self {
            bounds,
            left: u32::MAX,
            right: u32::MAX,
            start: start as u32,
            count: count as u32,
        }
    }

    fn branch(bounds: Aabb, left: usize, right: usize) -> Self {
        Self {
            bounds,
            left: left as u32,
            right: right as u32,
            start: 0,
            count: 0,
        }
    }

    fn is_leaf(self) -> bool {
        self.left == u32::MAX
    }
}

/// A binned bounding-volume hierarchy for a [`TriangleMesh`].
#[derive(Debug, Clone)]
pub struct MeshBvh {
    positions: Arc<[[f64; 3]]>,
    triangles: Arc<[[u32; 3]]>,
    triangle_indices: Vec<u32>,
    nodes: Vec<Node>,
}

impl MeshBvh {
    /// An empty BVH that hits nothing (fallback when a caller cannot
    /// build one for a rejected mesh).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            positions: Arc::from([]),
            triangles: Arc::from([]),
            triangle_indices: Vec::new(),
            nodes: Vec::new(),
        }
    }

    /// Build a deterministic 16-bin SAH BVH. Triangle order is preserved inside
    /// leaves, so equal-distance hits have a stable tie-break.
    ///
    /// # Errors
    ///
    /// Returns [`MeshValidationError::IndexOutOfRange`] for the first
    /// triangle slot naming a vertex outside `mesh.positions` — bad
    /// indices are rejected, never silently substituted with a
    /// fabricated vertex.
    pub fn try_build(mesh: &TriangleMesh) -> Result<Self, MeshValidationError> {
        for (triangle, tri) in mesh.triangles.iter().enumerate() {
            for (slot, &index) in tri.iter().enumerate() {
                if index as usize >= mesh.positions.len() {
                    return Err(MeshValidationError::IndexOutOfRange {
                        triangle,
                        slot,
                        index,
                        len: mesh.positions.len(),
                    });
                }
            }
        }
        let tri_count = mesh.triangles.len();
        let mut triangle_indices: Vec<u32> = (0..tri_count as u32).collect();
        let mut nodes = Vec::with_capacity(if tri_count == 0 {
            0
        } else {
            (tri_count / 2).max(1) + 2
        });

        if tri_count > 0 {
            let mut tri_bounds = Vec::with_capacity(tri_count);
            let mut centroids = Vec::with_capacity(tri_count);
            for tri in mesh.triangles.iter() {
                let mut bounds = Aabb::empty();
                // Indices were range-checked above.
                let a = mesh.positions[tri[0] as usize];
                let b = mesh.positions[tri[1] as usize];
                let c = mesh.positions[tri[2] as usize];
                bounds.include_point(a);
                bounds.include_point(b);
                bounds.include_point(c);
                tri_bounds.push(bounds);
                centroids.push([
                    (a[0] + b[0] + c[0]) * (1.0 / 3.0),
                    (a[1] + b[1] + c[1]) * (1.0 / 3.0),
                    (a[2] + b[2] + c[2]) * (1.0 / 3.0),
                ]);
            }

            build_node_in_place(
                &mut nodes,
                &mut triangle_indices,
                0,
                tri_count,
                0,
                &tri_bounds,
                &centroids,
            );
        }

        Ok(Self {
            positions: mesh.positions.clone(),
            triangles: mesh.triangles.clone(),
            triangle_indices,
            nodes,
        })
    }

    /// Intersect a ray and return the nearest triangle, ray parameter, and
    /// barycentric coordinates `[weight_a, weight_b, weight_c]`.
    pub fn ray_cast(&self, origin: [f64; 3], direction: [f64; 3]) -> Option<(u32, f64, [f64; 3])> {
        let root = self.nodes.first()?;
        let dir_zero = [
            direction[0].abs() <= f64::EPSILON,
            direction[1].abs() <= f64::EPSILON,
            direction[2].abs() <= f64::EPSILON,
        ];
        let inv_dir = [
            if dir_zero[0] { 0.0 } else { 1.0 / direction[0] },
            if dir_zero[1] { 0.0 } else { 1.0 / direction[1] },
            if dir_zero[2] { 0.0 } else { 1.0 / direction[2] },
        ];
        let root_entry = ray_aabb_entry(&root.bounds, origin, inv_dir, dir_zero, f64::INFINITY)?;

        let mut stack = [(0u32, 0.0_f64); MAX_BVH_STACK];
        stack[0] = (0, root_entry);
        let mut stack_len = 1;
        let mut best: Option<(u32, f64, [f64; 3])> = None;
        let mut best_t = f64::INFINITY;

        while stack_len > 0 {
            stack_len -= 1;
            let (node_index, entry_t) = stack[stack_len];
            if entry_t > best_t {
                continue;
            }
            let node = self.nodes[node_index as usize];
            if node.is_leaf() {
                let end = node.start as usize + node.count as usize;
                for &triangle_index in &self.triangle_indices[node.start as usize..end] {
                    let Some(triangle) = self.triangles.get(triangle_index as usize) else {
                        continue;
                    };
                    let Some(&a) = self.positions.get(triangle[0] as usize) else {
                        continue;
                    };
                    let Some(&b) = self.positions.get(triangle[1] as usize) else {
                        continue;
                    };
                    let Some(&c) = self.positions.get(triangle[2] as usize) else {
                        continue;
                    };
                    if let Some((t, barycentric)) = intersect_triangle(origin, direction, a, b, c)
                        && t < best_t
                    {
                        best_t = t;
                        best = Some((triangle_index, t, barycentric));
                    }
                }
            } else {
                let left = self.nodes[node.left as usize];
                let right = self.nodes[node.right as usize];
                let left_entry = ray_aabb_entry(&left.bounds, origin, inv_dir, dir_zero, best_t);
                let right_entry = ray_aabb_entry(&right.bounds, origin, inv_dir, dir_zero, best_t);
                let mut push = |child: u32, entry: f64| {
                    if stack_len < MAX_BVH_STACK {
                        stack[stack_len] = (child, entry);
                        stack_len += 1;
                    }
                };
                match (left_entry, right_entry) {
                    (Some(l_t), Some(r_t)) if l_t <= r_t => {
                        // The stack is LIFO: push the farther child first.
                        push(node.right, r_t);
                        push(node.left, l_t);
                    }
                    (Some(l_t), Some(r_t)) => {
                        push(node.left, l_t);
                        push(node.right, r_t);
                    }
                    (Some(l_t), None) => push(node.left, l_t),
                    (None, Some(r_t)) => push(node.right, r_t),
                    (None, None) => {}
                }
            }
        }

        best
    }
}

fn build_node_in_place(
    nodes: &mut Vec<Node>,
    triangle_indices: &mut [u32],
    start: usize,
    end: usize,
    depth: usize,
    tri_bounds: &[Aabb],
    centroids: &[[f64; 3]],
) -> usize {
    let count = end - start;
    let node_index = nodes.len();
    nodes.push(Node::leaf(Aabb::empty(), start, count));

    let mut bounds = Aabb::empty();
    let mut centroid_bounds = Aabb::empty();
    for &idx in &triangle_indices[start..end] {
        bounds.union_with(&tri_bounds[idx as usize]);
        centroid_bounds.include_point(centroids[idx as usize]);
    }

    if count <= LEAF_SIZE || depth >= MAX_BVH_DEPTH {
        triangle_indices[start..end].sort_unstable();
        nodes[node_index] = Node::leaf(bounds, start, count);
        return node_index;
    }

    let extent = centroid_bounds.extent();
    let axis = (0..3)
        .max_by(|&a, &b| extent[a].total_cmp(&extent[b]))
        .unwrap_or(0);

    let mid = partition_binned_sah_in_place(
        &mut triangle_indices[start..end],
        axis,
        centroid_bounds.min[axis],
        centroid_bounds.max[axis],
        tri_bounds,
        centroids,
    )
    .map(|local_mid| start + local_mid)
    .filter(|&mid| mid > start && mid < end)
    .unwrap_or_else(|| {
        let local_mid = count / 2;
        triangle_indices[start..end].select_nth_unstable_by(local_mid, |&a, &b| {
            centroids[a as usize][axis]
                .total_cmp(&centroids[b as usize][axis])
                .then_with(|| a.cmp(&b))
        });
        start + local_mid
    });

    let left = build_node_in_place(
        nodes,
        triangle_indices,
        start,
        mid,
        depth + 1,
        tri_bounds,
        centroids,
    );
    let right = build_node_in_place(
        nodes,
        triangle_indices,
        mid,
        end,
        depth + 1,
        tri_bounds,
        centroids,
    );
    nodes[node_index] = Node::branch(bounds, left, right);
    node_index
}

fn partition_binned_sah_in_place(
    slice: &mut [u32],
    axis: usize,
    min: f64,
    max: f64,
    tri_bounds: &[Aabb],
    centroids: &[[f64; 3]],
) -> Option<usize> {
    let extent = max - min;
    if !extent.is_finite() || extent <= f64::EPSILON {
        return None;
    }
    let scale = BIN_COUNT as f64 / extent;
    let bin_of = |idx: u32| -> usize {
        (((centroids[idx as usize][axis] - min) * scale)
            .floor()
            .clamp(0.0, (BIN_COUNT - 1) as f64)) as usize
    };

    let mut bin_counts = [0u32; BIN_COUNT];
    let mut bin_bounds = [Aabb::empty(); BIN_COUNT];
    for &idx in slice.iter() {
        let b = bin_of(idx);
        bin_counts[b] += 1;
        bin_bounds[b].union_with(&tri_bounds[idx as usize]);
    }

    let mut left_area = [0.0_f64; BIN_COUNT - 1];
    let mut left_count = [0u32; BIN_COUNT - 1];
    let mut accum_bounds = Aabb::empty();
    let mut accum_count = 0u32;
    for i in 0..BIN_COUNT - 1 {
        accum_count += bin_counts[i];
        if bin_counts[i] > 0 {
            accum_bounds.union_with(&bin_bounds[i]);
        }
        left_count[i] = accum_count;
        left_area[i] = accum_bounds.half_area();
    }

    let mut right_bounds = Aabb::empty();
    let mut right_count = 0u32;
    let mut best_cost = f64::INFINITY;
    let mut best_split = None;
    for i in (0..BIN_COUNT - 1).rev() {
        right_count += bin_counts[i + 1];
        if bin_counts[i + 1] > 0 {
            right_bounds.union_with(&bin_bounds[i + 1]);
        }
        if left_count[i] > 0 && right_count > 0 {
            let cost = f64::from(left_count[i]) * left_area[i]
                + f64::from(right_count) * right_bounds.half_area();
            if cost < best_cost {
                best_cost = cost;
                best_split = Some(i);
            }
        }
    }

    let split_bin = best_split?;
    // In-place partition: elements with `bin <= split_bin` move to the front.
    let mut write = 0usize;
    for read in 0..slice.len() {
        if bin_of(slice[read]) <= split_bin {
            slice.swap(write, read);
            write += 1;
        }
    }
    Some(write)
}

#[inline]
fn ray_aabb_entry(
    bounds: &Aabb,
    origin: [f64; 3],
    inv_dir: [f64; 3],
    dir_zero: [bool; 3],
    max_t: f64,
) -> Option<f64> {
    let mut near = 0.0_f64;
    let mut far = max_t;
    for axis in 0..3 {
        if dir_zero[axis] {
            if origin[axis] < bounds.min[axis] || origin[axis] > bounds.max[axis] {
                return None;
            }
        } else {
            let t0 = (bounds.min[axis] - origin[axis]) * inv_dir[axis];
            let t1 = (bounds.max[axis] - origin[axis]) * inv_dir[axis];
            let (t_min, t_max) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
            near = near.max(t_min);
            far = far.min(t_max);
            if near > far {
                return None;
            }
        }
    }
    (near <= max_t && far >= 0.0).then_some(near)
}

fn intersect_triangle(
    origin: [f64; 3],
    direction: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
) -> Option<(f64, [f64; 3])> {
    let edge1 = sub(b, a);
    let edge2 = sub(c, a);
    let pvec = cross(direction, edge2);
    let determinant = dot(edge1, pvec);
    if determinant.abs() <= EPSILON {
        return None;
    }
    let inverse = 1.0 / determinant;
    let tvec = sub(origin, a);
    let u = dot(tvec, pvec) * inverse;
    if !(-EPSILON..=1.0 + EPSILON).contains(&u) {
        return None;
    }
    let qvec = cross(tvec, edge1);
    let v = dot(direction, qvec) * inverse;
    if v < -EPSILON || u + v > 1.0 + EPSILON {
        return None;
    }
    let t = dot(edge2, qvec) * inverse;
    if t < EPSILON {
        return None;
    }
    Some((t, [1.0 - u - v, u, v]))
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh(triangles: &[[u32; 3]], positions: &[[f64; 3]]) -> TriangleMesh {
        TriangleMesh {
            id: "bvh".into(),
            positions: Arc::from(positions),
            triangles: Arc::from(triangles),
            vertex_ids: None,
            cell_ids: None,
        }
    }

    #[test]
    fn out_of_range_indices_are_rejected_not_substituted() {
        // Previously build() fabricated vertex 0 / vertex a for bad
        // slots, so corrupt meshes picked against invented geometry.
        let mesh = mesh(
            &[[0, 1, 99]],
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        assert!(matches!(
            MeshBvh::try_build(&mesh),
            Err(MeshValidationError::IndexOutOfRange {
                triangle: 0,
                slot: 2,
                index: 99,
                len: 3
            })
        ));
        assert!(
            MeshBvh::empty()
                .ray_cast([0.25, 0.25, 1.0], [0.0, 0.0, -1.0])
                .is_none()
        );
    }

    #[test]
    fn known_hit_returns_triangle_and_barycentric_coordinates() {
        let mesh = mesh(
            &[[0, 1, 2]],
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        let hit = MeshBvh::try_build(&mesh)
            .expect("valid fixture mesh")
            .ray_cast([0.25, 0.25, 1.0], [0.0, 0.0, -1.0])
            .unwrap();
        assert_eq!(hit.0, 0);
        assert!((hit.1 - 1.0).abs() < 1e-12);
        assert!((hit.2.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(hit.2.iter().all(|value| *value >= -EPSILON));
    }

    #[test]
    fn miss_returns_none() {
        let mesh = mesh(
            &[[0, 1, 2]],
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        assert!(
            MeshBvh::try_build(&mesh)
                .expect("valid fixture mesh")
                .ray_cast([2.0, 2.0, 1.0], [0.0, 0.0, -1.0])
                .is_none()
        );
    }

    #[test]
    fn nearest_triangle_wins() {
        let mesh = mesh(
            &[[0, 1, 2], [3, 4, 5]],
            &[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 2.0],
                [1.0, 0.0, 2.0],
                [0.0, 1.0, 2.0],
            ],
        );
        let hit = MeshBvh::try_build(&mesh)
            .expect("valid fixture mesh")
            .ray_cast([0.2, 0.2, 3.0], [0.0, 0.0, -1.0])
            .unwrap();
        assert_eq!(hit.0, 1);
        assert!((hit.1 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn scale_sanity_preserves_hit_parameter() {
        let mesh = mesh(
            &[[0, 1, 2]],
            &[
                [0.0, 0.0, 0.0],
                [1_000_000.0, 0.0, 0.0],
                [0.0, 1_000_000.0, 0.0],
            ],
        );
        let bvh = MeshBvh::try_build(&mesh).expect("valid fixture mesh");
        assert_eq!(bvh.triangle_indices.len(), 1, "no 2x dead prefix in BVH");
        let hit = bvh
            .ray_cast([250_000.0, 250_000.0, 10.0], [0.0, 0.0, -1.0])
            .unwrap();
        assert!((hit.1 - 10.0).abs() < 1e-10);
    }

    #[test]
    fn coincident_centroids_split_cleanly_without_dead_indices() {
        let mut tris = Vec::new();
        let mut pos = Vec::new();
        for i in 0..32u32 {
            let base = i * 3;
            pos.push([0.0, 0.0, f64::from(i) * 1e-16]);
            pos.push([1.0, 0.0, f64::from(i) * 1e-16]);
            pos.push([0.0, 1.0, f64::from(i) * 1e-16]);
            tris.push([base, base + 1, base + 2]);
        }
        let m = mesh(&tris, &pos);
        let bvh = MeshBvh::try_build(&m).expect("valid fixture mesh");
        assert_eq!(bvh.triangle_indices.len(), tris.len());
        let hit = bvh.ray_cast([0.25, 0.25, 1.0], [0.0, 0.0, -1.0]).unwrap();
        assert_eq!(hit.0, 31);
    }
}
