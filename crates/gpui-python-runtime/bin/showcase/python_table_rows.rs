//! Retained row data for a committed Python table.

// Rust guideline compliant 2026-10-09

use gpui::SharedString;
use gpui_python_runtime::ui_ir::{TableNode, TableRow};
use serde_json::Value;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

const MAX_DISPLAY_CACHE_ROWS: usize = 512;

fn table_cell_shared_string(value: &Value) -> SharedString {
    match value {
        Value::Null => SharedString::default(),
        Value::String(text) => SharedString::from(text.clone()),
        Value::Bool(flag) => SharedString::from(if *flag { "true" } else { "false" }),
        Value::Number(number) => SharedString::from(number.to_string()),
        other => SharedString::from(other.to_string()),
    }
}

struct RowDisplayCache {
    entries: HashMap<usize, Rc<[SharedString]>>,
    order: VecDeque<usize>,
    capacity: usize,
}

impl RowDisplayCache {
    fn new(capacity: usize) -> Self {
        Self {
            entries: HashMap::new(),
            order: VecDeque::new(),
            capacity: capacity.max(1),
        }
    }

    fn get_or_format(&mut self, index: usize, cells: &[Value]) -> Rc<[SharedString]> {
        if let Some(existing) = self.entries.get(&index) {
            return Rc::clone(existing);
        }
        while self.entries.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.entries.remove(&oldest);
        }
        let formatted: Rc<[SharedString]> = cells
            .iter()
            .map(table_cell_shared_string)
            .collect::<Vec<_>>()
            .into();
        self.order.push_back(index);
        self.entries.insert(index, Rc::clone(&formatted));
        formatted
    }
}

enum Rows {
    Legacy {
        offset: usize,
        rows: Vec<Rc<[SharedString]>>,
    },
    Typed {
        rows: Vec<TableRow>,
        display_cache: RefCell<RowDisplayCache>,
    },
}

pub(super) struct TableRows {
    rows: Rows,
    selected_row: Option<String>,
    selected_index: Option<usize>,
}

impl TableRows {
    pub(super) fn new(node: &TableNode, offset: usize, count: usize) -> Self {
        let rows = if node.typed_rows.is_empty() {
            Rows::Legacy {
                offset,
                rows: node
                    .rows
                    .iter()
                    .skip(offset)
                    .take(count)
                    .map(|cells| {
                        cells
                            .iter()
                            .cloned()
                            .map(SharedString::from)
                            .collect::<Vec<_>>()
                            .into()
                    })
                    .collect(),
            }
        } else {
            Rows::Typed {
                rows: node
                    .typed_rows
                    .iter()
                    .skip(offset)
                    .take(count)
                    .cloned()
                    .collect(),
                display_cache: RefCell::new(RowDisplayCache::new(MAX_DISPLAY_CACHE_ROWS)),
            }
        };
        let mut result = Self {
            rows,
            selected_row: node.selected_row.clone(),
            selected_index: None,
        };
        result.selected_index = result.selected_row.as_deref().and_then(|selected| {
            (0..result.len()).position(|index| result.id(index).as_deref() == Some(selected))
        });
        result
    }

    pub(super) fn len(&self) -> usize {
        match &self.rows {
            Rows::Legacy { rows, .. } => rows.len(),
            Rows::Typed { rows, .. } => rows.len(),
        }
    }

    pub(super) fn selected_index(&self) -> Option<usize> {
        self.selected_index
    }

