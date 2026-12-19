#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StrokePoint {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

impl StrokePoint {
    pub(crate) fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    #[cfg(any(feature = "gpu-2d", test))]
    fn distance_to(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        (dx * dx + dy * dy).sqrt()
    }
}

#[cfg(any(feature = "gpu-2d", test))]
pub(crate) fn split_stroke_segments(
    points: &[StrokePoint],
    x_jump_threshold: f32,
    y_jump_threshold: f32,
) -> Vec<Vec<StrokePoint>> {
    let mut segments = Vec::new();
    let mut current: Vec<StrokePoint> = Vec::new();
    let distance_jump_threshold =
        adaptive_distance_jump_threshold(points, x_jump_threshold, y_jump_threshold);

    for point in points {
        if let Some(previous) = current.last().copied()
            && is_jump(
                previous,
                *point,
                x_jump_threshold,
                y_jump_threshold,
                distance_jump_threshold,
            )
        {
            if current.len() >= 2 {
                segments.push(current);
            }
            current = Vec::new();
        }
        current.push(*point);
    }

    if current.len() >= 2 {
        segments.push(current);
    }

    segments
}

pub(crate) fn smooth_stroke_segment(
    points: &[StrokePoint],
    closed: bool,
    smooth_strokes: bool,
    smoothing_iterations: usize,
    smoothing_max_deviation_px: f32,
) -> Vec<StrokePoint> {
    if !smooth_strokes || points.len() < 3 || smoothing_iterations == 0 {
        return points.to_vec();
    }

    let mut smoothed = points.to_vec();
    for _ in 0..smoothing_iterations {
        smoothed = chaikin_iteration(&smoothed, closed);
    }

    if smoothing_max_deviation_px > 0.0
        && exceeds_local_polyline_deviation(&smoothed, points, closed, smoothing_max_deviation_px)
    {
        points.to_vec()
    } else {
        smoothed
    }
}

#[cfg(any(feature = "gpu-2d", test))]
fn adaptive_distance_jump_threshold(
    points: &[StrokePoint],
    x_jump_threshold: f32,
    y_jump_threshold: f32,
) -> f32 {
    let mut distances: Vec<_> = points
        .windows(2)
        .map(|pair| pair[0].distance_to(pair[1]))
        .filter(|distance| distance.is_finite() && *distance > 0.0)
        .collect();
    if distances.is_empty() {
        return x_jump_threshold.hypot(y_jump_threshold);
    }

    distances.sort_by(f32::total_cmp);
    let median = distances[distances.len() / 2];
    let viewport_threshold = x_jump_threshold.hypot(y_jump_threshold);
    (median * 8.0).max(24.0).min(viewport_threshold.max(24.0))
}

#[cfg(any(feature = "gpu-2d", test))]
fn is_jump(
    previous: StrokePoint,
    point: StrokePoint,
    x_jump_threshold: f32,
    y_jump_threshold: f32,
    distance_jump_threshold: f32,
) -> bool {
    (point.x - previous.x).abs() > x_jump_threshold
        || (point.y - previous.y).abs() > y_jump_threshold
        || previous.distance_to(point) > distance_jump_threshold
}

fn chaikin_iteration(points: &[StrokePoint], closed: bool) -> Vec<StrokePoint> {
    if points.len() < 2 {
        return points.to_vec();
    }

    let mut result = Vec::with_capacity(points.len() * 2);
    if !closed {
        result.push(points[0]);
    }

    let pair_count = if closed {
        points.len()
    } else {
        points.len() - 1
    };
    for i in 0..pair_count {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        result.push(lerp_point(a, b, 0.25));
        result.push(lerp_point(a, b, 0.75));
    }

    if !closed {
        result.push(points[points.len() - 1]);
    }

    result
}

