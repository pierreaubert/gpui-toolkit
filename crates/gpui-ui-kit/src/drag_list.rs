//! `DragList` component
//!
//! A reorderable list via drag-and-drop. Items can be reordered by dragging.
//!
//! # Usage
//!
//! ```ignore
//! DragList::new("plugin-rack", vec![
//!     DragItem::new("eq", div().child("EQ")),
//!     DragItem::new("comp", div().child("Compressor")),
//!     DragItem::new("limiter", div().child("Limiter")),
//! ])
//! .on_reorder(|from, to, window, cx| { /* handle reorder */ })
//! ```

use crate::ComponentTheme;
use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole};
use crate::data_navigation::DataVirtualWindow;
use crate::theme::ThemeExt;
use gpui::prelude::{InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{
    AnyElement, App, CursorStyle, Div, ElementId, Entity, MouseButton, Pixels, Rgba, SharedString,
    Stateful, StyleRefinement, Window, div, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// Theme colors for drag list
#[derive(Debug, Clone, ComponentTheme)]
pub struct DragListTheme {
    /// Item background
    #[theme(default = 0x1e1e1eff, from = surface)]
    pub item_bg: Rgba,
    /// Item hover background
    #[theme(default = 0x2a2a2aff, from = surface_hover)]
    pub item_hover: Rgba,
    /// Drag handle color
    #[theme(default = 0x666666ff, from = text_muted)]
    pub handle_color: Rgba,
    /// Drop indicator line
    #[theme(default = 0x007accff, from = accent)]
    pub drop_indicator: Rgba,
    /// Item border
    #[theme(default = 0x3a3a3aff, from = border)]
    pub border: Rgba,
    /// Dragging item background (overlay)
    #[theme(default = 0x2a2a2aee, from = surface)]
    pub dragging_bg: Rgba,
}

/// An item in a drag list
pub struct DragItem {
    id: SharedString,
    content: AnyElement,
}

impl DragItem {
    /// Create a new drag item
    pub fn new(id: impl Into<SharedString>, content: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            content: content.into_any_element(),
        }
    }
}

/// Drag list orientation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragListOrientation {
    /// Vertical list (default)
    #[default]
    Vertical,
    /// Horizontal list
    Horizontal,
}

#[derive(Default)]
struct DragListState {
    drag: Option<(usize, Option<usize>)>,
}

#[derive(Clone)]
enum DragListDragBackend {
    Keyed(Entity<DragListState>),
    Local(Rc<Cell<Option<(usize, Option<usize>)>>>),
}

impl DragListDragBackend {
    fn start(&self, idx: usize, cx: &mut App) {
        match self {
            Self::Keyed(entity) => entity.update(cx, |s, _| s.drag = Some((idx, None))),
            Self::Local(cell) => cell.set(Some((idx, None))),
        }
    }

    fn update_hover(&self, idx: usize, cx: &mut App) -> bool {
        match self {
            Self::Keyed(entity) => entity.update(cx, |s, _| {
                if let Some(entry) = &mut s.drag
                    && entry.1 != Some(idx)
                {
                    entry.1 = Some(idx);
                    true
                } else {
                    false
                }
            }),
            Self::Local(cell) => {
                if let Some((src, hover)) = cell.get()
                    && hover != Some(idx)
                {
                    cell.set(Some((src, Some(idx))));
                    true
                } else {
                    false
                }
            }
        }
    }

    fn take(&self, cx: &mut App) -> Option<(usize, Option<usize>)> {
        match self {
            Self::Keyed(entity) => entity.update(cx, |s, _| s.drag.take()),
            Self::Local(cell) => cell.take(),
        }
    }

    fn clear(&self, cx: &mut App) {
        let _ = self.take(cx);
    }
}

/// A reorderable drag list component
#[derive(gpui::IntoElement)]
pub struct DragList {
    id: ElementId,
    items: Vec<DragItem>,
    orientation: DragListOrientation,
    show_handles: bool,
    gap: Pixels,
    on_reorder: Option<Rc<dyn Fn(usize, usize, &mut Window, &mut App) + 'static>>,
    virtual_window: Option<DataVirtualWindow>,
    virtual_row_height: Option<f32>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
}

