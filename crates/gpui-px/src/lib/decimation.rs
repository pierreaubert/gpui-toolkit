//! Big-data downsampling for high-cardinality 1D and 2D series.
//!
//! Interactive line and scatter frames encode one GPU mark per datum. Past
//! ~10k points the per-frame geometry dominates frame time while adding no
//! visible detail on typical viewports, so render paths decimate to a fixed
//! point budget before encoding geometry:
//!
//! - [`lttb_indices`] — Largest-Triangle-Three-Buckets downsampling for
//!   ordered line data. Preserves visual shape (peaks, valleys, slopes).
//! - [`grid_bin_2d_indices`] — 2D sub-pixel bin grid deduplication for
//!   unordered 2D scatter point clouds, preserving full X/Y spatial structure.
//! - [`min_max_indices`] — per-bucket min/max decimation for 1D vertical
//!   envelopes.
//! - [`decimate_line_points`] / [`decimate_scatter_points`] and their
//!   viewport-aware variants — applied by `LineChart::build` and
//!   `ScatterChart::build`. Inputs at or below [`DECIMATION_THRESHOLD`] (when
//!   unclipped) are returned untouched (same `Arc`), so small charts pay no
//!   copy.
//!
//! Static SVG export (`to_svg`) keeps full resolution; decimation is a
//! render-time optimization only.

use d3rs::shape::{LinePoint, ScatterPoint};
use std::sync::Arc;

/// Point count above which interactive render paths decimate before encoding
/// geometry.
pub const DECIMATION_THRESHOLD: usize = 10_000;

/// Maximum points kept per series after decimation.
pub const DECIMATION_BUDGET: usize = 4_000;

/// Largest-Triangle-Three-Buckets downsampling.
///
/// Returns the sorted indices of at most `budget` points that best preserve
/// the polyline shape. The first and last points are always kept. Requires
/// `x.len() == y.len()`; mismatched or empty inputs yield an empty vector.
/// Non-finite coordinates contribute zero triangle area, so they are never
/// *preferred* but endpoints are still preserved.
///
/// Falls back to uniform stride when `budget < 3`.
pub fn lttb_indices(x: &[f64], y: &[f64], budget: usize) -> Vec<usize> {
    let count = x.len().min(y.len());
    if count == 0 || x.len() != y.len() {
        return Vec::new();
    }
    if budget >= count {
        return (0..count).collect();
    }
    if budget < 3 {
        return uniform_stride_indices(count, budget);
    }

    let bucket_width = (count - 2) as f64 / (budget - 2) as f64;
    let mut selected = Vec::with_capacity(budget);
    selected.push(0);
    let mut prev = 0usize;

    for bucket in 0..budget - 2 {
        let range_start = 1 + (bucket as f64 * bucket_width).floor() as usize;
        let range_end = (1 + ((bucket + 1) as f64 * bucket_width).floor() as usize)
            .max(range_start + 1)
            .min(count);

        // Average of the *next* bucket anchors the triangle base.
        let next_start = 1 + ((bucket + 1) as f64 * bucket_width).floor() as usize;
        let next_end = (1 + ((bucket + 2) as f64 * bucket_width).floor() as usize)
            .max(next_start + 1)
            .min(count);
        let mut avg_x = 0.0;
        let mut avg_y = 0.0;
        let mut avg_n = 0usize;
        for index in next_start..next_end {
            avg_x += x[index];
            avg_y += y[index];
            avg_n += 1;
        }
        if avg_n > 0 {
            avg_x /= avg_n as f64;
            avg_y /= avg_n as f64;
        } else {
            avg_x = x[count - 1];
            avg_y = y[count - 1];
        }

        let (prev_x, prev_y) = (x[prev], y[prev]);
        let mut best = range_start;
        let mut best_area = -1.0f64;
        for index in range_start..range_end {
            let area = ((prev_x - avg_x) * (y[index] - prev_y)
                - (prev_x - x[index]) * (avg_y - prev_y))
                .abs()
                * 0.5;
            let area = if area.is_finite() { area } else { 0.0 };
            if area > best_area {
                best_area = area;
                best = index;
            }
        }
        selected.push(best);
        prev = best;
    }
    selected.push(count - 1);
    selected
}

