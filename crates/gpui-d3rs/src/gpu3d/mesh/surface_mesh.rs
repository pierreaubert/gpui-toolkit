use super::super::config::SurfacePlotType;
use super::super::data::SurfaceData;
use super::GpuVertex;
use super::generate::generate_wireframe_indices;
use glam::Vec3;
use std::collections::HashSet;

/// Surface mesh containing GPU-ready vertex and index data
#[derive(Debug)]
pub struct SurfaceMesh {
    /// Vertex data
    pub vertices: Vec<GpuVertex>,
    /// Triangle indices
    pub indices: Vec<u32>,
    /// Number of vertices
    pub vertex_count: usize,
    /// Number of indices
    pub index_count: usize,
    /// Number of grid columns (X dimension)
    pub x_count: usize,
    /// Number of grid rows (Y dimension)
    pub y_count: usize,
}

impl SurfaceMesh {
    /// Generate a surface mesh from measured triangles.
    ///
    /// A missing or nonfinite sample leaves a gap in the mesh.
    pub fn from_data(data: &SurfaceData, plot_type: SurfacePlotType) -> Self {
        let x_count = data.x_count();
        let y_count = data.y_count();

        if x_count < 2 || y_count < 2 {
            return Self::empty();
        }

        // Generate vertices
        let mut vertices = Vec::with_capacity(x_count * y_count);

        for yi in 0..y_count {
            for xi in 0..x_count {
                let x = data.x_values[xi];
                let y = data.y_values[yi];
                // Normalize to [-1, 1] range for x and y, and scale z appropriately
                let nx = data.normalize_x(x);
                let ny = data.normalize_y(y);
                let nz = data
                    .z_at(xi, yi)
                    .filter(|z| z.is_finite())
                    .map_or(f32::NAN, |z| data.normalize_z(z));

                let position = match plot_type {
                    SurfacePlotType::Cartesian => {
                        // Map normalized z [0,1] to height [-0.5, 0.5]
                        let height = nz - 0.5;
                        Vec3::new(nx, height, ny)
                    }
                    SurfacePlotType::Spherical => {
                        // Map X (Freq) to Latitude (Phi): [-1, 1] -> [-PI/2, PI/2]
                        // Map Y (Angle) to Longitude (Theta): [-1, 1] -> [-PI, PI]
                        // Map Z (SPL) to Radius? Or just color.
                        // Let's use Radius = 1.0 + nz * 0.2 (slight extrusion)

                        let phi = nx * std::f32::consts::FRAC_PI_2; // -90 to 90 deg
                        let theta = ny * std::f32::consts::PI; // -180 to 180 deg
                        let radius = 1.0; // Unit sphere

                        // Spherical to Cartesian
                        // y is up (sin phi)
                        // x, z are horizontal plane
                        let y_pos = radius * phi.sin();
                        let r_xz = radius * phi.cos();
                        let x_pos = r_xz * theta.sin();
                        let z_pos = r_xz * theta.cos();

                        Vec3::new(x_pos, y_pos, z_pos)
                    }
                };

                let value = if position.is_finite() { nz } else { f32::NAN };
                vertices.push(GpuVertex::new(position, Vec3::Y, value));
            }
        }

        let has_gaps = vertices.iter().any(|vertex| !vertex.value.is_finite());
        let measured = |index| vertices[index as usize].value.is_finite();
        let mut indices = Vec::with_capacity((x_count - 1) * (y_count - 1) * 6);

        for yi in 0..(y_count - 1) {
            for xi in 0..(x_count - 1) {
                let i00 = (yi * x_count + xi) as u32;
                let i10 = (yi * x_count + xi + 1) as u32;
                let i01 = ((yi + 1) * x_count + xi) as u32;
                let i11 = ((yi + 1) * x_count + xi + 1) as u32;

                // If the default diagonal touches a gap, try the other diagonal.
                let triangles = if has_gaps && (!measured(i10) || !measured(i01)) {
                    [[i00, i10, i11], [i00, i11, i01]]
                } else {
                    [[i00, i10, i01], [i10, i11, i01]]
                };
                for triangle in triangles {
                    if !has_gaps || triangle.into_iter().all(measured) {
                        indices.extend(triangle);
                    }
                }
            }
        }

        if has_gaps {
            compute_gap_normals(&mut vertices, &indices, plot_type);
        } else {
            Self::compute_normals(&mut vertices, x_count, y_count);
        }

        Self {
            vertex_count: vertices.len(),
            index_count: indices.len(),
            vertices,
            indices,
            x_count,
            y_count,
        }
    }