    pub(super) fn id(&self, index: usize) -> Option<Cow<'_, str>> {
        match &self.rows {
            Rows::Legacy { offset, rows } => rows
                .get(index)
                .map(|_| Cow::Owned(format!("row-{}", offset + index))),
            Rows::Typed { rows, .. } => rows.get(index).map(|row| Cow::Borrowed(row.id.as_str())),
        }
    }

    /// Return the visible display text as `SharedString` slices without
    /// cloning raw JSON `Value` arrays on every rendered frame.
    pub(super) fn display_row(
        &self,
        index: usize,
    ) -> Option<(Cow<'_, str>, Rc<[SharedString]>, bool)> {
        match &self.rows {
            Rows::Legacy { offset, rows } => rows.get(index).map(|cells| {
                (
                    Cow::Owned(format!("row-{}", offset + index)),
                    Rc::clone(cells),
                    false,
                )
            }),
            Rows::Typed {
                rows,
                display_cache,
            } => rows.get(index).map(|row| {
                let display = display_cache.borrow_mut().get_or_format(index, &row.cells);
                (
                    Cow::Borrowed(row.id.as_str()),
                    display,
                    self.selected_row.as_deref() == Some(row.id.as_str()),
                )
            }),
        }
    }

    pub(super) fn row(&self, index: usize) -> Option<(String, Vec<Value>, bool)> {
        match &self.rows {
            Rows::Legacy { offset, rows } => rows.get(index).map(|cells| {
                (
                    format!("row-{}", offset + index),
                    cells
                        .iter()
                        .map(|cell| Value::String(cell.as_ref().to_owned()))
                        .collect(),
                    false,
                )
            }),
            Rows::Typed { rows, .. } => rows.get(index).map(|row| {
                (
                    row.id.clone(),
                    row.cells.clone(),
                    self.selected_row.as_deref() == Some(row.id.as_str()),
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TableRows;
    use gpui_python_runtime::ui_ir::TableNode;
    use serde_json::json;

    #[::core::prelude::v1::test]
    fn typed_rows_preserve_visible_values_and_selection() {
        let node: TableNode = serde_json::from_value(json!({
            "typed_rows": [
                {"id": "a", "cells": ["first"]},
                {"id": "b", "cells": [12, {"status": "ready"}]},
                {"id": "b", "cells": ["duplicate"]}
            ],
            "selected_row": "b"
        }))
        .unwrap();
        let rows = TableRows::new(&node, 1, 2);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows.selected_index(), Some(0));
        assert_eq!(
            rows.row(0),
            Some((
                "b".into(),
                vec![json!(12), json!({"status": "ready"})],
                true
            ))
        );
        assert_eq!(
            rows.row(1),
            Some(("b".into(), vec![json!("duplicate")], true))
        );
        assert_eq!(rows.id(2), None);
    }

    #[::core::prelude::v1::test]
    fn legacy_rows_keep_absolute_ids_and_keyboard_selection() {
        let node: TableNode = serde_json::from_value(json!({
            "rows": [["zero"], ["one"], ["two"]],
            "selected_row": "row-2"
        }))
        .unwrap();
        let rows = TableRows::new(&node, 1, 2);
        assert_eq!(rows.selected_index(), Some(1));
        assert_eq!(
            rows.row(0),
            Some(("row-1".into(), vec![json!("one")], false))
        );
        assert_eq!(rows.id(1).as_deref(), Some("row-2"));
        assert_eq!(TableRows::new(&node, 10, 2).len(), 0);
    }

    #[::core::prelude::v1::test]
    fn display_row_caches_shared_strings_without_cloning_values() {
        let node: TableNode = serde_json::from_value(json!({
            "typed_rows": [
                {"id": "a", "cells": ["first", 42, true, null]},
                {"id": "b", "cells": ["second", 99, false, "ok"]}
            ],
            "selected_row": "b"
        }))
        .unwrap();
        let rows = TableRows::new(&node, 0, 2);
        let (id0, cells0_first, sel0) = rows.display_row(0).unwrap();
        let (_, cells0_second, _) = rows.display_row(0).unwrap();
        assert_eq!(id0.as_ref(), "a");
        assert!(!sel0);
        assert!(std::rc::Rc::ptr_eq(&cells0_first, &cells0_second));
        let rendered = cells0_first
            .iter()
            .map(AsRef::as_ref)
            .collect::<Vec<&str>>();
        assert_eq!(rendered, ["first", "42", "true", ""]);

        let (id1, cells1, sel1) = rows.display_row(1).unwrap();
        assert_eq!(id1.as_ref(), "b");
        assert!(sel1);
        assert_eq!(cells1[2].as_ref(), "false");
    }
}
