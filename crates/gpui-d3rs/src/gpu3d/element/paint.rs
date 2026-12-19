use super::consts::ISOLINE_OCCLUSION_SAMPLE_PX;
use super::projected_depth_buffer::ProjectedDepthBuffer;
use crate::shape::contour_smoothing::StrokePoint;
use glam::Vec3;
use gpui::*;

/// Append a polyline segment into an existing `PathBuilder` so callers can
/// batch all segments sharing a stroke style into a single `window.paint_path`.
pub(super) fn push_stroke_segment(
    builder: &mut PathBuilder,
    segment: &[StrokePoint],
    bounds: Bounds<Pixels>,
) -> bool {
    if segment.len() < 2 {
        return false;
    }

    builder.move_to(Point {
        x: px(segment[0].x) + bounds.origin.x,
        y: px(segment[0].y) + bounds.origin.y,
    });
    for point in &segment[1..] {
        builder.line_to(Point {
            x: px(point.x) + bounds.origin.x,
            y: px(point.y) + bounds.origin.y,
        });
    }
    true
}

/// Sample `start..=end` against `depth_buffer` and append each visible run into
/// the caller-owned `builder`, reusing `visible_run` across segments to avoid
/// per-segment allocations and `paint_path` calls.
pub(super) fn push_depth_clipped_stroke_segment(
    builder: &mut PathBuilder,
    start: Vec3,
    end: Vec3,
    depth_buffer: &ProjectedDepthBuffer,
    bounds: Bounds<Pixels>,
    visible_run: &mut Vec<StrokePoint>,
) -> bool {
    let screen_length = (end - start).truncate().length();
    let steps = (screen_length / ISOLINE_OCCLUSION_SAMPLE_PX)
        .ceil()
        .max(1.0) as usize;
    visible_run.clear();
    let mut emitted = false;

    for step in 0..=steps {
        let t = step as f32 / steps as f32;
        let point = start.lerp(end, t);
        if depth_buffer.is_visible(point) {
            visible_run.push(StrokePoint::new(point.x, point.y));
        } else {
            if visible_run.len() >= 2 {
                emitted |= push_stroke_segment(builder, visible_run, bounds);
            }
            visible_run.clear();
        }
    }

    if visible_run.len() >= 2 {
        emitted |= push_stroke_segment(builder, visible_run, bounds);
    }
    emitted
}
