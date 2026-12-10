//! First-class hierarchy layouts beyond tidy trees.
//!
//! These layouts operate on [`HierarchyNode`] trees. Rectangular layouts return
//! explicit rectangles, packed layouts return explicit circles, and cluster
//! layout writes coordinates to the existing node fields like
//! [`TreeLayout`](crate::hierarchy::TreeLayout).

use super::{HierarchyError, HierarchyNode, validate_layout_dimension, validate_layout_padding};
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::marker::PhantomData;
use std::rc::Rc;

type NodeRef<T> = Rc<RefCell<HierarchyNode<T>>>;

/// Golden ratio `(1 + sqrt(5)) / 2` used as default squarified treemap aspect ratio.
#[allow(clippy::approx_constant)]
pub const GOLDEN_RATIO: f64 = 1.618_033_988_749_895;

/// A rectangular hierarchy layout result.
#[derive(Clone, Debug)]
pub struct HierarchyRect<T> {
    pub node: NodeRef<T>,
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    pub depth: usize,
    pub value: f64,
}

/// A circular hierarchy layout result.
#[derive(Clone, Debug)]
pub struct HierarchyCircle<T> {
    pub node: NodeRef<T>,
    pub x: f64,
    pub y: f64,
    pub r: f64,
    pub depth: usize,
    pub value: f64,
}

/// Standalone 2D circle primitive used by [`pack_siblings`] and [`pack_enclose`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackCircle {
    pub x: f64,
    pub y: f64,
    pub r: f64,
}

impl PackCircle {
    pub const fn new(x: f64, y: f64, r: f64) -> Self {
        Self { x, y, r }
    }

    pub const fn from_radius(r: f64) -> Self {
        Self { x: 0.0, y: 0.0, r }
    }
}

/// Construct a hierarchy rectangle. Useful for tests and examples.
pub fn hierarchy_rect<T>(
    node: NodeRef<T>,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    depth: usize,
    value: f64,
) -> HierarchyRect<T> {
    HierarchyRect {
        node,
        x0,
        y0,
        x1,
        y1,
        depth,
        value,
    }
}

/// Construct a hierarchy circle. Useful for tests and examples.
pub fn hierarchy_circle<T>(
    node: NodeRef<T>,
    x: f64,
    y: f64,
    r: f64,
    depth: usize,
    value: f64,
) -> HierarchyCircle<T> {
    HierarchyCircle {
        node,
        x,
        y,
        r,
        depth,
        value,
    }
}

/// Tiling strategy for [`TreemapLayout`] (`d3-hierarchy` treemap tiling methods).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TreemapTileMethod {
    /// Bruls–Huizing–van Wijk squarified treemap (`d3.treemapSquarify`).
    #[default]
    Squarify,
    /// Stable-row squarified treemap (`d3.treemapResquarify`).
    Resquarify,
    /// Recursive balanced binary weight partition (`d3.treemapBinary`).
    Binary,
    /// Horizontal strip subdivision (`d3.treemapSlice`).
    Slice,
    /// Vertical strip subdivision (`d3.treemapDice`).
    Dice,
    /// Alternating vertical (even depth) and horizontal (odd depth) subdivision (`d3.treemapSliceDice`).
    SliceDice,
}

/// Treemap layout supporting `Squarify`, `Resquarify`, `Binary`, `Slice`, `Dice`, and `SliceDice`
/// tiling plus independent inner and outer (`top`/`right`/`bottom`/`left`) padding.
#[derive(Clone, Debug)]
pub struct TreemapLayout<T = ()> {
    size: (f64, f64),
    padding_inner: f64,
    padding_top: f64,
    padding_right: f64,
    padding_bottom: f64,
    padding_left: f64,
    tile: TreemapTileMethod,
    ratio: f64,
    round: bool,
    _marker: PhantomData<T>,
}

/// Partition layout.
#[derive(Clone, Debug)]
pub struct PartitionLayout<T = ()> {
    size: (f64, f64),
    padding: f64,
    round: bool,
    _marker: PhantomData<T>,
}

/// Circle packing layout using Wang et al. (2006) $O(N)$ front-chain tangent packing.
#[derive(Clone, Debug)]
pub struct PackLayout<T = ()> {
    size: (f64, f64),
    padding: f64,
    radius: Option<f64>,
    _marker: PhantomData<T>,
}

/// Cluster layout configuration.
#[derive(Clone, Debug)]
pub struct ClusterLayout<T = ()> {
    size: (f64, f64),
    node_size: Option<(f64, f64)>,
    separation: fn(&HierarchyNode<T>, &HierarchyNode<T>) -> f64,
}

impl<T> Default for TreemapLayout<T> {
    fn default() -> Self {
        Self {
            size: (1.0, 1.0),
            padding_inner: 0.0,
            padding_top: 0.0,
            padding_right: 0.0,
            padding_bottom: 0.0,
            padding_left: 0.0,
            tile: TreemapTileMethod::SliceDice,
            ratio: GOLDEN_RATIO,
            round: false,
            _marker: PhantomData,
        }
    }
}

impl<T> Default for PartitionLayout<T> {
    fn default() -> Self {
        Self {
            size: (1.0, 1.0),
            padding: 0.0,
            round: false,
            _marker: PhantomData,
        }
    }
}

impl<T> Default for PackLayout<T> {
    fn default() -> Self {
        Self {
            size: (1.0, 1.0),
            padding: 0.0,
            radius: None,
            _marker: PhantomData,
        }
    }
}

impl<T> Default for ClusterLayout<T> {
    fn default() -> Self {
        Self {
            size: (1.0, 1.0),
            node_size: None,
            separation: default_separation,
        }
    }
}