impl DragList {
    /// Create a new drag list
    pub fn new(id: impl Into<ElementId>, items: Vec<DragItem>) -> Self {
        Self {
            id: id.into(),
            items,
            orientation: DragListOrientation::default(),
            show_handles: true,
            gap: px(2.0),
            on_reorder: None,
            virtual_window: None,
            virtual_row_height: None,
            aria_label: None,
            aria_role: None,
        }
    }

    /// Set orientation
    pub fn orientation(mut self, orientation: DragListOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Show/hide drag handles
    pub fn show_handles(mut self, show: bool) -> Self {
        self.show_handles = show;
        self
    }

    /// Set gap between items
    pub fn gap(mut self, gap: Pixels) -> Self {
        self.gap = gap;
        self
    }

    /// Set a virtual visible-item window for large lists.
    ///
    /// Only items in `[window.start, window.end)` are rendered, turning
    /// 10k-item racks from O(n) elements per frame into O(visible).
    /// Reorder callbacks still report global indices.
    pub fn virtual_window(mut self, window: DataVirtualWindow) -> Self {
        self.virtual_window = Some(window);
        self
    }

    /// Set a virtual visible-item window and fixed row height so scroll
    /// extent spacers keep the scrollbar stable while windowing.
    pub fn virtual_window_with_row_height(
        mut self,
        window: DataVirtualWindow,
        row_height: f32,
    ) -> Self {
        self.virtual_window = Some(window);
        self.virtual_row_height = Some(row_height);
        self
    }

    /// Compute and set a virtual window from scroll geometry.
    pub fn virtual_viewport(
        mut self,
        scroll_offset: f32,
        row_height: f32,
        viewport_height: f32,
        overscan: usize,
    ) -> Self {
        self.virtual_window = Some(DataVirtualWindow::from_viewport(
            self.items.len(),
            scroll_offset,
            row_height,
            viewport_height,
            overscan,
        ));
        self.virtual_row_height = Some(row_height);
        self
    }

    /// Called when items are reordered (`from_index`, `to_index`)
    pub fn on_reorder(
        mut self,
        handler: impl Fn(usize, usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_reorder = Some(Rc::new(handler));
        self
    }

    /// Set an explicit accessible label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (`Listbox`)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Build with theme
    pub fn build_with_theme(self, theme: &DragListTheme) -> Stateful<Div> {
        let backend = DragListDragBackend::Local(Rc::new(Cell::new(None)));
        self.build_inner(theme, backend, None)
    }

    fn build_inner(
        self,
        theme: &DragListTheme,
        backend: DragListDragBackend,
        active_drag: Option<(usize, Option<usize>)>,
    ) -> Stateful<Div> {
        let mut container = div().id(self.id.clone()).flex();

        container = match self.orientation {
            DragListOrientation::Vertical => container.flex_col().gap(self.gap),
            DragListOrientation::Horizontal => container.flex_row().gap(self.gap),
        };

        let on_reorder = self.on_reorder;
        let hover_bg = theme.item_hover;
        let apply_hover = move |s: StyleRefinement| s.bg(hover_bg);

        let total = self.items.len();
        let (start, end) = match &self.virtual_window {
            Some(window) => (
                window.start.min(total),
                window.end.min(total).max(window.start.min(total)),
            ),
            None => (0, total),
        };
        // Scroll-extent spacers keep the scrollbar stable while windowing.
        // The bottom spacer is appended after the rows below.
        let bottom_spacer: Option<Div> = match self.virtual_row_height {
            Some(row_height) => {
                let top = start as f32 * row_height;
                if top > 0.0 {
                    container = container.child(div().h(px(top)));
                }
                let bottom = (total.saturating_sub(end)) as f32 * row_height;
                (bottom > 0.0).then(|| div().h(px(bottom)))
            }
            None => None,
        };

        let orientation = self.orientation;

        for (offset, item) in self
            .items
            .into_iter()
            .enumerate()
            .skip(start)
            .take(end.saturating_sub(start))
        {
            let idx = offset;
            let is_dragging_source = active_drag.is_some_and(|(src, _)| src == idx);
            let show_drop_before = active_drag
                .is_some_and(|(src, hover)| hover == Some(idx) && src != idx && idx < src);
            let show_drop_after = active_drag
                .is_some_and(|(src, hover)| hover == Some(idx) && src != idx && idx > src);

            if show_drop_before {
                container = container.child(match orientation {
                    DragListOrientation::Vertical => {
                        div().w_full().h(px(2.0)).bg(theme.drop_indicator)
                    }
                    DragListOrientation::Horizontal => {
                        div().h_full().w(px(2.0)).bg(theme.drop_indicator)
                    }
                });
            }

            let mut row = div()
                .id(ElementId::from((self.id.clone(), item.id)))
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .bg(if is_dragging_source {
                    theme.dragging_bg
                } else {
                    theme.item_bg
                })
                .rounded(px(4.0))
                .border_1()
                .border_color(if is_dragging_source {
                    theme.drop_indicator
                } else {
                    theme.border
                })
                .cursor_pointer()
                .hover(apply_hover);

            // Drag handle
            if self.show_handles {
                row = row.child(
                    div()
                        .text_color(theme.handle_color)
                        .cursor(CursorStyle::ClosedHand)
                        .child("\u{2630}"), // ☰ hamburger
                );
            }

            row = row.child(div().flex_1().child(item.content));

            // Attach drag logic when a reorder handler is provided.
            if let Some(ref handler) = on_reorder {
                let backend_down = backend.clone();
                row = row.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                    backend_down.start(idx, cx);
                    window.refresh();
                });

                let backend_move = backend.clone();
                row = row.on_mouse_move(move |event, window, cx| {
                    if event.pressed_button != Some(MouseButton::Left) {
                        return;
                    }
                    if backend_move.update_hover(idx, cx) {
                        window.refresh();
                    }
                });

                let handler_up = handler.clone();
                let backend_up = backend.clone();
                row = row.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                    if let Some((source_idx, _)) = backend_up.take(cx)
                        && source_idx != idx
                    {
                        handler_up(source_idx, idx, window, cx);
                    }
                    window.refresh();
                    cx.stop_propagation();
                });
            }

