use super::super::bezier::{ObstacleRect, connection_path, connection_path_avoiding};
use super::super::state::{Position, ViewportState};
use gpui::{PathBuilder, Rgba, Window, point, px};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::Arc;

const CONNECTION_PATH_CACHE_CAPACITY: usize = 512;

/// Lateral clearance used when routing connections around node obstacles.
/// Shared with hit testing so both sides address the same cache entries.
pub(crate) const CONNECTION_ROUTING_MARGIN: f32 = 15.0;

/// Flattening tolerance for routed connection paths. Shared with hit
/// testing so both sides address the same cache entries.
pub(crate) const CONNECTION_FLATTEN_TOLERANCE: f32 = 2.0;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ConnectionPathCacheKey {
    from_x: u32,
    from_y: u32,
    to_x: u32,
    to_y: u32,
    margin: u32,
    tolerance: u32,
    obstacles_hash: u64,
    obstacles_len: usize,
}

/// A flattened connection path with its exact axis-aligned bounding box.
///
/// The bounds cover every flattened polyline point. Hit testing expands them
/// by its own tolerance before rejecting, so a stored box that misses means
/// the expensive per-segment distance walk can be skipped entirely.
#[derive(Debug)]
pub(crate) struct CachedConnectionPath {
    path: Arc<[Position]>,
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
}

impl CachedConnectionPath {
    fn new(path: Arc<[Position]>) -> Self {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for point in path.iter() {
            min_x = min_x.min(point.x);
            min_y = min_y.min(point.y);
            max_x = max_x.max(point.x);
            max_y = max_y.max(point.y);
        }
        Self {
            path,
            min_x,
            min_y,
            max_x,
            max_y,
        }
    }

    /// Raw flattened points for painting and segment-distance hit testing.
    pub(crate) fn path(&self) -> &Arc<[Position]> {
        &self.path
    }

    /// True when `(x, y)` lies inside the stored box expanded by `pad`.
    /// Hit testing calls this with its connection tolerance before walking
    /// any segments.
    pub(crate) fn contains_with_pad(&self, x: f32, y: f32, pad: f32) -> bool {
        x >= self.min_x - pad
            && x <= self.max_x + pad
            && y >= self.min_y - pad
            && y <= self.max_y + pad
    }
}

#[derive(Default)]
struct ConnectionPathCache {
    entries: FxHashMap<ConnectionPathCacheKey, Arc<CachedConnectionPath>>,
    order: VecDeque<ConnectionPathCacheKey>,
    #[cfg(test)]
    misses: usize,
}

thread_local! {
    /// Bounded per-UI-thread cache: paths normally stay identical across drag
    /// repaint frames and only change with endpoints or routing obstacles.
    /// Each entry carries its exact bounding box so hit testing can reject
    /// far-away points without flattening or walking any segments.
    static CONNECTION_PATH_CACHE: RefCell<ConnectionPathCache> =
        RefCell::new(ConnectionPathCache::default());
}