impl<T> TreemapLayout<T> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a treemap layout configured with `TreemapTileMethod::Squarify` ($\phi$ aspect ratio).
    pub fn squarify() -> Self {
        Self::default().tile(TreemapTileMethod::Squarify)
    }

    pub fn size(mut self, size: (f64, f64)) -> Self {
        self.size = size;
        self
    }

    /// Set both inner and outer (`top`/`right`/`bottom`/`left`) padding (`d3.treemap().padding()`).
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding_inner = padding;
        self.padding_top = padding;
        self.padding_right = padding;
        self.padding_bottom = padding;
        self.padding_left = padding;
        self
    }

    /// Set sibling separator padding (`d3.treemap().paddingInner()`).
    pub fn padding_inner(mut self, padding: f64) -> Self {
        self.padding_inner = padding;
        self
    }

    /// Set all four outer edge paddings (`d3.treemap().paddingOuter()`).
    pub fn padding_outer(mut self, padding: f64) -> Self {
        self.padding_top = padding;
        self.padding_right = padding;
        self.padding_bottom = padding;
        self.padding_left = padding;
        self
    }

    pub fn padding_top(mut self, padding: f64) -> Self {
        self.padding_top = padding;
        self
    }

    pub fn padding_right(mut self, padding: f64) -> Self {
        self.padding_right = padding;
        self
    }

    pub fn padding_bottom(mut self, padding: f64) -> Self {
        self.padding_bottom = padding;
        self
    }

    pub fn padding_left(mut self, padding: f64) -> Self {
        self.padding_left = padding;
        self
    }

    /// Set the tiling method (`Squarify`, `Resquarify`, `Binary`, `Slice`, `Dice`, `SliceDice`).
    pub fn tile(mut self, tile: TreemapTileMethod) -> Self {
        self.tile = tile;
        self
    }

    /// Set target aspect ratio ($\ge 1$) for `Squarify` / `Resquarify` (defaults to golden ratio $\phi$).
    pub fn ratio(mut self, ratio: f64) -> Self {
        self.ratio = if ratio.is_finite() && ratio > 1.0 {
            ratio
        } else {
            1.0
        };
        self
    }

    /// Enable or disable integer coordinate rounding (`d3.treemap().round()`).
    pub fn round(mut self, round: bool) -> Self {
        self.round = round;
        self
    }

    pub fn layout(&self, root: NodeRef<T>) -> Vec<HierarchyRect<T>> {
        let mut weights = HashMap::new();
        memoize_subtree_weights(&root, &mut weights);
        let mut rects = Vec::with_capacity(weights.len());
        self.layout_node(
            root,
            0.0,
            0.0,
            self.size.0,
            self.size.1,
            0,
            &weights,
            &mut rects,
        );
        if self.round {
            for r in &mut rects {
                r.x0 = r.x0.round();
                r.y0 = r.y0.round();
                r.x1 = r.x1.round();
                r.y1 = r.y1.round();
            }
        }
        rects
    }

    pub fn try_layout(&self, root: NodeRef<T>) -> Result<Vec<HierarchyRect<T>>, HierarchyError> {
        self.validate(root.clone())?;
        Ok(self.layout(root))
    }

    fn validate(&self, root: NodeRef<T>) -> Result<(), HierarchyError> {
        validate_layout_dimension("width", self.size.0)?;
        validate_layout_dimension("height", self.size.1)?;
        validate_layout_padding(self.padding_inner)?;
        validate_layout_padding(self.padding_top)?;
        validate_layout_padding(self.padding_right)?;
        validate_layout_padding(self.padding_bottom)?;
        validate_layout_padding(self.padding_left)?;
        validate_node_values(root)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_node(
        &self,
        node: NodeRef<T>,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        depth: usize,
        weights: &HashMap<usize, f64>,
        rects: &mut Vec<HierarchyRect<T>>,
    ) {
        let value = weight_of(&node, weights);
        rects.push(hierarchy_rect(node.clone(), x0, y0, x1, y1, depth, value));

        let ch = children(&node);
        if ch.is_empty() {
            return;
        }

        let (ix0, iy0, ix1, iy1) = inset_rect_sides(
            x0,
            y0,
            x1,
            y1,
            self.padding_top,
            self.padding_right,
            self.padding_bottom,
            self.padding_left,
        );

        let child_weights: Vec<f64> = ch.iter().map(|c| weight_of(c, weights)).collect();
        let child_boxes = self.tile_children(&child_weights, ix0, iy0, ix1, iy1, depth);

        for (child, (cx0, cy0, cx1, cy1)) in ch.into_iter().zip(child_boxes) {
            self.layout_node(child, cx0, cy0, cx1, cy1, depth + 1, weights, rects);
        }
    }

    fn tile_children(
        &self,
        child_weights: &[f64],
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        depth: usize,
    ) -> Vec<(f64, f64, f64, f64)> {
        if child_weights.is_empty() {
            return Vec::new();
        }
        let mut boxes = match self.tile {
            TreemapTileMethod::Dice => tile_dice(child_weights, x0, y0, x1, y1),
            TreemapTileMethod::Slice => tile_slice(child_weights, x0, y0, x1, y1),
            TreemapTileMethod::SliceDice => {
                if depth.is_multiple_of(2) {
                    tile_dice(child_weights, x0, y0, x1, y1)
                } else {
                    tile_slice(child_weights, x0, y0, x1, y1)
                }
            }
            TreemapTileMethod::Squarify | TreemapTileMethod::Resquarify => {
                tile_squarify(child_weights, x0, y0, x1, y1, self.ratio)
            }
            TreemapTileMethod::Binary => tile_binary(child_weights, x0, y0, x1, y1),
        };

        // Apply `padding_inner` between sibling rectangles without shrinking outer boundary edges.
        let p = self.padding_inner * 0.5;
        if p > 0.0 && boxes.len() > 1 {
            let eps = 1e-9;
            for b in &mut boxes {
                let nx0 = if (b.0 - x0).abs() > eps { b.0 + p } else { b.0 };
                let ny0 = if (b.1 - y0).abs() > eps { b.1 + p } else { b.1 };
                let nx1 = if (b.2 - x1).abs() > eps { b.2 - p } else { b.2 };
                let ny1 = if (b.3 - y1).abs() > eps { b.3 - p } else { b.3 };
                if nx0 <= nx1 {
                    b.0 = nx0;
                    b.2 = nx1;
                } else {
                    let mid = f64::midpoint(b.0, b.2);
                    b.0 = mid;
                    b.2 = mid;
                }
                if ny0 <= ny1 {
                    b.1 = ny0;
                    b.3 = ny1;
                } else {
                    let mid = f64::midpoint(b.1, b.3);
                    b.1 = mid;
                    b.3 = mid;
                }
            }
        }

        boxes
    }
}

fn tile_dice(
    weights: &[f64],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let total: f64 = weights.iter().sum();
    let count = weights.len() as f64;
    let mut cursor = x0;
    let mut out = Vec::with_capacity(weights.len());
    for (idx, &w) in weights.iter().enumerate() {
        let frac = if total > 0.0 { w / total } else { 1.0 / count };
        let next = if idx + 1 == weights.len() {
            x1
        } else {
            cursor + (x1 - x0) * frac
        };
        out.push((cursor, y0, next, y1));
        cursor = next;
    }
    out
}

fn tile_slice(
    weights: &[f64],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let total: f64 = weights.iter().sum();
    let count = weights.len() as f64;
    let mut cursor = y0;
    let mut out = Vec::with_capacity(weights.len());
    for (idx, &w) in weights.iter().enumerate() {
        let frac = if total > 0.0 { w / total } else { 1.0 / count };
        let next = if idx + 1 == weights.len() {
            y1
        } else {
            cursor + (y1 - y0) * frac
        };
        out.push((x0, cursor, x1, next));
        cursor = next;
    }
    out
}

fn tile_squarify(
    weights: &[f64],
    mut x0: f64,
    mut y0: f64,
    x1: f64,
    y1: f64,
    ratio: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let n = weights.len();
    let mut out = vec![(x0, y0, x0, y0); n];
    let dx = (x1 - x0).max(0.0);
    let dy = (y1 - y0).max(0.0);
    let total_weight: f64 = weights.iter().copied().filter(|&w| w > 0.0).sum();
    if dx <= 0.0 || dy <= 0.0 || total_weight <= 0.0 {
        return tile_dice(weights, x0, y0, x1, y1);
    }

    let area_scale = (dx * dy) / total_weight;
    let areas: Vec<f64> = weights.iter().map(|&w| w.max(0.0) * area_scale).collect();

    let mut i = 0usize;
    while i < n {
        let rem_dx = (x1 - x0).max(0.0);
        let rem_dy = (y1 - y0).max(0.0);
        let w = rem_dx.min(rem_dy);
        if w <= 0.0 {
            for slot in &mut out[i..n] {
                *slot = (x0, y0, x1, y1);
            }
            break;
        }

        // Skip leading zero-area items as degenerate strips at the current origin.
        if areas[i] <= 0.0 {
            out[i] = if rem_dx < rem_dy {
                (x0, y0, x1, y0)
            } else {
                (x0, y0, x0, y1)
            };
            i += 1;
            continue;
        }

        let alpha = w * w * ratio;
        let mut sum_a = areas[i];
        let mut min_a = areas[i];
        let mut max_a = areas[i];
        let mut best_score =
            (max_a * alpha / (sum_a * sum_a)).max((sum_a * sum_a) / (min_a * alpha));
        let mut j = i + 1;

        while j < n {
            let a = areas[j];
            if a <= 0.0 {
                j += 1;
                continue;
            }
            let next_sum = sum_a + a;
            let next_min = min_a.min(a);
            let next_max = max_a.max(a);
            let score = (next_max * alpha / (next_sum * next_sum))
                .max((next_sum * next_sum) / (next_min * alpha));
            if score <= best_score {
                sum_a = next_sum;
                min_a = next_min;
                max_a = next_max;
                best_score = score;
                j += 1;
            } else {
                break;
            }
        }

        let is_last_row = areas[j..].iter().all(|&a| a <= 0.0);
        if rem_dx < rem_dy {
            // Horizontal row spanning `[x0, x1]`, height `sum_a / rem_dx`.
            let row_y1 = if is_last_row {
                y1
            } else {
                (y0 + sum_a / rem_dx).min(y1)
            };
            let row_boxes = tile_dice(&areas[i..j], x0, y0, x1, row_y1);
            out[i..j].copy_from_slice(&row_boxes);
            y0 = row_y1;
        } else {
            // Vertical column spanning `[y0, y1]`, width `sum_a / rem_dy`.
            let col_x1 = if is_last_row {
                x1
            } else {
                (x0 + sum_a / rem_dy).min(x1)
            };
            let col_boxes = tile_slice(&areas[i..j], x0, y0, col_x1, y1);
            out[i..j].copy_from_slice(&col_boxes);
            x0 = col_x1;
        }

        if is_last_row {
            for slot in &mut out[j..n] {
                *slot = (x0, y0, x1, y1);
            }
            break;
        }
        i = j;
    }

    out
}

