//! Hit testing for workflow canvas elements

use super::bezier::{ObstacleRect, connection_path_into, horizontal_bezier};
use super::canvas::{
    CONNECTION_FLATTEN_TOLERANCE, CONNECTION_ROUTING_MARGIN, cached_connection_path_with_bounds,
    node_effective_dimensions, port_world_position,
};
use super::state::{
    Connection, ConnectionId, NodeId, Position, ViewportState, WorkflowGraph, WorkflowNodeData,
};
use std::cell::RefCell;

/// Result of a hit test
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTestResult {
    /// Nothing was hit
    None,
    /// A node was hit
    Node(NodeId),
    /// An input port was hit (`node_id`, `port_index`)
    InputPort(NodeId, usize),
    /// An output port was hit (`node_id`, `port_index`)
    OutputPort(NodeId, usize),
    /// A connection was hit
    Connection(ConnectionId),
    /// The canvas background was hit
    Canvas,
}

/// Hit tester for efficient spatial queries
#[derive(Debug, Default)]
pub struct HitTester {
    /// Port hit radius in screen pixels
    port_radius: f32,
    /// Connection hit tolerance in screen pixels
    connection_tolerance: f32,
    /// Reused while checking connection segments; one hit test only needs one
    /// flattened path at a time.
    path_scratch: RefCell<Vec<Position>>,
}

impl HitTester {
    pub fn new() -> Self {
        Self {
            port_radius: 10.0,
            connection_tolerance: 5.0,
            path_scratch: RefCell::new(Vec::new()),
        }
    }

    /// Set the port hit radius
    pub fn with_port_radius(mut self, radius: f32) -> Self {
        self.port_radius = radius;
        self
    }

    /// Set the connection hit tolerance
    pub fn with_connection_tolerance(mut self, tolerance: f32) -> Self {
        self.connection_tolerance = tolerance;
        self
    }

    /// Perform a hit test at the given screen coordinates (relative to canvas element)
    ///
    /// The viewport is needed because port positions include fixed pixel offsets
    /// (header, padding) that don't scale with zoom, and the viewport offset for panning.
    pub fn hit_test_with_viewport(
        &self,
        screen_point: Position,
        graph: &WorkflowGraph,
        viewport: &ViewportState,
    ) -> HitTestResult {
        self.hit_test_with_viewport_and_obstacles(screen_point, graph, viewport, &[])
    }

    /// Hit test against obstacle-routed connection curves.
    ///
    /// `obstacles` are node bounding rects in screen coordinates, matching
    /// what the canvas passes to connection routing at paint time. Detoured
    /// connections are then hittable along their routed (rather than direct)
    /// curves. Canvas mouse handlers can switch to this once they carry the
    /// paint-time obstacle set; until then the plain entry point above keeps
    /// behavior unchanged.
    pub(crate) fn hit_test_with_viewport_and_obstacles(
        &self,
        screen_point: Position,
        graph: &WorkflowGraph,
        viewport: &ViewportState,
        obstacles: &[ObstacleRect],
    ) -> HitTestResult {
        // Test ports first (highest priority)
        // Port positions are calculated in screen coordinates for accurate hit testing.
        // The hit radius scales with zoom to match the drawn port size, mirroring
        // `hit_test_with_world_node_rects`; the base radius is `self.port_radius`
        // (seedable via `with_port_radius`) because this legacy path carries no theme.
        let hit_radius = self.port_radius * viewport.zoom.max(1e-3);
        for node in graph.nodes.values() {
            // Test output ports
            for i in 0..node.output_count {
                let port_pos = self.port_screen_position(node, i, false, viewport);
                if screen_point.distance(&port_pos) <= hit_radius {
                    return HitTestResult::OutputPort(node.id, i);
                }
            }

            // Test input ports
            for i in 0..node.input_count {
                let port_pos = self.port_screen_position(node, i, true, viewport);
                if screen_point.distance(&port_pos) <= hit_radius {
                    return HitTestResult::InputPort(node.id, i);
                }
            }
        }

        // Test nodes (second priority) - in screen coordinates
        for node in graph.nodes.values() {
            if self.point_in_node_screen(screen_point, node, viewport) {
                return HitTestResult::Node(node.id);
            }
        }

        // Test connections (third priority) - in screen coordinates
        for conn in &graph.connections {
            if self.point_on_connection_screen_with_obstacles(
                screen_point,
                conn,
                graph,
                viewport,
                obstacles,
            ) {
                return HitTestResult::Connection(conn.id);
            }
        }

        HitTestResult::Canvas
    }

