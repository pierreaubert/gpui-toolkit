//! Canonical colormap palettes for the mesh rendering pipeline.
//!
//! D7 (bugs-20251215.md): the CPU rasterizer fallback and the shader
//! sources drifted apart — viridis/plasma/inferno were 7th-degree
//! polynomial fits on the CPU while every shader copy (mesh WGSL/MSL,
//! 3D WGSL/MSL) and the gpu3d CPU stops use the matplotlib 10-anchor
//! palette. These tables are the single source of truth: the CPU
//! offscreen rasterizer samples them directly, and the drift guard in
//! `tests/colormap_palette_tests.rs` pins the shader literals and the
//! gpu3d stops to them. Edit a table and every consumer must move with
//! it, or the guard fails.

/// Viridis anchors — matplotlib's 10-sample palette (#440154 … #FDE725).
pub const VIRIDIS: [[f32; 3]; 10] = [
    [68.0, 1.0, 84.0],
    [72.0, 40.0, 120.0],
    [62.0, 74.0, 137.0],
    [49.0, 104.0, 142.0],
    [38.0, 131.0, 143.0],
    [31.0, 158.0, 137.0],
    [53.0, 183.0, 121.0],
    [110.0, 206.0, 88.0],
    [181.0, 222.0, 43.0],
    [253.0, 231.0, 37.0],
];

/// Plasma anchors — matplotlib's 10-sample palette (#0D0887 … #F0F921).
pub const PLASMA: [[f32; 3]; 10] = [
    [13.0, 8.0, 135.0],
    [70.0, 3.0, 159.0],
    [114.0, 1.0, 168.0],
    [156.0, 23.0, 158.0],
    [189.0, 55.0, 134.0],
    [216.0, 87.0, 107.0],
    [237.0, 121.0, 83.0],
    [251.0, 159.0, 58.0],
    [253.0, 202.0, 38.0],
    [240.0, 249.0, 33.0],
];

/// Inferno anchors — matplotlib's 10-sample palette (#000004 … #FCFFA4).
pub const INFERNO: [[f32; 3]; 10] = [
    [0.0, 0.0, 4.0],
    [27.0, 12.0, 65.0],
    [74.0, 12.0, 107.0],
    [120.0, 28.0, 109.0],
    [165.0, 44.0, 96.0],
    [207.0, 68.0, 70.0],
    [237.0, 105.0, 37.0],
    [251.0, 155.0, 6.0],
    [247.0, 209.0, 61.0],
    [252.0, 255.0, 164.0],
];

/// Piecewise-linear sample of a 10-anchor palette, mirroring the shader
/// `colormap` functions exactly: clamp `t` to [0, 1], map to the segment
/// space [0, 9], clamp the segment index to 8 so `anchors[index + 1]`
/// stays in bounds, and mix the two bounding anchors. Returns normalized
/// 0..1 RGB; callers quantize. A NaN `t` flows through to the caller's
/// saturating quantizer, matching the pre-D7 polynomial behavior.
pub fn sample_anchors(anchors: &[[f32; 3]; 10], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    let position = t * 9.0;
    let index = (position as usize).min(8);
    let frac = position - index as f32;
    std::array::from_fn(|axis| {
        let left = anchors[index][axis] / 255.0;
        let right = anchors[index + 1][axis] / 255.0;
        left * (1.0 - frac) + right * frac
    })
}