fn tile_binary(
    weights: &[f64],
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let n = weights.len();
    let mut out = vec![(x0, y0, x1, y1); n];
    if n == 0 {
        return out;
    }
    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0.0);
    for &w in weights {
        prefix.push(prefix.last().unwrap() + w.max(0.0));
    }

    fn partition(
        i: usize,
        j: usize,
        value: f64,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        prefix: &[f64],
        out: &mut [(f64, f64, f64, f64)],
    ) {
        if i >= j {
            return;
        }
        if j - i == 1 {
            out[i] = (x0, y0, x1, y1);
            return;
        }
        if value <= 0.0 {
            let count = (j - i) as f64;
            if (x1 - x0) >= (y1 - y0) {
                for (offset, slot) in out[i..j].iter_mut().enumerate() {
                    let t0 = offset as f64 / count;
                    let t1 = (offset + 1) as f64 / count;
                    *slot = (x0 + (x1 - x0) * t0, y0, x0 + (x1 - x0) * t1, y1);
                }
            } else {
                for (offset, slot) in out[i..j].iter_mut().enumerate() {
                    let t0 = offset as f64 / count;
                    let t1 = (offset + 1) as f64 / count;
                    *slot = (x0, y0 + (y1 - y0) * t0, x1, y0 + (y1 - y0) * t1);
                }
            }
            return;
        }

        let target = prefix[i] + value * 0.5;
        let mut k = i + 1;
        while k + 1 < j && prefix[k] < target {
            k += 1;
        }
        if k > i + 1 && (target - prefix[k - 1]).abs() < (prefix[k] - target).abs() {
            k -= 1;
        }

        let left_val = prefix[k] - prefix[i];
        let right_val = value - left_val;
        if (x1 - x0) >= (y1 - y0) {
            let xm = x0 + (x1 - x0) * (left_val / value);
            partition(i, k, left_val, x0, y0, xm, y1, prefix, out);
            partition(k, j, right_val, xm, y0, x1, y1, prefix, out);
        } else {
            let ym = y0 + (y1 - y0) * (left_val / value);
            partition(i, k, left_val, x0, y0, x1, ym, prefix, out);
            partition(k, j, right_val, x0, ym, x1, y1, prefix, out);
        }
    }

    let total = *prefix.last().unwrap_or(&0.0);
    partition(0, n, total, x0, y0, x1, y1, &prefix, &mut out);
    out
}

impl<T> PartitionLayout<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(mut self, size: (f64, f64)) -> Self {
        self.size = size;
        self
    }

    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding;
        self
    }

    pub fn round(mut self, round: bool) -> Self {
        self.round = round;
        self
    }

    pub fn layout(&self, root: NodeRef<T>) -> Vec<HierarchyRect<T>> {
        let mut weights = HashMap::new();
        memoize_subtree_weights(&root, &mut weights);
        let mut rects = Vec::with_capacity(weights.len());
        let max_depth = max_depth(root.clone(), 0);
        let band_height = if max_depth == 0 {
            self.size.1
        } else {
            self.size.1 / (max_depth + 1) as f64
        };
        self.layout_node(root, 0.0, self.size.0, 0, band_height, &weights, &mut rects);
        if self.round {
            for r in &mut rects {
                r.x0 = r.x0.round();
                r.y0 = r.y0.round();
                r.x1 = r.x1.round();
                r.y1 = r.y1.round();
            }
        }
        rects
    }

    pub fn try_layout(&self, root: NodeRef<T>) -> Result<Vec<HierarchyRect<T>>, HierarchyError> {
        self.validate(root.clone())?;
        Ok(self.layout(root))
    }

    fn validate(&self, root: NodeRef<T>) -> Result<(), HierarchyError> {
        validate_common(self.size, self.padding, root)
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_node(
        &self,
        node: NodeRef<T>,
        x0: f64,
        x1: f64,
        depth: usize,
        band_height: f64,
        weights: &HashMap<usize, f64>,
        rects: &mut Vec<HierarchyRect<T>>,
    ) {
        let y0 = depth as f64 * band_height;
        let y1 = y0 + band_height;
        let (rx0, ry0, rx1, ry1) = inset_rect(x0, y0, x1, y1, self.padding);
        let value = weight_of(&node, weights);
        rects.push(hierarchy_rect(
            node.clone(),
            rx0,
            ry0,
            rx1,
            ry1,
            depth,
            value,
        ));

        let ch = children(&node);
        if ch.is_empty() {
            return;
        }

        let total: f64 = ch.iter().map(|c| weight_of(c, weights)).sum();
        let count = ch.len() as f64;
        let mut cursor = x0;
        for (index, child) in ch.into_iter().enumerate() {
            let fraction = if total > 0.0 {
                weight_of(&child, weights) / total
            } else {
                1.0 / count
            };
            let next = if index as f64 + 1.0 == count {
                x1
            } else {
                cursor + (x1 - x0) * fraction
            };
            self.layout_node(child, cursor, next, depth + 1, band_height, weights, rects);
            cursor = next;
        }
    }
}

/// Minimal enclosing circle of `circles` (`d3.packEnclose`), computed in expected $O(N)$ via
/// randomized incremental basis maintenance.
pub fn pack_enclose(circles: &[PackCircle]) -> PackCircle {
    if circles.is_empty() {
        return PackCircle::new(0.0, 0.0, 0.0);
    }
    if circles.len() == 1 {
        return circles[0];
    }

    // Deterministic LCG Fisher-Yates shuffle so expected complexity is O(N) on adversarial inputs.
    let mut shuffled: Vec<PackCircle> = circles.to_vec();
    let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
    for i in (1..shuffled.len()).rev() {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let j = ((seed >> 32) as usize) % (i + 1);
        shuffled.swap(i, j);
    }

    let mut basis: Vec<PackCircle> = Vec::with_capacity(3);
    let mut enc: Option<PackCircle> = None;

    let mut i = 0usize;
    while i < shuffled.len() {
        let p = shuffled[i];
        if enc.is_some_and(|e| encloses_weak(e, p)) {
            i += 1;
        } else {
            basis = extend_enclosing_basis(&basis, p);
            enc = Some(enclose_basis(&basis));
            i = 0;
        }
    }

    enc.unwrap_or(circles[0])
}

fn encloses_not(a: PackCircle, b: PackCircle) -> bool {
    let dr = a.r - b.r;
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    dr < 0.0 || dr * dr < dx * dx + dy * dy
}

fn encloses_weak(a: PackCircle, b: PackCircle) -> bool {
    let dr = a.r - b.r + 1e-6 * a.r.max(b.r).max(1.0);
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    dr >= 0.0 && dr * dr > dx * dx + dy * dy
}

fn encloses_weak_all(a: PackCircle, basis: &[PackCircle]) -> bool {
    basis.iter().all(|&b| encloses_weak(a, b))
}

fn enclose_basis(basis: &[PackCircle]) -> PackCircle {
    match basis.len() {
        1 => basis[0],
        2 => enclose_basis_2(basis[0], basis[1]),
        3 => enclose_basis_3(basis[0], basis[1], basis[2]),
        _ => PackCircle::new(0.0, 0.0, 0.0),
    }
}

