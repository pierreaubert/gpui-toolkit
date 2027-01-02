use super::super::state::{Position, ViewportState, WorkflowNodeData};

/// Zoom-invariant effective `(header_height, node_height)` in canvas/world units,
/// matching `WorkflowNode::render`.
pub(crate) fn node_effective_dimensions(node: &WorkflowNodeData) -> (f32, f32) {
    let chars_per_line = ((node.width / 8.0) as usize).max(1);
    let needs_two_lines = node.title.chars().count() > chars_per_line;
    let header_height = if needs_two_lines { 28.0 * 1.6 } else { 28.0 };
    let height = if needs_two_lines {
        node.height.max(header_height + 40.0)
    } else {
        node.height
    };
    (header_height, height)
}

/// Calculate port position in world/canvas coordinates (accounting for fixed 2px border at `zoom`).
pub(crate) fn port_world_position(
    node: &WorkflowNodeData,
    port_index: usize,
    is_input: bool,
    zoom: f32,
) -> Position {
    let count = if is_input {
        node.input_count
    } else {
        node.output_count
    };
    let z = zoom.max(1e-3);
    let border_world = 2.0_f32 / z;
    let (header_height, effective_height) = node_effective_dimensions(node);
    let padding = 8.0_f32;
    let content_height = (effective_height - header_height - 2.0 * border_world).max(0.0);
    let available = (content_height - 2.0 * padding).max(0.0);

    let y = if count == 0 {
        node.position.y + effective_height / 2.0
    } else {
        let spacing = available / count as f32;
        node.position.y
            + border_world
            + header_height
            + padding
            + spacing * (port_index as f32 + 0.5)
    };
    let x = if is_input {
        node.position.x + border_world
    } else {
        node.position.x + node.width - border_world
    };
    Position::new(x, y)
}

/// Calculate port position in screen coordinates
pub(super) fn port_screen_position(
    node: &WorkflowNodeData,
    port_index: usize,
    is_input: bool,
    viewport: &ViewportState,
) -> Position {
    let world = port_world_position(node, port_index, is_input, viewport.zoom);
    viewport.canvas_to_screen(&world)
}