fn obstacle_signature(obstacles: &[ObstacleRect]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for obstacle in obstacles {
        for part in [obstacle.x, obstacle.y, obstacle.w, obstacle.h] {
            hash ^= u64::from(part.to_bits());
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

/// Filter obstacles to the expanded 2D AABB of `(from, to)` so unrelated
/// node drags elsewhere on the canvas (horizontally or vertically) never
/// trigger obstacle tests or invalidate cached connection paths.
fn filter_corridor_obstacles(
    from: Position,
    to: Position,
    obstacles: impl Iterator<Item = ObstacleRect>,
    margin: f32,
) -> SmallVec<[ObstacleRect; 8]> {
    let pad = margin * 2.0;
    let min_x = from.x.min(to.x) - pad;
    let max_x = from.x.max(to.x) + pad;
    let min_y = from.y.min(to.y) - pad;
    let max_y = from.y.max(to.y) + pad;
    obstacles
        .filter(|obs| {
            obs.x + obs.w >= min_x
                && obs.x <= max_x
                && obs.y + obs.h >= min_y
                && obs.y <= max_y
        })
        .collect()
}

/// Flattened connection path plus its exact bounding box, shared between
/// painting and hit testing so a curve is flattened at most once per
/// distinct geometry.
pub(crate) fn cached_connection_path_with_bounds(
    from: Position,
    to: Position,
    obstacles: impl Iterator<Item = ObstacleRect>,
    margin: f32,
    tolerance: f32,
) -> Arc<CachedConnectionPath> {
    let relevant = filter_corridor_obstacles(from, to, obstacles, margin);
    let key = ConnectionPathCacheKey {
        from_x: from.x.to_bits(),
        from_y: from.y.to_bits(),
        to_x: to.x.to_bits(),
        to_y: to.y.to_bits(),
        margin: margin.to_bits(),
        tolerance: tolerance.to_bits(),
        obstacles_hash: obstacle_signature(&relevant),
        obstacles_len: relevant.len(),
    };
    CONNECTION_PATH_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(entry) = cache.entries.get(&key) {
            return Arc::clone(entry);
        }
        #[cfg(test)]
        let () = { cache.misses += 1 };
        while cache.entries.len() >= CONNECTION_PATH_CACHE_CAPACITY {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        let path: Arc<[Position]> =
            connection_path_avoiding(from, to, &relevant, margin, tolerance).into();
        let entry = Arc::new(CachedConnectionPath::new(Arc::clone(&path)));
        cache.order.push_back(key);
        cache.entries.insert(key, Arc::clone(&entry));
        entry
    })
}

fn cached_connection_path(
    from: Position,
    to: Position,
    obstacles: impl Iterator<Item = ObstacleRect>,
    margin: f32,
    tolerance: f32,
) -> Arc<[Position]> {
    Arc::clone(
        cached_connection_path_with_bounds(from, to, obstacles, margin, tolerance).path(),
    )
}

/// Draw a connection line whose endpoints and obstacles are in world/canvas coordinates,
/// translating cached world polyline vertices by `viewport` + `(origin_x, origin_y)` at paint time
/// so canvas panning hits `CONNECTION_PATH_CACHE` 100%.
#[allow(
    clippy::too_many_arguments,
    reason = "canvas drawing primitive takes geometry, style, and viewport offsets explicitly"
)]
pub(super) fn draw_connection(
    window: &mut Window,
    from: Position,
    to: Position,
    color: Rgba,
    width: f32,
    world_port_radius: f32,
    world_obstacles: impl Iterator<Item = ObstacleRect>,
    viewport: ViewportState,
    origin_x: f32,
    origin_y: f32,
) {
    // Shorten the line at both ends in world space so it doesn't overlap ports
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let length = (dx * dx + dy * dy).sqrt();

    if length < world_port_radius * 2.5 {
        return; // Too short to draw
    }

    let nx = dx / length;
    let ny = dy / length;
    let shortened_from = Position::new(
        from.x + nx * world_port_radius,
        from.y + ny * world_port_radius,
    );
    let shortened_to = Position::new(
        to.x - nx * world_port_radius,
        to.y - ny * world_port_radius,
    );

    let world_tolerance = CONNECTION_FLATTEN_TOLERANCE / viewport.zoom.max(0.25);
    let path_points = cached_connection_path(
        shortened_from,
        shortened_to,
        world_obstacles,
        CONNECTION_ROUTING_MARGIN,
        world_tolerance,
    );

    if path_points.len() < 2 {
        return;
    }

    let zoom = viewport.zoom;
    let tx = viewport.offset.x + origin_x;
    let ty = viewport.offset.y + origin_y;
    let mut builder = PathBuilder::stroke(px(width));

    builder.move_to(point(
        px(path_points[0].x * zoom + tx),
        px(path_points[0].y * zoom + ty),
    ));

    for point_pos in path_points.iter().skip(1) {
        builder.line_to(point(
            px(point_pos.x * zoom + tx),
            px(point_pos.y * zoom + ty),
        ));
    }

    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

/// Draw a connection preview line, shortened only at the port end
#[allow(
    clippy::too_many_arguments,
    reason = "canvas drawing primitive takes geometry, style, and viewport offsets explicitly"
)]
pub(super) fn draw_connection_preview(
    window: &mut Window,
    from: Position,
    to: Position,
    color: Rgba,
    width: f32,
    port_radius: f32,
    from_is_port: bool, // true if 'from' is the port, false if 'to' is the port
    offset_x: f32,
    offset_y: f32,
) {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let length = (dx * dx + dy * dy).sqrt();

    if length < port_radius * 1.5 {
        return; // Too short to draw
    }

    // Normalize direction
    let nx = dx / length;
    let ny = dy / length;

    // Shorten only the port end
    let (shortened_from, shortened_to) = if from_is_port {
        (
            Position::new(from.x + nx * port_radius, from.y + ny * port_radius),
            to,
        )
    } else {
        (
            from,
            Position::new(to.x - nx * port_radius, to.y - ny * port_radius),
        )
    };

    let path_points = connection_path(shortened_from, shortened_to, 2.0);

    if path_points.len() < 2 {
        return;
    }

    let mut builder = PathBuilder::stroke(px(width));

    builder.move_to(point(
        px(path_points[0].x + offset_x),
        px(path_points[0].y + offset_y),
    ));

    for point_pos in path_points.iter().skip(1) {
        builder.line_to(point(
            px(point_pos.x + offset_x),
            px(point_pos.y + offset_y),
        ));
    }

    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corridor_filter_early_rejects_vertically_distant_obstacles() {
        let from = Position::new(0.0, 100.0);
        let to = Position::new(400.0, 100.0);
        let blocking = ObstacleRect::new(150.0, 80.0, 80.0, 60.0);
        let far_below = ObstacleRect::new(150.0, 500.0, 80.0, 60.0);
        let far_right = ObstacleRect::new(600.0, 80.0, 80.0, 60.0);

        let filtered = filter_corridor_obstacles(
            from,
            to,
            [blocking, far_below, far_right].into_iter(),
            CONNECTION_ROUTING_MARGIN,
        );
        assert_eq!(filtered.len(), 1);
        assert!((filtered[0].y - 80.0).abs() < f32::EPSILON);
    }
}
