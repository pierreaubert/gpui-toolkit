//! Aligned natural-width GFM tables powered by `gpui-pretext` character metrics.

use super::{MarkdownTheme, indexed_md_id, indexed_md_id2};
use super::inline::{InlineLinkHandlers, InlineRuns, InlineRunsView};
use super::parser::{MdColumnAlign, MdTable};
use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, apply_native_accessibility,
};
use gpui::prelude::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled};
use gpui::{App, ElementId, FontWeight, Rgba, SharedString, Stateful, div, px};
use gpui_pretext::{EngineProfile, PrepareOptions, TextMeasure, layout, prepare};
use rustc_hash::{FxHashMap, FxHasher};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};

const MAX_PRETEXT_HEIGHT_CACHE_ENTRIES: usize = 512;
const MAX_PRETEXT_MEASURE_CACHE_ENTRIES: usize = 512;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TextBlockHeightKey {
    text_hash: u64,
    text_len: usize,
    font_px_bits: u32,
    line_height_bits: u32,
    max_width_bits: u32,
}

#[derive(Default)]
struct PretextHeightCache {
    entries: FxHashMap<TextBlockHeightKey, f32>,
    order: VecDeque<TextBlockHeightKey>,
    #[cfg(test)]
    misses: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct InlineMeasureKey {
    text_hash: u64,
    text_len: usize,
    font_px_bits: u64,
}

#[derive(Default)]
struct PretextMeasureCache {
    entries: FxHashMap<InlineMeasureKey, f64>,
    order: VecDeque<InlineMeasureKey>,
}

thread_local! {
    static PRETEXT_HEIGHT_CACHE: RefCell<PretextHeightCache> =
        RefCell::new(PretextHeightCache::default());
    static PRETEXT_MEASURE_CACHE: RefCell<PretextMeasureCache> =
        RefCell::new(PretextMeasureCache::default());
}

/// Minimum column width in logical pixels.
pub const MIN_TABLE_COL_WIDTH: f32 = 80.0;
/// Maximum column width in logical pixels before wrapping within the column.
pub const MAX_TABLE_COL_WIDTH: f32 = 420.0;

/// Lightweight deterministic character-width metric implementing [`gpui_pretext::TextMeasure`]
/// for natural table column sizing and virtualized block height estimation.
#[derive(Debug, Clone, Copy)]
pub struct MarkdownTextMeasure {
    /// Base font size in pixels.
    pub font_px: f64,
}

impl Default for MarkdownTextMeasure {
    fn default() -> Self {
        Self { font_px: 14.0 }
    }
}

impl TextMeasure for MarkdownTextMeasure {
    fn measure_width(&self, text: &str) -> f64 {
        let mut width = 0.0_f64;
        for ch in text.chars() {
            let factor = if ch.is_ascii_whitespace() {
                0.32
            } else if ch.is_ascii_uppercase() {
                0.66
            } else if ch.is_ascii_digit() {
                0.60
            } else if ch.is_ascii() {
                0.56
            } else if is_wide_unicode(ch) {
                1.05
            } else {
                0.68
            };
            width += self.font_px * factor;
        }
        width
    }
}

fn is_wide_unicode(ch: char) -> bool {
    let cp = ch as u32;
    (0x1100..=0x115F).contains(&cp)
        || (0x2E80..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7A3).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFE10..=0xFE6F).contains(&cp)
        || (0xFF01..=0xFF60).contains(&cp)
        || (0x1F300..=0x1FAFF).contains(&cp)
}

/// Estimate wrapped height of `text` within `max_width_px` using `gpui_pretext`.
pub fn estimate_text_block_height(text: &str, font_px: f32, line_height_px: f32, max_width_px: f32) -> f32 {
    if text.trim().is_empty() {
        return line_height_px;
    }
    let clamped_width = max_width_px.max(120.0);
    let mut hasher = FxHasher::default();
    text.hash(&mut hasher);
    let key = TextBlockHeightKey {
        text_hash: hasher.finish(),
        text_len: text.len(),
        font_px_bits: font_px.to_bits(),
        line_height_bits: line_height_px.to_bits(),
        max_width_bits: clamped_width.to_bits(),
    };
    PRETEXT_HEIGHT_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(&cached) = cache.entries.get(&key) {
            return cached;
        }
        #[cfg(test)]
        let () = { cache.misses += 1 };
        let measure = MarkdownTextMeasure {
            font_px: f64::from(font_px),
        };
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();
        let prepared = prepare(text, &measure, &profile, &options);
        let res = layout(
            &prepared,
            f64::from(clamped_width),
            f64::from(line_height_px),
            &profile,
        );
        let height = (res.height as f32).max(line_height_px);
        while cache.entries.len() >= MAX_PRETEXT_HEIGHT_CACHE_ENTRIES {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        cache.order.push_back(key);
        cache.entries.insert(key, height);
        height
    })
}

