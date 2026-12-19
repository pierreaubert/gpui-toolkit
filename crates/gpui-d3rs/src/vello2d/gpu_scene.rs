//! Replay a [`ChartScene`] into a `vello::Scene` for GPU rendering.

use crate::vello2d::{ChartCmd, ChartScene};
use vello::kurbo::Affine;

/// Encode `scene` into an existing `vello::Scene`, resetting it first so its
/// internal path/draw allocations are reused across frames.
pub fn encode_into_vello_scene(scene: &ChartScene, transform: Affine, out: &mut vello::Scene) {
    out.reset();
    for cmd in scene.commands() {
        match cmd {
            ChartCmd::Fill { path, fill, brush } => {
                out.fill(*fill, transform, brush, None, path);
            }
            ChartCmd::Stroke {
                path,
                stroke,
                brush,
            } => {
                out.stroke(stroke, transform, brush, None, path);
            }
            ChartCmd::Text { runs } => {
                for run in runs {
                    // Rotation composes with the logical→physical map; hint
                    // only axis-aligned runs (grid-fitting rotated outlines
                    // smears strokes across pixels).
                    let composed = transform * run.transform;
                    out.draw_glyphs(&run.font)
                        .font_size(run.size)
                        .transform(composed)
                        .hint(is_axis_aligned(composed))
                        .brush(&run.brush)
                        .draw(vello::peniko::Fill::NonZero, run.glyphs.iter().copied());
                }
            }
        }
    }
}

/// Build a fresh `vello::Scene` from the IR, with `transform` applied to
/// every draw call (used to map logical scene coordinates onto physical
/// pixels). Prefer [`encode_into_vello_scene`] in hot paths to reuse buffers.
pub fn to_vello_scene(scene: &ChartScene, transform: Affine) -> vello::Scene {
    let mut out = vello::Scene::new();
    encode_into_vello_scene(scene, transform, &mut out);
    out
}

/// Whether `transform` has no rotation or shear (scale + translate only).
fn is_axis_aligned(transform: Affine) -> bool {
    let coeffs = transform.as_coeffs();
    coeffs[1] == 0.0 && coeffs[2] == 0.0
}
