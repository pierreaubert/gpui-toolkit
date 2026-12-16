//! Regression tests for the workflow-canvas phantom-viewport paste bug (U4,
//! bugs-20251215.md): `ViewportState::size` stayed at its `Default` (800, 600)
//! forever — nothing ever wrote the canvas element's bounds into it — so the
//! platform-modifier "v" handler computed the drop point from a phantom
//! viewport and pasted nodes landed off-canvas (or clustered wrong) in any
//! window whose canvas was not 800x600. The fix keeps `viewport.size` in
//! sync with the connections layer's prepaint bounds; these tests pin that
//! contract end to end.
//!
//! These tests live under `canvas/` because they assert on `pub(super)`
//! canvas state, which is only visible inside `workflow::canvas`.

use gpui::{
    AppContext, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement, Render,
    Styled, TestAppContext, VisualTestContext, Window, div, point, px,
};

use super::workflow_canvas::WorkflowCanvas;
use crate::workflow::state::{Position, WorkflowNodeData};

/// Host view that constrains the canvas to a 500x500 region at the window
/// origin — deliberately NOT the phantom 800x600 viewport the buggy code
/// assumed.
struct CanvasHost {
    canvas: Entity<WorkflowCanvas>,
}

impl Render for CanvasHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size(px(500.0)).child(self.canvas.clone())
    }
}

fn host_window(cx: &mut TestAppContext, canvas: Entity<WorkflowCanvas>) -> VisualTestContext {
    let window = cx.add_window(move |_, _| CanvasHost {
        canvas: canvas.clone(),
    });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.run_until_parked();
    // Nudge the event machinery so the element tree is laid out and
    // prepainted — the same sequence U2's drag tests rely on.
    vcx.simulate_mouse_move(
        point(px(1.0), px(1.0)),
        None::<MouseButton>,
        Modifiers::default(),
    );
    vcx.run_until_parked();
    vcx
}

/// The connections layer's prepaint must write the element's real bounds
/// into `viewport.size`. Before the fix this stayed at the phantom
/// `Default` (800, 600) regardless of the actual canvas size.
#[gpui::test]
fn viewport_size_tracks_real_canvas_bounds(cx: &mut TestAppContext) {
    let canvas = cx.new(WorkflowCanvas::new);
    host_window(cx, canvas.clone());

    let size = canvas.update(cx, |canvas, _| canvas.state.viewport.size);
    assert_eq!(
        size,
        (500.0, 500.0),
        "viewport.size must track the canvas element's real bounds (500x500 \
         host), not the phantom Default (800, 600)"
    );
}

/// End-to-end: platform-modifier "v" must paste the copied node centered on
/// the REAL canvas center — (250, 250) for this 500x500 host — not the
/// phantom 800x600 center (400, 300) the buggy code computed. The copied-node
/// assertion is the positive control proving the keystroke actually reached
/// the paste handler.
#[gpui::test]
fn paste_centers_on_real_canvas_center(cx: &mut TestAppContext) {
    let canvas = cx.new(WorkflowCanvas::new);
    let original_id = canvas.update(cx, |canvas, _| {
        let node = WorkflowNodeData::new("PasteMe", Position::new(100.0, 100.0));
        let id = node.id;
        canvas.add_node(node);
        canvas.state.selection.selected_nodes.insert(id);
        // Copy through the same path Ctrl+X/Cut uses.
        canvas.clipboard = canvas.copy_selection();
        assert!(
            canvas.clipboard.is_some(),
            "copy_selection must serialize the selection"
        );
        id
    });

    let mut vcx = host_window(cx, canvas.clone());

    // Focus the canvas (its root div tracks this handle) so the key event
    // reaches the paste handler — the U5 harness pattern.
    let focus = canvas.update(cx, |canvas, _| canvas.focus_handle.clone());
    vcx.update(|window, app| window.focus(&focus, app));
    vcx.run_until_parked();
    assert!(
        vcx.update(|window, _| focus.is_focused(window)),
        "canvas focus handle must accept focus in the test harness"
    );

    // "cmd-v" parses to modifiers.platform — the modifier the paste handler
    // gates on (Keystroke::parse maps "ctrl" to `control` only).
    vcx.simulate_keystrokes("cmd-v");

    let (count, center) = canvas.update(cx, |canvas, _| {
        let pasted = canvas
            .graph()
            .nodes
            .values()
            .find(|n| n.id != original_id);
        let center =
            pasted.map(|n| (n.position.x + n.width / 2.0, n.position.y + n.height / 2.0));
        let count = canvas.graph().nodes.len();
        (count, center)
    });
    assert_eq!(
        count, 2,
        "the pasted node is missing — the keystroke never reached the paste handler"
    );
    let (x, y) = center.expect("pasted node missing");
    assert_eq!(
        (x, y),
        (250.0, 250.0),
        "pasted node must center on the REAL canvas center (250, 250), \
         not the phantom 800x600 center (400, 300)"
    );
}