fn enclose_basis_2(a: PackCircle, b: PackCircle) -> PackCircle {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let d = dx.hypot(dy);
    if d <= 0.0 {
        return if a.r >= b.r { a } else { b };
    }
    if a.r >= d + b.r {
        return a;
    }
    if b.r >= d + a.r {
        return b;
    }
    let r = (d + a.r + b.r) * 0.5;
    let k = (r - a.r) / d;
    PackCircle::new(a.x + dx * k, a.y + dy * k, r)
}

fn enclose_basis_3(a: PackCircle, b: PackCircle, c: PackCircle) -> PackCircle {
    let x1 = a.x;
    let y1 = a.y;
    let r1 = a.r;
    let dx2 = b.x - x1;
    let dy2 = b.y - y1;
    let dr2 = r1 - b.r;
    let dx3 = c.x - x1;
    let dy3 = c.y - y1;
    let dr3 = r1 - c.r;

    let det = dx2 * dy3 - dx3 * dy2;
    if det.abs() > 1e-12 {
        let c2 = 0.5 * (dx2 * dx2 + dy2 * dy2 - dr2 * dr2);
        let c3 = 0.5 * (dx3 * dx3 + dy3 * dy3 - dr3 * dr3);
        // dx = u0 + u1 * dr, dy = v0 + v1 * dr, where dr = r - r1 >= 0
        let u0 = (c2 * dy3 - c3 * dy2) / det;
        let u1 = (-dr2 * dy3 + dr3 * dy2) / det;
        let v0 = (dx2 * c3 - dx3 * c2) / det;
        let v1 = (-dx2 * dr3 + dx3 * dr2) / det;

        let qa = u1 * u1 + v1 * v1 - 1.0;
        let qb = 2.0 * (u0 * u1 + v0 * v1);
        let qc = u0 * u0 + v0 * v0;

        let mut candidates = Vec::with_capacity(2);
        if qa.abs() <= 1e-12 {
            if qb.abs() > 1e-12 {
                candidates.push(-qc / qb);
            }
        } else {
            let disc = (qb * qb - 4.0 * qa * qc).max(0.0).sqrt();
            candidates.push((-qb - disc) / (2.0 * qa));
            candidates.push((-qb + disc) / (2.0 * qa));
        }

        let mut best: Option<PackCircle> = None;
        for dr in candidates {
            let r = r1 + dr;
            if r.is_finite() && r >= r1.max(b.r).max(c.r) - 1e-9 {
                let cand = PackCircle::new(x1 + u0 + u1 * dr, y1 + v0 + v1 * dr, r.max(0.0));
                if encloses_weak_all(cand, &[a, b, c])
                    && best.is_none_or(|prev| cand.r < prev.r)
                {
                    best = Some(cand);
                }
            }
        }
        if let Some(sol) = best {
            return sol;
        }
    }

    // Collinear or degenerate fallback: pick smallest valid pairwise enclosing circle.
    let pairs = [
        enclose_basis_2(a, b),
        enclose_basis_2(a, c),
        enclose_basis_2(b, c),
    ];
    pairs
        .into_iter()
        .filter(|&e| encloses_weak_all(e, &[a, b, c]))
        .min_by(|p, q| p.r.partial_cmp(&q.r).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or_else(|| enclose_basis_2(enclose_basis_2(a, b), c))
}

fn extend_enclosing_basis(basis: &[PackCircle], p: PackCircle) -> Vec<PackCircle> {
    if encloses_weak_all(p, basis) {
        return vec![p];
    }

    let mut best_2: Option<(f64, Vec<PackCircle>)> = None;
    for &b in basis {
        if encloses_not(p, b) {
            let e = enclose_basis_2(b, p);
            if encloses_weak_all(e, basis)
                && best_2.as_ref().is_none_or(|(r, _)| e.r < *r)
            {
                best_2 = Some((e.r, vec![b, p]));
            }
        }
    }
    if let Some((_, b2)) = best_2 {
        return b2;
    }

    let mut best_3: Option<(f64, Vec<PackCircle>)> = None;
    for i in 0..basis.len() {
        for j in (i + 1)..basis.len() {
            let bi = basis[i];
            let bj = basis[j];
            if encloses_not(enclose_basis_2(bi, bj), p)
                && encloses_not(enclose_basis_2(bi, p), bj)
                && encloses_not(enclose_basis_2(bj, p), bi)
            {
                let e = enclose_basis_3(bi, bj, p);
                if encloses_weak_all(e, basis)
                    && best_3.as_ref().is_none_or(|(r, _)| e.r < *r)
                {
                    best_3 = Some((e.r, vec![bi, bj, p]));
                }
            }
        }
    }
    if let Some((_, b3)) = best_3 {
        return b3;
    }

    let mut fallback = basis.to_vec();
    if fallback.len() < 3 {
        fallback.push(p);
    }
    fallback
}

/// Place `c` externally tangent to `a` and `b` on the right side of vector `a -> b`.
#[inline]
fn place_tangent(b: PackCircle, a: PackCircle, c: &mut PackCircle) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let d2 = dx * dx + dy * dy;
    if d2 > 0.0 {
        let a2 = (a.r + c.r) * (a.r + c.r);
        let b2 = (b.r + c.r) * (b.r + c.r);
        if a2 > b2 {
            let x = (d2 + b2 - a2) / (2.0 * d2);
            let y = (b2 / d2 - x * x).max(0.0).sqrt();
            c.x = b.x - x * dx + y * dy;
            c.y = b.y - x * dy - y * dx;
        } else {
            let x = (d2 + a2 - b2) / (2.0 * d2);
            let y = (a2 / d2 - x * x).max(0.0).sqrt();
            c.x = a.x + x * dx + y * dy;
            c.y = a.y + x * dy - y * dx;
        }
    } else {
        c.x = a.x + c.r;
        c.y = a.y;
    }
}

#[inline]
fn circles_intersect(a: PackCircle, b: PackCircle) -> bool {
    let dr = a.r + b.r - 1e-6;
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    dr > 0.0 && dr * dr > dx * dx + dy * dy
}

#[derive(Clone, Copy)]
struct ChainNode {
    circle_idx: usize,
    next: usize,
    prev: usize,
}

#[inline]
fn chain_pair_score(circles: &[PackCircle], chain: &[ChainNode], node: usize) -> f64 {
    let a = circles[chain[node].circle_idx];
    let b = circles[chain[chain[node].next].circle_idx];
    let ab = a.r + b.r;
    if ab <= 0.0 {
        return a.x * a.x + a.y * a.y;
    }
    let tx = (a.x * b.r + b.x * a.r) / ab;
    let ty = (a.y * b.r + b.y * a.r) / ab;
    tx * tx + ty * ty
}

