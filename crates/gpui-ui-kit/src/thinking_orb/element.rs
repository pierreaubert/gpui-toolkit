//! Custom GPUI element painting one resolved orb frame through the
//! `d3rs::vello2d` layer (vello-on-wgpu zero-copy custom draw, with an
//! automatic `vello_cpu` fallback). Modeled on
//! `gpui_audio_kit::spectrum::SpectrumElement`.

use super::engine::OrbFrame;
use d3rs::vello2d::kurbo::{BezPath, Circle, PathEl, Shape as _, Stroke};
use d3rs::vello2d::peniko::{Brush, Color};
use d3rs::vello2d::{ChartScene, VelloScenePainter};
use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement, LayoutId,
    Pixels, Rgba, Style, Window, size,
};
use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;

#[inline]
fn ink_rgba(white: f64, a: Option<f64>, dark: bool) -> [f32; 4] {
    let white = if dark { 1.0 - white } else { white };
    let gray = white.clamp(0.0, 1.0) as f32;
    let alpha = a.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    [gray, gray, gray, alpha]
}

#[inline]
fn tint_rgba(tint: Rgba, white: f64, a: Option<f64>, dark: bool) -> [f32; 4] {
    let strength = (1.0 - white).clamp(0.0, 1.0) as f32;
    let background = if dark { 0.0 } else { 1.0 };
    let mix = |component: f32| background + (component - background) * strength;
    let alpha = tint.a * a.unwrap_or(1.0).clamp(0.0, 1.0) as f32;
    [mix(tint.r), mix(tint.g), mix(tint.b), alpha]
}

/// Tint preset ink while retaining its light/dark depth fade and alpha.
///
/// `white` is an ink value (`0` = darkest ink, i.e. the near/large dots), so
/// tint strength is the ink amount `1 - white`: near/large dots render
/// near-full tint and far/small dots fade toward the theme background,
/// mirroring [`ink_brush`].
#[cfg_attr(not(test), allow(dead_code))]
fn tint_brush(tint: Rgba, white: f64, a: Option<f64>, dark: bool) -> Brush {
    Brush::Solid(Color::new(tint_rgba(tint, white, a, dark)))
}

#[inline]
fn rgba_key(rgba: [f32; 4]) -> [u32; 4] {
    [
        rgba[0].to_bits(),
        rgba[1].to_bits(),
        rgba[2].to_bits(),
        rgba[3].to_bits(),
    ]
}

/// Vello-painted element for a single finished [`OrbFrame`], laid out as a
/// fixed `size` × `size` square. Engine coordinates remain local to that
/// square: both Vello backends rasterize an element-local scene.
pub struct ThinkingOrbElement {
    id: ElementId,
    source_location: &'static Location<'static>,
    frame: OrbFrame,
    size: Pixels,
    dark: bool,
    dot_color: Option<Rgba>,
    dot_scale: f64,
    painter: VelloScenePainter,
}

impl ThinkingOrbElement {
    #[track_caller]
    pub fn new(
        id: ElementId,
        frame: OrbFrame,
        size: Pixels,
        dark: bool,
        dot_color: Option<Rgba>,
        dot_scale: f64,
    ) -> Self {
        Self {
            id,
            source_location: Location::caller(),
            frame,
            size,
            dark,
            dot_color,
            dot_scale,
            painter: VelloScenePainter::new(),
        }
    }
}

thread_local! {
    /// Reusable scratch `Vec<PathEl>` for accumulating batched line/dot path
    /// commands before committing each batch to `ChartScene`, eliminating
    /// incremental `BezPath::new()` growth allocations on 60fps animation frames.
    static ORB_PATH_SCRATCH: RefCell<Vec<PathEl>> = RefCell::new(Vec::with_capacity(64));
}

