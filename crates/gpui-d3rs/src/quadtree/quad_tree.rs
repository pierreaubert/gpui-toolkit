use super::extent::Extent;
use super::quad_node::{Aggregate, QuadNode};
use super::quad_point::QuadPoint;
use std::fmt;

const NONE_IDX: u32 = u32::MAX;

#[inline]
fn fast_midpoint(a: f64, b: f64) -> f64 {
    // Overflow-safe, branchless midpoint for finite quadtree bounds.
    // Exact for the power-of-two extents produced by `QuadTree::cover`.
    a.mul_add(0.5, b * 0.5)
}

#[derive(Debug, Clone)]
pub(super) enum ArenaNode {
    /// Leaf pointing to the head index in `points` (`next == NONE_IDX` terminates the chain).
    Leaf { head: u32 },
    /// Internal node with four child indices (`[NW, NE, SW, SE]`, `NONE_IDX` = empty)
    /// and an optional aggregate.
    Internal {
        children: [u32; 4],
        aggregate: Option<Aggregate>,
    },
}

#[derive(Debug, Clone)]
pub(super) struct ArenaPoint<T> {
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) data: T,
    pub(super) next: u32,
}

/// `QuadTree` for 2D spatial indexing
///
/// A quadtree recursively partitions 2D space into quadrants, enabling efficient
/// spatial queries like nearest neighbor search. Backed by a flat contiguous
/// node/point arena to avoid per-node heap allocations.
#[derive(Debug, Clone)]
pub struct QuadTree<T> {
    /// Flat arena of internal and leaf nodes
    pub(super) nodes: Vec<ArenaNode>,
    /// Flat arena of points (coincident points chain via `ArenaPoint::next`)
    pub(super) points: Vec<ArenaPoint<T>>,
    /// Index of the root node in `nodes`, or `NONE_IDX` when empty
    pub(super) root: u32,
    /// Bounding box of the tree
    pub(super) extent: Option<Extent>,
    /// Number of points in the tree
    pub(super) size: usize,
}

/// Recoverable errors for checked quadtree construction and insertion.
#[derive(Debug, Clone, PartialEq)]
pub enum QuadTreeError {
    /// Quadtree coordinates must be finite before they can participate in
    /// extent expansion or spatial search.
    NonFiniteCoordinate {
        /// Index in the source data slice when available.
        index: Option<usize>,
        x: f64,
        y: f64,
    },
}

impl fmt::Display for QuadTreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFiniteCoordinate { index, x, y } => {
                if let Some(index) = index {
                    write!(
                        f,
                        "quadtree point at index {index} has non-finite coordinates: ({x}, {y})"
                    )
                } else {
                    write!(f, "quadtree point has non-finite coordinates: ({x}, {y})")
                }
            }
        }
    }
}

impl std::error::Error for QuadTreeError {}

impl<T: Clone> Default for QuadTree<T> {
    fn default() -> Self {
        Self::new()
    }
}

const MAX_QUADTREE_DEPTH: u8 = 64;