/// Pack `circles` in-place around `(0, 0)` without overlaps using the Wang et al. (2006)
/// front-chain tangent circle-packing algorithm (`d3.packSiblings`), returning the
/// minimal enclosing radius.
///
/// Cost is O(N * front-chain length): each placement walks the chain to
/// resolve intersections, like d3. The chain holds only boundary circles,
/// so typical inputs run near O(N^1.5), but sets whose tiny circles tile
/// the whole perimeter (fast-shrinking radii) keep the chain at O(N) and
/// degrade to O(N^2). The closest-pair choice for the next placement is
/// served from a heap instead of rescanning the chain each round.
pub fn pack_siblings(circles: &mut [PackCircle]) -> f64 {
    let n = circles.len();
    if n == 0 {
        return 0.0;
    }

    // Clamp negative radii safely.
    for c in circles.iter_mut() {
        if !c.r.is_finite() || c.r < 0.0 {
            c.r = 0.0;
        }
    }

    circles[0].x = 0.0;
    circles[0].y = 0.0;
    if n == 1 {
        return circles[0].r;
    }

    // First two circles tangent along X-axis.
    circles[0].x = -circles[1].r;
    circles[1].x = circles[0].r;
    circles[1].y = 0.0;
    if n == 2 {
        return circles[0].r + circles[1].r;
    }

    place_tangent(circles[1], circles[0], &mut circles[2]);

    // Initialize circular front-chain `0 -> 2 -> 1 -> 0` so right-hand normals of every
    // directed edge `u -> u.next` point strictly outward from the packed cluster!
    let mut chain = Vec::with_capacity(n);
    chain.push(ChainNode {
        circle_idx: 0,
        next: 2,
        prev: 1,
    });
    chain.push(ChainNode {
        circle_idx: 1,
        next: 0,
        prev: 2,
    });
    chain.push(ChainNode {
        circle_idx: 2,
        next: 1,
        prev: 0,
    });

    // Closest-pair selection without rescanning the chain: a pair's score
    // depends only on its two circles, which never move once placed, so
    // push (score, node, next) whenever an adjacency forms and lazily
    // discard entries whose node left the chain or whose next changed.
    // Scores are sums of squares (>= 0), so bit order matches value order.
    let mut in_chain: Vec<bool> = vec![true; 3];
    let mut pair_heap: BinaryHeap<Reverse<(u64, usize, usize)>> = BinaryHeap::new();
    let push_pair = |circles: &[PackCircle],
                         chain: &[ChainNode],
                         heap: &mut BinaryHeap<Reverse<(u64, usize, usize)>>,
                         node: usize| {
        heap.push(Reverse((
            chain_pair_score(circles, chain, node).to_bits(),
            node,
            chain[node].next,
        )));
    };
    for node in 0..3 {
        push_pair(circles, &chain, &mut pair_heap, node);
    }

    let mut a = 0usize;
    let mut b = 2usize;

    for i in 3..n {
        place_tangent(
            circles[chain[b].circle_idx],
            circles[chain[a].circle_idx],
            &mut circles[i],
        );

        let mut j = chain[b].next;
        let mut k = chain[a].prev;
        let mut sj = circles[chain[b].circle_idx].r;
        let mut sk = circles[chain[a].circle_idx].r;
        let mut guard = 0usize;
        let max_guard = (i + 1) * 16;

        while guard < max_guard {
            guard += 1;
            if sj <= sk {
                if circles_intersect(circles[chain[j].circle_idx], circles[i]) {
                    // Nodes between a and j leave the chain; each node is
                    // dropped at most once, so marking stays amortized O(1).
                    let mut dropped = chain[a].next;
                    while dropped != j {
                        in_chain[dropped] = false;
                        dropped = chain[dropped].next;
                    }
                    b = j;
                    chain[a].next = b;
                    chain[b].prev = a;
                    push_pair(circles, &chain, &mut pair_heap, a);
                    place_tangent(
                        circles[chain[b].circle_idx],
                        circles[chain[a].circle_idx],
                        &mut circles[i],
                    );
                    j = chain[b].next;
                    k = chain[a].prev;
                    sj = circles[chain[b].circle_idx].r;
                    sk = circles[chain[a].circle_idx].r;
                    continue;
                }
                sj += circles[chain[j].circle_idx].r;
                if j == k {
                    break;
                }
                j = chain[j].next;
            } else {
                if circles_intersect(circles[chain[k].circle_idx], circles[i]) {
                    let mut dropped = chain[k].next;
                    while dropped != b {
                        in_chain[dropped] = false;
                        dropped = chain[dropped].next;
                    }
                    a = k;
                    chain[a].next = b;
                    chain[b].prev = a;
                    push_pair(circles, &chain, &mut pair_heap, a);
                    place_tangent(
                        circles[chain[b].circle_idx],
                        circles[chain[a].circle_idx],
                        &mut circles[i],
                    );
                    j = chain[b].next;
                    k = chain[a].prev;
                    sj = circles[chain[b].circle_idx].r;
                    sk = circles[chain[a].circle_idx].r;
                    continue;
                }
                sk += circles[chain[k].circle_idx].r;
                if j == k {
                    break;
                }
                k = chain[k].prev;
            }
        }

        // Insert circle `i` into front-chain between `a` and `b`.
        let c_node = chain.len();
        chain.push(ChainNode {
            circle_idx: i,
            next: b,
            prev: a,
        });
        in_chain.push(true);
        chain[a].next = c_node;
        chain[b].prev = c_node;
        push_pair(circles, &chain, &mut pair_heap, a);
        push_pair(circles, &chain, &mut pair_heap, c_node);

        // Select front-chain pair closest to origin for round growth: the
        // first heap entry that still names a current adjacency. Every
        // live pair was pushed when it formed, so this is the same
        // minimum the old full-chain scan found (exact ties may resolve
        // to a different equally-close pair).
        while let Some(Reverse((bits, node, next))) = pair_heap.pop() {
            if in_chain[node]
                && chain[node].next == next
                && chain_pair_score(circles, &chain, node).to_bits() == bits
            {
                a = node;
                b = next;
                // The pair stays live for later rounds.
                pair_heap.push(Reverse((bits, node, next)));
                break;
            }
        }
    }

    let enc = pack_enclose(circles);
    for c in circles.iter_mut() {
        c.x -= enc.x;
        c.y -= enc.y;
    }
    enc.r
}