fn measure_inline_runs_px(runs: &InlineRuns, measure: &MarkdownTextMeasure, bold_boost: f64) -> f64 {
    if runs.is_empty() {
        return 0.0;
    }
    let text = runs.as_str();
    let mut hasher = FxHasher::default();
    text.hash(&mut hasher);
    let key = InlineMeasureKey {
        text_hash: hasher.finish(),
        text_len: text.len(),
        font_px_bits: measure.font_px.to_bits(),
    };
    let base_w = PRETEXT_MEASURE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(&cached) = cache.entries.get(&key) {
            return cached;
        }
        let profile = EngineProfile::default();
        let options = PrepareOptions::default();
        let prepared = prepare(text, measure, &profile, &options);
        // Measure unconstrained single-line width via wide line budget, adding code-pill bonus.
        let single = layout(&prepared, 100_000.0, measure.font_px * 1.4, &profile);
        let computed = if single.line_count <= 1 {
            measure.measure_width(text)
        } else {
            text.lines()
                .map(|l| measure.measure_width(l))
                .fold(0.0_f64, f64::max)
        };
        while cache.entries.len() >= MAX_PRETEXT_MEASURE_CACHE_ENTRIES {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        cache.order.push_back(key);
        cache.entries.insert(key, computed);
        computed
    });
    let code_spans_bonus: f64 = runs
        .spans
        .iter()
        .filter(|(_, s)| s.code || s.kbd)
        .map(|(r, _)| (r.len() as f64) * measure.font_px * 0.08 + 8.0)
        .sum();
    (base_w + code_spans_bonus) * bold_boost
}

/// Compute natural per-column widths in `[80px, 420px]` from header and body cell runs.
pub fn compute_natural_column_widths(
    headers: &[InlineRuns],
    rows: &[Vec<InlineRuns>],
) -> Vec<f32> {
    let col_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return Vec::new();
    }

    let measure = MarkdownTextMeasure::default();
    let cell_padding_px = 26.0_f64;
    let mut widths = vec![MIN_TABLE_COL_WIDTH; col_count];

    for (c, width_slot) in widths.iter_mut().enumerate() {
        let mut max_w = 0.0_f64;
        if let Some(h_cell) = headers.get(c) {
            max_w = max_w.max(measure_inline_runs_px(h_cell, &measure, 1.08) + cell_padding_px);
        }
        for row in rows {
            if let Some(cell) = row.get(c) {
                max_w = max_w.max(measure_inline_runs_px(cell, &measure, 1.0) + cell_padding_px);
            }
        }
        *width_slot = (max_w as f32).clamp(MIN_TABLE_COL_WIDTH, MAX_TABLE_COL_WIDTH);
    }

    widths
}