    /// Create an empty mesh
    pub fn empty() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            vertex_count: 0,
            index_count: 0,
            x_count: 0,
            y_count: 0,
        }
    }

    /// Compute vertex normals using central differences
    pub(super) fn compute_normals(vertices: &mut [GpuVertex], x_count: usize, y_count: usize) {
        for yi in 0..y_count {
            for xi in 0..x_count {
                let idx = yi * x_count + xi;

                // Get neighboring heights
                let get_pos = |xi: usize, yi: usize| -> Vec3 {
                    let i = yi * x_count + xi;
                    Vec3::from_array(vertices[i].position)
                };

                // Use central differences where possible, forward/backward at edges
                let pos = get_pos(xi, yi);

                let dx = if xi == 0 {
                    get_pos(xi + 1, yi) - pos
                } else if xi == x_count - 1 {
                    pos - get_pos(xi - 1, yi)
                } else {
                    (get_pos(xi + 1, yi) - get_pos(xi - 1, yi)) * 0.5
                };

                let dy = if yi == 0 {
                    get_pos(xi, yi + 1) - pos
                } else if yi == y_count - 1 {
                    pos - get_pos(xi, yi - 1)
                } else {
                    (get_pos(xi, yi + 1) - get_pos(xi, yi - 1)) * 0.5
                };

                // Normal is cross product of tangent vectors
                let normal = dy.cross(dx).normalize_or_zero();

                // Ensure normal points upward (positive Y component)
                let normal = if normal.y < 0.0 { -normal } else { normal };

                vertices[idx].normal = normal.to_array();
            }
        }
    }

    /// Get vertex buffer data as bytes
    pub fn vertex_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.vertices)
    }

    /// Get index buffer data as bytes
    pub fn index_bytes(&self) -> &[u8] {
        bytemuck::cast_slice(&self.indices)
    }

    pub(in crate::gpu3d) fn has_gaps(&self) -> bool {
        self.indices.len() < self.x_count.saturating_sub(1) * self.y_count.saturating_sub(1) * 6
    }

    pub(in crate::gpu3d) fn wireframe_indices(&self) -> Vec<u32> {
        if !self.has_gaps() {
            return generate_wireframe_indices(self.x_count, self.y_count);
        }
        let width = self.x_count as u32;
        let mut seen = HashSet::new();
        let mut lines = Vec::new();
        for &[a, b, c] in self.indices.as_chunks::<3>().0 {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                let [left, right] = [a.min(b), a.max(b)];
                let span = right - left;
                let grid_edge = span == width || (span == 1 && left / width == right / width);
                if grid_edge && seen.insert([left, right]) {
                    lines.extend([left, right]);
                }
            }
        }
        lines
    }

    pub(in crate::gpu3d) fn isoline_segments<'a>(
        &'a self,
        levels: &'a [f64],
    ) -> impl Iterator<Item = (Vec3, Vec3)> + 'a {
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(move |triangle| {
                let vertices = triangle.map(|index| self.vertices[index as usize]);
                levels
                    .iter()
                    .filter_map(move |&level| triangle_isoline(vertices, level as f32))
            })
    }

    /// Return whether there are any drawable triangles.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

fn triangle_isoline([a, b, c]: [GpuVertex; 3], level: f32) -> Option<(Vec3, Vec3)> {
    let edges = [(a, b), (b, c), (c, a)];
    let mut crossing = edges.into_iter().filter_map(|(a, b)| {
        if (a.value < level) == (b.value < level) {
            return None;
        }
        let fraction = (level - a.value) / (b.value - a.value);
        Some(Vec3::from_array(a.position).lerp(Vec3::from_array(b.position), fraction))
    });
    let start = crossing.next()?;
    let end = crossing.next()?;
    (start != end).then_some((start, end))
}

fn compute_gap_normals(vertices: &mut [GpuVertex], indices: &[u32], plot_type: SurfacePlotType) {
    for vertex in vertices.iter_mut() {
        vertex.normal = [0.0; 3];
    }
    for triangle in indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle.map(|index| Vec3::from_array(vertices[index as usize].position));
        let normal = (c - a).cross(b - a);
        let outward = match plot_type {
            SurfacePlotType::Cartesian => Vec3::Y,
            SurfacePlotType::Spherical => a + b + c,
        };
        let normal = if normal.dot(outward) < 0.0 {
            -normal
        } else {
            normal
        };
        for &index in triangle {
            let vertex = &mut vertices[index as usize];
            vertex.normal = (Vec3::from_array(vertex.normal) + normal).to_array();
        }
    }
    for vertex in vertices {
        vertex.normal = Vec3::from_array(vertex.normal)
            .normalize_or(Vec3::Y)
            .to_array();
    }
}