/// Direct LTTB over `&[LinePoint]` without allocating temporary `Vec<f64>`s.
fn lttb_line_slice(points: &[LinePoint], budget: usize) -> Vec<LinePoint> {
    let count = points.len();
    if count == 0 || budget == 0 {
        return Vec::new();
    }
    if budget >= count {
        return points.to_vec();
    }
    if budget < 3 {
        return uniform_stride_indices(count, budget)
            .into_iter()
            .map(|idx| points[idx])
            .collect();
    }

    let bucket_width = (count - 2) as f64 / (budget - 2) as f64;
    let mut selected = Vec::with_capacity(budget);
    selected.push(points[0]);
    let mut prev = 0usize;

    for bucket in 0..budget - 2 {
        let range_start = 1 + (bucket as f64 * bucket_width).floor() as usize;
        let range_end = (1 + ((bucket + 1) as f64 * bucket_width).floor() as usize)
            .max(range_start + 1)
            .min(count);

        let next_start = 1 + ((bucket + 1) as f64 * bucket_width).floor() as usize;
        let next_end = (1 + ((bucket + 2) as f64 * bucket_width).floor() as usize)
            .max(next_start + 1)
            .min(count);
        let mut avg_x = 0.0;
        let mut avg_y = 0.0;
        let mut avg_n = 0usize;
        for pt in &points[next_start..next_end] {
            avg_x += pt.x;
            avg_y += pt.y;
            avg_n += 1;
        }
        if avg_n > 0 {
            avg_x /= avg_n as f64;
            avg_y /= avg_n as f64;
        } else {
            avg_x = points[count - 1].x;
            avg_y = points[count - 1].y;
        }

        let (prev_x, prev_y) = (points[prev].x, points[prev].y);
        let mut best = range_start;
        let mut best_area = -1.0f64;
        for (offset, pt) in points[range_start..range_end].iter().enumerate() {
            let area = ((prev_x - avg_x) * (pt.y - prev_y)
                - (prev_x - pt.x) * (avg_y - prev_y))
                .abs()
                * 0.5;
            let area = if area.is_finite() { area } else { 0.0 };
            if area > best_area {
                best_area = area;
                best = range_start + offset;
            }
        }
        selected.push(points[best]);
        prev = best;
    }
    selected.push(points[count - 1]);
    selected
}

/// Per-bucket min/max decimation for 1D vertical envelopes.
///
/// Splits `y` into `budget / 2` buckets and keeps the min and max sample of
/// each bucket, preserving the vertical envelope. Returns sorted, deduplicated
/// indices with at most `budget` entries. Empty input yields an empty vector.
pub fn min_max_indices(y: &[f64], budget: usize) -> Vec<usize> {
    let count = y.len();
    if count == 0 || budget == 0 {
        return Vec::new();
    }
    if budget >= count {
        return (0..count).collect();
    }
    if budget < 2 {
        return uniform_stride_indices(count, budget);
    }

    let buckets = budget / 2;
    let bucket_width = count as f64 / buckets as f64;
    let mut selected = Vec::with_capacity(budget);
    for bucket in 0..buckets {
        let start = (bucket as f64 * bucket_width).floor() as usize;
        let end =
            ((((bucket + 1) as f64 * bucket_width).floor() as usize).max(start + 1)).min(count);
        let mut min_index = start;
        let mut max_index = start;
        for index in start..end {
            if y[index].is_finite() {
                if !y[min_index].is_finite() || y[index] < y[min_index] {
                    min_index = index;
                }
                if !y[max_index].is_finite() || y[index] > y[max_index] {
                    max_index = index;
                }
            }
        }
        selected.push(min_index);
        if max_index != min_index {
            selected.push(max_index);
        }
    }
    selected.sort_unstable();
    selected.dedup();
    selected.truncate(budget);
    selected
}

