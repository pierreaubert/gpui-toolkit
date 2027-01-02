//! Section builders extracted from `Table::build`: header, body, footer,
//! and pagination. Each helper takes explicit parameters so `build` stays a
//! thin composition over [`TablePaddings`].

use super::{
    Column, PaginationState, SelectionMode, SortDirection, SortState, TableTheme,
    virtual_spacer_height,
};
use crate::data_navigation::DataVirtualWindow;
use gpui::prelude::{
    InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled,
};
use gpui::{
    AnyElement, App, CursorStyle, Div, ElementId, Entity, FontWeight, MouseButton, Pixels,
    SharedString, Stateful, UniformListScrollHandle, Window, div, px, uniform_list,
};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

/// Active column-resize drag state persisted via `window.use_keyed_state`.
#[derive(Default, Clone)]
pub(super) struct TableColumnResizeState {
    pub active: Option<(SharedString, Pixels, Pixels, Pixels)>,
}

/// Cell and control spacing derived from the design system.
#[derive(Clone, Copy)]
pub(super) struct TablePaddings {
    pub cell_padding_x: Pixels,
    pub cell_padding_y: Pixels,
    pub compact_padding_x: Pixels,
    pub compact_padding_y: Pixels,
    pub resize_hit_width: Pixels,
    pub control_radius: Pixels,
}

/// Header section: sortable/filterable column cells with resize handles.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_header_row<T: 'static>(
    columns: &[Column<T>],
    table_id: &ElementId,
    sort_state: Option<&SortState>,
    on_sort: Option<&Rc<Box<dyn Fn(&SortState, &mut Window, &mut App) + 'static>>>,
    on_resize: Option<&Rc<Box<dyn Fn(&SharedString, Pixels, &mut Window, &mut App) + 'static>>>,
    resize_state: Option<&Entity<TableColumnResizeState>>,
    theme: &TableTheme,
    pad: &TablePaddings,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut header_row = div()
        .flex()
        .w_full()
        .bg(theme.header_bg)
        .border_b_1()
        .border_color(theme.header_border);

    for column in columns {
        let column_id = column.id.clone();
        let is_sorted = sort_state.is_some_and(|s| s.column_id == column_id);
        let direction = if is_sorted {
            sort_state.map(|s| s.direction)
        } else {
            None
        };

        let cell_id = ElementId::from((table_id.clone(), column_id.clone()));
        let mut header_cell = div()
            .id(cell_id.clone())
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .px(pad.cell_padding_x)
            .py(pad.cell_padding_y)
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.header_text);

        if let Some(width) = column.width {
            header_cell = header_cell.w(width).flex_shrink_0();
        } else {
            header_cell = header_cell.flex_1();
        }

        if let Some(min_width) = column.min_width {
            header_cell = header_cell.min_w(min_width);
        }

        if column.sortable {
            header_cell = header_cell.cursor_pointer();
            if let Some(handler) = on_sort {
                let handler = handler.clone();
                let col_id = column_id.clone();
                let new_dir = match direction {
                    Some(SortDirection::Ascending) => SortDirection::Descending,
                    _ => SortDirection::Ascending,
                };
                header_cell =
                    header_cell.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                        handler(
                            &SortState {
                                column_id: col_id.clone(),
                                direction: new_dir,
                            },
                            window,
                            cx,
                        );
                    });
            }

            // Sort icon
            let icon_name = match direction {
                Some(SortDirection::Ascending) => crate::IconName::ArrowUp,
                Some(SortDirection::Descending) => crate::IconName::ArrowDown,
                None => crate::IconName::ArrowUpDown,
            };

            let icon_color = if is_sorted {
                theme.sort_icon_color
            } else {
                crate::color_tokens::with_alpha(theme.header_text, 0.3)
            };

            header_cell = header_cell.child(
                crate::ThemedIcon::new(icon_name)
                    .size(px(14.0))
                    .color(icon_color)
                    .glass(false),
            );
        }

        if column.filterable {
            header_cell = header_cell.child(
                crate::ThemedIcon::new(crate::IconName::Filter)
                    .size(px(12.0))
                    .color(crate::color_tokens::with_alpha(theme.header_text, 0.3))
                    .glass(false),
            );
        }

        if let Some(ref render) = column.header_render {
            header_cell = header_cell.child(render(window, cx));
        } else {
            header_cell = header_cell.child(column.header.clone());
        }

        if column.resizable {
            let handle_el = div()
                .id(ElementId::from((cell_id, "resize")))
                .absolute()
                .right_0()
                .top_0()
                .bottom_0()
                .w(pad.resize_hit_width)
                .cursor(CursorStyle::ResizeLeftRight)
                .hover(|s| s.bg(theme.sort_icon_color));

            if let (Some(_), Some(resize_entity)) = (on_resize, resize_state) {
                let col_id = column_id.clone();
                let initial_width = column.width.unwrap_or(px(120.0));
                let min_width = column.min_width.unwrap_or(px(40.0));
                let resize_for_down = resize_entity.clone();
                let resize_for_up = resize_entity.clone();
                header_cell = header_cell.child(
                    handle_el
                        .on_mouse_down(MouseButton::Left, move |event, _window, cx| {
                            cx.stop_propagation();
                            resize_for_down.update(cx, |state, _| {
                                state.active = Some((
                                    col_id.clone(),
                                    event.position.x,
                                    initial_width,
                                    min_width,
                                ));
                            });
                        })
                        .on_mouse_up(MouseButton::Left, move |_event, _window, cx| {
                            resize_for_up.update(cx, |state, _| state.active = None);
                        })
                        .on_mouse_up_out(MouseButton::Left, {
                            let resize_for_out = resize_entity.clone();
                            move |_event, _window, cx| {
                                resize_for_out.update(cx, |state, _| state.active = None);
                            }
                        }),
                );
            } else {
                header_cell = header_cell.child(handle_el);
            }
        }

        header_row = header_row.child(header_cell);
    }
    header_row
}

