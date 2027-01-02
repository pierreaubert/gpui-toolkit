//! Regression tests for the workflow-canvas "stuck drag" bug (U2,
//! bugs-20251215.md): releasing the mouse outside the canvas never ran
//! `handle_mouse_up` (GPUI only delivers mouse-up to the element under the
//! cursor), and `on_mouse_move` had no `pressed_button` guard — so the
//! canvas kept dragging nodes / tracking box selection on plain hover.
//!
//! These tests live under `canvas/` because they assert on `pub(super)`
//! canvas state, which is only visible inside `workflow::canvas`.

use gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

use super::workflow_canvas::WorkflowCanvas;
use crate::workflow::state::{InteractionMode, NodeDragState, Position, WorkflowNodeData};

/// Host view that constrains the canvas to a 400x400 region at the window
/// origin, so events at x > 400 land outside the canvas hitbox.
struct CanvasHost {
    canvas: Entity<WorkflowCanvas>,
}

impl Render for CanvasHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size(px(400.0)).child(self.canvas.clone())
    }
}

fn host_window(cx: &mut TestAppContext, canvas: Entity<WorkflowCanvas>) -> VisualTestContext {
    let window = cx.add_window(move |_, _| CanvasHost {
        canvas: canvas.clone(),
    });
    VisualTestContext::from_window(window.into(), cx)
}

/// A stale `DraggingNodes` mode (exactly what a release-outside leaves
/// behind) must not cause node movement on hover with no button held.
/// Pins the `pressed_button` guard on the move path.
#[gpui::test]
fn hover_without_pressed_button_does_not_drag_stuck_nodes(cx: &mut TestAppContext) {
    let canvas = cx.new(WorkflowCanvas::new);
    let node_id = canvas.update(cx, |canvas, _| {
        let node = WorkflowNodeData::new("Stuck", Position::new(20.0, 30.0));
        let id = node.id;
        canvas.add_node(node);
        // Arrange the stuck state directly: this is precisely what a
        // mouse-up outside the canvas fails to clear.
        let mut original_positions = std::collections::HashMap::new();
        original_positions.insert(id, Position::new(20.0, 30.0));
        canvas.state.mode = InteractionMode::DraggingNodes;
        canvas.state.node_drag = Some(NodeDragState {
            dragging_nodes: vec![id],
            start_mouse: Position::new(100.0, 80.0),
            original_positions,
        });
        id
    });

    let mut vcx = host_window(cx, canvas.clone());
    vcx.run_until_parked();

    // Hover across the node with NO button held.
    vcx.simulate_mouse_move(
        point(px(150.0), px(110.0)),
        None::<MouseButton>,
        Modifiers::default(),
    );
    vcx.run_until_parked();

    let (x, y) = canvas.update(cx, |canvas, _| {
        let node = canvas.graph().nodes.get(&node_id).expect("node missing");
        (node.position.x, node.position.y)
    });
    assert_eq!(
        (x, y),
        (20.0, 30.0),
        "hover without a held button must not move nodes from a stale drag"
    );
}

/// End-to-end: press a node, drag it, release outside the canvas. The drag
/// must end (mode cleared, drag state taken), and a later hover must not
/// move the node. Pins `on_mouse_up_out` and the user-visible symptom.
#[gpui::test]
fn release_outside_canvas_ends_drag_and_stops_hover_drag(cx: &mut TestAppContext) {
    let canvas = cx.new(WorkflowCanvas::new);
    let node_id = canvas.update(cx, |canvas, _| {
        let node = WorkflowNodeData::new("Dragged", Position::new(20.0, 30.0));
        let id = node.id;
        canvas.add_node(node);
        id
    });

    let mut vcx = host_window(cx, canvas.clone());
    vcx.run_until_parked();

    // Press on the node body (node spans (20,30)-(200,130); canvas is at
    // the window origin with an identity viewport) and drag by (+50, +30).
    vcx.simulate_mouse_down(
        point(px(100.0), px(80.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.run_until_parked();
    vcx.simulate_mouse_move(
        point(px(150.0), px(110.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.run_until_parked();

    // Sanity: the drag started and the held move moved the node.
    let (dragging, pos) = canvas.update(cx, |canvas, _| {
        let node = canvas.graph().nodes.get(&node_id).expect("node missing");
        (
            canvas.state.node_drag.is_some(),
            (node.position.x, node.position.y),
        )
    });
    assert!(dragging, "press+move on a node must start a node drag");
    assert_eq!(pos, (70.0, 60.0), "held drag must move the node");

    // Release OUTSIDE the canvas (host constrains it to 400x400).
    vcx.simulate_mouse_up(
        point(px(600.0), px(200.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    vcx.run_until_parked();

    let stuck = canvas.update(cx, |canvas, _| {
        matches!(canvas.state.mode, InteractionMode::DraggingNodes)
            || canvas.state.node_drag.is_some()
    });
    assert!(
        !stuck,
        "releasing outside the canvas must end the drag, not leave it stuck"
    );

    // Hover with no button held: the node must stay where the drag left it.
    vcx.simulate_mouse_move(
        point(px(300.0), px(200.0)),
        None::<MouseButton>,
        Modifiers::default(),
    );
    vcx.run_until_parked();

    let (x, y) = canvas.update(cx, |canvas, _| {
        let node = canvas.graph().nodes.get(&node_id).expect("node missing");
        (node.position.x, node.position.y)
    });
    assert_eq!(
        (x, y),
        (70.0, 60.0),
        "node must stay at the dragged position after hover"
    );
}
