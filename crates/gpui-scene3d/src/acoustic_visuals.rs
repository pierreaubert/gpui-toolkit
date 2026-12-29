//! `RadiationBalloon3D`, instanced oscillating intensity glyphs, and 2D GPU LIC (Layer B9).

// Rust guideline compliant 2026-10-09

use gpui_mesh::{DataSet, Field};

/// Instanced arrow/cone glyph shader supporting oscillating complex intensity vectors $\operatorname{Re}(\mathbf{I} e^{-j\phi})$.
pub const GLYPH_WGSL: &str = r"
struct GlyphUniforms {
    view_proj: mat4x4<f32>,
    phase_rad: f32,
    scale: f32,
    _pad0: vec2<f32>,
};

struct GlyphInstance {
    @location(1) origin: vec3<f32>,
    @location(2) vec_re: vec3<f32>,
    @location(3) vec_im: vec3<f32>,
    @location(4) color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> uniforms: GlyphUniforms;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_glyph(@location(0) unit_pos: vec3<f32>, inst: GlyphInstance) -> VertexOutput {
    let dir_inst = inst.vec_re * cos(uniforms.phase_rad) + inst.vec_im * sin(uniforms.phase_rad);
    let len = length(dir_inst);
    var axis = vec3<f32>(0.0, 0.0, 1.0);
    if (len > 1e-12) {
        axis = dir_inst / len;
    }
    var ref_up = vec3<f32>(0.0, 1.0, 0.0);
    if (abs(dot(axis, ref_up)) > 0.9) {
        ref_up = vec3<f32>(1.0, 0.0, 0.0);
    }
    let tangent = normalize(cross(ref_up, axis));
    let bitangent = cross(axis, tangent);
    let world_offset = tangent * (unit_pos.x * uniforms.scale * len)
        + bitangent * (unit_pos.y * uniforms.scale * len)
        + axis * (unit_pos.z * uniforms.scale * len);
    var out: VertexOutput;
    out.clip_position = uniforms.view_proj * vec4<f32>(inst.origin + world_offset, 1.0);
    out.color = inst.color;
    return out;
}

@fragment
fn fs_glyph(input: VertexOutput) -> @location(0) vec4<f32> {
    return input.color;
}
";

/// 2D GPU Line Integral Convolution (LIC) compute shader for vector-field cut planes.
pub const LIC_WGSL: &str = r"
struct LicUniforms {
    width: u32,
    height: u32,
    steps: u32,
    step_size: f32,
};

@group(0) @binding(0) var<uniform> params: LicUniforms;
@group(0) @binding(1) var<storage, read> vel_field: array<vec2<f32>>;
@group(0) @binding(2) var<storage, read> noise_tex: array<f32>;
@group(0) @binding(3) var<storage, read_write> out_lic: array<f32>;

fn sample_noise(p: vec2<f32>) -> f32 {
    let x = clamp(u32(p.x), 0u, params.width - 1u);
    let y = clamp(u32(p.y), 0u, params.height - 1u);
    return noise_tex[y * params.width + x];
}

fn sample_vel(p: vec2<f32>) -> vec2<f32> {
    let x = clamp(u32(p.x), 0u, params.width - 1u);
    let y = clamp(u32(p.y), 0u, params.height - 1u);
    return vel_field[y * params.width + x];
}

@compute @workgroup_size(8, 8)
fn cs_lic_2d(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.width || gid.y >= params.height) {
        return;
    }
    var acc = sample_noise(vec2<f32>(f32(gid.x), f32(gid.y)));
    var count = 1.0;
    for (var dir_sign: i32 = -1; dir_sign <= 1; dir_sign = dir_sign + 2) {
        var pos = vec2<f32>(f32(gid.x) + 0.5, f32(gid.y) + 0.5);
        for (var s: u32 = 0u; s < params.steps; s = s + 1u) {
            let v = sample_vel(pos);
            let n = length(v);
            if (n < 1e-12) {
                break;
            }
            pos = pos + (v / n) * (f32(dir_sign) * params.step_size);
            if (pos.x < 0.0 || pos.y < 0.0 || pos.x >= f32(params.width) || pos.y >= f32(params.height)) {
                break;
            }
            acc = acc + sample_noise(pos);
            count = count + 1.0;
        }
    }
    out_lic[gid.y * params.width + gid.x] = acc / count;
}
";

/// GPU Radiation Balloon shader sampling a `[n_angles, n_freqs]` `R32Float` storage/lookup texture.
///
/// Updates vertex radius and colour directly on the GPU when scrubbing frequency or phase
/// without rebuilding or re-uploading mesh buffers.
pub const BALLOON_WGSL: &str = r"
struct BalloonUniforms {
    view_proj: mat4x4<f32>,
    center: vec3<f32>,
    freq_pos: f32,
    min_radius: f32,
    max_radius: f32,
    floor_db: f32,
    dynamic_span_db: f32,
    scalar_min: f32,
    scalar_max: f32,
    n_angles: u32,
    n_freqs: u32,
};