/// 2D spatial grid-bin deduplication for unordered `(x, y)` scatter point clouds.
///
/// Quantizes finite `(x, y)` coordinates within the optional visible viewport
/// into a 2D bin grid sized to `budget` cells so dense 2D point clouds preserve
/// their full 2D spatial clusters and interior density instead of collapsing to
/// 1D Y-extrema.
pub fn grid_bin_2d_indices(
    x: &[f64],
    y: &[f64],
    x_viewport: Option<[f64; 2]>,
    y_viewport: Option<[f64; 2]>,
    budget: usize,
) -> Vec<usize> {
    let count = x.len().min(y.len());
    if count == 0 || x.len() != y.len() || budget == 0 {
        return Vec::new();
    }

    let in_viewport = |px: f64, py: f64| -> bool {
        if !px.is_finite() || !py.is_finite() {
            return false;
        }
        if let Some([x0, x1]) = x_viewport {
            let (lo, hi) = (x0.min(x1), x0.max(x1));
            if px < lo || px > hi {
                return false;
            }
        }
        if let Some([y0, y1]) = y_viewport {
            let (lo, hi) = (y0.min(y1), y0.max(y1));
            if py < lo || py > hi {
                return false;
            }
        }
        true
    };

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut visible_count = 0usize;

    for i in 0..count {
        let (px, py) = (x[i], y[i]);
        if in_viewport(px, py) {
            x_min = x_min.min(px);
            x_max = x_max.max(px);
            y_min = y_min.min(py);
            y_max = y_max.max(py);
            visible_count += 1;
        }
    }

    if visible_count == 0 {
        return Vec::new();
    }

    if visible_count <= budget {
        if visible_count == count {
            return (0..count).collect();
        }
        let mut selected = Vec::with_capacity(visible_count);
        for i in 0..count {
            if in_viewport(x[i], y[i]) {
                selected.push(i);
            }
        }
        return selected;
    }

    let x_span = x_max - x_min;
    let y_span = y_max - y_min;

    let (cols, rows) = if x_span <= f64::EPSILON && y_span <= f64::EPSILON {
        (1usize, 1usize)
    } else if x_span <= f64::EPSILON {
        (1usize, budget.max(1))
    } else if y_span <= f64::EPSILON {
        (budget.max(1), 1usize)
    } else {
        let cols = (budget as f64).sqrt().floor().max(1.0) as usize;
        let rows = (budget / cols).max(1);
        (cols, rows)
    };

    let mut occupied = vec![false; cols * rows];
    let mut selected = Vec::with_capacity(cols * rows);

    for i in 0..count {
        let (px, py) = (x[i], y[i]);
        if !in_viewport(px, py) {
            continue;
        }
        let col = if cols <= 1 || x_span <= f64::EPSILON {
            0
        } else {
            (((px - x_min) / x_span) * cols as f64)
                .floor()
                .clamp(0.0, (cols - 1) as f64) as usize
        };
        let row = if rows <= 1 || y_span <= f64::EPSILON {
            0
        } else {
            (((py - y_min) / y_span) * rows as f64)
                .floor()
                .clamp(0.0, (rows - 1) as f64) as usize
        };
        let cell = row * cols + col;
        if !occupied[cell] {
            occupied[cell] = true;
            selected.push(i);
        }
    }

    selected
}

/// Uniform-stride fallback used for degenerate budgets.
fn uniform_stride_indices(count: usize, budget: usize) -> Vec<usize> {
    if count == 0 || budget == 0 {
        return Vec::new();
    }
    if budget >= count {
        return (0..count).collect();
    }
    if budget == 1 {
        return vec![0];
    }
    let step = (count - 1) as f64 / (budget - 1) as f64;
    (0..budget)
        .map(|slot| ((slot as f64 * step).round() as usize).min(count - 1))
        .collect()
}

/// Decimate cached line points to `budget` after slicing/filtering to the
/// visible X viewport (keeping 1 neighbor outside each edge so boundary line
/// segments remain continuous). Avoids cloning `Vec<f64>`s and returns the
/// input `Arc` directly when no clipping or decimation is needed.
pub fn decimate_line_points_in_viewport(
    points: &Arc<[LinePoint]>,
    x_viewport: Option<[f64; 2]>,
    budget: usize,
) -> Arc<[LinePoint]> {
    if points.is_empty() || budget == 0 {
        return if points.is_empty() {
            Arc::clone(points)
        } else {
            Arc::from([])
        };
    }

    if let Some([v0, v1]) = x_viewport {
        let (x_min, x_max) = (v0.min(v1), v0.max(v1));
        let is_monotonic = points.windows(2).all(|w| w[0].x <= w[1].x);
        if is_monotonic {
            let first_in = points.partition_point(|p| p.x < x_min);
            let start = first_in.saturating_sub(1);
            let after_in = points.partition_point(|p| p.x <= x_max);
            let end = (after_in + 1).min(points.len());
            if start >= end {
                return Arc::from([]);
            }
            if start == 0 && end == points.len() && points.len() <= budget {
                return Arc::clone(points);
            }
            let slice = &points[start..end];
            if slice.len() <= budget {
                return Arc::from(slice);
            }
            return lttb_line_slice(slice, budget).into();
        }

        // Non-monotonic polyline: keep every in-viewport vertex plus its
        // immediate neighbors so segments crossing the viewport border stay
        // continuous.
        let n = points.len();
        let mut keep = vec![false; n];
        let mut kept_count = 0usize;
        for (i, pt) in points.iter().enumerate() {
            if pt.x >= x_min && pt.x <= x_max {
                for idx in [i.saturating_sub(1), i, (i + 1).min(n - 1)] {
                    if !keep[idx] {
                        keep[idx] = true;
                        kept_count += 1;
                    }
                }
            }
        }
        if kept_count == n && n <= budget {
            return Arc::clone(points);
        }
        let mut filtered = Vec::with_capacity(kept_count);
        for (i, &flag) in keep.iter().enumerate() {
            if flag {
                filtered.push(points[i]);
            }
        }
        if filtered.len() <= budget {
            return filtered.into();
        }
        return lttb_line_slice(&filtered, budget).into();
    }

    if points.len() <= DECIMATION_THRESHOLD && points.len() <= budget {
        return Arc::clone(points);
    }
    if points.len() <= budget {
        return Arc::clone(points);
    }
    lttb_line_slice(points, budget).into()
}

