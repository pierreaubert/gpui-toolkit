//! D7 drift guard (bugs-20251215.md): the canonical colormap anchor tables
//! in `mesh::gpu::colormap` must stay in lockstep with every other copy of
//! the matplotlib 10-anchor palette — the mesh WGSL/MSL shader literals, the
//! 3D WGSL/MSL shader literals, and the gpu3d CPU stops. Edit one copy
//! without the others and this test fails.
//!
//! The shader sources are pulled in with `include_str!` so the guard runs
//! on every platform regardless of the `gpu-2d`/`gpu-metal` compile gates
//! (those gates exclude the modules from unit-test builds but never the
//! files from disk). The CPU sampling oracle itself lives in
//! `mesh::gpu::offscreen::tests::cpu_colormap_matches_canonical_anchor_palette`.

use d3rs::gpu3d::Colormap;
use d3rs::mesh::gpu::colormap::{INFERNO, PLASMA, VIRIDIS};

const MESH_WGSL_SRC: &str = include_str!("../src/mesh/gpu/shaders.rs");
const MESH_MSL_SRC: &str = include_str!("../src/mesh/gpu/shaders_metal.rs");
const MESH3D_SRC: &str = include_str!("../src/mesh/gpu/shaders3d.rs");

fn anchor_triples(anchors: &[[f32; 3]; 10]) -> Vec<String> {
    anchors
        .iter()
        .map(|anchor| format!("{:.1}, {:.1}, {:.1}", anchor[0], anchor[1], anchor[2]))
        .collect()
}

#[test]
fn shader_literals_match_the_canonical_anchor_tables() {
    for (map_name, anchors) in [
        ("viridis", &VIRIDIS),
        ("plasma", &PLASMA),
        ("inferno", &INFERNO),
    ] {
        for (source_name, source) in [
            ("mesh WGSL", MESH_WGSL_SRC),
            ("mesh MSL", MESH_MSL_SRC),
            ("3D WGSL+MSL", MESH3D_SRC),
        ] {
            for triple in anchor_triples(anchors) {
                assert!(
                    source.contains(&triple),
                    "{map_name} anchor [{triple}] missing from {source_name}"
                );
            }
        }
    }
}

#[test]
fn gpu3d_cpu_stops_match_the_canonical_anchor_tables() {
    for (map_name, map, anchors) in [
        ("viridis", Colormap::Viridis, VIRIDIS),
        ("plasma", Colormap::Plasma, PLASMA),
        ("inferno", Colormap::Inferno, INFERNO),
    ] {
        for (index, anchor) in anchors.iter().enumerate() {
            let t = index as f32 / 9.0;
            let (r, g, b) = map.color_at(t);
            assert!(
                (r * 255.0 - anchor[0]).abs() <= 0.51
                    && (g * 255.0 - anchor[1]).abs() <= 0.51
                    && (b * 255.0 - anchor[2]).abs() <= 0.51,
                "{map_name} stop {index}: color_at({t}) = ({r}, {g}, {b}) vs anchor {anchor:?}"
            );
        }
    }
}

#[test]
fn wgsl_and_msl_shaders_expose_uniform_custom_lut_bindings() {
    for (name, wgsl_src) in [("2D WGSL", MESH_WGSL_SRC), ("3D WGSL", MESH3D_SRC)] {
        assert!(
            wgsl_src.contains("texture_1d<f32>"),
            "{name} missing 1D LUT texture binding"
        );
        assert!(
            wgsl_src.contains("lut_sampler: sampler"),
            "{name} missing LUT sampler binding"
        );
        assert!(
            wgsl_src.contains("(safe_t * 255.0 + 0.5) / 256.0"),
            "{name} missing texel-center LUT UV mapping"
        );
        let sample_pos = wgsl_src
            .find("textureSample(lut_texture, lut_sampler")
            .expect("textureSample present");
        let discard_pos = wgsl_src.find("discard;").expect("discard present");
        assert!(
            sample_pos < discard_pos,
            "{name} must sample LUT in uniform control flow before discard"
        );
    }

    assert!(MESH_MSL_SRC.contains("const device float4* lut [[buffer(2)]]"));
    assert!(MESH_MSL_SRC.contains("sample_lut(lut, t)"));
    assert!(MESH3D_SRC.contains("const device float4* lut [[buffer(3)]]"));
    assert!(MESH3D_SRC.contains("sample_lut(lut, t)"));
}