/// Body section: virtual-windowed rows with selection and alternating fills.
///
/// Copies the (usually tiny) selection set once per render so `build` can
/// keep moving it into the keyboard handler with zero copies.
pub(super) struct TableBodyParams<'a, T: 'static> {
    pub rows: &'a Arc<[T]>,
    pub columns: &'a Rc<[Column<T>]>,
    pub table_id: &'a ElementId,
    pub selection_mode: SelectionMode,
    pub focused_index: Option<usize>,
    pub focused_id: Option<u64>,
    pub selected_indices: &'a Rc<HashSet<usize>>,
    pub selected_ids: &'a Rc<HashSet<u64>>,
    pub on_selection_change:
        &'a Option<Rc<Box<dyn Fn(&HashSet<usize>, &mut Window, &mut App) + 'static>>>,
    pub on_selection_ids_change:
        &'a Option<Rc<Box<dyn Fn(&HashSet<u64>, &mut Window, &mut App) + 'static>>>,
    /// Stable row identity, when keyed: element ids and id-selection
    /// mapping use it instead of the row index.
    pub row_key: &'a Option<Arc<dyn Fn(&T) -> u64 + 'static>>,
    pub alternating_rows: bool,
    pub virtual_window: DataVirtualWindow,
    pub virtual_row_height: Option<f32>,
    pub use_uniform_list: bool,
    pub theme: &'a Rc<TableTheme>,
    pub pad: &'a TablePaddings,
}