/// Render an aligned, natural-width GFM table with styled header, zebra rows, crisp borders,
/// and horizontal scroll containment.
#[allow(clippy::too_many_arguments)]
pub fn render_gfm_table(
    id: ElementId,
    table: &MdTable,
    theme: &MarkdownTheme,
    header_bg: Rgba,
    zebra_bg: Rgba,
    border_color: Rgba,
    link_handlers: &InlineLinkHandlers,
    cx: &mut App,
) -> Stateful<gpui::Div> {
    let columns = table
        .column_widths
        .len()
        .max(table.headers.len())
        .max(table.rows.iter().map(Vec::len).max().unwrap_or(0));

    let table_label: SharedString = format!("Markdown table ({columns} columns)").into();
    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: table_label.clone(),
        props: AriaProps::with_role(AriaRole::Table),
    });

    let total_width: f32 = (0..columns)
        .map(|c| {
            table
                .column_widths
                .get(c)
                .copied()
                .unwrap_or(MIN_TABLE_COL_WIDTH)
        })
        .sum();

    let mut grid = div()
        .flex()
        .flex_col()
        .w(px(total_width.max(MIN_TABLE_COL_WIDTH)))
        .rounded(px(6.0))
        .border_1()
        .border_color(border_color)
        .overflow_hidden();

    // Header row
    if !table.headers.is_empty() {
        let head_row_id = ElementId::from((id.clone(), "thead-row"));
        let mut head_row = apply_native_accessibility(
            div()
                .id(head_row_id)
                .flex()
                .flex_row()
                .bg(header_bg)
                .border_b_1()
                .border_color(border_color)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.heading),
            "Header row",
            &AriaProps::with_role(AriaRole::Row),
        );

        for col in 0..columns {
            let col_w = table
                .column_widths
                .get(col)
                .copied()
                .unwrap_or(MIN_TABLE_COL_WIDTH);
            let align = table
                .alignments
                .get(col)
                .copied()
                .unwrap_or(MdColumnAlign::None);
            let cell_runs = table.headers.get(col).cloned().unwrap_or_default();
            let cell_id = indexed_md_id(&id, "md-th", col);
            let inline_id = indexed_md_id(&id, "md-th-in", col);

            let mut cell = div()
                .id(cell_id)
                .w(px(col_w))
                .min_w(px(col_w))
                .px_3()
                .py_2()
                .flex()
                .items_center();
            if col + 1 < columns {
                cell = cell.border_r_1().border_color(border_color);
            }
            cell = apply_cell_alignment(cell, align);
            let cell_label = cell_runs.text.clone();
            cell = apply_native_accessibility(
                cell.child(InlineRunsView::new(
                    inline_id,
                    cell_runs,
                    theme.clone(),
                    link_handlers.clone(),
                )),
                cell_label,
                &AriaProps::with_role(AriaRole::Columnheader),
            );
            head_row = head_row.child(cell);
        }

        grid = grid.child(head_row);
    }

    // Body rows with zebra striping
    let row_count = table.rows.len();
    for (r_idx, row) in table.rows.iter().enumerate() {
        let row_id = indexed_md_id(&id, "md-tr", r_idx);
        let mut tr = div()
            .id(row_id)
            .flex()
            .flex_row()
            .text_color(theme.body);
        if r_idx % 2 == 1 {
            tr = tr.bg(zebra_bg);
        }
        if r_idx + 1 < row_count {
            tr = tr.border_b_1().border_color(border_color);
        }
        tr = apply_native_accessibility(
            tr,
            format!("Row {}", r_idx + 1),
            &AriaProps::with_role(AriaRole::Row),
        );

        for col in 0..columns {
            let col_w = table
                .column_widths
                .get(col)
                .copied()
                .unwrap_or(MIN_TABLE_COL_WIDTH);
            let align = table
                .alignments
                .get(col)
                .copied()
                .unwrap_or(MdColumnAlign::None);
            let cell_runs = row.get(col).cloned().unwrap_or_default();
            let cell_id = indexed_md_id2(&id, "md-td", r_idx, col);
            let inline_id = indexed_md_id2(&id, "md-td-in", r_idx, col);

            let mut cell = div()
                .id(cell_id)
                .w(px(col_w))
                .min_w(px(col_w))
                .px_3()
                .py_1p5()
                .flex()
                .items_center();
            if col + 1 < columns {
                cell = cell.border_r_1().border_color(border_color);
            }
            cell = apply_cell_alignment(cell, align);
            let cell_label = cell_runs.text.clone();
            cell = apply_native_accessibility(
                cell.child(InlineRunsView::new(
                    inline_id,
                    cell_runs,
                    theme.clone(),
                    link_handlers.clone(),
                )),
                cell_label,
                &AriaProps::with_role(AriaRole::Cell),
            );
            tr = tr.child(cell);
        }

        grid = grid.child(tr);
    }

    let scroll_id = ElementId::from((id.clone(), "table-scroll"));
    apply_native_accessibility(
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .child(div().id(scroll_id).w_full().overflow_x_scroll().child(grid)),
        table_label,
        &AriaProps::with_role(AriaRole::Table),
    )
}

fn apply_cell_alignment(cell: Stateful<gpui::Div>, align: MdColumnAlign) -> Stateful<gpui::Div> {
    match align {
        MdColumnAlign::None | MdColumnAlign::Left => cell.justify_start().text_left(),
        MdColumnAlign::Center => cell.justify_center().text_center(),
        MdColumnAlign::Right => cell.justify_end().text_right(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretext_height_cache_avoids_recomputing() {
        let text = "A deterministic paragraph for pretext height measurement caching.";
        let before = PRETEXT_HEIGHT_CACHE.with(|c| c.borrow().misses);
        let h1 = estimate_text_block_height(text, 14.0, 21.0, 320.0);
        let after_first = PRETEXT_HEIGHT_CACHE.with(|c| c.borrow().misses);
        let h2 = estimate_text_block_height(text, 14.0, 21.0, 320.0);
        let after_second = PRETEXT_HEIGHT_CACHE.with(|c| c.borrow().misses);

        assert_eq!(after_first, before + 1);
        assert_eq!(after_second, after_first, "second call should hit cache");
        assert!((h1 - h2).abs() < f32::EPSILON);
    }
}