impl<T> PackLayout<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(mut self, size: (f64, f64)) -> Self {
        self.size = size;
        self
    }

    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding;
        self
    }

    /// Set a fixed leaf radius override (`d3.pack().radius(r)`).
    pub fn radius(mut self, radius: f64) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn layout(&self, root: NodeRef<T>) -> Vec<HierarchyCircle<T>> {
        let mut weights = HashMap::new();
        memoize_subtree_weights(&root, &mut weights);

        let dx = self.size.0;
        let dy = self.size.1;
        let target_r = dx.min(dy) * 0.5;
        let n_nodes = weights.len();

        // Single-node fast path.
        if children(&root).is_empty() {
            let r = self.radius.unwrap_or(target_r);
            return vec![hierarchy_circle(
                root.clone(),
                dx * 0.5,
                dy * 0.5,
                r,
                0,
                weight_of(&root, &weights),
            )];
        }

        // Pass 1: unpadded packing with leaf radius = `radius_override` or `sqrt(weight)`.
        let mut local: HashMap<usize, PackCircle> = HashMap::with_capacity(n_nodes);
        let mut child_offsets: HashMap<usize, (f64, f64)> = HashMap::with_capacity(n_nodes);
        self.pack_subtree_unpadded(&root, &weights, &mut local, &mut child_offsets);

        let root_ptr = root.as_ptr() as usize;
        let root_r0 = local.get(&root_ptr).map_or(0.0, |c| c.r);

        // Pass 2 (when `padding > 0` and no explicit leaf radius): pre-scale leaves by `k0`
        // and re-pack with `padding / 2` inflation on siblings + parent (`d3-hierarchy/pack`).
        if self.padding > 0.0 && self.radius.is_none() && root_r0 > 0.0 && target_r > 0.0 {
            let k0 = target_r / root_r0;
            local.clear();
            child_offsets.clear();
            self.pack_subtree_padded(
                &root,
                &weights,
                k0,
                self.padding,
                &mut local,
                &mut child_offsets,
            );
        } else if self.padding > 0.0 && self.radius.is_some() {
            local.clear();
            child_offsets.clear();
            self.pack_subtree_padded(
                &root,
                &weights,
                1.0,
                self.padding,
                &mut local,
                &mut child_offsets,
            );
        }

        let packed_root_r = local.get(&root_ptr).map_or(0.0, |c| c.r);
        let scale = if self.radius.is_some() {
            1.0
        } else if packed_root_r > 0.0 {
            target_r / packed_root_r
        } else {
            0.0
        };

        let mut circles = Vec::with_capacity(n_nodes);
        Self::emit_packed_circles(
            root,
            dx * 0.5,
            dy * 0.5,
            target_r,
            scale,
            self.radius.is_some(),
            0,
            &weights,
            &local,
            &child_offsets,
            &mut circles,
        );
        circles
    }

    pub fn try_layout(&self, root: NodeRef<T>) -> Result<Vec<HierarchyCircle<T>>, HierarchyError> {
        self.validate(root.clone())?;
        Ok(self.layout(root))
    }

    fn validate(&self, root: NodeRef<T>) -> Result<(), HierarchyError> {
        validate_common(self.size, self.padding, root)
    }

    fn pack_subtree_unpadded(
        &self,
        node: &NodeRef<T>,
        weights: &HashMap<usize, f64>,
        local: &mut HashMap<usize, PackCircle>,
        child_offsets: &mut HashMap<usize, (f64, f64)>,
    ) {
        let ptr = node.as_ptr() as usize;
        let ch = children(node);
        if ch.is_empty() {
            let r = self
                .radius
                .unwrap_or_else(|| weight_of(node, weights).max(0.0).sqrt());
            local.insert(ptr, PackCircle::new(0.0, 0.0, r));
            return;
        }

        let mut sibs = Vec::with_capacity(ch.len());
        for child in &ch {
            self.pack_subtree_unpadded(child, weights, local, child_offsets);
            let cr = local
                .get(&(child.as_ptr() as usize))
                .map_or(0.0, |c| c.r);
            sibs.push(PackCircle::from_radius(cr));
        }

        let enc_r = pack_siblings(&mut sibs);
        for (child, placed) in ch.iter().zip(&sibs) {
            let c_ptr = child.as_ptr() as usize;
            child_offsets.insert(c_ptr, (placed.x, placed.y));
            if let Some(entry) = local.get_mut(&c_ptr) {
                entry.x = placed.x;
                entry.y = placed.y;
            }
        }
        local.insert(ptr, PackCircle::new(0.0, 0.0, enc_r));
    }

    fn pack_subtree_padded(
        &self,
        node: &NodeRef<T>,
        weights: &HashMap<usize, f64>,
        leaf_scale: f64,
        padding: f64,
        local: &mut HashMap<usize, PackCircle>,
        child_offsets: &mut HashMap<usize, (f64, f64)>,
    ) {
        let ptr = node.as_ptr() as usize;
        let ch = children(node);
        if ch.is_empty() {
            let r = self
                .radius
                .unwrap_or_else(|| weight_of(node, weights).max(0.0).sqrt() * leaf_scale);
            local.insert(ptr, PackCircle::new(0.0, 0.0, r));
            return;
        }

        let half_pad = padding * 0.5;
        let mut sibs = Vec::with_capacity(ch.len());
        for child in &ch {
            self.pack_subtree_padded(child, weights, leaf_scale, padding, local, child_offsets);
            let cr = local
                .get(&(child.as_ptr() as usize))
                .map_or(0.0, |c| c.r);
            sibs.push(PackCircle::from_radius(cr + half_pad));
        }

        let enc_r = pack_siblings(&mut sibs) + half_pad;
        for (child, placed) in ch.iter().zip(&sibs) {
            let c_ptr = child.as_ptr() as usize;
            child_offsets.insert(c_ptr, (placed.x, placed.y));
            if let Some(entry) = local.get_mut(&c_ptr) {
                entry.x = placed.x;
                entry.y = placed.y;
            }
        }
        local.insert(ptr, PackCircle::new(0.0, 0.0, enc_r));
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_packed_circles(
        node: NodeRef<T>,
        cx: f64,
        cy: f64,
        target_root_r: f64,
        scale: f64,
        explicit_radius: bool,
        depth: usize,
        weights: &HashMap<usize, f64>,
        local: &HashMap<usize, PackCircle>,
        child_offsets: &HashMap<usize, (f64, f64)>,
        out: &mut Vec<HierarchyCircle<T>>,
    ) {
        let ptr = node.as_ptr() as usize;
        let raw_r = local.get(&ptr).map_or(0.0, |c| c.r);
        let r = if depth == 0 && !explicit_radius {
            target_root_r
        } else {
            raw_r * scale
        };
        let value = weight_of(&node, weights);
        out.push(hierarchy_circle(node.clone(), cx, cy, r, depth, value));

        for child in children(&node) {
            let c_ptr = child.as_ptr() as usize;
            let (ox, oy) = child_offsets.get(&c_ptr).copied().unwrap_or((0.0, 0.0));
            Self::emit_packed_circles(
                child,
                cx + ox * scale,
                cy + oy * scale,
                target_root_r,
                scale,
                explicit_radius,
                depth + 1,
                weights,
                local,
                child_offsets,
                out,
            );
        }
    }
}

impl<T> ClusterLayout<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn size(mut self, size: (f64, f64)) -> Self {
        self.size = size;
        self.node_size = None;
        self
    }

    pub fn node_size(mut self, size: (f64, f64)) -> Self {
        self.node_size = Some(size);
        self.size = size;
        self
    }

    pub fn separation(
        mut self,
        separation: fn(&HierarchyNode<T>, &HierarchyNode<T>) -> f64,
    ) -> Self {
        self.separation = separation;
        self
    }

    pub fn layout(&self, root: NodeRef<T>)
    where
        T: Clone + 'static,
    {
        let leaf_nodes = leaves(root.clone());
        self.position_leaves(&leaf_nodes);
        let (root_breadth, root_height) = first_walk_cluster(root.clone());

        if let Some((node_width, node_height)) = self.node_size {
            HierarchyNode::each(root, |node| {
                let (breadth, height) = {
                    let n = node.borrow();
                    (n.x, n.y)
                };
                let mut n = node.borrow_mut();
                n.x = (root_height - height) * node_width;
                n.y = (breadth - root_breadth) * node_height;
            });
            return;
        }

        let (extent_min, extent_max) = match (leaf_nodes.first(), leaf_nodes.last()) {
            (Some(first), Some(last)) => {
                let first_x = first.borrow().x;
                let last_x = last.borrow().x;
                let pad_before = {
                    let (f, l) = (first.borrow(), last.borrow());
                    (self.separation)(&f, &l) / 2.0
                };
                let pad_after = {
                    let (f, l) = (first.borrow(), last.borrow());
                    (self.separation)(&l, &f) / 2.0
                };
                (first_x - pad_before, last_x + pad_after)
            }
            _ => (0.0, 1.0),
        };
        let span = extent_max - extent_min;
        let breadth_scale = (span.is_finite() && span > 0.0).then(|| self.size.1 / span);

        HierarchyNode::each(root, |node| {
            let (breadth, height) = {
                let n = node.borrow();
                (n.x, n.y)
            };
            let mut n = node.borrow_mut();
            n.y = match breadth_scale {
                Some(scale) => (breadth - extent_min) * scale,
                None => self.size.1 / 2.0,
            };
            n.x = if root_height > 0.0 {
                (1.0 - height / root_height) * self.size.0
            } else {
                0.0
            };
        });
    }

    pub fn try_layout(&self, root: NodeRef<T>) -> Result<(), HierarchyError>
    where
        T: Clone + 'static,
    {
        if let Some((node_width, node_height)) = self.node_size {
            validate_layout_dimension("node_width", node_width)?;
            validate_layout_dimension("node_height", node_height)?;
        } else {
            validate_layout_dimension("width", self.size.0)?;
            validate_layout_dimension("height", self.size.1)?;
        }
        validate_separation(root.clone(), self.separation)?;
        self.layout(root);
        Ok(())
    }

    fn position_leaves(&self, leaves: &[NodeRef<T>]) {
        let Some(first) = leaves.first() else {
            return;
        };

        first.borrow_mut().x = 0.0;
        for pair in leaves.windows(2) {
            let previous_x = pair[0].borrow().x;
            let separation = {
                let previous = pair[0].borrow();
                let current = pair[1].borrow();
                (self.separation)(&current, &previous)
            };
            pair[1].borrow_mut().x = previous_x + separation;
        }
    }
}