#[allow(clippy::too_many_arguments)]
fn build_single_row<T: 'static>(
    row_idx: usize,
    row_data: &T,
    rows: &Arc<[T]>,
    columns: &[Column<T>],
    table_name: &SharedString,
    selection_mode: SelectionMode,
    focused_index: Option<usize>,
    focused_id: Option<u64>,
    selected_indices: &Rc<HashSet<usize>>,
    selected_ids: &Rc<HashSet<u64>>,
    on_selection_change: Option<&Rc<Box<dyn Fn(&HashSet<usize>, &mut Window, &mut App) + 'static>>>,
    on_selection_ids_change: Option<
        &Rc<Box<dyn Fn(&HashSet<u64>, &mut Window, &mut App) + 'static>>,
    >,
    row_key: Option<&Arc<dyn Fn(&T) -> u64 + 'static>>,
    alternating_rows: bool,
    theme: &TableTheme,
    pad: &TablePaddings,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let row_id = row_key.map(|key| key(row_data));
    let is_selected = (!selected_indices.is_empty() && selected_indices.contains(&row_idx))
        || row_id.is_some_and(|id| !selected_ids.is_empty() && selected_ids.contains(&id));
    let is_focused =
        focused_index == Some(row_idx) || (focused_id.is_some() && row_id == focused_id);
    let element_key = row_id.map_or(row_idx, |id| id as usize);

    let mut row_el = div()
        .id(ElementId::named_usize(table_name.clone(), element_key))
        .flex()
        .w_full()
        .border_b_1()
        .border_color(theme.cell_border);

    if is_selected {
        row_el = row_el.bg(theme.row_selected_bg);
    } else if is_focused {
        row_el = row_el.bg(theme.row_hover_bg);
    } else {
        let bg = if alternating_rows && !row_idx.is_multiple_of(2) {
            theme.row_alt_bg
        } else {
            theme.row_bg
        };
        let hover_bg = theme.row_hover_bg;
        row_el = row_el.bg(bg).hover(move |s| s.bg(hover_bg));
    }

    if selection_mode != SelectionMode::None {
        row_el = row_el.cursor_pointer();
        if on_selection_change.is_some() || on_selection_ids_change.is_some() {
            let handler = on_selection_change.cloned();
            let ids_handler = on_selection_ids_change.cloned();
            let current_selected = selected_indices.clone();
            let current_selected_ids = selected_ids.clone();
            let rows_for_ids = ids_handler.as_ref().map(|_| rows.clone());
            let row_key_for_ids = ids_handler.as_ref().and_then(|_| row_key.cloned());
            row_el = row_el.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                if let Some(handler) = &handler {
                    let mut next_selected = (*current_selected).clone();
                    match selection_mode {
                        SelectionMode::Single => {
                            next_selected.clear();
                            next_selected.insert(row_idx);
                        }
                        SelectionMode::Multiple => {
                            if !next_selected.remove(&row_idx) {
                                next_selected.insert(row_idx);
                            }
                        }
                        SelectionMode::None => {}
                    }
                    handler(&next_selected, window, cx);
                }
                if let Some(handler) = &ids_handler
                    && let Some(key) = &row_key_for_ids
                    && let Some(rows_ref) = &rows_for_ids
                {
                    let clicked_id = row_id.or_else(|| rows_ref.get(row_idx).map(|r| key(r)));
                    if let Some(clicked_id) = clicked_id {
                        let mut next_ids = (*current_selected_ids).clone();
                        for &sel_idx in current_selected.iter() {
                            if let Some(r) = rows_ref.get(sel_idx) {
                                next_ids.insert(key(r));
                            }
                        }
                        match selection_mode {
                            SelectionMode::Single => {
                                next_ids.clear();
                                next_ids.insert(clicked_id);
                            }
                            SelectionMode::Multiple => {
                                if !next_ids.remove(&clicked_id) {
                                    next_ids.insert(clicked_id);
                                }
                            }
                            SelectionMode::None => {}
                        }
                        handler(&next_ids, window, cx);
                    }
                }
            });
        }
    }

    for column in columns {
        let mut cell = div()
            .px(pad.cell_padding_x)
            .py(pad.cell_padding_y)
            .text_sm()
            .text_color(theme.cell_text)
            .flex()
            .items_center();

        if let Some(width) = column.width {
            cell = cell.w(width).flex_shrink_0();
        } else {
            cell = cell.flex_1();
        }

        if let Some(min_width) = column.min_width {
            cell = cell.min_w(min_width);
        }

        if column.numeric {
            cell = cell
                .justify_end()
                .font_features(crate::design::tabular_numerals());
        }

        cell = cell.child((column.cell_render)(row_data, row_idx, window, cx));
        row_el = row_el.child(cell);
    }
    row_el
}

pub(super) fn build_body<T: 'static>(
    params: TableBodyParams<'_, T>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let TableBodyParams {
        rows,
        columns,
        table_id,
        selection_mode,
        focused_index,
        focused_id,
        selected_indices,
        selected_ids,
        on_selection_change,
        on_selection_ids_change,
        row_key,
        alternating_rows,
        virtual_window,
        virtual_row_height,
        use_uniform_list,
        theme,
        pad,
    } = params;

    let table_name: SharedString = match table_id {
        ElementId::Name(name) => name.clone(),
        other => other.to_string().into(),
    };

    if use_uniform_list {
        let scroll_handle = window
            .use_keyed_state((table_id.clone(), "scroll"), cx, |_, _| {
                UniformListScrollHandle::new()
            })
            .read(cx)
            .clone();
        let rows = rows.clone();
        let columns = columns.clone();
        let selected_indices = selected_indices.clone();
        let selected_ids = selected_ids.clone();
        let on_selection_change = on_selection_change.clone();
        let on_selection_ids_change = on_selection_ids_change.clone();
        let row_key = row_key.clone();
        let theme = theme.clone();
        let pad = *pad;

        return uniform_list(
            ElementId::from((table_id.clone(), "uniform-body")),
            rows.len(),
            move |visible_range, window, cx| {
                visible_range
                    .filter_map(|row_idx| {
                        let row_data = rows.get(row_idx)?;
                        Some(build_single_row(
                            row_idx,
                            row_data,
                            &rows,
                            &columns,
                            &table_name,
                            selection_mode,
                            focused_index,
                            focused_id,
                            &selected_indices,
                            &selected_ids,
                            on_selection_change.as_ref(),
                            on_selection_ids_change.as_ref(),
                            row_key.as_ref(),
                            alternating_rows,
                            &theme,
                            &pad,
                            window,
                            cx,
                        ))
                    })
                    .collect::<Vec<_>>()
            },
        )
        .flex_1()
        .w_full()
        .track_scroll(&scroll_handle)
        .into_any_element();
    }

    let mut body = div()
        .id((table_id.clone(), "body"))
        .flex_1()
        .overflow_y_scroll()
        .flex()
        .flex_col();
    if let Some(height) = virtual_spacer_height(virtual_row_height, virtual_window.before_count()) {
        body = body.child(div().h(height).flex_shrink_0());
    }
    for (row_idx, row_data) in rows
        .iter()
        .enumerate()
        .skip(virtual_window.start)
        .take(virtual_window.len())
    {
        let row_el = build_single_row(
            row_idx,
            row_data,
            rows,
            columns,
            &table_name,
            selection_mode,
            focused_index,
            focused_id,
            selected_indices,
            selected_ids,
            on_selection_change.as_ref(),
            on_selection_ids_change.as_ref(),
            row_key.as_ref(),
            alternating_rows,
            theme,
            pad,
            window,
            cx,
        );
        body = body.child(row_el);
    }
    if let Some(height) = virtual_spacer_height(virtual_row_height, virtual_window.after_count()) {
        body = body.child(div().h(height).flex_shrink_0());
    }
    body.into_any_element()
}

