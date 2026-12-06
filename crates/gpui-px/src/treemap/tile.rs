use super::treemap_node::TreemapNode;

/// Slice tiling - horizontal strips.
pub(super) fn tile_slice(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    total: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let height = y1 - y0;
    let mut rects = Vec::with_capacity(children.len());
    let mut y = y0;

    for child in children {
        let value = child.total_value();
        let h = (value / total) * height;
        rects.push((x0, y, x1, y + h));
        y += h;
    }

    rects
}

/// Dice tiling - vertical strips.
pub(super) fn tile_dice(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    total: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let width = x1 - x0;
    let mut rects = Vec::with_capacity(children.len());
    let mut x = x0;

    for child in children {
        let value = child.total_value();
        let w = (value / total) * width;
        rects.push((x, y0, x + w, y1));
        x += w;
    }

    rects
}

/// Slice-Dice tiling - alternates between slice and dice based on depth.
pub(super) fn tile_slice_dice(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    total: f64,
    depth: usize,
) -> Vec<(f64, f64, f64, f64)> {
    if depth.is_multiple_of(2) {
        tile_slice(children, x0, y0, x1, y1, total)
    } else {
        tile_dice(children, x0, y0, x1, y1, total)
    }
}

/// Binary tiling - recursively subdivides into two halves.
pub(super) fn tile_binary(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    _total: f64,
) -> Vec<(f64, f64, f64, f64)> {
    if children.is_empty() {
        return Vec::new();
    }
    if children.len() == 1 {
        return vec![(x0, y0, x1, y1)];
    }

    // Find partition point that balances the two halves
    let total: f64 = children
        .iter()
        .map(super::treemap_node::TreemapNode::total_value)
        .sum();
    let mut cumsum = 0.0;
    let mut split_idx = 0;
    let half = total / 2.0;

    for (i, child) in children.iter().enumerate() {
        cumsum += child.total_value();
        if cumsum >= half {
            split_idx = i + 1;
            break;
        }
    }

    split_idx = split_idx.max(1).min(children.len() - 1);

    let left: f64 = children[..split_idx]
        .iter()
        .map(super::treemap_node::TreemapNode::total_value)
        .sum();
    let right: f64 = children[split_idx..]
        .iter()
        .map(super::treemap_node::TreemapNode::total_value)
        .sum();
    let left_ratio = left / (left + right);

    let width = x1 - x0;
    let height = y1 - y0;

    let mut rects = Vec::with_capacity(children.len());

    if width >= height {
        // Split horizontally
        let mid_x = x0 + width * left_ratio;
        let left_rects = tile_binary(&children[..split_idx], x0, y0, mid_x, y1, left);
        let right_rects = tile_binary(&children[split_idx..], mid_x, y0, x1, y1, right);
        rects.extend(left_rects);
        rects.extend(right_rects);
    } else {
        // Split vertically
        let mid_y = y0 + height * left_ratio;
        let top_rects = tile_binary(&children[..split_idx], x0, y0, x1, mid_y, left);
        let bottom_rects = tile_binary(&children[split_idx..], x0, mid_y, x1, y1, right);
        rects.extend(top_rects);
        rects.extend(bottom_rects);
    }

    rects
}

/// Squarify tiling — $O(N)$ Bruls–Huizing–van Wijk area-scaled squarification.
///
/// Scales positive child values to total pixel area `width * height` and
/// evaluates worst aspect ratio `max((w^2 * r+) / s^2, s^2 / (w^2 * r-))` in
/// $O(1)$ per step along the shorter side `w = min(rect.w, rect.h)`.
pub(super) fn tile_squarify(
    children: &[TreemapNode],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    _total: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let width = x1 - x0;
    let height = y1 - y0;
    if width <= 0.0 || height <= 0.0 || !width.is_finite() || !height.is_finite() {
        return vec![(x0, y0, x0, y0); children.len()];
    }

    let mut indices: Vec<usize> = (0..children.len())
        .filter(|&i| {
            let v = children[i].total_value();
            v.is_finite() && v > 0.0
        })
        .collect();
    if indices.is_empty() {
        return vec![(x0, y0, x0, y0); children.len()];
    }

    // Sort positive-valued children descending so each row tracks r_max and
    // r_min in O(1).
    indices.sort_by(|&a, &b| {
        children[b]
            .total_value()
            .total_cmp(&children[a].total_value())
    });

    let positive_sum: f64 = indices.iter().map(|&i| children[i].total_value()).sum();
    if positive_sum <= 0.0 || !positive_sum.is_finite() {
        return vec![(x0, y0, x0, y0); children.len()];
    }

    let total_area = width * height;
    let area_scale = total_area / positive_sum;
    let areas: Vec<f64> = indices
        .iter()
        .map(|&i| children[i].total_value() * area_scale)
        .collect();

    #[inline]
    fn worst_aspect(row_sum: f64, r_min: f64, r_max: f64, short_side: f64) -> f64 {
        let s2 = row_sum * row_sum;
        let w2 = short_side * short_side;
        if s2 <= 0.0 || w2 <= 0.0 || r_min <= 0.0 {
            return f64::INFINITY;
        }
        ((w2 * r_max) / s2).max(s2 / (w2 * r_min))
    }

    // Keep output in declaration order.
    let mut rects = vec![(x0, y0, x0, y0); children.len()];
    let mut row_start = 0usize;
    let mut x = x0;
    let mut y = y0;
    let mut w = width;
    let mut h = height;

    while row_start < areas.len() {
        let short_side = w.min(h);
        if short_side <= 0.0 {
            // Degenerate remaining strip: collapse remaining items along current edge.
            for &orig_idx in &indices[row_start..] {
                rects[orig_idx] = (x, y, x1, y1);
            }
            break;
        }

        let mut row_end = row_start;
        let mut row_sum = areas[row_start];
        let r_max = areas[row_start];
        let mut best_worst = worst_aspect(row_sum, r_max, r_max, short_side);

        while row_end + 1 < areas.len() {
            let candidate = areas[row_end + 1];
            let next_sum = row_sum + candidate;
            let next_worst = worst_aspect(next_sum, candidate, r_max, short_side);
            if next_worst <= best_worst {
                row_end += 1;
                row_sum = next_sum;
                best_worst = next_worst;
            } else {
                break;
            }
        }

        if w <= h {
            // Lay out row horizontally across width `w`
            let row_height = if w > 0.0 {
                (row_sum / w).min(h)
            } else {
                0.0
            };
            let mut rx = x;
            for k in row_start..=row_end {
                let rw = if row_sum > 0.0 {
                    (areas[k] / row_sum) * w
                } else {
                    0.0
                };
                let next_rx = if k == row_end { x + w } else { rx + rw };
                rects[indices[k]] = (rx, y, next_rx, y + row_height);
                rx = next_rx;
            }
            y += row_height;
            h = (y1 - y).max(0.0);
        } else {
            // Lay out column vertically across height `h`
            let row_width = if h > 0.0 {
                (row_sum / h).min(w)
            } else {
                0.0
            };
            let mut ry = y;
            for k in row_start..=row_end {
                let rh = if row_sum > 0.0 {
                    (areas[k] / row_sum) * h
                } else {
                    0.0
                };
                let next_ry = if k == row_end { y + h } else { ry + rh };
                rects[indices[k]] = (x, ry, x + row_width, next_ry);
                ry = next_ry;
            }
            x += row_width;
            w = (x1 - x).max(0.0);
        }

        row_start = row_end + 1;
    }

    rects
}
