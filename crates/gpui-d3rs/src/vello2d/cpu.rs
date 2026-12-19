//! CPU replay of a [`ChartScene`] via `vello_cpu`'s sparse-strips rasterizer.
//!
//! Universal fallback (Metal renderer, missing wgpu hook) and the
//! deterministic QA oracle for GPU output. Output is premultiplied RGBA8,
//! matching what `gpu2d/element.rs` hands to `window.paint_image`.

use crate::vello2d::{ChartCmd, ChartScene};
use vello_cpu::Glyph as CpuGlyph;
use vello_cpu::peniko::Brush;
use vello_cpu::peniko::kurbo::Affine;
use vello_cpu::{PixmapMut, RenderContext, Resources};

/// Reusable `vello_cpu` rasterizer; recreates its context only on resize
/// while preserving glyph resources across resizes.
pub struct CpuRasterizer {
    ctx: RenderContext,
    resources: Resources,
    size: (u16, u16),
}

impl CpuRasterizer {
    pub fn new(width: u16, height: u16) -> Self {
        Self {
            ctx: RenderContext::new(width, height),
            resources: Resources::new(),
            size: (width, height),
        }
    }

    /// Rasterize `scene` directly into `out` (`width * height * 4` premultiplied
    /// RGBA8 bytes), reusing `out`'s existing heap allocation whenever possible.
    pub fn rasterize_into(
        &mut self,
        scene: &ChartScene,
        width: u16,
        height: u16,
        scale: f32,
        out: &mut Vec<u8>,
    ) {
        if self.size == (width, height) {
            self.ctx.reset();
        } else {
            self.ctx = RenderContext::new(width, height);
            self.size = (width, height);
        }
        // Map logical scene coordinates onto the physical pixmap. Set after
        // every reset/new: neither preserves a previous transform. Text runs
        // temporarily replace it with their composed anchor (restored
        // below), because the glyph builder's own transform only shapes
        // outlines in place — it does not move run offsets.
        let scene_scale = Affine::scale(f64::from(scale.max(0.01)));
        self.ctx.set_transform(scene_scale);
        for cmd in scene.commands() {
            match cmd {
                ChartCmd::Fill { path, brush, .. } => {
                    apply_paint(&mut self.ctx, brush);
                    self.ctx.fill_path(path);
                }
                ChartCmd::Stroke {
                    path,
                    stroke,
                    brush,
                } => {
                    apply_paint(&mut self.ctx, brush);
                    self.ctx.set_stroke(stroke.clone());
                    self.ctx.stroke_path(path);
                }
                ChartCmd::Text { runs } => {
                    for run in runs {
                        // Mirror `apply_paint`: image brushes warn and skip
                        // instead of painting with stale state.
                        if matches!(run.brush, Brush::Image(_)) {
                            log::warn!("vello2d: image brush unsupported on CPU backend, skipped");
                            continue;
                        }
                        apply_paint(&mut self.ctx, &run.brush);
                        // Compose the run anchor into the scene transform so
                        // rotation moves glyph offsets exactly like the GPU
                        // replay's `global × anchor`.
                        self.ctx.set_transform(scene_scale * run.transform);
                        if let Err(error) = self
                            .ctx
                            .glyph_run(&mut self.resources, &run.font)
                            .font_size(run.size)
                            .hint(is_axis_aligned(run.transform))
                            .fill_glyphs(run.glyphs.iter().map(|glyph| CpuGlyph {
                                id: glyph.id,
                                x: glyph.x,
                                y: glyph.y,
                            }))
                        {
                            log::warn!("vello2d: CPU glyph rendering failed: {error:?}");
                        }
                        self.ctx.set_transform(scene_scale);
                    }
                }
            }
        }
        self.ctx.flush();
        let byte_len = usize::from(width) * usize::from(height) * 4;
        out.clear();
        out.resize(byte_len, 0);
        if let Some(target) = PixmapMut::new(width, height, out.as_mut_slice()) {
            self.ctx.render(target, &mut self.resources);
        }
    }

    /// Rasterize `scene` at `width`x`height` physical pixels; returns
    /// premultiplied RGBA8 bytes (`width*4` row stride). Scene commands are
    /// encoded in logical coordinates, so `scale` (physical per logical
    /// pixel) must be applied or output renders at 1/scale size anchored
    /// into the top-left of the image. An empty scene yields cleared output.
    pub fn rasterize(
        &mut self,
        scene: &ChartScene,
        width: u16,
        height: u16,
        scale: f32,
    ) -> Vec<u8> {
        let mut out = Vec::with_capacity(usize::from(width) * usize::from(height) * 4);
        self.rasterize_into(scene, width, height, scale, &mut out);
        out
    }
}

fn apply_paint(ctx: &mut RenderContext, brush: &Brush) {
    match brush {
        Brush::Solid(color) => ctx.set_paint(*color),
        Brush::Gradient(gradient) => ctx.set_paint(gradient.clone()),
        // Charts never paint images; vello_cpu image paints are out of scope.
        Brush::Image(_) => log::warn!("vello2d: image brush unsupported on CPU backend, skipped"),
    }
}

/// Whether `transform` has no rotation or shear. The scene scale applied by
/// [`CpuRasterizer::rasterize`] is always axis-aligned, so checking the run
/// anchor alone decides hinting — mirroring the GPU replay.
fn is_axis_aligned(transform: Affine) -> bool {
    let coeffs = transform.as_coeffs();
    coeffs[1] == 0.0 && coeffs[2] == 0.0
}

#[cfg(test)]
mod tests {
    use super::CpuRasterizer;
    use crate::vello2d::ChartScene;
    use crate::vello2d::kurbo::Rect;
    use crate::vello2d::peniko::{Brush, Color};

    #[test]
    fn rasterize_into_reuses_buffer_and_matches_rasterize() {
        let mut scene = ChartScene::new();
        scene.fill_rect(
            Rect::new(2.0, 2.0, 10.0, 10.0),
            Brush::Solid(Color::from_rgb8(200, 100, 50)),
        );
        let mut rasterizer = CpuRasterizer::new(16, 16);
        let expected = rasterizer.rasterize(&scene, 16, 16, 1.0);
        let mut reused = Vec::with_capacity(16 * 16 * 4);
        let initial_ptr = reused.as_ptr();
        rasterizer.rasterize_into(&scene, 16, 16, 1.0, &mut reused);
        assert_eq!(reused, expected);
        assert_eq!(reused.as_ptr(), initial_ptr);

        // Second call with an empty scene clears the reused buffer cleanly.
        rasterizer.rasterize_into(&ChartScene::new(), 16, 16, 1.0, &mut reused);
        assert!(reused.iter().all(|&b| b == 0));
        assert_eq!(reused.as_ptr(), initial_ptr);
    }
}
