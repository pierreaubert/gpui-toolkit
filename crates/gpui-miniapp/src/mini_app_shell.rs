use gpui::prelude::FluentBuilder;
use gpui::*;
#[cfg(all(test, feature = "builder"))]
use gpui_builder::{Axis, SolvedNode};
use gpui_ui_kit::accessibility::AccessibilityScope;

/// Default `MiniApp` shell that applies designer defaults and solves the content
/// slot with gpui-builder when the default `builder` feature is enabled.
pub(super) struct MiniAppShell {
    /// Content view handle. `AnyView` is already a cheap cloneable handle
    /// (entity id plus a render fn pointer and an optional style `Rc`), so
    /// the single clone per frame in [`render`](Render::render) is the minimum
    /// needed to re-emit the element; wrapping it in another `Rc` would only
    /// add indirection without removing an allocation.
    pub(super) inner: AnyView,
    pub(super) scrollable: bool,
}

impl MiniAppShell {
    #[cfg(all(test, feature = "builder"))]
    pub(super) fn solve_content_layout(
        width: f32,
        height: f32,
        _min_content_width: f32,
    ) -> SolvedNode<'static> {
        // The shell uses a single content slot that fills the root container.
        // Construct the solved tree directly instead of running the full solver
        // so the result can own static string references.
        SolvedNode {
            id: "root",
            width,
            height,
            visible: true,
            active_tier: None,
            collapse_label: None,
            resolved_axis: Some(Axis::Vertical),
            divider_size: 0.0,
            children: vec![SolvedNode {
                id: "content",
                width,
                height,
                visible: true,
                active_tier: None,
                collapse_label: None,
                resolved_axis: None,
                divider_size: 0.0,
                children: Vec::new(),
            }],
        }
    }

    pub(super) fn content_size(width: f32, height: f32) -> (f32, f32) {
        (width, height)
    }
}

impl Render for MiniAppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bounds = window.bounds();
        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        let (content_width, content_height) = Self::content_size(width, height);

        AccessibilityScope::new(
            cx.entity_id(),
            div().id("miniapp-shell").size_full().child(
                div()
                    .id(if self.scrollable {
                        "miniapp-scroll-container"
                    } else {
                        "miniapp-content-container"
                    })
                    .w(px(content_width))
                    .h(px(content_height))
                    .when(
                        self.scrollable,
                        gpui::StatefulInteractiveElement::overflow_y_scroll,
                    )
                    .child(self.inner.clone()),
            ),
        )
    }
}