fn default_separation<T>(a: &HierarchyNode<T>, b: &HierarchyNode<T>) -> f64 {
    if a.parent
        .as_ref()
        .and_then(std::rc::Weak::upgrade)
        .map(|p| p.as_ptr())
        == b.parent
            .as_ref()
            .and_then(std::rc::Weak::upgrade)
            .map(|p| p.as_ptr())
    {
        1.0
    } else {
        2.0
    }
}

fn validate_common<T>(
    size: (f64, f64),
    padding: f64,
    root: NodeRef<T>,
) -> Result<(), HierarchyError> {
    validate_layout_dimension("width", size.0)?;
    validate_layout_dimension("height", size.1)?;
    validate_layout_padding(padding)?;
    validate_node_values(root)
}

fn validate_node_values<T>(root: NodeRef<T>) -> Result<(), HierarchyError> {
    let mut index = 0;
    let mut error = None;
    HierarchyNode::each(root, |node| {
        if error.is_some() {
            return;
        }
        if let Some(value) = node.borrow().value {
            if !value.is_finite() {
                error = Some(HierarchyError::NonFiniteValue {
                    node_index: index,
                    value,
                });
            } else if value < 0.0 {
                error = Some(HierarchyError::NegativeValue {
                    node_index: index,
                    value,
                });
            }
        }
        index += 1;
    });
    error.map_or(Ok(()), Err)
}

fn validate_separation<T>(
    root: NodeRef<T>,
    separation: fn(&HierarchyNode<T>, &HierarchyNode<T>) -> f64,
) -> Result<(), HierarchyError>
where
    T: Clone + 'static,
{
    for pair in leaves(root).windows(2) {
        let left = pair[0].borrow();
        let right = pair[1].borrow();
        let value = separation(&left, &right);
        if !value.is_finite() {
            return Err(HierarchyError::NonFiniteLayoutSeparation { value });
        }
        if value < 0.0 {
            return Err(HierarchyError::NegativeLayoutSeparation { value });
        }
    }
    Ok(())
}

fn children<T>(node: &NodeRef<T>) -> Vec<NodeRef<T>> {
    node.borrow().children.clone().unwrap_or_default()
}

fn memoize_subtree_weights<T>(node: &NodeRef<T>, weights: &mut HashMap<usize, f64>) -> f64 {
    let ch = children(node);
    let mut child_sum = 0.0;
    for child in &ch {
        child_sum += memoize_subtree_weights(child, weights);
    }

    let w = if let Some(value) = node.borrow().value {
        sanitize_weight(value)
    } else if ch.is_empty() {
        1.0
    } else {
        child_sum.max(0.0)
    };
    weights.insert(node.as_ptr() as usize, w);
    w
}

#[inline]
fn weight_of<T>(node: &NodeRef<T>, weights: &HashMap<usize, f64>) -> f64 {
    weights.get(&(node.as_ptr() as usize)).copied().unwrap_or(0.0)
}

fn sanitize_weight(value: f64) -> f64 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        0.0
    }
}

fn inset_rect(x0: f64, y0: f64, x1: f64, y1: f64, padding: f64) -> (f64, f64, f64, f64) {
    inset_rect_sides(x0, y0, x1, y1, padding, padding, padding, padding)
}

#[allow(clippy::too_many_arguments)]
fn inset_rect_sides(
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    top: f64,
    right: f64,
    bottom: f64,
    left: f64,
) -> (f64, f64, f64, f64) {
    let nx0 = x0 + left.max(0.0);
    let nx1 = x1 - right.max(0.0);
    let ny0 = y0 + top.max(0.0);
    let ny1 = y1 - bottom.max(0.0);
    let (fx0, fx1) = if nx0 <= nx1 {
        (nx0, nx1)
    } else {
        let mid = f64::midpoint(x0, x1);
        (mid, mid)
    };
    let (fy0, fy1) = if ny0 <= ny1 {
        (ny0, ny1)
    } else {
        let mid = f64::midpoint(y0, y1);
        (mid, mid)
    };
    (fx0, fy0, fx1, fy1)
}

fn max_depth<T>(node: NodeRef<T>, depth: usize) -> usize {
    let ch = children(&node);
    if ch.is_empty() {
        depth
    } else {
        ch.into_iter()
            .map(|child| max_depth(child, depth + 1))
            .max()
            .unwrap_or(depth)
    }
}

fn leaves<T>(root: NodeRef<T>) -> Vec<NodeRef<T>>
where
    T: Clone + 'static,
{
    let mut result = Vec::new();
    HierarchyNode::each(root, |node| {
        if children(&node).is_empty() {
            result.push(node);
        }
    });
    result
}

fn first_walk_cluster<T>(node: NodeRef<T>) -> (f64, f64) {
    let node_children = children(&node);
    if node_children.is_empty() {
        node.borrow_mut().y = 0.0;
        return (node.borrow().x, 0.0);
    }

    let mut sum_x = 0.0;
    let mut max_height = 0.0f64;
    for child in &node_children {
        let (child_x, child_height) = first_walk_cluster(child.clone());
        sum_x += child_x;
        max_height = max_height.max(child_height);
    }
    let mean_x = sum_x / node_children.len() as f64;
    let height = max_height + 1.0;
    let mut n = node.borrow_mut();
    n.x = mean_x;
    n.y = height;
    (mean_x, height)
}