    /// Hit test using world-space node obstacle rects `(NodeId, ObstacleRect)`,
    /// sharing the world-space `CONNECTION_PATH_CACHE` with `draw_connection`.
    ///
    /// The port hit radius is `world_port_radius * zoom` screen pixels, matching
    /// the drawn port size (`WorkflowTheme::scale` feeds node.rs). The caller
    /// passes the active theme's radius (seeded at the canvas dispatch site), so
    /// zoomed-in canvases hit the whole drawn port and zoomed-out canvases stop
    /// letting an oversized halo steal clicks.
    pub(crate) fn hit_test_with_world_node_rects(
        &self,
        screen_point: Position,
        graph: &WorkflowGraph,
        viewport: &ViewportState,
        world_node_rects: &[(NodeId, ObstacleRect)],
        world_port_radius: f32,
    ) -> HitTestResult {
        let hit_radius = world_port_radius * viewport.zoom.max(1e-3);
        for node in graph.nodes.values() {
            for i in 0..node.output_count {
                let port_pos = self.port_screen_position(node, i, false, viewport);
                if screen_point.distance(&port_pos) <= hit_radius {
                    return HitTestResult::OutputPort(node.id, i);
                }
            }
            for i in 0..node.input_count {
                let port_pos = self.port_screen_position(node, i, true, viewport);
                if screen_point.distance(&port_pos) <= hit_radius {
                    return HitTestResult::InputPort(node.id, i);
                }
            }
        }

        for node in graph.nodes.values() {
            if self.point_in_node_screen(screen_point, node, viewport) {
                return HitTestResult::Node(node.id);
            }
        }

        let world_point = viewport.screen_to_canvas(screen_point.x, screen_point.y);
        let zoom = viewport.zoom.max(1e-3);
        let world_hit_tol = self.connection_tolerance / zoom;
        let world_flatten_tol = CONNECTION_FLATTEN_TOLERANCE / viewport.zoom.max(0.25);

        for conn in &graph.connections {
            let Some(from_node) = graph.nodes.get(&conn.from_node) else {
                continue;
            };
            let Some(to_node) = graph.nodes.get(&conn.to_node) else {
                continue;
            };
            let from_world = port_world_position(from_node, conn.from_port, false, zoom);
            let to_world = port_world_position(to_node, conn.to_port, true, zoom);
            let dx = to_world.x - from_world.x;
            let dy = to_world.y - from_world.y;
            let length = (dx * dx + dy * dy).sqrt();
            let (start_w, end_w) = if length >= world_port_radius * 2.5 && world_port_radius > 0.0 {
                let nx = dx / length;
                let ny = dy / length;
                (
                    Position::new(
                        from_world.x + nx * world_port_radius,
                        from_world.y + ny * world_port_radius,
                    ),
                    Position::new(
                        to_world.x - nx * world_port_radius,
                        to_world.y - ny * world_port_radius,
                    ),
                )
            } else {
                (from_world, to_world)
            };

            // Stream rects (minus this connection's endpoints) into the
            // corridor filter instead of materializing every node rect
            // per connection: the collect made each hit test
            // O(connections * nodes) with an allocation per connection.
            let entry = cached_connection_path_with_bounds(
                start_w,
                end_w,
                world_node_rects
                    .iter()
                    .filter(|(id, _)| *id != conn.from_node && *id != conn.to_node)
                    .map(|(_, r)| *r),
                CONNECTION_ROUTING_MARGIN,
                world_flatten_tol,
            );
            if !entry.contains_with_pad(world_point.x, world_point.y, world_hit_tol) {
                continue;
            }
            let path_points = entry.path();
            if path_points
                .windows(2)
                .any(|seg| point_to_segment_distance(&world_point, &seg[0], &seg[1]) <= world_hit_tol)
            {
                return HitTestResult::Connection(conn.id);
            }
        }

        HitTestResult::Canvas
    }