/// Footer section (aggregate row); `None` when footers are hidden.
pub(super) fn build_footer_row<T: 'static>(
    columns: &[Column<T>],
    theme: &TableTheme,
    pad: &TablePaddings,
    window: &mut Window,
    cx: &mut App,
) -> Div {
    let mut footer_row = div()
        .flex()
        .w_full()
        .bg(theme.footer_bg)
        .border_t_1()
        .border_color(theme.header_border);

    for column in columns {
        let mut footer_cell = div()
            .px(pad.cell_padding_x)
            .py(pad.cell_padding_y)
            .text_xs()
            .text_color(theme.footer_text)
            .flex()
            .items_center();

        if let Some(width) = column.width {
            footer_cell = footer_cell.w(width).flex_shrink_0();
        } else {
            footer_cell = footer_cell.flex_1();
        }

        if let Some(ref render) = column.footer_render {
            footer_cell = footer_cell.child(render(window, cx));
        }

        footer_row = footer_row.child(footer_cell);
    }
    footer_row
}

/// Pagination bar; `None` when pagination is disabled.
pub(super) fn build_pagination_bar(
    pagination: &PaginationState,
    on_page_change: Option<&Rc<Box<dyn Fn(&usize, &mut Window, &mut App) + 'static>>>,
    theme: &TableTheme,
    pad: &TablePaddings,
    _window: &mut Window,
    _cx: &mut App,
) -> Div {
    let total_pages = pagination.total_pages();
    let current_page = pagination.current_page;

    let mut pagination_bar = div()
        .flex()
        .items_center()
        .justify_between()
        .px(pad.cell_padding_x)
        .py(pad.cell_padding_y)
        .bg(theme.header_bg)
        .border_t_1()
        .border_color(theme.header_border);

    // Page info
    let (start_item, end_item) = pagination.page_range();
    pagination_bar = pagination_bar.child(div().text_xs().text_color(theme.pagination_text).child(
        format!(
            "Showing {} to {} of {} items",
            start_item, end_item, pagination.total_items
        ),
    ));

    // Controls
    let mut controls = div().flex().items_center().gap_2();

    // Prev button
    let mut prev_btn = div()
        .px(pad.compact_padding_x)
        .py(pad.compact_padding_y)
        .text_xs()
        .rounded(pad.control_radius)
        .border_1()
        .border_color(theme.header_border)
        .text_color(theme.pagination_text);

    if current_page > 0 {
        prev_btn = prev_btn
            .cursor_pointer()
            .hover(|s| s.bg(theme.row_hover_bg));
        if let Some(handler) = on_page_change {
            let handler = handler.clone();
            let prev_page = current_page - 1;
            prev_btn = prev_btn.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                handler(&prev_page, window, cx);
            });
        }
    } else {
        prev_btn = prev_btn.opacity(0.5);
    }
    controls = controls.child(prev_btn.child("Previous"));

    // Page numbers
    controls = controls.child(
        div()
            .text_xs()
            .text_color(theme.pagination_text)
            .child(format!("Page {} of {}", current_page + 1, total_pages)),
    );

    // Next button
    let mut next_btn = div()
        .px(pad.compact_padding_x)
        .py(pad.compact_padding_y)
        .text_xs()
        .rounded(pad.control_radius)
        .border_1()
        .border_color(theme.header_border)
        .text_color(theme.pagination_text);

    if current_page + 1 < total_pages {
        next_btn = next_btn
            .cursor_pointer()
            .hover(|s| s.bg(theme.row_hover_bg));
        if let Some(handler) = on_page_change {
            let handler = handler.clone();
            let next_page = current_page + 1;
            next_btn = next_btn.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                handler(&next_page, window, cx);
            });
        }
    } else {
        next_btn = next_btn.opacity(0.5);
    }
    controls = controls.child(next_btn.child("Next"));

    pagination_bar = pagination_bar.child(controls);
    pagination_bar
}