@group(0) @binding(0) var<uniform> params: BalloonUniforms;
@group(0) @binding(1) var spl_table: texture_2d<f32>;
@group(0) @binding(2) var lut_texture: texture_1d<f32>;
@group(0) @binding(3) var lut_sampler: sampler;

struct BalloonVertexInput {
    @location(0) unit_dir: vec3<f32>,
    @location(1) angle_idx: u32,
};

struct BalloonVertexOut {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) spl_db: f32,
};

@vertex
fn vs_balloon(input: BalloonVertexInput) -> BalloonVertexOut {
    let f_max = max(i32(params.n_freqs) - 1, 0);
    let f0 = clamp(i32(floor(params.freq_pos)), 0, f_max);
    let f1 = min(f0 + 1, f_max);
    let frac = clamp(params.freq_pos - f32(f0), 0.0, 1.0);
    let ax = clamp(i32(input.angle_idx), 0, max(i32(params.n_angles) - 1, 0));
    let spl0 = textureLoad(spl_table, vec2<i32>(ax, f0), 0).x;
    let spl1 = textureLoad(spl_table, vec2<i32>(ax, f1), 0).x;
    let spl = mix(spl0, spl1, frac);
    let span = max(params.dynamic_span_db, 1.0);
    let norm = clamp((spl - params.floor_db) / span, 0.0, 1.0);
    let r = params.min_radius + norm * (params.max_radius - params.min_radius);
    let pos = params.center + input.unit_dir * r;
    var out: BalloonVertexOut;
    out.clip_position = params.view_proj * vec4<f32>(pos, 1.0);
    out.normal = input.unit_dir;
    out.spl_db = spl;
    return out;
}

@fragment
fn fs_balloon(input: BalloonVertexOut) -> @location(0) vec4<f32> {
    let range = max(params.scalar_max - params.scalar_min, 1e-6);
    let t = clamp((input.spl_db - params.scalar_min) / range, 0.0, 1.0);
    let colour = textureSample(lut_texture, lut_sampler, t);
    let light_dir = normalize(vec3<f32>(-0.4, 0.7, 0.6));
    let sq = dot(input.normal, input.normal);
    var diffuse = 0.0;
    if (sq > 0.0) {
        diffuse = clamp(abs(dot(input.normal, light_dir)) / sqrt(sq), 0.0, 1.0);
    }
    return vec4<f32>(colour.rgb * (0.35 + 0.65 * diffuse), colour.a);
}
";

/// 3D Radiation Balloon surface builder mapping `(theta, phi)` directivity SPL/phase into 3D mesh geometry.
#[derive(Debug, Clone, PartialEq)]
pub struct RadiationBalloon3D {
    /// Center position of the radiation balloon in world coordinates [m].
    pub center: [f64; 3],
    /// Minimum dynamic floor in dB mapped to radius `min_radius_m`.
    pub floor_db: f64,
    /// Dynamic range span in dB mapped to `[min_radius_m, max_radius_m]`.
    pub dynamic_range_db: f64,
    /// Minimum balloon radius [m].
    pub min_radius_m: f64,
    /// Maximum balloon radius [m].
    pub max_radius_m: f64,
}

impl Default for RadiationBalloon3D {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0, 0.0],
            floor_db: 40.0,
            dynamic_range_db: 40.0,
            min_radius_m: 0.05,
            max_radius_m: 0.65,
        }
    }
}