    /// Legacy hit test without zoom (for tests) - assumes zoom = 1.0, no offset
    pub fn hit_test(&self, point: Position, graph: &WorkflowGraph) -> HitTestResult {
        let default_viewport = ViewportState::default();
        self.hit_test_with_viewport(point, graph, &default_viewport)
    }

    /// Calculate port position in screen coordinates
    ///
    /// This matches the visual layout where:
    /// - Node position is scaled by zoom and offset by viewport
    /// - Header, padding, and border are fixed screen pixels (matching `WorkflowTheme` defaults)
    /// - Content area is scaled node height minus fixed header
    /// - Ports are positioned at content edges (inside the border)
    fn port_screen_position(
        &self,
        node: &WorkflowNodeData,
        index: usize,
        is_input: bool,
        viewport: &ViewportState,
    ) -> Position {
        let world = port_world_position(node, index, is_input, viewport.zoom);
        viewport.canvas_to_screen(&world)
    }

    /// Check if a point is inside a node's bounds (canvas coordinates)
    #[allow(dead_code)]
    fn point_in_node(&self, point: Position, node: &WorkflowNodeData) -> bool {
        let (_, effective_h) = node_effective_dimensions(node);
        point.x >= node.position.x
            && point.x <= node.position.x + node.width
            && point.y >= node.position.y
            && point.y <= node.position.y + effective_h
    }

    /// Check if a point is inside a node's bounds (screen coordinates)
    fn point_in_node_screen(
        &self,
        point: Position,
        node: &WorkflowNodeData,
        viewport: &ViewportState,
    ) -> bool {
        let zoom = viewport.zoom;
        let (_, effective_h) = node_effective_dimensions(node);
        let screen_x = node.position.x * zoom + viewport.offset.x;
        let screen_y = node.position.y * zoom + viewport.offset.y;
        let screen_w = node.width * zoom;
        let screen_h = effective_h * zoom;

        point.x >= screen_x
            && point.x <= screen_x + screen_w
            && point.y >= screen_y
            && point.y <= screen_y + screen_h
    }

    /// Check if a point is near a connection curve (canvas coordinates)
    #[allow(dead_code)]
    fn point_on_connection(
        &self,
        point: Position,
        conn: &Connection,
        graph: &WorkflowGraph,
    ) -> bool {
        let Some(from_node) = graph.nodes.get(&conn.from_node) else {
            return false;
        };
        let Some(to_node) = graph.nodes.get(&conn.to_node) else {
            return false;
        };

        let from_pos = from_node.output_port_position(conn.from_port);
        let to_pos = to_node.input_port_position(conn.to_port);

        if !self.point_in_connection_bounds(point, from_pos, to_pos) {
            return false;
        }

        // Get the connection path points
        let mut path_points = self.path_scratch.borrow_mut();
        connection_path_into(from_pos, to_pos, 2.0, &mut path_points);

        // Check if point is near any segment of the path
        for i in 0..path_points.len().saturating_sub(1) {
            let p1 = &path_points[i];
            let p2 = &path_points[i + 1];
            if point_to_segment_distance(&point, p1, p2) <= self.connection_tolerance {
                return true;
            }
        }

        false
    }

    /// Check if a point is near an obstacle-routed connection curve (screen
    /// coordinates).
    ///
    /// The flattened routed path and its exact bounding box come from the
    /// canvas connection-path cache, so repeated hit tests over unchanged
    /// geometry never re-flatten. A point outside the stored box (expanded
    /// by the connection tolerance) returns false without walking segments.
    fn point_on_connection_screen_with_obstacles(
        &self,
        point: Position,
        conn: &Connection,
        graph: &WorkflowGraph,
        viewport: &ViewportState,
        obstacles: &[ObstacleRect],
    ) -> bool {
        let Some(from_node) = graph.nodes.get(&conn.from_node) else {
            return false;
        };
        let Some(to_node) = graph.nodes.get(&conn.to_node) else {
            return false;
        };

        // Get port positions in screen coordinates
        let from_pos = self.port_screen_position(from_node, conn.from_port, false, viewport);
        let to_pos = self.port_screen_position(to_node, conn.to_port, true, viewport);

        // AABB pre-reject on the exact flattened-path bounds. With no
        // obstacles this matches the direct bezier within flattening
        // tolerance, so no separate control-hull check is needed here.
        let entry = cached_connection_path_with_bounds(
            from_pos,
            to_pos,
            obstacles.iter().copied(),
            CONNECTION_ROUTING_MARGIN,
            CONNECTION_FLATTEN_TOLERANCE,
        );
        if !entry.contains_with_pad(point.x, point.y, self.connection_tolerance) {
            return false;
        }

        // Check if point is near any segment of the shared cached path
        let path_points = entry.path();
        for i in 0..path_points.len().saturating_sub(1) {
            let p1 = &path_points[i];
            let p2 = &path_points[i + 1];
            if point_to_segment_distance(&point, p1, p2) <= self.connection_tolerance {
                return true;
            }
        }

        false
    }