/// Decimate cached line points to [`DECIMATION_BUDGET`] when the series
/// exceeds [`DECIMATION_THRESHOLD`]. Smaller inputs return the same `Arc`
/// without copying.
pub fn decimate_line_points(points: &Arc<[LinePoint]>) -> Arc<[LinePoint]> {
    if points.len() <= DECIMATION_THRESHOLD {
        return Arc::clone(points);
    }
    lttb_line_slice(points, DECIMATION_BUDGET).into()
}

/// Decimate cached scatter points within an optional X/Y viewport using 2D
/// sub-pixel bin deduplication sized to `budget` cells.
pub fn decimate_scatter_points_in_viewport(
    points: &Arc<[ScatterPoint]>,
    x_viewport: Option<[f64; 2]>,
    y_viewport: Option<[f64; 2]>,
    budget: usize,
) -> Arc<[ScatterPoint]> {
    if x_viewport.is_none()
        && y_viewport.is_none()
        && points.len() <= DECIMATION_THRESHOLD
        && points.len() <= budget
    {
        return Arc::clone(points);
    }
    if points.is_empty() || budget == 0 {
        return if points.is_empty() {
            Arc::clone(points)
        } else {
            Arc::from([])
        };
    }

    let in_viewport = |pt: ScatterPoint| -> bool {
        if !pt.x.is_finite() || !pt.y.is_finite() {
            return false;
        }
        if let Some([x0, x1]) = x_viewport {
            let (lo, hi) = (x0.min(x1), x0.max(x1));
            if pt.x < lo || pt.x > hi {
                return false;
            }
        }
        if let Some([y0, y1]) = y_viewport {
            let (lo, hi) = (y0.min(y1), y0.max(y1));
            if pt.y < lo || pt.y > hi {
                return false;
            }
        }
        true
    };

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    let mut visible_count = 0usize;

    for &pt in points.iter() {
        if in_viewport(pt) {
            x_min = x_min.min(pt.x);
            x_max = x_max.max(pt.x);
            y_min = y_min.min(pt.y);
            y_max = y_max.max(pt.y);
            visible_count += 1;
        }
    }

    if visible_count == 0 {
        return Arc::from([]);
    }

    if visible_count <= budget && (x_viewport.is_some() || y_viewport.is_some()) {
        if visible_count == points.len() {
            return Arc::clone(points);
        }
        let mut selected = Vec::with_capacity(visible_count);
        for &pt in points.iter() {
            if in_viewport(pt) {
                selected.push(pt);
            }
        }
        return selected.into();
    }

    if visible_count <= budget {
        return Arc::clone(points);
    }

    let x_span = x_max - x_min;
    let y_span = y_max - y_min;
    let (cols, rows) = if x_span <= f64::EPSILON && y_span <= f64::EPSILON {
        (1usize, 1usize)
    } else if x_span <= f64::EPSILON {
        (1usize, budget.max(1))
    } else if y_span <= f64::EPSILON {
        (budget.max(1), 1usize)
    } else {
        let cols = (budget as f64).sqrt().floor().max(1.0) as usize;
        let rows = (budget / cols).max(1);
        (cols, rows)
    };

    let mut occupied = vec![false; cols * rows];
    let mut selected = Vec::with_capacity(cols * rows);

    for &pt in points.iter() {
        if !in_viewport(pt) {
            continue;
        }
        let col = if cols <= 1 || x_span <= f64::EPSILON {
            0
        } else {
            (((pt.x - x_min) / x_span) * cols as f64)
                .floor()
                .clamp(0.0, (cols - 1) as f64) as usize
        };
        let row = if rows <= 1 || y_span <= f64::EPSILON {
            0
        } else {
            (((pt.y - y_min) / y_span) * rows as f64)
                .floor()
                .clamp(0.0, (rows - 1) as f64) as usize
        };
        let cell = row * cols + col;
        if !occupied[cell] {
            occupied[cell] = true;
            selected.push(pt);
        }
    }

    selected.into()
}