impl<T: Clone> QuadTree<T> {
    /// Create a new empty quadtree
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            points: Vec::new(),
            root: NONE_IDX,
            extent: None,
            size: 0,
        }
    }

    /// Create an empty quadtree with pre-allocated arena capacity for `point_capacity` points.
    pub fn with_capacity(point_capacity: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(point_capacity.saturating_mul(2)),
            points: Vec::with_capacity(point_capacity),
            root: NONE_IDX,
            extent: None,
            size: 0,
        }
    }

    /// Clear all points and nodes while retaining the underlying arena buffers
    /// for allocation-free reuse across simulation ticks.
    pub fn clear(&mut self) {
        self.nodes.clear();
        self.points.clear();
        self.root = NONE_IDX;
        self.extent = None;
        self.size = 0;
    }

    /// Shrink retained arena buffers if they exceed `max_points`.
    pub fn shrink_arena_to(&mut self, max_points: usize) {
        if self.points.capacity() > max_points {
            self.points.shrink_to(max_points);
        }
        let max_nodes = max_points.saturating_mul(2);
        if self.nodes.capacity() > max_nodes {
            self.nodes.shrink_to(max_nodes);
        }
    }

    /// Reset and rebuild the quadtree from `data` while reusing existing arena capacity.
    pub fn reset_from_data<F, G>(&mut self, data: &[T], x: F, y: G)
    where
        F: Fn(&T) -> f64,
        G: Fn(&T) -> f64,
    {
        self.clear();
        if data.is_empty() {
            return;
        }

        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        let mut finite_count = 0usize;

        for item in data {
            let px = x(item);
            let py = y(item);
            if px.is_finite() && py.is_finite() {
                x0 = x0.min(px);
                y0 = y0.min(py);
                x1 = x1.max(px);
                y1 = y1.max(py);
                finite_count += 1;
            }
        }

        if finite_count == 0 {
            return;
        }

        self.points.reserve(finite_count);
        self.nodes.reserve(finite_count.saturating_mul(2));
        self.cover(x0, y0);
        self.cover(x1, y1);

        for item in data {
            let px = x(item);
            let py = y(item);
            if px.is_finite() && py.is_finite() {
                self.add_covered(px, py, item.clone());
            }
        }
    }

    /// Reset and rebuild the quadtree from an iterator of `(x, y, data)` tuples,
    /// reusing existing arena buffers without cloning data.
    pub fn reset_from_points<I>(&mut self, iter: I, x0: f64, y0: f64, x1: f64, y1: f64, len_hint: usize)
    where
        I: IntoIterator<Item = (f64, f64, T)>,
    {
        self.clear();
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            return;
        }
        self.points.reserve(len_hint);
        self.nodes.reserve(len_hint.saturating_mul(2));
        self.cover(x0, y0);
        self.cover(x1, y1);
        for (px, py, data) in iter {
            if px.is_finite() && py.is_finite() {
                self.add_covered(px, py, data);
            }
        }
    }

    /// Create a quadtree from data with accessor functions
    ///
    /// # Arguments
    /// * `data` - Slice of data items
    /// * `x` - Function to extract x coordinate
    /// * `y` - Function to extract y coordinate
    pub fn from_data<F, G>(data: &[T], x: F, y: G) -> Self
    where
        F: Fn(&T) -> f64,
        G: Fn(&T) -> f64,
    {
        let mut tree = Self::with_capacity(data.len());
        tree.reset_from_data(data, x, y);
        tree
    }

    /// Create a quadtree from data, returning an error for the first non-finite
    /// coordinate instead of silently skipping it.
    pub fn try_from_data<F, G>(data: &[T], x: F, y: G) -> Result<Self, QuadTreeError>
    where
        F: Fn(&T) -> f64,
        G: Fn(&T) -> f64,
    {
        let mut tree = Self::with_capacity(data.len());
        tree.try_add_all(data, x, y)?;
        Ok(tree)
    }

    /// Expand the extent to cover the given point
    pub fn cover(&mut self, x: f64, y: f64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }

        match &mut self.extent {
            None => {
                // Initialize with a unit square centered on the point
                let x0 = x.floor();
                let y0 = y.floor();
                self.extent = Some(Extent::new(x0, y0, x0 + 1.0, y0 + 1.0));
            }
            Some(ext) => {
                // Expand to cover the point, doubling size as needed
                let mut x0 = ext.x0;
                let mut y0 = ext.y0;
                let mut x1 = ext.x1;
                let mut y1 = ext.y1;

                while x < x0 || x >= x1 || y < y0 || y >= y1 {
                    let i = usize::from(y < y0) << 1 | usize::from(x < x0);
                    let z = x1 - x0;
                    if !z.is_finite() || z <= 0.0 || z > f64::MAX / 4.0 {
                        x0 = x0.min(x);
                        y0 = y0.min(y);
                        x1 = x1.max(x);
                        y1 = y1.max(y);
                        break;
                    }

                    match i {
                        0 => {
                            // Point is to SE - expand NW
                            x1 = x0 + z * 2.0;
                            y1 = y0 + z * 2.0;
                        }
                        1 => {
                            // Point is to SW - expand NE
                            x0 -= z;
                            x1 = x0 + z * 2.0;
                            y1 = y0 + z * 2.0;
                        }
                        2 => {
                            // Point is to NE - expand SW
                            x1 = x0 + z * 2.0;
                            y0 -= z;
                            y1 = y0 + z * 2.0;
                        }
                        3 => {
                            // Point is to NW - expand SE
                            x0 -= z;
                            y0 -= z;
                            x1 = x0 + z * 2.0;
                            y1 = y0 + z * 2.0;
                        }
                        _ => unreachable!(),
                    }

                    // Wrap existing root in new internal node
                    // D3.js places old node at parent[i] where i is the cover direction
                    if self.root != NONE_IDX {
                        let old_root = self.root;
                        let mut children = [NONE_IDX; 4];
                        children[i] = old_root;
                        let new_root = self.nodes.len() as u32;
                        self.nodes.push(ArenaNode::Internal {
                            children,
                            aggregate: None,
                        });
                        self.root = new_root;
                    }
                }

                self.extent = Some(Extent::new(x0, y0, x1, y1));
            }
        }
    }

    /// Add a point to the quadtree
    pub fn add(&mut self, x: f64, y: f64, data: T) -> &mut Self {
        if !x.is_finite() || !y.is_finite() {
            return self;
        }

        self.cover(x, y);
        self.add_covered(x, y, data);
        self
    }

    /// Insert a finite point whose coordinates are already covered by `self.extent`.
    #[inline]
    fn add_covered(&mut self, px: f64, py: f64, data: T) {
        self.size += 1;

        let point_idx = self.points.len() as u32;
        self.points.push(ArenaPoint {
            x: px,
            y: py,
            data,
            next: NONE_IDX,
        });

        let ext = self.extent.unwrap();
        if self.root == NONE_IDX {
            let leaf_idx = self.nodes.len() as u32;
            self.nodes.push(ArenaNode::Leaf { head: point_idx });
            self.root = leaf_idx;
            return;
        }

        let mut cur_idx = self.root;
        let mut x0 = ext.x0;
        let mut y0 = ext.y0;
        let mut x1 = ext.x1;
        let mut y1 = ext.y1;
        let mut depth: u8 = 0;

        loop {
            match &mut self.nodes[cur_idx as usize] {
                ArenaNode::Internal {
                    children,
                    aggregate,
                } => {
                    let xm = fast_midpoint(x0, x1);
                    let ym = fast_midpoint(y0, y1);
                    let q = Self::quadrant(px, py, xm, ym);
                    let child = children[q];
                    if aggregate.is_some() {
                        *aggregate = None;
                    }
                    if child == NONE_IDX {
                        let leaf_idx = self.nodes.len() as u32;
                        self.nodes.push(ArenaNode::Leaf { head: point_idx });
                        if let ArenaNode::Internal {
                            ref mut children, ..
                        } = self.nodes[cur_idx as usize]
                        {
                            children[q] = leaf_idx;
                        }
                        return;
                    }
                    let (nx0, ny0, nx1, ny1) = Self::child_extent(q, x0, y0, x1, y1, xm, ym);
                    cur_idx = child;
                    x0 = nx0;
                    y0 = ny0;
                    x1 = nx1;
                    y1 = ny1;
                    depth = depth.saturating_add(1);
                }
                ArenaNode::Leaf { head } => {
                    let head = *head;
                    let ex = self.points[head as usize].x;
                    let ey = self.points[head as usize].y;
                    let xm = fast_midpoint(x0, x1);
                    let ym = fast_midpoint(y0, y1);
                    let cannot_subdivide = depth >= MAX_QUADTREE_DEPTH
                        || ((xm == x0 || xm == x1) && (ym == y0 || ym == y1));
                    // Chain only exact coincident coordinates (or when MAX_QUADTREE_DEPTH / f64 ULP limit is reached)
                    if (ex == px && ey == py) || cannot_subdivide {
                        let old_next = self.points[head as usize].next;
                        self.points[point_idx as usize].next = old_next;
                        self.points[head as usize].next = point_idx;
                        return;
                    }
                    let old_q = Self::quadrant(ex, ey, xm, ym);
                    let new_q = Self::quadrant(px, py, xm, ym);
                    if old_q != new_q {
                        let old_leaf = self.nodes.len() as u32;
                        self.nodes.push(ArenaNode::Leaf { head });
                        let new_leaf = self.nodes.len() as u32;
                        self.nodes.push(ArenaNode::Leaf { head: point_idx });
                        let mut children = [NONE_IDX; 4];
                        children[old_q] = old_leaf;
                        children[new_q] = new_leaf;
                        self.nodes[cur_idx as usize] = ArenaNode::Internal {
                            children,
                            aggregate: None,
                        };
                        return;
                    }
                    let child_leaf = self.nodes.len() as u32;
                    self.nodes.push(ArenaNode::Leaf { head });
                    let mut children = [NONE_IDX; 4];
                    children[old_q] = child_leaf;
                    self.nodes[cur_idx as usize] = ArenaNode::Internal {
                        children,
                        aggregate: None,
                    };
                    let (nx0, ny0, nx1, ny1) = Self::child_extent(old_q, x0, y0, x1, y1, xm, ym);
                    cur_idx = child_leaf;
                    x0 = nx0;
                    y0 = ny0;
                    x1 = nx1;
                    y1 = ny1;
                    depth = depth.saturating_add(1);
                }
            }
        }
    }

    /// Add a point to the quadtree, returning an error for non-finite
    /// coordinates instead of silently ignoring the point.
    pub fn try_add(&mut self, x: f64, y: f64, data: T) -> Result<&mut Self, QuadTreeError> {
        validate_coordinate(None, x, y)?;
        Ok(self.add(x, y, data))
    }

    /// Determine which quadrant a point belongs to
    /// D3.js convention: i = (bottom << 1) | right
    /// Returns: 0=NW (left, top), 1=NE (right, top), 2=SW (left, bottom), 3=SE (right, bottom)
    #[inline]
    pub(super) fn quadrant(x: f64, y: f64, xm: f64, ym: f64) -> usize {
        let right = x >= xm;
        let bottom = y >= ym;
        usize::from(bottom) << 1 | usize::from(right)
    }

    #[inline]
    pub(super) fn child_extent(
        i: usize,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        xm: f64,
        ym: f64,
    ) -> (f64, f64, f64, f64) {
        // D3.js convention: 0=NW, 1=NE, 2=SW, 3=SE
        match i {
            0 => (x0, y0, xm, ym), // NW (left, top)
            1 => (xm, y0, x1, ym), // NE (right, top)
            2 => (x0, ym, xm, y1), // SW (left, bottom)
            3 => (xm, ym, x1, y1), // SE (right, bottom)
            _ => unreachable!(),
        }
    }

    /// Add multiple points to the quadtree
    pub fn add_all<F, G>(&mut self, data: &[T], x: F, y: G) -> &mut Self
    where
        F: Fn(&T) -> f64,
        G: Fn(&T) -> f64,
    {
        // First, expand extent to cover all points
        for item in data {
            let px = x(item);
            let py = y(item);
            if px.is_finite() && py.is_finite() {
                self.cover(px, py);
            }
        }

        // Then add all points
        for item in data {
            let px = x(item);
            let py = y(item);
            if px.is_finite() && py.is_finite() {
                self.add(px, py, item.clone());
            }
        }

        self
    }

    /// Add multiple points, returning an error for the first non-finite
    /// coordinate before mutating the tree.
    pub fn try_add_all<F, G>(&mut self, data: &[T], x: F, y: G) -> Result<&mut Self, QuadTreeError>
    where
        F: Fn(&T) -> f64,
        G: Fn(&T) -> f64,
    {
        let mut coordinates = Vec::with_capacity(data.len());
        for (index, item) in data.iter().enumerate() {
            let px = x(item);
            let py = y(item);
            validate_coordinate(Some(index), px, py)?;
            coordinates.push((px, py));
        }

        for (px, py) in &coordinates {
            self.cover(*px, *py);
        }

        for ((px, py), item) in coordinates.into_iter().zip(data) {
            self.add(px, py, item.clone());
        }

        Ok(self)
    }

    /// Remove a point from the quadtree
    ///
    /// Returns true if a point was removed
    pub fn remove(&mut self, x: f64, y: f64) -> bool {
        if !x.is_finite() || !y.is_finite() || self.root == NONE_IDX {
            return false;
        }

        let ext = match &self.extent {
            Some(e) => *e,
            None => return false,
        };

        if !ext.contains(x, y) {
            return false;
        }

        let root = self.root;
        let (new_root, removed) =
            self.remove_from_node(root, x, y, ext.x0, ext.y0, ext.x1, ext.y1);

        self.root = new_root;

        if removed {
            self.size -= 1;
        }

        removed
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "quadtree removal carries node index and bounds explicitly"
    )]
    fn remove_from_node(
        &mut self,
        node_idx: u32,
        x: f64,
        y: f64,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
    ) -> (u32, bool) {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                // Match exact coordinates first so distinct nearby points in a max-depth leaf
                // are never confused, falling back to 1e-12 only if no exact match exists.
                if let Some(new_head) =
                    self.unlink_point(head, |p| p.x == x && p.y == y)
                {
                    if new_head == NONE_IDX {
                        return (NONE_IDX, true);
                    }
                    self.nodes[node_idx as usize] = ArenaNode::Leaf { head: new_head };
                    return (node_idx, true);
                }
                if let Some(new_head) = self.unlink_point(head, |p| {
                    (p.x - x).abs() < 1e-12 && (p.y - y).abs() < 1e-12
                }) {
                    if new_head == NONE_IDX {
                        return (NONE_IDX, true);
                    }
                    self.nodes[node_idx as usize] = ArenaNode::Leaf { head: new_head };
                    return (node_idx, true);
                }
                (node_idx, false)
            }
            ArenaNode::Internal { mut children, .. } => {
                let xm = f64::midpoint(x0, x1);
                let ym = f64::midpoint(y0, y1);
                let i = Self::quadrant(x, y, xm, ym);

                let child = children[i];
                if child == NONE_IDX {
                    (node_idx, false)
                } else {
                    let (nx0, ny0, nx1, ny1) = Self::child_extent(i, x0, y0, x1, y1, xm, ym);
                    let (new_child, removed) =
                        self.remove_from_node(child, x, y, nx0, ny0, nx1, ny1);
                    children[i] = new_child;

                    // Check if we can collapse the node
                    let mut non_empty_count = 0;
                    let mut single_leaf = NONE_IDX;

                    for &c in &children {
                        if c != NONE_IDX {
                            non_empty_count += 1;
                            if matches!(self.nodes[c as usize], ArenaNode::Leaf { .. }) {
                                single_leaf = c;
                            }
                        }
                    }

                    if non_empty_count == 0 {
                        (NONE_IDX, removed)
                    } else if non_empty_count == 1 && single_leaf != NONE_IDX {
                        // Collapse to single leaf
                        (single_leaf, removed)
                    } else {
                        self.nodes[node_idx as usize] = ArenaNode::Internal {
                            children,
                            aggregate: None,
                        };
                        (node_idx, removed)
                    }
                }
            }
        }
    }

    /// Unlink the first point in the chain starting at `head` that matches `pred`.
    /// Returns `Some(new_head)` if a point was removed (`NONE_IDX` if the chain became empty).
    fn unlink_point<F>(&mut self, head: u32, pred: F) -> Option<u32>
    where
        F: Fn(&ArenaPoint<T>) -> bool,
    {
        if pred(&self.points[head as usize]) {
            return Some(self.points[head as usize].next);
        }
        let mut prev = head;
        let mut cur = self.points[head as usize].next;
        while cur != NONE_IDX {
            if pred(&self.points[cur as usize]) {
                let next = self.points[cur as usize].next;
                self.points[prev as usize].next = next;
                return Some(head);
            }
            prev = cur;
            cur = self.points[cur as usize].next;
        }
        None
    }

    /// Remove all points matching the predicate
    pub fn remove_all<F>(&mut self, predicate: F) -> usize
    where
        F: Fn(&T, f64, f64) -> bool,
    {
        let mut points_to_remove: Vec<(f64, f64)> = Vec::new();
        self.visit_points(
            |_, _, _, _, _| true,
            |_, _, _, _, px, py, data| {
                if predicate(data, px, py) {
                    points_to_remove.push((px, py));
                }
            },
        );

        let mut removed = 0;
        for (x, y) in points_to_remove {
            if self.remove(x, y) {
                removed += 1;
            }
        }

        removed
    }

    /// Find the closest point to (x, y) within optional radius
    ///
    /// # Arguments
    /// * `x` - X coordinate to search from
    /// * `y` - Y coordinate to search from
    /// * `radius` - Optional maximum search radius (None for unlimited)
    ///
    /// # Returns
    /// Reference to the closest point's data, or None if no point found
    pub fn find(&self, x: f64, y: f64, radius: Option<f64>) -> Option<&T> {
        if self.root == NONE_IDX {
            return None;
        }
        let ext = self.extent?;
        let mut best: Option<(&T, f64)> = None;
        let mut max_dist_sq = radius.map_or(f64::INFINITY, |r| r * r);

        self.find_recursive(
            self.root,
            x,
            y,
            ext.x0,
            ext.y0,
            ext.x1,
            ext.y1,
            &mut best,
            &mut max_dist_sq,
        );

        best.map(|(data, _)| data)
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "quadtree recursion carries node bounds and search state explicitly"
    )]
    fn find_recursive<'a>(
        &'a self,
        node_idx: u32,
        x: f64,
        y: f64,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        best: &mut Option<(&'a T, f64)>,
        max_dist_sq: &mut f64,
    ) {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let mut cur = head;
                while cur != NONE_IDX {
                    let p = &self.points[cur as usize];
                    let dx = p.x - x;
                    let dy = p.y - y;
                    let dist_sq = dx * dx + dy * dy;

                    if dist_sq < *max_dist_sq {
                        *max_dist_sq = dist_sq;
                        *best = Some((&p.data, dist_sq));
                    }

                    cur = p.next;
                }
            }
            ArenaNode::Internal { children, .. } => {
                let xm = f64::midpoint(x0, x1);
                let ym = f64::midpoint(y0, y1);

                // Visit children in order of distance to query point
                let mut order = [(0, 0.0), (1, 0.0), (2, 0.0), (3, 0.0)];

                for (i, item) in order.iter_mut().enumerate() {
                    let (cx0, cy0, cx1, cy1) = Self::child_extent(i, x0, y0, x1, y1, xm, ym);
                    item.0 = i;
                    item.1 = Self::box_distance_sq(x, y, cx0, cy0, cx1, cy1);
                }

                order.sort_by(|a, b| a.1.total_cmp(&b.1));

                for (i, dist_sq) in order {
                    if dist_sq >= *max_dist_sq {
                        continue;
                    }

                    let child = children[i];
                    if child != NONE_IDX {
                        let (cx0, cy0, cx1, cy1) = Self::child_extent(i, x0, y0, x1, y1, xm, ym);
                        self.find_recursive(child, x, y, cx0, cy0, cx1, cy1, best, max_dist_sq);
                    }
                }
            }
        }
    }

    /// Compute squared distance from point to box
    #[inline]
    pub(super) fn box_distance_sq(x: f64, y: f64, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
        let dx = if x < x0 {
            x0 - x
        } else if x > x1 {
            x - x1
        } else {
            0.0
        };

        let dy = if y < y0 {
            y0 - y
        } else if y > y1 {
            y - y1
        } else {
            0.0
        };

        dx * dx + dy * dy
    }

    /// Zero-allocation pre-order traversal of the flat arena carrying shared mutable state.
    ///
    /// For internal nodes, calls `on_internal(state, x0, y0, x1, y1, aggregate) -> bool`
    /// (returning `true` visits children, `false` prunes the subtree).
    /// For leaf nodes, calls `on_leaf(state, x0, y0, x1, y1, px, py, &data)` for every
    /// point stored in the leaf.
    pub fn visit_points_with<S, FI, FL>(&self, state: &mut S, mut on_internal: FI, mut on_leaf: FL)
    where
        FI: FnMut(&mut S, f64, f64, f64, f64, Option<Aggregate>) -> bool,
        FL: FnMut(&mut S, f64, f64, f64, f64, f64, f64, &T),
    {
        if self.root != NONE_IDX
            && let Some(ext) = self.extent
        {
            self.visit_points_recursive(
                self.root,
                ext.x0,
                ext.y0,
                ext.x1,
                ext.y1,
                state,
                &mut on_internal,
                &mut on_leaf,
            );
        }
    }

    /// Zero-allocation pre-order traversal of the flat arena.
    ///
    /// For internal nodes, calls `on_internal(x0, y0, x1, y1, aggregate) -> bool`
    /// (returning `true` visits children, `false` prunes the subtree).
    /// For leaf nodes, calls `on_leaf(x0, y0, x1, y1, px, py, &data)` for every
    /// point stored in the leaf.
    pub fn visit_points<FI, FL>(&self, mut on_internal: FI, mut on_leaf: FL)
    where
        FI: FnMut(f64, f64, f64, f64, Option<Aggregate>) -> bool,
        FL: FnMut(f64, f64, f64, f64, f64, f64, &T),
    {
        self.visit_points_with(
            &mut (),
            |(), x0, y0, x1, y1, agg| on_internal(x0, y0, x1, y1, agg),
            |(), x0, y0, x1, y1, px, py, data| on_leaf(x0, y0, x1, y1, px, py, data),
        );
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "arena traversal carries node index, bounds, shared state, and split callbacks"
    )]
    fn visit_points_recursive<S, FI, FL>(
        &self,
        node_idx: u32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        state: &mut S,
        on_internal: &mut FI,
        on_leaf: &mut FL,
    ) where
        FI: FnMut(&mut S, f64, f64, f64, f64, Option<Aggregate>) -> bool,
        FL: FnMut(&mut S, f64, f64, f64, f64, f64, f64, &T),
    {
        match &self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let mut cur = *head;
                while cur != NONE_IDX {
                    let p = &self.points[cur as usize];
                    on_leaf(state, x0, y0, x1, y1, p.x, p.y, &p.data);
                    cur = p.next;
                }
            }
            ArenaNode::Internal {
                children,
                aggregate,
            } => {
                if !on_internal(state, x0, y0, x1, y1, *aggregate) {
                    return;
                }
                let xm = fast_midpoint(x0, x1);
                let ym = fast_midpoint(y0, y1);
                let [c0, c1, c2, c3] = *children;
                if c0 != NONE_IDX {
                    self.visit_points_recursive(c0, x0, y0, xm, ym, state, on_internal, on_leaf);
                }
                if c1 != NONE_IDX {
                    self.visit_points_recursive(c1, xm, y0, x1, ym, state, on_internal, on_leaf);
                }
                if c2 != NONE_IDX {
                    self.visit_points_recursive(c2, x0, ym, xm, y1, state, on_internal, on_leaf);
                }
                if c3 != NONE_IDX {
                    self.visit_points_recursive(c3, xm, ym, x1, y1, state, on_internal, on_leaf);
                }
            }
        }
    }

    /// Specialized Barnes-Hut center-of-mass traversal for many-body forces.
    ///
    /// Expects `compute_aggregates()` to have been called. Invokes `on_body(dx, dy, dist2, mass)`
    /// for each accepted internal aggregate and each leaf point where `is_self(&data)` is `false`.
    pub(crate) fn visit_barnes_hut<FS, FB>(
        &self,
        target_x: f64,
        target_y: f64,
        theta2: f64,
        is_self: FS,
        mut on_body: FB,
    ) where
        FS: Fn(&T) -> bool,
        FB: FnMut(f64, f64, f64, f64),
    {
        if self.root == NONE_IDX {
            return;
        }
        let Some(ext) = self.extent else {
            return;
        };
        let width = ext.x1 - ext.x0;
        let height = ext.y1 - ext.y0;
        if width == height && width.is_finite() {
            let contains = target_x >= ext.x0
                && target_x <= ext.x1
                && target_y >= ext.y0
                && target_y <= ext.y1;
            self.visit_barnes_hut_square(
                self.root,
                ext.x0,
                ext.y0,
                width,
                contains,
                target_x,
                target_y,
                theta2,
                &is_self,
                &mut on_body,
            );
        } else {
            self.visit_points_with(
                &mut on_body,
                |on_body, bx0, by0, bx1, by1, aggregate| {
                    let Some(agg) = aggregate else {
                        return true;
                    };
                    if agg.mass == 0.0 {
                        return false;
                    }
                    if target_x >= bx0 && target_x <= bx1 && target_y >= by0 && target_y <= by1 {
                        return true;
                    }
                    let w = bx1 - bx0;
                    let dx = agg.x - target_x;
                    let dy = agg.y - target_y;
                    let dist2 = dx * dx + dy * dy;
                    if w * w < theta2 * dist2 {
                        on_body(dx, dy, dist2, agg.mass);
                        false
                    } else {
                        true
                    }
                },
                |on_body, _bx0, _by0, _bx1, _by1, px, py, data| {
                    if !is_self(data) {
                        let dx = px - target_x;
                        let dy = py - target_y;
                        on_body(dx, dy, dx * dx + dy * dy, 1.0);
                    }
                },
            );
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "square-cell Barnes-Hut traversal keeps bounds and target parameters in registers"
    )]
    fn visit_barnes_hut_square<FS, FB>(
        &self,
        node_idx: u32,
        x0: f64,
        y0: f64,
        size: f64,
        contains_target: bool,
        target_x: f64,
        target_y: f64,
        theta2: f64,
        is_self: &FS,
        on_body: &mut FB,
    ) where
        FS: Fn(&T) -> bool,
        FB: FnMut(f64, f64, f64, f64),
    {
        match &self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let mut cur = *head;
                while cur != NONE_IDX {
                    let p = &self.points[cur as usize];
                    if !is_self(&p.data) {
                        let dx = p.x - target_x;
                        let dy = p.y - target_y;
                        on_body(dx, dy, dx * dx + dy * dy, 1.0);
                    }
                    cur = p.next;
                }
            }
            ArenaNode::Internal {
                children,
                aggregate,
            } => {
                if !contains_target && let Some(agg) = *aggregate {
                    if agg.mass == 0.0 {
                        return;
                    }
                    let dx = agg.x - target_x;
                    let dy = agg.y - target_y;
                    let dist2 = dx * dx + dy * dy;
                    if size * size < theta2 * dist2 {
                        on_body(dx, dy, dist2, agg.mass);
                        return;
                    }
                }
                let half = size * 0.5;
                let xm = x0 + half;
                let ym = y0 + half;
                let [c0, c1, c2, c3] = *children;
                if contains_target {
                    let in_left = target_x <= xm;
                    let in_right = target_x >= xm;
                    let in_top = target_y <= ym;
                    let in_bottom = target_y >= ym;
                    if c0 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c0,
                            x0,
                            y0,
                            half,
                            in_left && in_top,
                            target_x,
                            target_y,
                            theta2,
                            is_self,
                            on_body,
                        );
                    }
                    if c1 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c1,
                            xm,
                            y0,
                            half,
                            in_right && in_top,
                            target_x,
                            target_y,
                            theta2,
                            is_self,
                            on_body,
                        );
                    }
                    if c2 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c2,
                            x0,
                            ym,
                            half,
                            in_left && in_bottom,
                            target_x,
                            target_y,
                            theta2,
                            is_self,
                            on_body,
                        );
                    }
                    if c3 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c3,
                            xm,
                            ym,
                            half,
                            in_right && in_bottom,
                            target_x,
                            target_y,
                            theta2,
                            is_self,
                            on_body,
                        );
                    }
                } else {
                    if c0 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c0, x0, y0, half, false, target_x, target_y, theta2, is_self, on_body,
                        );
                    }
                    if c1 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c1, xm, y0, half, false, target_x, target_y, theta2, is_self, on_body,
                        );
                    }
                    if c2 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c2, x0, ym, half, false, target_x, target_y, theta2, is_self, on_body,
                        );
                    }
                    if c3 != NONE_IDX {
                        self.visit_barnes_hut_square(
                            c3, xm, ym, half, false, target_x, target_y, theta2, is_self, on_body,
                        );
                    }
                }
            }
        }
    }

    fn materialize_leaf(&self, head: u32) -> QuadNode<T> {
        let p0 = &self.points[head as usize];
        let mut root_pt = QuadPoint::new(p0.x, p0.y, p0.data.clone());
        let mut cur = p0.next;
        if cur != NONE_IDX {
            let mut tail = &mut root_pt.next;
            while cur != NONE_IDX {
                let p = &self.points[cur as usize];
                let boxed = Box::new(QuadPoint::new(p.x, p.y, p.data.clone()));
                *tail = Some(boxed);
                tail = &mut tail.as_mut().unwrap().next;
                cur = p.next;
            }
        }
        QuadNode::Leaf(root_pt)
    }

    #[inline]
    fn leaf_aggregate(&self, head: u32) -> Aggregate {
        if head == NONE_IDX {
            return Aggregate::new(0.0, 0.0, 0.0);
        }
        let first = &self.points[head as usize];
        if first.next == NONE_IDX {
            return Aggregate::new(1.0, first.x, first.y);
        }
        let mut mass = 1.0;
        let mut x = first.x;
        let mut y = first.y;
        let mut cur = first.next;
        while cur != NONE_IDX {
            let p = &self.points[cur as usize];
            mass += 1.0;
            x += p.x;
            y += p.y;
            cur = p.next;
        }
        Aggregate::new(mass, x / mass, y / mass)
    }

    /// Visit each node in pre-order (node before children)
    ///
    /// The callback receives the node extent and a reference to the node.
    /// Return false to skip visiting children of this node.
    pub fn visit<F>(&self, mut callback: F)
    where
        F: FnMut(f64, f64, f64, f64, &QuadNode<T>) -> bool,
    {
        if self.root != NONE_IDX
            && let Some(ext) = self.extent
        {
            let mut scratch_internal = QuadNode::new_internal();
            self.visit_recursive(
                self.root,
                ext.x0,
                ext.y0,
                ext.x1,
                ext.y1,
                &mut scratch_internal,
                &mut callback,
            );
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "pre-order traversal carries bounds and reusable internal scratch node"
    )]
    fn visit_recursive<F>(
        &self,
        node_idx: u32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        scratch_internal: &mut QuadNode<T>,
        callback: &mut F,
    ) where
        F: FnMut(f64, f64, f64, f64, &QuadNode<T>) -> bool,
    {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let leaf = self.materialize_leaf(head);
                let _ = callback(x0, y0, x1, y1, &leaf);
            }
            ArenaNode::Internal {
                children,
                aggregate,
            } => {
                if let QuadNode::Internal(_, ref mut agg) = *scratch_internal {
                    *agg = aggregate;
                }
                if !callback(x0, y0, x1, y1, scratch_internal) {
                    return;
                }
                let xm = f64::midpoint(x0, x1);
                let ym = f64::midpoint(y0, y1);
                for (i, &child) in children.iter().enumerate() {
                    if child != NONE_IDX {
                        let (cx0, cy0, cx1, cy1) = Self::child_extent(i, x0, y0, x1, y1, xm, ym);
                        self.visit_recursive(
                            child,
                            cx0,
                            cy0,
                            cx1,
                            cy1,
                            scratch_internal,
                            callback,
                        );
                    }
                }
            }
        }
    }

    /// Visit each node in post-order (children before node)
    pub fn visit_after<F>(&self, mut callback: F)
    where
        F: FnMut(f64, f64, f64, f64, &QuadNode<T>),
    {
        if self.root != NONE_IDX
            && let Some(ext) = self.extent
        {
            let mut scratch_internal = QuadNode::new_internal();
            self.visit_after_recursive(
                self.root,
                ext.x0,
                ext.y0,
                ext.x1,
                ext.y1,
                &mut scratch_internal,
                &mut callback,
            );
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "post-order traversal carries bounds and reusable internal scratch node"
    )]
    fn visit_after_recursive<F>(
        &self,
        node_idx: u32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        scratch_internal: &mut QuadNode<T>,
        callback: &mut F,
    ) where
        F: FnMut(f64, f64, f64, f64, &QuadNode<T>),
    {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let leaf = self.materialize_leaf(head);
                callback(x0, y0, x1, y1, &leaf);
            }
            ArenaNode::Internal {
                children,
                aggregate,
            } => {
                let xm = f64::midpoint(x0, x1);
                let ym = f64::midpoint(y0, y1);
                for (i, &child) in children.iter().enumerate() {
                    if child != NONE_IDX {
                        let (cx0, cy0, cx1, cy1) = Self::child_extent(i, x0, y0, x1, y1, xm, ym);
                        self.visit_after_recursive(
                            child,
                            cx0,
                            cy0,
                            cx1,
                            cy1,
                            scratch_internal,
                            callback,
                        );
                    }
                }
                if let QuadNode::Internal(_, ref mut agg) = *scratch_internal {
                    *agg = aggregate;
                }
                callback(x0, y0, x1, y1, scratch_internal);
            }
        }
    }

    /// Compute center-of-mass aggregates for every internal node.
    ///
    /// Each leaf point is assigned a mass of one, so coincident points
    /// contribute their full count to the aggregate.
    pub fn compute_aggregates(&mut self) {
        if self.root == NONE_IDX || self.extent.is_none() {
            return;
        }
        let root = self.root;
        let _ = self.compute_aggregates_at(root);
    }

    fn compute_aggregates_at(&mut self, node_idx: u32) -> Aggregate {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => self.leaf_aggregate(head),
            ArenaNode::Internal { children, .. } => {
                let mut total_mass = 0.0;
                let mut sum_mx = 0.0;
                let mut sum_my = 0.0;
                for child in children {
                    if child != NONE_IDX {
                        let child_agg = self.compute_aggregates_at(child);
                        total_mass += child_agg.mass;
                        sum_mx += child_agg.mass * child_agg.x;
                        sum_my += child_agg.mass * child_agg.y;
                    }
                }
                let agg = if total_mass == 0.0 {
                    Aggregate::new(0.0, 0.0, 0.0)
                } else {
                    Aggregate::new(total_mass, sum_mx / total_mass, sum_my / total_mass)
                };
                if let ArenaNode::Internal {
                    ref mut aggregate, ..
                } = self.nodes[node_idx as usize]
                {
                    *aggregate = Some(agg);
                }
                agg
            }
        }
    }

    /// Compute subtree maximum scalar (e.g. collision radius) for every internal node,
    /// storing `max_val` in `Aggregate.mass` for $O(N \log N)$ broad-phase pruning.
    pub fn compute_max_by<F>(&mut self, f: F)
    where
        F: Fn(&T) -> f64,
    {
        if self.root != NONE_IDX {
            let root = self.root;
            let _ = self.compute_max_at(root, &f);
        }
    }

    fn compute_max_at<F>(&mut self, node_idx: u32, f: &F) -> f64
    where
        F: Fn(&T) -> f64,
    {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let mut max_v = 0.0_f64;
                let mut cur = head;
                while cur != NONE_IDX {
                    let p = &self.points[cur as usize];
                    let v = f(&p.data);
                    if v > max_v {
                        max_v = v;
                    }
                    cur = p.next;
                }
                max_v
            }
            ArenaNode::Internal { children, .. } => {
                let mut max_v = 0.0_f64;
                for child in children {
                    if child != NONE_IDX {
                        let cv = self.compute_max_at(child, f);
                        if cv > max_v {
                            max_v = cv;
                        }
                    }
                }
                if let ArenaNode::Internal {
                    ref mut aggregate, ..
                } = self.nodes[node_idx as usize]
                {
                    *aggregate = Some(Aggregate::new(max_v, 0.0, 0.0));
                }
                max_v
            }
        }
    }

    /// Visit each node in pre-order with aggregate information.
    ///
    /// The callback receives the node extent, a reference to the node, and the
    /// node's aggregate. For internal nodes the aggregate is the pre-computed
    /// center of mass; for leaf nodes it is derived from the stored point(s).
    /// Returns `false` to skip visiting children of this node.
    pub fn visit_aggregate<F>(&self, mut callback: F)
    where
        F: FnMut(f64, f64, f64, f64, &QuadNode<T>, Option<Aggregate>) -> bool,
    {
        if self.root != NONE_IDX
            && let Some(ext) = self.extent
        {
            let mut scratch_internal = QuadNode::new_internal();
            self.visit_aggregate_recursive(
                self.root,
                ext.x0,
                ext.y0,
                ext.x1,
                ext.y1,
                &mut scratch_internal,
                &mut callback,
            );
        }
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "aggregate traversal carries bounds and reusable internal scratch node"
    )]
    fn visit_aggregate_recursive<F>(
        &self,
        node_idx: u32,
        x0: f64,
        y0: f64,
        x1: f64,
        y1: f64,
        scratch_internal: &mut QuadNode<T>,
        callback: &mut F,
    ) where
        F: FnMut(f64, f64, f64, f64, &QuadNode<T>, Option<Aggregate>) -> bool,
    {
        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let leaf = self.materialize_leaf(head);
                let agg = leaf.aggregate();
                let _ = callback(x0, y0, x1, y1, &leaf, agg);
            }
            ArenaNode::Internal {
                children,
                aggregate,
            } => {
                if let QuadNode::Internal(_, ref mut agg) = *scratch_internal {
                    *agg = aggregate;
                }
                if !callback(x0, y0, x1, y1, scratch_internal, aggregate) {
                    return;
                }
                let xm = f64::midpoint(x0, x1);
                let ym = f64::midpoint(y0, y1);
                for (i, &child) in children.iter().enumerate() {
                    if child != NONE_IDX {
                        let (cx0, cy0, cx1, cy1) = Self::child_extent(i, x0, y0, x1, y1, xm, ym);
                        self.visit_aggregate_recursive(
                            child,
                            cx0,
                            cy0,
                            cx1,
                            cy1,
                            scratch_internal,
                            callback,
                        );
                    }
                }
            }
        }
    }

    /// Get all data points as (x, y, data) tuples
    pub fn data(&self) -> Vec<(f64, f64, T)> {
        let mut result = Vec::with_capacity(self.size);
        self.extend_data_into(&mut result);
        result
    }

    /// Append all data points as (x, y, data) tuples into `out`.
    ///
    /// Clone-free counterpart to [`data()`](Self::data) for hot paths: the
    /// caller reuses one buffer across calls, so no per-call `Vec` is
    /// allocated — only the growth of `out` itself.
    pub fn extend_data_into(&self, out: &mut Vec<(f64, f64, T)>) {
        out.reserve(self.size);

        self.visit_points(
            |_, _, _, _, _| true,
            |_, _, _, _, px, py, data| {
                out.push((px, py, data.clone()));
            },
        );
    }

    /// Get the number of points in the tree
    pub fn size(&self) -> usize {
        self.size
    }

    /// Get the extent (bounding box) of the tree
    pub fn extent(&self) -> Option<Extent> {
        self.extent
    }

    /// Create a deep copy of the tree
    pub fn copy(&self) -> Self {
        self.clone()
    }

    /// Find all points within a radius of (x, y)
    pub fn find_all(&self, x: f64, y: f64, radius: f64) -> Vec<&T> {
        let mut result = Vec::new();
        self.find_all_into(x, y, radius, &mut result);
        result
    }

    /// Borrowed, allocation-free variant of [`find_all()`](Self::find_all):
    /// appends references to all points within `radius` of `(x, y)` into
    /// `out`, so callers can reuse one buffer across repeated queries.
    pub fn find_all_into<'a>(&'a self, x: f64, y: f64, radius: f64, out: &mut Vec<&'a T>) {
        if self.root == NONE_IDX {
            return;
        }
        let Some(ext) = self.extent else { return };
        let radius_sq = radius * radius;
        self.find_all_recursive(self.root, x, y, radius_sq, ext, out);
    }

    fn find_all_recursive<'a>(
        &'a self,
        node_idx: u32,
        x: f64,
        y: f64,
        radius_sq: f64,
        ext: Extent,
        result: &mut Vec<&'a T>,
    ) {
        // Check if this box could contain points within radius
        if Self::box_distance_sq(x, y, ext.x0, ext.y0, ext.x1, ext.y1) > radius_sq {
            return;
        }

        match self.nodes[node_idx as usize] {
            ArenaNode::Leaf { head } => {
                let mut cur = head;
                while cur != NONE_IDX {
                    let p = &self.points[cur as usize];
                    let dx = p.x - x;
                    let dy = p.y - y;
                    if dx * dx + dy * dy <= radius_sq {
                        result.push(&p.data);
                    }
                    cur = p.next;
                }
            }
            ArenaNode::Internal { children, .. } => {
                let xm = f64::midpoint(ext.x0, ext.x1);
                let ym = f64::midpoint(ext.y0, ext.y1);

                for (i, &child) in children.iter().enumerate() {
                    if child != NONE_IDX {
                        let (cx0, cy0, cx1, cy1) =
                            Self::child_extent(i, ext.x0, ext.y0, ext.x1, ext.y1, xm, ym);
                        self.find_all_recursive(
                            child,
                            x,
                            y,
                            radius_sq,
                            Extent::new(cx0, cy0, cx1, cy1),
                            result,
                        );
                    }
                }
            }
        }
    }

    /// Check if the tree is empty
    pub fn is_empty(&self) -> bool {
        self.size == 0
    }
}