    /// Conservative control-point bounds for the horizontal cubic. A Bezier
    /// curve lies in the convex hull of its controls, so this eliminates the
    /// allocation-heavy flattening path for clicks nowhere near a connection.
    fn point_in_connection_bounds(&self, point: Position, from: Position, to: Position) -> bool {
        let (p0, p1, p2, p3) = horizontal_bezier(from, to);
        let min_x = p0.x.min(p1.x).min(p2.x).min(p3.x) - self.connection_tolerance;
        let max_x = p0.x.max(p1.x).max(p2.x).max(p3.x) + self.connection_tolerance;
        let min_y = p0.y.min(p1.y).min(p2.y).min(p3.y) - self.connection_tolerance;
        let max_y = p0.y.max(p1.y).max(p2.y).max(p3.y) + self.connection_tolerance;
        point.x >= min_x && point.x <= max_x && point.y >= min_y && point.y <= max_y
    }

    /// Find all nodes within a rectangle
    pub fn nodes_in_rect(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        graph: &WorkflowGraph,
    ) -> Vec<NodeId> {
        graph
            .nodes
            .values()
            .filter(|node| {
                // Check if node rect intersects with selection rect
                !(node.position.x + node.width < x
                    || node.position.x > x + width
                    || node.position.y + node.height < y
                    || node.position.y > y + height)
            })
            .map(|node| node.id)
            .collect()
    }
}

/// Calculate the minimum distance from a point to a line segment
fn point_to_segment_distance(point: &Position, seg_start: &Position, seg_end: &Position) -> f32 {
    let dx = seg_end.x - seg_start.x;
    let dy = seg_end.y - seg_start.y;
    let length_sq = dx * dx + dy * dy;

    if length_sq < 1e-10 {
        return point.distance(seg_start);
    }

    // Project point onto line segment
    let t = ((point.x - seg_start.x) * dx + (point.y - seg_start.y) * dy) / length_sq;
    let t = t.clamp(0.0, 1.0);

    let proj = Position::new(seg_start.x + t * dx, seg_start.y + t * dy);
    point.distance(&proj)
}

#[cfg(test)]
mod tests {
    use super::super::{Position, ViewportState, WorkflowGraph, WorkflowNodeData};
    use super::{HitTestResult, HitTester};

    fn create_test_graph() -> WorkflowGraph {
        let mut graph = WorkflowGraph::new();

        let node1 = WorkflowNodeData::new("Node 1", Position::new(100.0, 100.0))
            .with_ports(1, 2)
            .with_size(180.0, 100.0);
        let node2 = WorkflowNodeData::new("Node 2", Position::new(400.0, 150.0))
            .with_ports(2, 1)
            .with_size(180.0, 100.0);

        let id1 = graph.add_node(node1);
        let id2 = graph.add_node(node2);
        graph.add_connection(id1, 0, id2, 0).unwrap();

        graph
    }

    #[test]
    fn test_hit_test_node() {
        let graph = create_test_graph();
        let tester = HitTester::new();

        // Hit the first node
        let result = tester.hit_test(Position::new(150.0, 130.0), &graph);
        match result {
            HitTestResult::Node(_) => (),
            _ => panic!("Expected Node hit, got {result:?}"),
        }
    }