/// Decimate cached scatter points to [`DECIMATION_BUDGET`] when the series
/// exceeds [`DECIMATION_THRESHOLD`] using 2D sub-pixel grid bin deduplication.
/// Smaller inputs return the same `Arc` without copying.
pub fn decimate_scatter_points(points: &Arc<[ScatterPoint]>) -> Arc<[ScatterPoint]> {
    if points.len() <= DECIMATION_THRESHOLD {
        return Arc::clone(points);
    }
    decimate_scatter_points_in_viewport(points, None, None, DECIMATION_BUDGET)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lttb_preserves_endpoints_and_budget_on_large_data() {
        let x: Vec<f64> = (0..20_000).map(f64::from).collect();
        let y: Vec<f64> = x.iter().map(|value| value.sin()).collect();
        let selected = lttb_indices(&x, &y, DECIMATION_BUDGET);
        assert_eq!(selected.len(), DECIMATION_BUDGET);
        assert_eq!(selected[0], 0);
        assert_eq!(selected[selected.len() - 1], x.len() - 1);
        assert!(selected.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn lttb_keeps_spikes_that_stride_would_drop() {
        let count = 1_000;
        let x: Vec<f64> = (0..count).map(|value| value as f64).collect();
        let mut y = vec![0.0; count];
        y[count / 2] = 100.0;
        let selected = lttb_indices(&x, &y, 10);
        assert!(selected.contains(&(count / 2)));
    }

    #[test]
    fn lttb_handles_degenerate_inputs() {
        assert!(lttb_indices(&[], &[], 100).is_empty());
        assert!(lttb_indices(&[1.0], &[1.0, 2.0], 100).is_empty());
        let x = vec![1.0, 2.0, 3.0];
        let y = vec![1.0, 2.0, 3.0];
        assert_eq!(lttb_indices(&x, &y, 100), vec![0, 1, 2]);
        assert!(lttb_indices(&x, &y, 0).is_empty());
        assert_eq!(lttb_indices(&x, &y, 1), vec![0]);
        assert_eq!(lttb_indices(&x, &y, 2).len(), 2);
    }

    #[test]
    fn min_max_preserves_envelope_per_bucket() {
        let count = 20_000;
        let y: Vec<f64> = (0..count)
            .map(|index| if index % 2 == 0 { 100.0 } else { -100.0 })
            .collect();
        let selected = min_max_indices(&y, DECIMATION_BUDGET);
        assert!(selected.len() <= DECIMATION_BUDGET);
        assert!(selected.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(selected.iter().any(|&index| y[index] == 100.0));
        assert!(selected.iter().any(|&index| y[index] == -100.0));
    }

    #[test]
    fn min_max_handles_degenerate_inputs() {
        assert!(min_max_indices(&[], 100).is_empty());
        assert!(min_max_indices(&[1.0, 2.0], 0).is_empty());
        assert_eq!(min_max_indices(&[1.0, 2.0, 3.0], 100), vec![0, 1, 2]);
        assert_eq!(min_max_indices(&[1.0, 2.0, 3.0], 1).len(), 1);
    }

    #[test]
    fn point_wrappers_are_identity_below_threshold_and_bounded_above() {
        let small: Arc<[LinePoint]> = (0..100)
            .map(|value| LinePoint::new(f64::from(value), f64::from(value)))
            .collect::<Vec<_>>()
            .into();
        assert!(Arc::ptr_eq(&decimate_line_points(&small), &small));

        let big: Arc<[LinePoint]> = (0..=DECIMATION_THRESHOLD)
            .map(|value| LinePoint::new(value as f64, (value as f64).sin()))
            .collect::<Vec<_>>()
            .into();
        let decimated = decimate_line_points(&big);
        assert_eq!(decimated.len(), DECIMATION_BUDGET);
        assert_eq!(decimated[0].x, 0.0);

        let small_scatter: Arc<[ScatterPoint]> = (0..100)
            .map(|value| ScatterPoint::new(f64::from(value), f64::from(value)))
            .collect::<Vec<_>>()
            .into();
        assert!(Arc::ptr_eq(
            &decimate_scatter_points(&small_scatter),
            &small_scatter
        ));

        let big_scatter: Arc<[ScatterPoint]> = (0..=DECIMATION_THRESHOLD)
            .map(|value| ScatterPoint::new(value as f64, (value % 7) as f64))
            .collect::<Vec<_>>()
            .into();
        assert!(decimate_scatter_points(&big_scatter).len() <= DECIMATION_BUDGET);
    }
}