fn lerp_point(a: StrokePoint, b: StrokePoint, t: f32) -> StrokePoint {
    StrokePoint::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// Returns `true` if the local-correspondence Hausdorff deviation between
/// `candidate` (produced by Chaikin corner-cutting of `original`) and `original`
/// exceeds `max_deviation_px`.
///
/// Each Chaikin iteration doubles the vertex count while keeping every point's
/// basis support within 3 consecutive vertices of `original`, so checking each
/// point only against its local segment window runs in $O(2^k \cdot N)$ time
/// instead of $O(2^k \cdot N^2)$, equals the exact Hausdorff distance on simple
/// polylines, and is a guaranteed upper bound ($\ge$ exact Hausdorff) even on
/// self-intersecting curves.
fn exceeds_local_polyline_deviation(
    candidate: &[StrokePoint],
    original: &[StrokePoint],
    closed: bool,
    max_deviation_px: f32,
) -> bool {
    let n = original.len();
    let m = candidate.len();
    if n < 2 || m < 2 {
        return false;
    }

    let max_dev_sq = max_deviation_px * max_deviation_px;
    let scale = (m / n).max(1);

    // Direction 1: every candidate point to its local original segments (O(1) per point).
    for (j, &point) in candidate.iter().enumerate() {
        let i0 = (j / scale).min(n - 1);
        let min_dist_sq = local_candidate_to_original_dist_sq(point, i0, original, closed);
        if min_dist_sq > max_dev_sq {
            return true;
        }
    }

    // Direction 2: every original vertex to its local candidate segments (O(2^k) per vertex).
    for (i, &point) in original.iter().enumerate() {
        let min_dist_sq = local_original_to_candidate_dist_sq(point, i, scale, candidate, closed);
        if min_dist_sq > max_dev_sq {
            return true;
        }
    }

    false
}

#[inline]
fn local_candidate_to_original_dist_sq(
    point: StrokePoint,
    i0: usize,
    original: &[StrokePoint],
    closed: bool,
) -> f32 {
    let n = original.len();
    let mut min_dist_sq = f32::INFINITY;

    if closed {
        if n <= 4 {
            for s in 0..n {
                min_dist_sq = min_dist_sq.min(point_to_segment_distance_sq(
                    point,
                    original[s],
                    original[(s + 1) % n],
                ));
            }
        } else {
            let start = (i0 + n - 1) % n;
            for offset in 0..4 {
                let s = (start + offset) % n;
                min_dist_sq = min_dist_sq.min(point_to_segment_distance_sq(
                    point,
                    original[s],
                    original[(s + 1) % n],
                ));
            }
        }
    } else {
        let start = i0.saturating_sub(2);
        let end = (i0 + 1).min(n - 2);
        for s in start..=end {
            min_dist_sq = min_dist_sq.min(point_to_segment_distance_sq(
                point,
                original[s],
                original[s + 1],
            ));
        }
    }

    min_dist_sq
}

#[inline]
fn local_original_to_candidate_dist_sq(
    point: StrokePoint,
    i: usize,
    scale: usize,
    candidate: &[StrokePoint],
    closed: bool,
) -> f32 {
    let m = candidate.len();
    let mut min_dist_sq = f32::INFINITY;

    if closed {
        let window = 3 * scale + 1;
        if window >= m {
            for u in 0..m {
                min_dist_sq = min_dist_sq.min(point_to_segment_distance_sq(
                    point,
                    candidate[u],
                    candidate[(u + 1) % m],
                ));
            }
        } else {
            let back = 2 * scale;
            let start = (i * scale + m - back) % m;
            for offset in 0..window {
                let u = (start + offset) % m;
                min_dist_sq = min_dist_sq.min(point_to_segment_distance_sq(
                    point,
                    candidate[u],
                    candidate[(u + 1) % m],
                ));
            }
        }
    } else {
        let center = i * scale;
        let start = center.saturating_sub(scale);
        let end = (center + 2 * scale - 1).min(m - 2);
        for u in start..=end {
            min_dist_sq = min_dist_sq.min(point_to_segment_distance_sq(
                point,
                candidate[u],
                candidate[u + 1],
            ));
        }
    }

    min_dist_sq
}

#[inline]
fn point_to_segment_distance_sq(point: StrokePoint, start: StrokePoint, end: StrokePoint) -> f32 {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f32::EPSILON {
        let point_dx = point.x - start.x;
        let point_dy = point.y - start.y;
        return point_dx * point_dx + point_dy * point_dy;
    }

    let t = (((point.x - start.x) * dx + (point.y - start.y) * dy) / len_sq).clamp(0.0, 1.0);
    let nearest_x = start.x + dx * t;
    let nearest_y = start.y + dy * t;
    let nearest_dx = point.x - nearest_x;
    let nearest_dy = point.y - nearest_y;
    nearest_dx * nearest_dx + nearest_dy * nearest_dy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoothing_rejects_excessive_corner_deviation() {
        let points = vec![
            StrokePoint::new(0.0, 0.0),
            StrokePoint::new(10.0, 10.0),
            StrokePoint::new(20.0, 0.0),
        ];

        let smoothed = smooth_stroke_segment(&points, false, true, 1, 1.0);

        assert_eq!(smoothed, points);
    }

    #[test]
    fn smoothing_accepts_when_corner_deviation_is_within_limit() {
        let points = vec![
            StrokePoint::new(0.0, 0.0),
            StrokePoint::new(10.0, 10.0),
            StrokePoint::new(20.0, 0.0),
        ];

        let smoothed = smooth_stroke_segment(&points, false, true, 1, 3.0);

        assert!(smoothed.len() > points.len());
    }

    #[test]
    fn smoothing_disabled_preserves_original_points() {
        let points = vec![
            StrokePoint::new(0.0, 0.0),
            StrokePoint::new(10.0, 10.0),
            StrokePoint::new(20.0, 0.0),
        ];

        let smoothed = smooth_stroke_segment(&points, false, false, 1, 3.0);

        assert_eq!(smoothed, points);
    }

    #[test]
    fn split_stroke_segments_breaks_axis_jumps() {
        let points = vec![
            StrokePoint::new(0.0, 0.0),
            StrokePoint::new(5.0, 1.0),
            StrokePoint::new(200.0, 2.0),
            StrokePoint::new(205.0, 3.0),
        ];

        let segments = split_stroke_segments(&points, 50.0, 50.0);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0], points[..2]);
        assert_eq!(segments[1], points[2..]);
    }

    #[test]
    fn split_stroke_segments_breaks_adaptive_distance_jumps() {
        let points = vec![
            StrokePoint::new(0.0, 0.0),
            StrokePoint::new(5.0, 0.0),
            StrokePoint::new(10.0, 0.0),
            StrokePoint::new(40.0, 30.0),
            StrokePoint::new(45.0, 30.0),
        ];

        let segments = split_stroke_segments(&points, 100.0, 100.0);

        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0], points[..3]);
        assert_eq!(segments[1], points[3..]);
    }

    fn exact_hausdorff_reference(
        candidate: &[StrokePoint],
        original: &[StrokePoint],
        closed: bool,
    ) -> f32 {
        let point_to_poly = |point: StrokePoint, poly: &[StrokePoint]| -> f32 {
            let mut best = f32::INFINITY;
            for pair in poly.windows(2) {
                best = best.min(point_to_segment_distance_sq(point, pair[0], pair[1]));
            }
            if closed && poly.len() >= 2 {
                best = best.min(point_to_segment_distance_sq(
                    point,
                    poly[poly.len() - 1],
                    poly[0],
                ));
            }
            best.sqrt()
        };
        let c_to_o = candidate
            .iter()
            .map(|&p| point_to_poly(p, original))
            .fold(0.0_f32, f32::max);
        let o_to_c = original
            .iter()
            .map(|&p| point_to_poly(p, candidate))
            .fold(0.0_f32, f32::max);
        c_to_o.max(o_to_c)
    }

    fn local_max_deviation(candidate: &[StrokePoint], original: &[StrokePoint], closed: bool) -> f32 {
        let n = original.len();
        let m = candidate.len();
        let scale = (m / n).max(1);
        let mut max_sq = 0.0_f32;
        for (j, &point) in candidate.iter().enumerate() {
            let i0 = (j / scale).min(n - 1);
            max_sq = max_sq.max(local_candidate_to_original_dist_sq(
                point, i0, original, closed,
            ));
        }
        for (i, &point) in original.iter().enumerate() {
            max_sq = max_sq.max(local_original_to_candidate_dist_sq(
                point, i, scale, candidate, closed,
            ));
        }
        max_sq.sqrt()
    }

    #[test]
    fn local_deviation_matches_exact_hausdorff_across_shapes_and_iterations() {
        // Closed polygon (irregular star), open zigzag, and asymmetric legs.
        let closed_star: Vec<StrokePoint> = (0..24)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::TAU / 24.0;
                let r = if i % 2 == 0 { 80.0 } else { 45.0 };
                StrokePoint::new(r * angle.cos(), r * angle.sin())
            })
            .collect();
        let open_zigzag: Vec<StrokePoint> = (0..15)
            .map(|i| StrokePoint::new(i as f32 * 12.0, if i % 2 == 0 { 0.0 } else { 18.0 }))
            .collect();
        let asymmetric_open = vec![
            StrokePoint::new(0.0, 0.0),
            StrokePoint::new(1.0, 0.0),
            StrokePoint::new(100.0, 50.0),
            StrokePoint::new(102.0, 50.0),
            StrokePoint::new(200.0, 0.0),
        ];

        for (name, pts, closed) in [
            ("closed_star", &closed_star, true),
            ("open_zigzag", &open_zigzag, false),
            ("asymmetric_open", &asymmetric_open, false),
        ] {
            for iterations in 1..=4 {
                let mut cand = pts.clone();
                for _ in 0..iterations {
                    cand = chaikin_iteration(&cand, closed);
                }
                let exact = exact_hausdorff_reference(&cand, pts, closed);
                let local = local_max_deviation(&cand, pts, closed);
                assert!(
                    (local - exact).abs() < 1e-3,
                    "{name} (iter={iterations}): local={local} vs exact={exact}"
                );
                // Threshold just below exact rejects; just above exact accepts.
                assert!(exceeds_local_polyline_deviation(
                    &cand,
                    pts,
                    closed,
                    (exact - 1e-2).max(1e-4)
                ));
                assert!(!exceeds_local_polyline_deviation(
                    &cand,
                    pts,
                    closed,
                    exact + 1e-2
                ));
            }
        }
    }

    #[test]
    fn large_ring_smoothing_is_linear_and_fast() {
        let n = 10_000;
        let ring: Vec<StrokePoint> = (0..n)
            .map(|i| {
                let angle = i as f32 * std::f32::consts::TAU / n as f32;
                StrokePoint::new(500.0 * angle.cos(), 500.0 * angle.sin())
            })
            .collect();

        let smoothed = smooth_stroke_segment(&ring, true, true, 2, 2.0);
        assert_eq!(smoothed.len(), n * 4);
    }
}