    #[test]
    fn test_hit_test_canvas() {
        let graph = create_test_graph();
        let tester = HitTester::new();

        // Miss everything
        let result = tester.hit_test(Position::new(0.0, 0.0), &graph);
        assert_eq!(result, HitTestResult::Canvas);
    }

    #[test]
    fn test_nodes_in_rect() {
        let graph = create_test_graph();
        let tester = HitTester::new();

        // Select both nodes
        let nodes = tester.nodes_in_rect(50.0, 50.0, 600.0, 300.0, &graph);
        assert_eq!(nodes.len(), 2);

        // Select only the first node
        let nodes = tester.nodes_in_rect(50.0, 50.0, 200.0, 200.0, &graph);
        assert_eq!(nodes.len(), 1);
    }

    #[test]
    fn test_hit_test_with_viewport_zoom() {
        let graph = create_test_graph();
        let tester = HitTester::new();

        // With default viewport (zoom=1), node at (100,100) is hit at screen (150,130)
        let result = tester.hit_test_with_viewport(
            Position::new(150.0, 130.0),
            &graph,
            &ViewportState::default(),
        );
        assert!(matches!(result, HitTestResult::Node(_)));

        // With zoom=2, the same node occupies 2x the screen space.
        // Node screen position becomes (200, 200) with size (360, 200).
        // Screen point (150, 130) should now miss.
        let zoomed_viewport = ViewportState {
            zoom: 2.0,
            offset: Position::new(0.0, 0.0),
            size: (800.0, 600.0),
        };
        let result =
            tester.hit_test_with_viewport(Position::new(150.0, 130.0), &graph, &zoomed_viewport);
        assert_eq!(result, HitTestResult::Canvas);

        // Screen point (300, 250) should hit the zoomed node
        let result =
            tester.hit_test_with_viewport(Position::new(300.0, 250.0), &graph, &zoomed_viewport);
        assert!(matches!(result, HitTestResult::Node(_)));
    }

    #[test]
    fn obstacle_routed_connection_hit_follows_detour() {
        use super::super::bezier::{ObstacleRect, connection_path, connection_path_avoiding};
        use super::super::canvas::cached_connection_path_with_bounds;
        use std::sync::Arc;

        let mut graph = WorkflowGraph::new();
        let node1 = WorkflowNodeData::new("A", Position::new(0.0, 0.0))
            .with_ports(1, 1)
            .with_size(100.0, 60.0);
        let node2 = WorkflowNodeData::new("B", Position::new(300.0, 100.0))
            .with_ports(1, 1)
            .with_size(100.0, 60.0);
        let id1 = graph.add_node(node1);
        let id2 = graph.add_node(node2);
        graph.add_connection(id1, 0, id2, 0).unwrap();

        let tester = HitTester::new();
        let viewport = ViewportState::default();
        let from_node = graph.nodes.get(&id1).expect("node 1");
        let to_node = graph.nodes.get(&id2).expect("node 2");
        let from = tester.port_screen_position(from_node, 0, false, &viewport);
        let to = tester.port_screen_position(to_node, 0, true, &viewport);

        // Center an obstacle on a direct-curve sample so the direct path is
        // guaranteed to collide and the router is forced onto a detour.
        let direct = connection_path(from, to, 2.0);
        assert!(direct.len() >= 2);
        let anchor = direct[direct.len() / 2];
        let obstacle = ObstacleRect::new(anchor.x - 30.0, anchor.y - 30.0, 60.0, 60.0);

        // Pick the routed point farthest from the direct curve.
        let routed = connection_path_avoiding(from, to, &[obstacle], 15.0, 2.0);
        let clearance = |candidate: &Position| {
            direct
                .iter()
                .map(|sample| candidate.distance(sample))
                .fold(f32::INFINITY, f32::min)
        };
        let detour = routed
            .iter()
            .max_by(|a, b| {
                clearance(a)
                    .partial_cmp(&clearance(b))
                    .expect("distances are finite")
            })
            .expect("routed path is non-empty");
        assert!(
            clearance(detour) > 5.0,
            "test detour should clear the direct curve by more than hit tolerance"
        );

        let conn = graph.connections.first().expect("one connection").clone();
        assert!(tester.point_on_connection_screen_with_obstacles(
            *detour,
            &conn,
            &graph,
            &viewport,
            &[obstacle],
        ));
        // The same point misses the direct curve tested without obstacles.
        assert!(!tester.point_on_connection_screen_with_obstacles(
            *detour,
            &conn,
            &graph,
            &viewport,
            &[],
        ));

        // Shared cache: repeated lookups return the identical entry whose
        // stored box contains the detour and rejects far-away points.
        let first = cached_connection_path_with_bounds(from, to, [obstacle].into_iter(), 15.0, 2.0);
        let second = cached_connection_path_with_bounds(from, to, [obstacle].into_iter(), 15.0, 2.0);
        assert!(Arc::ptr_eq(&first, &second));
        assert!(first.contains_with_pad(detour.x, detour.y, 5.0));
        assert!(!first.contains_with_pad(-500.0, -500.0, 5.0));

        // A far-away point still resolves to canvas through the public API.
        assert_eq!(
            tester.hit_test_with_viewport_and_obstacles(
                Position::new(-500.0, -500.0),
                &graph,
                &viewport,
                &[obstacle],
            ),
            HitTestResult::Canvas
        );
    }