#[cfg(test)]
mod tests {
    use super::{
        ClusterLayout, HierarchyError, HierarchyNode, PackCircle, PackLayout, PartitionLayout,
        TreemapLayout, TreemapTileMethod, pack_enclose, pack_siblings,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn treemap_returns_first_class_rectangles() {
        let (root, left, right) = valued_tree();

        let rects = TreemapLayout::new()
            .size((120.0, 80.0))
            .padding(2.0)
            .try_layout(root)
            .unwrap();

        assert_eq!(rects.len(), 3);
        assert_eq!(rects[0].x0, 0.0);
        assert_eq!(rects[0].y0, 0.0);
        assert_eq!(rects[0].x1, 120.0);
        assert_eq!(rects[0].y1, 80.0);

        let left_rect = rects
            .iter()
            .find(|rect| Rc::ptr_eq(&rect.node, &left))
            .unwrap();
        let right_rect = rects
            .iter()
            .find(|rect| Rc::ptr_eq(&rect.node, &right))
            .unwrap();
        assert_eq!(left_rect.depth, 1);
        assert!(left_rect.x0 >= 2.0);
        assert!(right_rect.x1 <= 118.0);
        assert!(left_rect.x1 < right_rect.x1);
    }

    #[test]
    fn treemap_squarify_and_binary_preserve_area_proportions() {
        let root = HierarchyNode::new("root");
        let vals = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let mut ch = Vec::new();
        for &v in &vals {
            let n = HierarchyNode::new("leaf");
            n.borrow_mut().value = Some(v);
            ch.push(n);
        }
        root.borrow_mut().set_children(&root, ch);
        root.borrow_mut().value = Some(vals.iter().sum());

        for method in [
            TreemapTileMethod::Squarify,
            TreemapTileMethod::Resquarify,
            TreemapTileMethod::Binary,
            TreemapTileMethod::Slice,
            TreemapTileMethod::Dice,
        ] {
            let rects = TreemapLayout::new()
                .size((600.0, 400.0))
                .tile(method)
                .try_layout(root.clone())
                .unwrap();
            let leaf_area: f64 = rects
                .iter()
                .filter(|r| r.depth == 1)
                .map(|r| (r.x1 - r.x0) * (r.y1 - r.y0))
                .sum();
            assert!(
                (leaf_area - 600.0 * 400.0).abs() < 1e-6,
                "method {method:?} did not conserve area: {leaf_area}"
            );
        }
    }

    #[test]
    fn partition_returns_depth_banded_rectangles() {
        let (root, left, right) = valued_tree();

        let rects = PartitionLayout::new()
            .size((120.0, 90.0))
            .try_layout(root.clone())
            .unwrap();

        let root_rect = rects
            .iter()
            .find(|rect| Rc::ptr_eq(&rect.node, &root))
            .unwrap();
        let left_rect = rects
            .iter()
            .find(|rect| Rc::ptr_eq(&rect.node, &left))
            .unwrap();
        let right_rect = rects
            .iter()
            .find(|rect| Rc::ptr_eq(&rect.node, &right))
            .unwrap();

        assert_eq!(root_rect.y0, 0.0);
        assert_eq!(root_rect.y1, 45.0);
        assert_eq!(left_rect.y0, 45.0);
        assert_eq!(left_rect.y1, 90.0);
        assert!(left_rect.x1 < right_rect.x1);
    }

    #[test]
    fn pack_returns_bounded_circles() {
        let (root, left, right) = valued_tree();

        let circles = PackLayout::new()
            .size((100.0, 80.0))
            .padding(2.0)
            .try_layout(root.clone())
            .unwrap();

        assert_eq!(circles.len(), 3);
        let root_circle = circles
            .iter()
            .find(|circle| Rc::ptr_eq(&circle.node, &root))
            .unwrap();
        assert_eq!(root_circle.x, 50.0);
        assert_eq!(root_circle.y, 40.0);
        assert_eq!(root_circle.r, 40.0);

        for node in [left, right] {
            let circle = circles
                .iter()
                .find(|circle| Rc::ptr_eq(&circle.node, &node))
                .unwrap();
            assert!(circle.x - circle.r >= -1e-9);
            assert!(circle.y - circle.r >= -1e-9);
            assert!(circle.x + circle.r <= 100.0 + 1e-9);
            assert!(circle.y + circle.r <= 80.0 + 1e-9);
        }
    }

    #[test]
    fn pack_siblings_never_overlaps_for_large_k() {
        let mut circles: Vec<PackCircle> = (1..=30)
            .map(|i| PackCircle::from_radius(f64::from((i * 7 % 19) + 1)))
            .collect();
        let enc_r = pack_siblings(&mut circles);
        let enc = pack_enclose(&circles);
        assert!((enc.r - enc_r).abs() < 1e-6);

        for i in 0..circles.len() {
            let ci = circles[i];
            assert!(ci.x.hypot(ci.y) + ci.r <= enc_r + 1e-5);
            for cj in &circles[(i + 1)..] {
                let dist = (ci.x - cj.x).hypot(ci.y - cj.y);
                assert!(
                    dist + 1e-5 >= ci.r + cj.r,
                    "overlap between circles: dist={dist}, r_sum={}",
                    ci.r + cj.r
                );
            }
        }
    }

    #[test]
    fn pack_siblings_handles_shrinking_radii_at_scale() {
        // Harmonic radii in descending order: tiny circles tile the
        // perimeter and keep the front chain long, the case that made
        // closest-pair selection by full rescan quadratic.
        let n = 2_000u32;
        let mut circles: Vec<PackCircle> = (0..n)
            .map(|i| PackCircle::from_radius(1.0 / f64::from(i + 1)))
            .collect();
        let enc_r = pack_siblings(&mut circles);
        assert!(enc_r.is_finite() && enc_r > 0.0);
        for i in 0..circles.len() {
            let ci = circles[i];
            assert!(ci.x.hypot(ci.y) + ci.r <= enc_r + 1e-4);
            for cj in &circles[(i + 1)..] {
                let dist = (ci.x - cj.x).hypot(ci.y - cj.y);
                assert!(
                    dist + 1e-4 >= ci.r + cj.r,
                    "overlap: dist={dist}, r_sum={}",
                    ci.r + cj.r
                );
            }
        }
    }

    #[test]
    fn cluster_is_a_public_coordinate_layout() {
        let (root, first_leaf, second_leaf, third_leaf) = cluster_tree();

        ClusterLayout::<()>::new()
            .size((200.0, 120.0))
            .separation(|_, _| 1.0)
            .try_layout(root.clone())
            .unwrap();

        assert_eq!(root.borrow().x, 0.0);
        assert_eq!(first_leaf.borrow().y, 20.0);
        assert_eq!(second_leaf.borrow().y, 60.0);
        assert_eq!(third_leaf.borrow().y, 100.0);
        for leaf in [&first_leaf, &second_leaf, &third_leaf] {
            assert_eq!(leaf.borrow().x, 200.0);
        }
    }

    #[test]
    fn checked_layouts_reject_invalid_padding_and_values() {
        let (root, _, _) = valued_tree();

        assert_eq!(
            TreemapLayout::new()
                .padding(-1.0)
                .try_layout(root.clone())
                .err()
                .unwrap(),
            HierarchyError::NegativeLayoutPadding { value: -1.0 }
        );

        root.borrow_mut().value = Some(f64::NAN);
        assert!(matches!(
            PackLayout::new().try_layout(root),
            Err(HierarchyError::NonFiniteValue {
                node_index: 0,
                value,
            }) if value.is_nan()
        ));
    }

    type NumberNode = Rc<RefCell<HierarchyNode<&'static str>>>;

    fn valued_tree() -> (NumberNode, NumberNode, NumberNode) {
        let root = HierarchyNode::new("root");
        let left = HierarchyNode::new("left");
        let right = HierarchyNode::new("right");
        root.borrow_mut()
            .set_children(&root, vec![left.clone(), right.clone()]);

        left.borrow_mut().value = Some(1.0);
        right.borrow_mut().value = Some(3.0);
        root.borrow_mut().value = Some(4.0);

        (root, left, right)
    }

    type UnitNode = Rc<RefCell<HierarchyNode<()>>>;

    #[test]
    fn cluster_aligns_leaves_of_varying_depth_at_max_radius() {
        let root = HierarchyNode::new(());
        let a = HierarchyNode::new(());
        let b = HierarchyNode::new(());
        let c_branch = HierarchyNode::new(());
        let c = HierarchyNode::new(());
        let a1 = HierarchyNode::new(());
        let a2 = HierarchyNode::new(());
        let b1 = HierarchyNode::new(());
        let c1 = HierarchyNode::new(());
        a.borrow_mut()
            .set_children(&a, vec![a1.clone(), a2.clone()]);
        b.borrow_mut().set_children(&b, vec![b1.clone()]);
        c.borrow_mut().set_children(&c, vec![c1.clone()]);
        c_branch
            .borrow_mut()
            .set_children(&c_branch, vec![c.clone()]);
        root.borrow_mut()
            .set_children(&root, vec![a.clone(), b.clone(), c_branch.clone()]);

        ClusterLayout::<()>::new()
            .size((300.0, 12.0))
            .separation(|_, _| 1.0)
            .try_layout(root.clone())
            .unwrap();

        for leaf in [&a1, &a2, &b1, &c1] {
            assert_eq!(leaf.borrow().x, 300.0);
        }
        assert_eq!(root.borrow().x, 0.0);
        for node in [&a, &b, &c] {
            assert!((node.borrow().x - 200.0).abs() < 1e-9);
        }
        assert!((c_branch.borrow().x - 100.0).abs() < 1e-9);
        assert_eq!(a1.borrow().y, 1.5);
        assert_eq!(a2.borrow().y, 4.5);
        assert_eq!(b1.borrow().y, 7.5);
        assert_eq!(c1.borrow().y, 10.5);
        assert!((root.borrow().y - 7.0).abs() < 1e-9);
    }

    fn cluster_tree() -> (UnitNode, UnitNode, UnitNode, UnitNode) {
        let root = HierarchyNode::new(());
        let group = HierarchyNode::new(());
        let first_leaf = HierarchyNode::new(());
        let second_leaf = HierarchyNode::new(());
        let third_leaf = HierarchyNode::new(());

        group
            .borrow_mut()
            .set_children(&group, vec![first_leaf.clone(), second_leaf.clone()]);
        root.borrow_mut()
            .set_children(&root, vec![group, third_leaf.clone()]);

        (root, first_leaf, second_leaf, third_leaf)
    }
}