impl RadiationBalloon3D {
    /// Build a 3D [`DataSet`] sphere whose vertex radii represent directional SPL in dB.
    ///
    /// `spl_grid` is indexed `[theta_idx * phi_angles.len() + phi_idx]`, where `theta` runs
    /// from `0..=pi` (polar) and `phi` runs over `0..2*pi` (azimuthal).
    #[must_use]
    pub fn build_dataset(&self, theta_rad: &[f64], phi_rad: &[f64], spl_db: &[f64]) -> DataSet {
        let nt = theta_rad.len();
        let np = phi_rad.len();
        let Some(total_verts) = nt.checked_mul(np) else {
            return DataSet::surface("radiation-balloon", Vec::new(), &[]);
        };
        if nt < 2
            || np < 3
            || spl_db.len() != total_verts
            || u32::try_from(total_verts).is_err()
        {
            return DataSet::surface("radiation-balloon", Vec::new(), &[]);
        }

        let peak = spl_db.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let floor = peak - self.dynamic_range_db.max(1.0);
        let span = self.dynamic_range_db.max(1.0);

        let mut positions = Vec::with_capacity(total_verts);
        let mut values = Vec::with_capacity(total_verts);
        for (ti, &theta) in theta_rad.iter().enumerate() {
            let (st, ct) = theta.sin_cos();
            for (pi, &phi) in phi_rad.iter().enumerate() {
                let (sp, cp) = phi.sin_cos();
                let spl = spl_db[ti * np + pi];
                let norm = ((spl - floor) / span).clamp(0.0, 1.0);
                let r = self.min_radius_m + norm * (self.max_radius_m - self.min_radius_m);
                positions.push([
                    self.center[0] + r * st * cp,
                    self.center[1] + r * st * sp,
                    self.center[2] + r * ct,
                ]);
                values.push(spl);
            }
        }

        let tri_cap = (nt - 1)
            .checked_mul(np)
            .and_then(|n| n.checked_mul(2))
            .unwrap_or(0);
        let mut tris = Vec::with_capacity(tri_cap);
        for ti in 0..(nt - 1) {
            for pi in 0..np {
                let pi_next = (pi + 1) % np;
                let (Ok(a), Ok(b), Ok(c), Ok(d)) = (
                    u32::try_from(ti * np + pi),
                    u32::try_from(ti * np + pi_next),
                    u32::try_from((ti + 1) * np + pi_next),
                    u32::try_from((ti + 1) * np + pi),
                ) else {
                    return DataSet::surface("radiation-balloon", Vec::new(), &[]);
                };
                tris.push([a, b, c]);
                tris.push([a, c, d]);
            }
        }

        DataSet::surface("radiation-balloon", positions, &tris)
            .with_field(Field::scalar("SPL", values))
    }
}

/// CPU/software Line Integral Convolution parity routine matching [`LIC_WGSL`].
#[must_use]
pub fn compute_lic_2d(
    width: usize,
    height: usize,
    vel_xy: &[[f32; 2]],
    steps: usize,
    step_size: f32,
) -> Vec<f32> {
    if width == 0 || height == 0 || vel_xy.len() != width * height {
        return Vec::new();
    }
    // Deterministic hash noise matching shader pseudo-random grain.
    let noise: Vec<f32> = (0..width * height)
        .map(|idx| {
            let mut x = (idx as u32).wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
            x = ((x >> ((x >> 28).wrapping_add(4))) ^ x).wrapping_mul(277_803_737);
            x ^= x >> 22;
            (x as f32) / (u32::MAX as f32)
        })
        .collect();

    let sample_noise = |px: f32, py: f32| -> f32 {
        let x = (px as usize).min(width - 1);
        let y = (py as usize).min(height - 1);
        noise[y * width + x]
    };
    let sample_vel = |px: f32, py: f32| -> [f32; 2] {
        let x = (px as usize).min(width - 1);
        let y = (py as usize).min(height - 1);
        vel_xy[y * width + x]
    };

    let mut out = vec![0.0_f32; width * height];
    for gy in 0..height {
        for gx in 0..width {
            let mut acc = noise[gy * width + gx];
            let mut count = 1.0_f32;
            for dir_sign in [-1.0_f32, 1.0_f32] {
                let mut px = gx as f32 + 0.5;
                let mut py = gy as f32 + 0.5;
                for _ in 0..steps {
                    let v = sample_vel(px, py);
                    let n = v[0].hypot(v[1]);
                    if n < 1.0e-12 {
                        break;
                    }
                    px += (v[0] / n) * dir_sign * step_size;
                    py += (v[1] / n) * dir_sign * step_size;
                    if px < 0.0 || py < 0.0 || px >= width as f32 || py >= height as f32 {
                        break;
                    }
                    acc += sample_noise(px, py);
                    count += 1.0;
                }
            }
            out[gy * width + gx] = acc / count;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn radiation_balloon_and_lic_produce_valid_outputs() {
        let thetas: Vec<f64> = (0..=8)
            .map(|i| f64::from(i) * std::f64::consts::PI / 8.0)
            .collect();
        let phis: Vec<f64> = (0..16)
            .map(|i| f64::from(i) * std::f64::consts::TAU / 16.0)
            .collect();
        let spl: Vec<f64> = thetas
            .iter()
            .flat_map(|&t| phis.iter().map(move |_| 80.0 + 10.0 * t.cos()))
            .collect();
        let ds = RadiationBalloon3D::default().build_dataset(&thetas, &phis, &spl);
        assert!(ds.cell_count() > 0);
        ds.validate().unwrap();

        let lic = compute_lic_2d(16, 16, &vec![[1.0, 0.25]; 256], 6, 1.0);
        assert_eq!(lic.len(), 256);
        assert!(lic.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)));
    }

    #[cfg(all(feature = "gpu", not(target_family = "wasm")))]
    #[test]
    fn glyph_and_lic_wgsl_compile_on_real_wgpu_device() {
        let instance = wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default())).ok()
        else {
            return;
        };
        let (device, _) = pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        for (label, src) in [("glyph", GLYPH_WGSL), ("lic", LIC_WGSL)] {
            let _ = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(src.into()),
            });
        }
    }
}