    #[test]
    fn world_rects_hit_test_finds_connection_among_many_nodes() {
        use super::super::bezier::ObstacleRect;
        use super::super::canvas::{
            CONNECTION_FLATTEN_TOLERANCE, CONNECTION_ROUTING_MARGIN,
            cached_connection_path_with_bounds, port_world_position,
        };
        use super::{Position, ViewportState, WorkflowNodeData};

        // 12 nodes in a row (past the old per-connection SmallVec
        // inline capacity): the streaming obstacle filter must keep
        // endpoint exclusion and corridor semantics identical.
        let mut graph = WorkflowGraph::new();
        let mut ids = Vec::new();
        for i in 0..12 {
            let node = WorkflowNodeData::new("N", Position::new(i as f32 * 300.0, 100.0))
                .with_ports(1, 1)
                .with_size(180.0, 100.0);
            ids.push(graph.add_node(node));
        }
        for pair in ids.windows(2) {
            graph.add_connection(pair[0], 0, pair[1], 0).unwrap();
        }
        let rects: Vec<_> = graph
            .nodes
            .values()
            .map(|node| {
                (
                    node.id,
                    ObstacleRect {
                        x: node.position.x,
                        y: node.position.y,
                        w: node.width,
                        h: node.height,
                    },
                )
            })
            .collect();

        let target = graph.connections[5].id;
        let from_node = &graph.nodes[&ids[5]];
        let to_node = &graph.nodes[&ids[6]];
        let from_world = port_world_position(from_node, 0, false, 1.0);
        let to_world = port_world_position(to_node, 0, true, 1.0);
        let entry = cached_connection_path_with_bounds(
            from_world,
            to_world,
            rects
                .iter()
                .filter(|(id, _)| *id != ids[5] && *id != ids[6])
                .map(|(_, r)| *r),
            CONNECTION_ROUTING_MARGIN,
            CONNECTION_FLATTEN_TOLERANCE,
        );
        // Segment midpoint: on the (straight, unobstructed) path and
        // well clear of the port hit radius that takes priority. The
        // cached entry lookup above also proves the cache key built
        // from the streamed iterator matches the hit tester's.
        assert!(entry.contains_with_pad(
            f32::midpoint(from_world.x, to_world.x),
            from_world.y,
            5.0
        ));
        let mid = Position::new(f32::midpoint(from_world.x, to_world.x), from_world.y);
        let tester = HitTester::new();
        let viewport = ViewportState::default();
        assert_eq!(
            tester.hit_test_with_world_node_rects(mid, &graph, &viewport, &rects, 0.0),
            HitTestResult::Connection(target)
        );
        assert_eq!(
            tester.hit_test_with_world_node_rects(
                Position::new(-500.0, -500.0),
                &graph,
                &viewport,
                &rects,
                0.0,
            ),
            HitTestResult::Canvas
        );
    }

    // === U9 regression pins: the port hit radius must match the drawn radius ===
    //
    // Ports are drawn at `theme.port_radius * zoom` screen pixels
    // (`WorkflowTheme::scale` feeds node.rs). A hit radius that ignores zoom
    // and the active theme leaves the outer ring unhittable when zoomed in
    // and lets an oversized halo steal clicks when zoomed out.