fn validate_coordinate(index: Option<usize>, x: f64, y: f64) -> Result<(), QuadTreeError> {
    if x.is_finite() && y.is_finite() {
        Ok(())
    } else {
        Err(QuadTreeError::NonFiniteCoordinate { index, x, y })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_tree() {
        let tree: QuadTree<i32> = QuadTree::new();
        assert!(tree.is_empty());
        assert_eq!(tree.size(), 0);
        assert!(tree.extent().is_none());
        assert!(tree.find(0.0, 0.0, None).is_none());
    }

    #[test]
    fn test_single_point() {
        let mut tree = QuadTree::new();
        tree.add(1.0, 2.0, 42);

        assert_eq!(tree.size(), 1);
        assert!(!tree.is_empty());
        assert!(tree.extent().is_some());
        assert_eq!(tree.find(1.0, 2.0, None), Some(&42));
    }

    #[test]
    fn test_multiple_points() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, "origin");
        tree.add(1.0, 0.0, "right");
        tree.add(0.0, 1.0, "up");
        tree.add(1.0, 1.0, "diagonal");

        assert_eq!(tree.size(), 4);

        // Find nearest to each point
        assert_eq!(tree.find(0.0, 0.0, None), Some(&"origin"));
        assert_eq!(tree.find(1.0, 0.0, None), Some(&"right"));
        assert_eq!(tree.find(0.0, 1.0, None), Some(&"up"));
        assert_eq!(tree.find(1.0, 1.0, None), Some(&"diagonal"));

        // Find nearest to intermediate point
        let nearest = tree.find(0.4, 0.4, None);
        assert_eq!(nearest, Some(&"origin")); // Closest to origin
    }

    #[test]
    fn test_find_with_radius() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, "a");
        tree.add(5.0, 0.0, "b");
        tree.add(10.0, 0.0, "c");

        // Within radius
        assert_eq!(tree.find(0.0, 0.0, Some(1.0)), Some(&"a"));

        // Outside radius
        assert!(tree.find(0.0, 0.0, Some(0.1)).is_some()); // Still finds "a" at origin

        // Find with larger radius from middle
        assert_eq!(tree.find(5.0, 0.0, Some(1.0)), Some(&"b"));
    }

    #[test]
    fn test_find_all() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, 1);
        tree.add(1.0, 0.0, 2);
        tree.add(0.0, 1.0, 3);
        tree.add(1.0, 1.0, 4);
        tree.add(10.0, 10.0, 5);

        let within_2 = tree.find_all(0.5, 0.5, 2.0);
        assert_eq!(within_2.len(), 4); // All except (10, 10)

        let within_15 = tree.find_all(0.0, 0.0, 15.0);
        assert_eq!(within_15.len(), 5); // All points
    }

    #[test]
    fn test_remove() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, "a");
        tree.add(1.0, 1.0, "b");
        tree.add(2.0, 2.0, "c");

        assert_eq!(tree.size(), 3);

        assert!(tree.remove(1.0, 1.0));
        assert_eq!(tree.size(), 2);

        // Should not find removed point
        assert_ne!(tree.find(1.0, 1.0, None), Some(&"b"));

        // Other points still exist
        assert_eq!(tree.find(0.0, 0.0, None), Some(&"a"));
        assert_eq!(tree.find(2.0, 2.0, None), Some(&"c"));

        // Removing non-existent point
        assert!(!tree.remove(100.0, 100.0));
    }

    #[test]
    fn test_coincident_points() {
        let mut tree = QuadTree::new();
        tree.add(1.0, 1.0, "first");
        tree.add(1.0, 1.0, "second");
        tree.add(1.0, 1.0, "third");

        assert_eq!(tree.size(), 3);

        // Remove one coincident point
        assert!(tree.remove(1.0, 1.0));
        assert_eq!(tree.size(), 2);

        // Remove another
        assert!(tree.remove(1.0, 1.0));
        assert_eq!(tree.size(), 1);

        // Remove last
        assert!(tree.remove(1.0, 1.0));
        assert_eq!(tree.size(), 0);
    }

    #[test]
    fn test_visit() {
        let points = vec![(0.0, 0.0, 1), (1.0, 0.0, 2), (0.0, 1.0, 3), (1.0, 1.0, 4)];

        let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);

        let mut visited = 0;
        tree.visit(|_x0, _y0, _x1, _y1, _node| {
            visited += 1;
            true
        });

        assert!(visited > 0);
    }

    #[test]
    fn test_data() {
        let points = vec![(0.0, 0.0, 'a'), (1.0, 1.0, 'b'), (2.0, 2.0, 'c')];

        let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);
        let data = tree.data();

        assert_eq!(data.len(), 3);
    }

    #[test]
    fn test_extent() {
        let points = vec![(-10.0, -5.0, 1), (20.0, 15.0, 2)];

        let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);
        let ext = tree.extent().unwrap();

        assert!(ext.x0 <= -10.0);
        assert!(ext.y0 <= -5.0);
        assert!(ext.x1 >= 20.0);
        assert!(ext.y1 >= 15.0);
    }

    #[test]
    fn test_copy() {
        let points = vec![(0.0, 0.0, 1), (1.0, 1.0, 2)];
        let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);
        let copy = tree.copy();

        assert_eq!(copy.size(), tree.size());
        assert_eq!(copy.extent(), tree.extent());
    }

    #[test]
    fn test_nan_handling() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, "valid");
        tree.add(f64::NAN, 0.0, "nan_x");
        tree.add(0.0, f64::NAN, "nan_y");
        tree.add(f64::INFINITY, 0.0, "inf");

        // Only valid point should be added
        assert_eq!(tree.size(), 1);
    }

    #[test]
    fn try_add_rejects_non_finite_coordinates_without_mutating() {
        let mut tree = QuadTree::new();
        tree.try_add(0.0, 0.0, "valid").unwrap();

        let error = tree.try_add(f64::NAN, 1.0, "invalid").unwrap_err();
        match error {
            QuadTreeError::NonFiniteCoordinate { index, x, y } => {
                assert_eq!(index, None);
                assert!(x.is_nan());
                assert_eq!(y, 1.0);
            }
        }

        assert_eq!(tree.size(), 1);
        assert_eq!(tree.find(0.0, 0.0, None), Some(&"valid"));
    }

    #[test]
    fn try_add_all_rejects_non_finite_coordinates_before_mutating() {
        let mut tree = QuadTree::new();
        tree.try_add(0.0, 0.0, (0.0, 0.0, "existing")).unwrap();
        let before_extent = tree.extent();
        let points = vec![(1.0, 1.0, "a"), (f64::INFINITY, 2.0, "b")];

        let error = tree
            .try_add_all(&points, |point| point.0, |point| point.1)
            .unwrap_err();

        match error {
            QuadTreeError::NonFiniteCoordinate { index, x, y } => {
                assert_eq!(index, Some(1));
                assert!(x.is_infinite());
                assert_eq!(y, 2.0);
            }
        }

        assert_eq!(tree.size(), 1);
        assert_eq!(tree.extent(), before_extent);
        assert_eq!(tree.find(1.0, 1.0, Some(0.1)), None);
    }

    #[test]
    fn try_from_data_reports_invalid_source_index() {
        let points = vec![(0.0, 0.0, "a"), (1.0, f64::NEG_INFINITY, "b")];

        let error = QuadTree::try_from_data(&points, |point| point.0, |point| point.1).unwrap_err();

        match error {
            QuadTreeError::NonFiniteCoordinate { index, x, y } => {
                assert_eq!(index, Some(1));
                assert_eq!(x, 1.0);
                assert!(y.is_infinite());
            }
        }
    }

    #[test]
    fn test_large_dataset() {
        let points: Vec<(f64, f64, i32)> = (0..1000)
            .map(|i| {
                let x = (f64::from(i) * 0.618033988749895).fract() * 100.0;
                let y = (f64::from(i) * 0.381966011250105).fract() * 100.0;
                (x, y, i)
            })
            .collect();

        let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);

        assert_eq!(tree.size(), 1000);

        // Verify we can find points
        for (x, y, _) in points.iter().take(10) {
            assert!(tree.find(*x, *y, Some(0.1)).is_some());
        }
    }

    #[test]
    fn test_compute_aggregates() {
        let points = vec![(0.0, 0.0, 1), (2.0, 0.0, 2), (0.0, 2.0, 3), (2.0, 2.0, 4)];
        let mut tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);
        tree.compute_aggregates();

        let mut root_aggregate = None;
        tree.visit_aggregate(|_x0, _y0, _x1, _y1, node, aggregate| {
            if matches!(node, QuadNode::Internal(_, _)) {
                root_aggregate = aggregate;
            }
            true
        });

        let agg = root_aggregate.expect("root should have an aggregate");
        assert_eq!(agg.mass, 4.0);
        assert!((agg.x - 1.0).abs() < 1e-12);
        assert!((agg.y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn extend_data_into_matches_data_and_reuses_buffer() {
        let points = vec![(0.0, 0.0, 'a'), (1.0, 1.0, 'b'), (2.0, 2.0, 'c')];
        let tree = QuadTree::from_data(&points, |p| p.0, |p| p.1);

        // Pre-size for two passes so the reuse assertion is deterministic.
        let mut buf = Vec::with_capacity(8);
        tree.extend_data_into(&mut buf);
        let first_ptr = buf.as_ptr();
        let mut expected = tree.data();
        let mut got = buf.clone();
        expected.sort_by(|a, b| a.0.total_cmp(&b.0));
        got.sort_by(|a, b| a.0.total_cmp(&b.0));
        assert_eq!(got, expected);

        // Reusing the buffer across calls must not reallocate.
        let cap_before = buf.capacity();
        tree.extend_data_into(&mut buf);
        assert_eq!(buf.as_ptr(), first_ptr);
        assert_eq!(buf.capacity(), cap_before);
        assert_eq!(buf.len(), 2 * expected.len());
    }

    #[test]
    fn find_all_into_matches_find_all() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, 1);
        tree.add(1.0, 0.0, 2);
        tree.add(0.0, 1.0, 3);
        tree.add(10.0, 10.0, 4);

        let mut buf = Vec::new();
        tree.find_all_into(0.5, 0.5, 2.0, &mut buf);
        let mut got: Vec<i32> = buf.iter().copied().copied().collect();
        let mut expected: Vec<i32> = tree.find_all(0.5, 0.5, 2.0).into_iter().copied().collect();
        got.sort_unstable();
        expected.sort_unstable();
        assert_eq!(got, expected);
        assert_eq!(got.len(), 3);
    }

    #[test]
    fn remove_all_without_clones_removes_matching_points() {
        let mut tree = QuadTree::new();
        tree.add(0.0, 0.0, 1);
        tree.add(1.0, 0.0, 2);
        tree.add(0.0, 1.0, 3);
        tree.add(1.0, 1.0, 4);

        let removed = tree.remove_all(|d, _, _| *d % 2 == 0);
        assert_eq!(removed, 2);
        assert_eq!(tree.size(), 2);
        let mut rest: Vec<i32> = tree.data().into_iter().map(|(_, _, d)| d).collect();
        rest.sort_unstable();
        assert_eq!(rest, vec![1, 3]);
    }

    #[test]
    fn test_compute_aggregates_coincident() {
        let mut tree = QuadTree::new();
        tree.add(1.0, 1.0, "a");
        tree.add(1.0, 1.0, "b");
        tree.add(1.0, 1.0, "c");
        tree.compute_aggregates();

        let mut root_aggregate = None;
        tree.visit_aggregate(|_x0, _y0, _x1, _y1, node, aggregate| {
            if matches!(node, QuadNode::Leaf(_)) {
                root_aggregate = aggregate;
            }
            true
        });

        let agg = root_aggregate.expect("leaf should have an aggregate");
        assert_eq!(agg.mass, 3.0);
        assert!((agg.x - 1.0).abs() < 1e-12);
        assert!((agg.y - 1.0).abs() < 1e-12);
    }

    #[test]
    fn test_nearby_sub_1e12_points_remove_and_extreme_cover_no_hang() {
        let mut tree = QuadTree::new();
        tree.add(0.5, 0.5, 1);
        tree.add(0.5 + 1e-13, 0.5, 2);
        assert_eq!(tree.size(), 2);
        assert!(tree.remove(0.5 + 1e-13, 0.5));
        assert_eq!(tree.size(), 1);
        assert_eq!(tree.find(0.5, 0.5, None), Some(&1));

        // Extreme coordinates near f64::MAX must not hang in cover()
        let mut huge = QuadTree::new();
        huge.add(-1e308, -1e308, "min");
        huge.add(1e308, 1e308, "max");
        assert_eq!(huge.size(), 2);
    }

    #[test]
    fn visit_points_with_shares_mutable_state_across_internal_and_leaf() {
        let mut tree = QuadTree::new();
        for i in 0..16 {
            tree.add(f64::from(i % 4), f64::from(i / 4), i);
        }
        tree.compute_aggregates();

        // Accumulate (pruned_internal_mass, visited_leaf_count) via shared state.
        let mut acc = (0.0_f64, 0usize);
        tree.visit_points_with(
            &mut acc,
            |(pruned_mass, _), x0, _y0, x1, _y1, agg| {
                // Prune subtrees strictly to the right of x = 1.5 using aggregate mass.
                if x0 > 1.5 && x1 > 1.5 {
                    if let Some(a) = agg {
                        *pruned_mass += a.mass;
                    }
                    false
                } else {
                    true
                }
            },
            |(_, leaf_count), _x0, _y0, _x1, _y1, _px, _py, _data| {
                *leaf_count += 1;
            },
        );

        assert!(acc.0 > 0.0, "expected at least one pruned internal subtree");
        assert_eq!(acc.0 + acc.1 as f64, 16.0);
    }

    #[test]
    fn test_drop_200k_coincident_points_on_2mib_stack() {
        let handle = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(|| {
                let pts: Vec<(usize, f64, f64)> = (0..200_000).map(|i| (i, 0.0, 0.0)).collect();
                let tree = QuadTree::from_data(&pts, |p| p.1, |p| p.2);
                assert_eq!(tree.size(), 200_000);
                drop(tree);
            })
            .expect("spawn 2 MiB quadtree drop thread");
        handle
            .join()
            .expect("dropping 200k coincident quadtree points must not overflow stack");
    }
}