fn scene_for_frame(
    frame: &OrbFrame,
    dark: bool,
    dot_color: Option<Rgba>,
    dot_scale: f64,
) -> ChartScene {
    let mut scene = ChartScene::new();
    ORB_PATH_SCRATCH.with(|scratch_cell| {
        let mut scratch = scratch_cell.borrow_mut();

        // Lines first: batch consecutive segments with identical stroke width & brush.
        let mut active_line_style: Option<(u64, [u32; 4], f64, [f32; 4])> = None;
        scratch.clear();
        for line in &frame.lines {
            let rgba = ink_rgba(line.white, line.a, dark);
            let style_key = (line.w.to_bits(), rgba_key(rgba));
            if let Some((prev_w_bits, prev_rgba_bits, prev_w, prev_rgba)) = active_line_style
                && (prev_w_bits, prev_rgba_bits) != style_key
                && !scratch.is_empty()
            {
                let path = BezPath::from_vec(scratch.clone());
                scene.stroke_path(
                    path,
                    Stroke::new(prev_w),
                    Brush::Solid(Color::new(prev_rgba)),
                );
                scratch.clear();
            }
            active_line_style = Some((style_key.0, style_key.1, line.w, rgba));
            scratch.push(PathEl::MoveTo((line.x1, line.y1).into()));
            scratch.push(PathEl::LineTo((line.x2, line.y2).into()));
        }
        if let Some((_, _, w, rgba)) = active_line_style
            && !scratch.is_empty()
        {
            let path = BezPath::from_vec(scratch.clone());
            scene.stroke_path(path, Stroke::new(w), Brush::Solid(Color::new(rgba)));
            scratch.clear();
        }

        // Z-sorted (far→near) dots: batch consecutive circles with identical solid brush.
        let mut active_dot_brush: Option<([u32; 4], [f32; 4])> = None;
        for dot in &frame.dots {
            let radius = dot.r * dot_scale;
            if radius <= 0.0 {
                continue;
            }
            let rgba = dot_color.map_or_else(
                || ink_rgba(dot.white, dot.a, dark),
                |color| tint_rgba(color, dot.white, dot.a, dark),
            );
            let key = rgba_key(rgba);
            if let Some((prev_key, prev_rgba)) = active_dot_brush
                && prev_key != key
                && !scratch.is_empty()
            {
                let path = BezPath::from_vec(scratch.clone());
                scene.fill_path(path, Brush::Solid(Color::new(prev_rgba)));
                scratch.clear();
            }
            active_dot_brush = Some((key, rgba));
            scratch.extend(Circle::new((dot.x, dot.y), radius).path_elements(0.1));
        }
        if let Some((_, rgba)) = active_dot_brush
            && !scratch.is_empty()
        {
            let path = BezPath::from_vec(scratch.clone());
            scene.fill_path(path, Brush::Solid(Color::new(rgba)));
            scratch.clear();
        }
    });
    scene
}

impl IntoElement for ThinkingOrbElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for ThinkingOrbElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static Location<'static>> {
        Some(self.source_location)
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = window.request_layout(
            Style {
                size: size(self.size.into(), self.size.into()),
                ..Default::default()
            },
            [],
            cx,
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let scene = scene_for_frame(&self.frame, self.dark, self.dot_color, self.dot_scale);
        if let Some(id) = id {
            // Retain the painter in GPUI element state across reconstructions
            // (so WGPU custom-draw registrations and CPU rasterizers survive
            // frames) while submitting the owned `ChartScene` via `paint_owned`
            // to avoid the WGPU borrow-clone.
            let retained = window.with_element_state::<Rc<RefCell<VelloScenePainter>>, _>(
                id,
                |state, _window| {
                    let state =
                        state.unwrap_or_else(|| Rc::new(RefCell::new(VelloScenePainter::new())));
                    (Rc::clone(&state), state)
                },
            );
            retained.borrow_mut().paint_owned(scene, bounds, window);
        } else {
            self.painter.paint_owned(scene, bounds, window);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thinking_orb::engine;
    use crate::thinking_orb::presets::{OrbSize, OrbState, resolve_preset};
    use d3rs::vello2d::CpuRasterizer;
    use gpui::Rgba;

    fn solid_rgba(brush: &Brush) -> [f32; 4] {
        match brush {
            Brush::Solid(color) => color.components,
            _ => panic!("orb dots must paint as solid brushes"),
        }
    }

    #[test]
    fn tint_keeps_near_and_far_dots_visible_on_both_themes() {
        let tint = Rgba {
            r: 0.4,
            g: 0.6,
            b: 1.0,
            a: 1.0,
        };
        for dark in [false, true] {
            let background = if dark { 0.0 } else { 1.0 };
            // Near/large dots (`white` ≈ 0, darkest ink) render near-full
            // tint so they stay visible on the theme background.
            let near = solid_rgba(&tint_brush(tint, 0.0, None, dark));
            assert!(
                (near[0] - tint.r).abs() < 0.01
                    && (near[1] - tint.g).abs() < 0.01
                    && (near[2] - tint.b).abs() < 0.01,
                "near dots must show the tint (dark={dark}): {near:?}"
            );
            // Far/small dots (`white` ≈ 1) fade toward the theme background.
            let far = solid_rgba(&tint_brush(tint, 1.0, None, dark));
            assert!(
                (far[0] - background).abs() < 0.01
                    && (far[1] - background).abs() < 0.01
                    && (far[2] - background).abs() < 0.01,
                "far dots must fade to the background (dark={dark}): {far:?}"
            );
            // Depth ordering is monotonic: nearer ink is always more tinted.
            let mid = solid_rgba(&tint_brush(tint, 0.5, None, dark));
            let dist =
                |c: [f32; 4]| (c[0] - tint.r).abs() + (c[1] - tint.g).abs() + (c[2] - tint.b).abs();
            assert!(
                dist(near) <= dist(mid) && dist(mid) <= dist(far),
                "tint strength must follow ink depth (dark={dark})"
            );
        }
    }

    #[test]
    fn cpu_scene_has_coverage_at_its_local_raster_origin() {
        let resolved = resolve_preset(OrbState::Working, OrbSize::Px64);
        let frame = engine::frame(resolved.mode, 96.0, 0.0, &resolved.opts);
        let scene = scene_for_frame(&frame, true, None, 1.0);

        let pixels = CpuRasterizer::new(96, 96).rasterize(&scene, 96, 96, 1.0);
        assert!(
            pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0),
            "local orb geometry must cover the CPU fallback raster"
        );
    }
}