    /// The node from `create_test_graph` with exactly one output port.
    fn single_output_node(graph: &WorkflowGraph) -> &WorkflowNodeData {
        graph
            .nodes
            .values()
            .find(|n| n.output_count == 1)
            .expect("fixture graph must contain a node with one output port")
    }

    #[test]
    fn port_hit_radius_scales_with_zoom_in() {
        let graph = create_test_graph();
        let tester = HitTester::new();
        let viewport = ViewportState {
            zoom: 4.0,
            offset: Position::new(0.0, 0.0),
            size: (800.0, 600.0),
        };
        let node = single_output_node(&graph);
        let port_pos = tester.port_screen_position(node, 0, false, &viewport);

        // Positive control: a press exactly on the port hits at any radius,
        // proving the fixture and the coordinate path are wired.
        let result = tester.hit_test_with_world_node_rects(port_pos, &graph, &viewport, &[], 6.0);
        assert!(
            matches!(result, HitTestResult::OutputPort(_, 0)),
            "port center must hit, got {result:?}"
        );

        // Drawn radius at zoom 4 with the default theme radius 6.0 is 24 px
        // on screen; 15 px from the center is inside the drawn port but
        // outside the buggy fixed 10 px hit radius.
        let inside_drawn = Position::new(port_pos.x + 15.0, port_pos.y);
        let result =
            tester.hit_test_with_world_node_rects(inside_drawn, &graph, &viewport, &[], 6.0);
        assert!(
            matches!(result, HitTestResult::OutputPort(_, 0)),
            "a point 15 px from the port center is inside the drawn 24 px port at zoom 4 and must hit, got {result:?}"
        );
    }

    #[test]
    fn port_hit_radius_follows_theme_radius() {
        let graph = create_test_graph();
        let tester = HitTester::new();
        let viewport = ViewportState::default();
        let node = single_output_node(&graph);
        let port_pos = tester.port_screen_position(node, 0, false, &viewport);

        // Positive control: the port center hits at zoom 1.
        let result = tester.hit_test_with_world_node_rects(port_pos, &graph, &viewport, &[], 18.0);
        assert!(
            matches!(result, HitTestResult::OutputPort(_, 0)),
            "port center must hit, got {result:?}"
        );

        // A custom theme with radius 18 draws an 18 px port at zoom 1; a
        // point 15 px away is inside it. The fixed 10 px default misses it.
        let inside_drawn = Position::new(port_pos.x + 15.0, port_pos.y);
        let result =
            tester.hit_test_with_world_node_rects(inside_drawn, &graph, &viewport, &[], 18.0);
        assert!(
            matches!(result, HitTestResult::OutputPort(_, 0)),
            "a point 15 px from the center is inside the drawn 18 px port (custom theme) and must hit, got {result:?}"
        );
    }

    #[test]
    fn port_hit_radius_shrinks_with_zoom_out() {
        let graph = create_test_graph();
        let tester = HitTester::new();
        let viewport = ViewportState {
            zoom: 0.5,
            offset: Position::new(0.0, 0.0),
            size: (800.0, 600.0),
        };
        let node = single_output_node(&graph);
        let port_pos = tester.port_screen_position(node, 0, false, &viewport);

        // Positive control: the port center still hits when zoomed out.
        let result = tester.hit_test_with_world_node_rects(port_pos, &graph, &viewport, &[], 6.0);
        assert!(
            matches!(result, HitTestResult::OutputPort(_, 0)),
            "port center must hit at zoom 0.5, got {result:?}"
        );

        // Drawn radius at zoom 0.5 with theme radius 6.0 is 3 px; 8 px above
        // the center is outside the drawn port. The buggy fixed 10 px radius
        // lets the halo steal this click.
        let outside_drawn = Position::new(port_pos.x, port_pos.y - 8.0);
        let result =
            tester.hit_test_with_world_node_rects(outside_drawn, &graph, &viewport, &[], 6.0);
        assert!(
            !matches!(result, HitTestResult::OutputPort(..)),
            "a point 8 px from the center is outside the drawn 3 px port at zoom 0.5 and must not fire the port, got {result:?}"
        );
    }
}