            container = container.child(row);

            if show_drop_after {
                container = container.child(match orientation {
                    DragListOrientation::Vertical => {
                        div().w_full().h(px(2.0)).bg(theme.drop_indicator)
                    }
                    DragListOrientation::Horizontal => {
                        div().h_full().w(px(2.0)).bg(theme.drop_indicator)
                    }
                });
            }
        }

        if let Some(spacer) = bottom_spacer {
            container = container.child(spacer);
        }

        // If a drag is released outside any row, clear the state.
        if on_reorder.is_some() {
            let backend_clear = backend;
            container = container.on_mouse_up(MouseButton::Left, move |_event, _window, cx| {
                backend_clear.clear(cx);
            });
        }

        container
    }
}

impl RenderOnce for DragList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: self
                .aria_label
                .clone()
                .unwrap_or_else(|| "Reorderable list".into()),
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Listbox)),
        });

        let state_entity = window.use_keyed_state(
            ElementId::from((self.id.clone(), "drag-list")),
            cx,
            |_, _| DragListState::default(),
        );
        let active_drag = state_entity.read(cx).drag;
        let global_theme = cx.theme();
        let theme = DragListTheme::from(global_theme);
        self.build_inner(
            &theme,
            DragListDragBackend::Keyed(state_entity),
            active_drag,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{DragItem, DragList};
    use gpui::{ParentElement, div};

    #[test]
    fn test_drag_list_virtual_window_builders() {
        use crate::data_navigation::DataVirtualWindow;

        let list = DragList::new(
            "test-virtual",
            vec![
                DragItem::new("a", div().child("A")),
                DragItem::new("b", div().child("B")),
            ],
        )
        .virtual_window(DataVirtualWindow::new(2, 0, 1))
        .virtual_window_with_row_height(DataVirtualWindow::new(2, 0, 1), 24.0);
        assert!(list.virtual_window.is_some());
        assert_eq!(list.virtual_row_height, Some(24.0));

        let viewport =
            DragList::new("test-viewport", Vec::new()).virtual_viewport(0.0, 24.0, 240.0, 2);
        assert!(viewport.virtual_window.is_some());
        assert_eq!(viewport.virtual_row_height, Some(24.0));
    }

    #[test]
    fn test_drag_list_builds_with_reorder_handler() {
        let _el = DragList::new(
            "test-drag-list",
            vec![
                DragItem::new("a", div().child("A")),
                DragItem::new("b", div().child("B")),
            ],
        )
        .on_reorder(|_from, _to, _window, _cx| {})
        .build_with_theme(&super::DragListTheme::default());
    }
}
