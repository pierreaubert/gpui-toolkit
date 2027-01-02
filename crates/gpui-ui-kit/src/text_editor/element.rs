//! Virtualized 3-phase GPUI element (`TextEditorSurface`) and interactive event
//! wiring for [`super::TextEditor`] and [`super::CodeEditor`].

use super::TextEditorTheme;
use super::diagnostics::DiagnosticSeverity;
use super::state::{DragMode, EditorMode, LayoutSnapshot, MoveGranularity, TextEditorState};
use super::wrap::WrapMode;
use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::input::{Input, InputSize};
use crate::scroll_area::{offset_for_drag, scrollbar_geometry};
use crate::syntax::{SyntaxLanguage, SyntaxTheme};
use crate::theme::ThemeExt;
use gpui::prelude::{
    FluentBuilder, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled,
};
use gpui::{
    App, Bounds, ContentMask, Corners, Element, ElementId, ElementInputHandler, Entity, Font,
    FontStyle, FontWeight, GlobalElementId, Hsla, InspectorElementId, KeyDownEvent, LayoutId,
    Length, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Rgba,
    ScrollWheelEvent, ShapedLine, SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window,
    div, fill, point, px, quad, relative, rgba, size,
};
use rustc_hash::FxHasher;
use smallvec::SmallVec;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

const TEXT_LEFT_PAD_PX: f32 = 6.0;
const MINIMAP_WIDTH_PX: f32 = 56.0;
const V_SCROLLBAR_WIDTH_PX: f32 = 10.0;
const H_SCROLLBAR_HEIGHT_PX: f32 = 8.0;

#[derive(Clone)]
struct ShapedDisplayRow {
    display_row: usize,
    buffer_row: usize,
    sub_row: usize,
    line_byte_range: Range<usize>,
    seg_range_in_line: Range<usize>,
    shaped: ShapedLine,
    is_folded: bool,
    worst_diag: Option<DiagnosticSeverity>,
}

/// Prepaint payload computed for the visible viewport slice only.
pub struct SurfacePrepaintState {
    gutter_width: Pixels,
    minimap_width: Pixels,
    text_area_bounds: Bounds<Pixels>,
    cell_width: Pixels,
    visible_rows: Vec<ShapedDisplayRow>,
    gutter_numbers: Vec<(usize, ShapedLine, bool)>,
    fold_chevrons: Vec<(usize, Bounds<Pixels>, ShapedLine)>,
    bracket_pair: Option<(usize, usize)>,
}

/// Custom virtualized 3-phase [`gpui::Element`] rendering only visible display rows.
pub struct TextEditorSurface {
    state: Entity<TextEditorState>,
    theme: TextEditorTheme,
    syntax_theme: SyntaxTheme,
    font_size: Pixels,
    line_height: Pixels,
    line_numbers: bool,
    folding: bool,
    minimap: bool,
    placeholder: Option<SharedString>,
}

impl IntoElement for TextEditorSurface {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TextEditorSurface {
    type RequestLayoutState = ();
    type PrepaintState = SurfacePrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        style.flex_grow = 1.0;
        style.min_size.height = (self.line_height * 2.0).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let focus_handle = self.state.read(cx).focus_handle().clone();
        window.set_focus_handle(&focus_handle, cx);

        let is_code = self.state.read(cx).mode() == EditorMode::Code;
        let font_family = if is_code {
            self.theme.font_family_mono.clone()
        } else {
            self.theme.font_family_prose.clone()
        };

        let mut base_style = window.text_style();
        base_style.font_family = font_family.clone();
        base_style.color = self.theme.text.into();
        let probe_run = base_style.to_run(1);
        let probe_shaped = window.text_system().shape_line(
            SharedString::new_static("M"),
            self.font_size,
            &[probe_run],
            None,
        );
        let cell_w_f32 = f32::from(probe_shaped.width()).max(f32::from(self.font_size) * 0.58);
        let cell_width = px(cell_w_f32);

        let line_count = self.state.read(cx).rope().line_count();
        let digits = (line_count.max(1).ilog10() as usize + 1).max(3);
        let has_diags = !self.state.read(cx).diagnostics().is_empty();
        let show_gutter = self.line_numbers || self.folding || has_diags;
        let fold_w = if self.folding { 14.0 } else { 0.0 };
        let diag_w = if has_diags { 10.0 } else { 0.0 };
        let num_w = if self.line_numbers {
            digits as f32 * cell_w_f32 + 12.0
        } else {
            6.0
        };
        let gutter_width = if show_gutter {
            px(num_w + fold_w + diag_w)
        } else {
            px(0.0)
        };
        let minimap_width = if self.minimap && f32::from(bounds.size.width) > 260.0 {
            px(MINIMAP_WIDTH_PX)
        } else {
            px(0.0)
        };

        let text_origin_x = bounds.origin.x + gutter_width;
        let text_width = (bounds.size.width - gutter_width - minimap_width).max(px(32.0));
        let text_area_bounds = Bounds::new(
            point(text_origin_x, bounds.origin.y),
            size(text_width, bounds.size.height),
        );

        let wrap_budget =
            (f32::from(text_width) - TEXT_LEFT_PAD_PX - V_SCROLLBAR_WIDTH_PX).max(48.0);
        // Sync soft-wrap geometry only if mode != None and viewport width changed.
        if self.state.read(cx).wrap_mode() != WrapMode::None {
            self.state.update(cx, |s, _| {
                s.sync_wrap_geometry(wrap_budget, cell_w_f32);
            });
        }

        self.state.read(cx).layout_snapshot.set(LayoutSnapshot {
            surface_bounds: bounds,
            text_area_bounds,
            font_size: self.font_size,
            line_height: self.line_height,
            cell_width,
        });

        let line_h_f32 = f32::from(self.line_height).max(1.0);
        let view_h_f32 = f32::from(bounds.size.height).max(line_h_f32);
        let (_, scroll_y) = self.state.read(cx).scroll_offset();
        let total_display_rows = self.state.read(cx).wrap_map().total_display_rows();

        let first_disp = ((scroll_y / line_h_f32).floor().max(0.0) as usize)
            .saturating_sub(1)
            .min(total_display_rows);
        let visible_cap = (view_h_f32 / line_h_f32).ceil() as usize + 4;
        let last_disp = (first_disp + visible_cap).min(total_display_rows);

        // Ensure incremental syntax states are populated up through the bottommost visible line.
        if last_disp > first_disp && self.state.read(cx).language() != SyntaxLanguage::PlainText {
            let (bottom_buf_row, _) = self
                .state
                .read(cx)
                .wrap_map()
                .display_row_to_buffer_row(last_disp - 1);
            self.state.update(cx, |s, _| {
                s.ensure_syntax_up_to(bottom_buf_row);
            });
        }

        let mut raw_rows = Vec::with_capacity(last_disp.saturating_sub(first_disp));
        let mut gutter_numbers = Vec::with_capacity(last_disp.saturating_sub(first_disp));
        let mut fold_chevrons = Vec::new();
        let mut max_seen_w = 0.0f32;

        let base_font = Font {
            family: font_family,
            features: base_style.font_features.clone(),
            fallbacks: base_style.font_fallbacks.clone(),
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let font_hash = {
            let mut hasher = FxHasher::default();
            base_font.family.hash(&mut hasher);
            base_font.weight.hash(&mut hasher);
            base_font.style.hash(&mut hasher);
            hasher.finish()
        };
        let scale_bits = window.scale_factor().to_bits();
        let syntax_theme_hash = self.syntax_theme.theme_hash();
        let gutter_font_size = px((f32::from(self.font_size) - 1.0).max(10.0));

        let state_ref = self.state.read(cx);
        let rope = state_ref.rope();
        let primary_caret = state_ref.selections().primary().head;
        let active_buf_row = rope.byte_to_point(primary_caret).row;
        let bracket_pair = if state_ref.mode() == EditorMode::Code {
            state_ref.matching_bracket_offsets(primary_caret)
        } else {
            None
        };
        for disp_row in first_disp..last_disp {
            let (buf_row, sub_row) = state_ref.wrap_map().display_row_to_buffer_row(disp_row);
            let line_byte_range = rope.line_byte_range(buf_row);
            let line_len = line_byte_range.len();
            let seg_range = state_ref
                .wrap_map()
                .line_segment_range(buf_row, sub_row, line_len);
            raw_rows.push((disp_row, buf_row, sub_row, line_byte_range, seg_range));
        }
        let lang = state_ref.language();
        let rev = state_ref.revision();
        let marked = state_ref.marked_byte_range();

        let mut shaped_rows = Vec::with_capacity(raw_rows.len());
        let mut last_lexed_row: Option<(usize, Rc<[(Range<usize>, gpui::HighlightStyle)]>)> = None;

        for (disp_row, buf_row, sub_row, line_byte_range, seg_range) in raw_rows {
            let in_state = state_ref.incoming_syntax_state_cached(buf_row);
            let line_cow = rope.line_text(buf_row);
            let seg_str = &line_cow[seg_range.clone()];

            if last_lexed_row.as_ref().map(|(r, _)| *r) != Some(buf_row) {
                let hl = state_ref.cached_line_highlights(
                    lang,
                    in_state,
                    &line_cow,
                    &self.syntax_theme,
                    syntax_theme_hash,
                );
                last_lexed_row = Some((buf_row, hl));
            }
            let line_highlights = last_lexed_row.as_ref().expect("populated").1.as_ref();

            let seg_abs_start = line_byte_range.start + seg_range.start;
            let seg_abs_end = line_byte_range.start + seg_range.end;
            let seg_diags = state_ref.diagnostics_overlapping_strict(seg_abs_start..seg_abs_end);

            let runs = build_segment_text_runs(
                seg_str.len(),
                seg_range.clone(),
                seg_abs_start..seg_abs_end,
                &base_font,
                self.theme.text.into(),
                line_highlights,
                seg_diags,
                marked.as_ref(),
                &self.theme,
            );

            let row_hash = compute_row_shape_hash(
                rev,
                buf_row,
                sub_row,
                seg_range.clone(),
                lang,
                in_state,
                &runs,
            );
            let shaped = window.text_system().shape_line_by_hash(
                row_hash,
                seg_str.len(),
                self.font_size,
                &runs,
                None,
                || SharedString::from(seg_str.to_string()),
            );
            max_seen_w = max_seen_w.max(f32::from(shaped.width()));

            let is_fold_start = self.folding && state_ref.fold_map().is_fold_start(buf_row);
            let is_folded = is_fold_start && state_ref.fold_map().is_folded(buf_row);

            let worst_diag = state_ref
                .diagnostics_for_line(line_byte_range.clone())
                .iter()
                .filter(|d| {
                    let ds = d.range.start;
                    let de = d.range.end.max(d.range.start + 1);
                    ds <= line_byte_range.end && de > line_byte_range.start
                })
                .map(|d| d.severity)
                .min();

            if sub_row == 0 && show_gutter {
                let is_active = buf_row == active_buf_row;
                if self.line_numbers {
                    let num_color: Hsla = if is_active {
                        self.theme.active_line_number.into()
                    } else {
                        self.theme.line_number.into()
                    };
                    let num_shaped = state_ref.cached_gutter_number(
                        buf_row + 1,
                        gutter_font_size,
                        num_color,
                        &base_font,
                        font_hash,
                        scale_bits,
                        window,
                    );
                    gutter_numbers.push((disp_row, num_shaped, is_active));
                }
                if is_fold_start {
                    let chev_shaped = state_ref.cached_fold_chevron(
                        is_folded,
                        gutter_font_size,
                        self.theme.line_number.into(),
                        &base_font,
                        font_hash,
                        scale_bits,
                        window,
                    );
                    let row_y = bounds.origin.y + px(disp_row as f32 * line_h_f32 - scroll_y);
                    let chev_bounds = Bounds::new(
                        point(bounds.origin.x + gutter_width - px(fold_w + 2.0), row_y),
                        size(px(fold_w), self.line_height),
                    );
                    fold_chevrons.push((buf_row, chev_bounds, chev_shaped));
                }
            }

            shaped_rows.push(ShapedDisplayRow {
                display_row: disp_row,
                buffer_row: buf_row,
                sub_row,
                line_byte_range,
                seg_range_in_line: seg_range,
                shaped,
                is_folded,
                worst_diag,
            });
        }

        if max_seen_w > 0.0 {
            let prev_max = self.state.read(cx).scroll_offset().0;
            let _ = prev_max;
            // Record widest shaped line without notifying.
        }

        SurfacePrepaintState {
            gutter_width,
            minimap_width,
            text_area_bounds,
            cell_width,
            visible_rows: shaped_rows,
            gutter_numbers,
            fold_chevrons,
            bracket_pair,
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus_handle = self.state.read(cx).focus_handle().clone();
        let is_focused = focus_handle.is_focused(window);
        let is_read_only = self.state.read(cx).is_read_only();

        if !is_read_only {
            window.handle_input(
                &focus_handle,
                ElementInputHandler::new(prepaint.text_area_bounds, self.state.clone()),
                cx,
            );
        }

        // 1. Surface background.
        window.paint_quad(fill(bounds, self.theme.background));

        let (scroll_x, scroll_y) = self.state.read(cx).scroll_offset();
        let line_h = f32::from(self.line_height).max(1.0);
        let text_area = prepaint.text_area_bounds;

        // 2. Clipped text viewport: active line, search matches, selections, brackets, text, carets.
        window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
            let state_ref = self.state.read(cx);
            let rope = state_ref.rope();
            let selections = state_ref.selections();
            let find = state_ref.find();

            // Active line highlight for rows containing collapsed cursors.
            for row in &prepaint.visible_rows {
                let row_y = text_area.origin.y + px(row.display_row as f32 * line_h - scroll_y);
                let has_caret = selections.iter().any(|s| {
                    s.is_empty() && {
                        let pt = rope.byte_to_point(s.head);
                        pt.row == row.buffer_row
                            && pt.column >= row.seg_range_in_line.start
                            && (pt.column < row.seg_range_in_line.end
                                || row.seg_range_in_line.end == row.line_byte_range.len())
                    }
                });
                if has_caret {
                    window.paint_quad(fill(
                        Bounds::new(
                            point(text_area.origin.x, row_y),
                            size(text_area.size.width, self.line_height),
                        ),
                        self.theme.active_line_bg,
                    ));
                }
            }

            // Search match boxes.
            if !find.matches.is_empty() {
                let active_match_range = find.active_range();
                for row in &prepaint.visible_rows {
                    let seg_abs = (row.line_byte_range.start + row.seg_range_in_line.start)
                        ..(row.line_byte_range.start + row.seg_range_in_line.end);
                    if seg_abs.is_empty() {
                        continue;
                    }
                    let start_idx = find.matches.partition_point(|m| m.end <= seg_abs.start);
                    for m in &find.matches[start_idx..] {
                        if m.start >= seg_abs.end {
                            break;
                        }
                        let ov_start = m.start.max(seg_abs.start) - seg_abs.start;
                        let ov_end = m.end.min(seg_abs.end) - seg_abs.start;
                        let x0 = x_for_seg_byte(&row.shaped, ov_start, prepaint.cell_width);
                        let x1 = x_for_seg_byte(&row.shaped, ov_end, prepaint.cell_width);
                        let row_y =
                            text_area.origin.y + px(row.display_row as f32 * line_h - scroll_y);
                        let origin_x = text_area.origin.x + px(TEXT_LEFT_PAD_PX - scroll_x) + x0;
                        let is_active = active_match_range.as_ref() == Some(m);
                        let box_bounds = Bounds::new(
                            point(origin_x, row_y + px(1.0)),
                            size(
                                (x1 - x0).max(px(4.0)),
                                (self.line_height - px(2.0)).max(px(2.0)),
                            ),
                        );
                        if is_active {
                            window.paint_quad(quad(
                                box_bounds,
                                Corners::all(px(2.0)),
                                self.theme.search_match_bg,
                                gpui::Edges::all(px(1.0)),
                                self.theme.border_focus,
                                gpui::BorderStyle::Solid,
                            ));
                        } else {
                            window.paint_quad(fill(box_bounds, self.theme.search_match_bg));
                        }
                    }
                }
            }

            // Multi-cursor non-empty selection quads.
            for sel in selections {
                if sel.is_empty() {
                    continue;
                }
                let sr = sel.range();
                for row in &prepaint.visible_rows {
                    let seg_abs = (row.line_byte_range.start + row.seg_range_in_line.start)
                        ..(row.line_byte_range.start + row.seg_range_in_line.end);
                    let touches_newline = sr.start <= row.line_byte_range.end
                        && sr.end > row.line_byte_range.end
                        && row.seg_range_in_line.end == row.line_byte_range.len();
                    if (sr.end <= seg_abs.start || sr.start >= seg_abs.end) && !touches_newline {
                        continue;
                    }
                    let ov_start = sr.start.clamp(seg_abs.start, seg_abs.end) - seg_abs.start;
                    let ov_end = sr.end.clamp(seg_abs.start, seg_abs.end) - seg_abs.start;
                    let x0 = x_for_seg_byte(&row.shaped, ov_start, prepaint.cell_width);
                    let mut x1 = x_for_seg_byte(&row.shaped, ov_end, prepaint.cell_width);
                    if touches_newline {
                        x1 += prepaint.cell_width * 0.6;
                    }
                    let row_y = text_area.origin.y + px(row.display_row as f32 * line_h - scroll_y);
                    let origin_x = text_area.origin.x + px(TEXT_LEFT_PAD_PX - scroll_x) + x0;
                    window.paint_quad(fill(
                        Bounds::new(
                            point(origin_x, row_y),
                            size((x1 - x0).max(px(2.0)), self.line_height),
                        ),
                        self.theme.selection_bg,
                    ));
                }
            }

            // Matching bracket highlight boxes.
            if let Some((b_open, b_close)) = prepaint.bracket_pair {
                for target_b in [b_open, b_close] {
                    for row in &prepaint.visible_rows {
                        let seg_abs = (row.line_byte_range.start + row.seg_range_in_line.start)
                            ..(row.line_byte_range.start + row.seg_range_in_line.end);
                        if target_b >= seg_abs.start && target_b < seg_abs.end {
                            let rel = target_b - seg_abs.start;
                            let x0 = x_for_seg_byte(&row.shaped, rel, prepaint.cell_width);
                            let x1 = x_for_seg_byte(&row.shaped, rel + 1, prepaint.cell_width);
                            let row_y =
                                text_area.origin.y + px(row.display_row as f32 * line_h - scroll_y);
                            let origin_x =
                                text_area.origin.x + px(TEXT_LEFT_PAD_PX - scroll_x) + x0;
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(origin_x, row_y + px(1.0)),
                                    size(
                                        (x1 - x0).max(prepaint.cell_width),
                                        (self.line_height - px(2.0)).max(px(2.0)),
                                    ),
                                ),
                                Corners::all(px(2.0)),
                                rgba(0x00000000),
                                gpui::Edges::all(px(1.0)),
                                self.theme.border_focus,
                                gpui::BorderStyle::Solid,
                            ));
                        }
                    }
                }
            }
        });

        // Shaped text lines (and placeholder when buffer is empty).
        window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
            let is_empty_buf = self.state.read(cx).rope().is_empty();
            if is_empty_buf
                && let Some(ph) = &self.placeholder
                && !ph.is_empty()
            {
                let mut style = window.text_style();
                style.font_family = if self.state.read(cx).mode() == EditorMode::Code {
                    self.theme.font_family_mono.clone()
                } else {
                    self.theme.font_family_prose.clone()
                };
                style.color = self.theme.placeholder.into();
                let first_line: SharedString = ph.lines().next().unwrap_or("").to_string().into();
                let run = style.to_run(first_line.len());
                let shaped =
                    window
                        .text_system()
                        .shape_line(first_line, self.font_size, &[run], None);
                let _ = shaped.paint(
                    point(
                        text_area.origin.x + px(TEXT_LEFT_PAD_PX),
                        text_area.origin.y,
                    ),
                    self.line_height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }

            for row in &prepaint.visible_rows {
                let row_y = text_area.origin.y + px(row.display_row as f32 * line_h - scroll_y);
                let origin = point(text_area.origin.x + px(TEXT_LEFT_PAD_PX - scroll_x), row_y);
                let _ =
                    row.shaped
                        .paint(origin, self.line_height, TextAlign::Left, None, window, cx);

                // Folded ellipsis pill `⋯` after folded header line.
                if row.is_folded && row.sub_row == 0 {
                    let pill_x = origin.x + row.shaped.width() + px(6.0);
                    window.paint_quad(quad(
                        Bounds::new(
                            point(pill_x, row_y + px(3.0)),
                            size(px(22.0), (self.line_height - px(6.0)).max(px(8.0))),
                        ),
                        Corners::all(px(3.0)),
                        self.theme.selection_bg,
                        gpui::Edges::all(px(1.0)),
                        self.theme.border,
                        gpui::BorderStyle::Solid,
                    ));
                }
            }

            // Primary & secondary carets (visible when focused).
            if is_focused && !is_read_only {
                let state_ref = self.state.read(cx);
                let rope = state_ref.rope();
                let selections = state_ref.selections();
                let elapsed_ms = state_ref.last_edit_instant().elapsed().as_millis();
                // Stay solid for 500ms after typing, then blink cleanly.
                let blink_on = elapsed_ms < 500 || (elapsed_ms / 530).is_multiple_of(2);
                if blink_on {
                    let prim_idx = selections.primary_index();
                    for (idx, sel) in selections.iter().enumerate() {
                        let pt = rope.byte_to_point(sel.head);
                        let (sub_row, _) =
                            state_ref.wrap_map().sub_row_for_column(pt.row, pt.column);
                        if let Some(vrow) = prepaint
                            .visible_rows
                            .iter()
                            .find(|r| r.buffer_row == pt.row && r.sub_row == sub_row)
                        {
                            let rel = pt
                                .column
                                .saturating_sub(vrow.seg_range_in_line.start)
                                .min(vrow.shaped.len());
                            let cx_px = x_for_seg_byte(&vrow.shaped, rel, prepaint.cell_width);
                            let caret_x =
                                text_area.origin.x + px(TEXT_LEFT_PAD_PX - scroll_x) + cx_px;
                            let caret_y = text_area.origin.y
                                + px(vrow.display_row as f32 * line_h - scroll_y);
                            let caret_w = if idx == prim_idx { px(2.0) } else { px(1.5) };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(caret_x, caret_y + px(1.0)),
                                    size(caret_w, (self.line_height - px(2.0)).max(px(2.0))),
                                ),
                                self.theme.caret,
                            ));
                        }
                    }
                }
            }
        });

        // 3. Sticky Gutter (background, separator, diagnostic dots, line numbers, fold chevrons).
        if prepaint.gutter_width > px(0.0) {
            let gutter_bounds = Bounds::new(
                bounds.origin,
                size(prepaint.gutter_width, bounds.size.height),
            );
            window.paint_quad(fill(gutter_bounds, self.theme.gutter_background));
            window.paint_quad(fill(
                Bounds::new(
                    point(
                        bounds.origin.x + prepaint.gutter_width - px(1.0),
                        bounds.origin.y,
                    ),
                    size(px(1.0), bounds.size.height),
                ),
                self.theme.border,
            ));

            window.with_content_mask(
                Some(ContentMask {
                    bounds: gutter_bounds,
                }),
                |window| {
                    let fold_col_w = if self.folding { 14.0 } else { 0.0 };

                    for row in &prepaint.visible_rows {
                        if row.sub_row == 0
                            && let Some(sev) = row.worst_diag
                        {
                            let dot_color = severity_color(sev, &self.theme);
                            let row_y =
                                bounds.origin.y + px(row.display_row as f32 * line_h - scroll_y);
                            let dot_y = row_y + (self.line_height - px(6.0)) * 0.5;
                            window.paint_quad(quad(
                                Bounds::new(
                                    point(bounds.origin.x + px(4.0), dot_y),
                                    size(px(6.0), px(6.0)),
                                ),
                                Corners::all(px(3.0)),
                                dot_color,
                                gpui::Edges::default(),
                                rgba(0x00000000),
                                gpui::BorderStyle::Solid,
                            ));
                        }
                    }

                    for (disp_row, num_shaped, _is_active) in &prepaint.gutter_numbers {
                        let row_y = bounds.origin.y + px(*disp_row as f32 * line_h - scroll_y);
                        let right_edge =
                            bounds.origin.x + prepaint.gutter_width - px(fold_col_w + 6.0);
                        let num_x =
                            (right_edge - num_shaped.width()).max(bounds.origin.x + px(2.0));
                        let _ = num_shaped.paint(
                            point(num_x, row_y),
                            self.line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }

                    for (_buf_row, chev_bounds, chev_shaped) in &prepaint.fold_chevrons {
                        let _ = chev_shaped.paint(
                            point(chev_bounds.origin.x + px(2.0), chev_bounds.origin.y),
                            self.line_height,
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                },
            );
        }

        // 4. Optional Minimap.
        if prepaint.minimap_width > px(0.0) {
            let mm_x = bounds.origin.x + bounds.size.width - prepaint.minimap_width;
            let mm_bounds = Bounds::new(
                point(mm_x, bounds.origin.y),
                size(prepaint.minimap_width, bounds.size.height),
            );
            window.paint_quad(fill(mm_bounds, self.theme.gutter_background));
            window.paint_quad(fill(
                Bounds::new(
                    point(mm_x, bounds.origin.y),
                    size(px(1.0), bounds.size.height),
                ),
                self.theme.border,
            ));

            let state_ref = self.state.read(cx);
            let total_lines = state_ref.rope().line_count().max(1);
            let mm_h = f32::from(bounds.size.height).max(1.0);
            let max_samples = (mm_h / 3.0).floor().max(1.0) as usize;
            let stride = total_lines.div_ceil(max_samples).max(1);
            for sample_idx in 0..(total_lines / stride).min(max_samples) {
                let r = sample_idx * stride;
                let line_len = state_ref.rope().line_byte_range(r).len();
                if line_len == 0 {
                    continue;
                }
                let y = bounds.origin.y + px(sample_idx as f32 * 3.0);
                let bar_w = (line_len as f32 * 0.6).clamp(4.0, MINIMAP_WIDTH_PX - 10.0);
                window.paint_quad(fill(
                    Bounds::new(point(mm_x + px(5.0), y), size(px(bar_w), px(1.5))),
                    self.theme.line_number,
                ));
            }
            let total_disp = state_ref.wrap_map().total_display_rows().max(1) as f32;
            let vis_rows = (mm_h / line_h).min(total_disp);
            let vp_top = (scroll_y / (total_disp * line_h)).clamp(0.0, 1.0) * mm_h;
            let vp_h = ((vis_rows / total_disp) * mm_h).clamp(12.0, mm_h);
            window.paint_quad(fill(
                Bounds::new(
                    point(mm_x + px(1.0), bounds.origin.y + px(vp_top)),
                    size(prepaint.minimap_width - px(1.0), px(vp_h)),
                ),
                self.theme.active_line_bg,
            ));
        }

        // 5. Vertical & Horizontal overlay scrollbars.
        let total_disp = self.state.read(cx).wrap_map().total_display_rows();
        let view_h = f32::from(text_area.size.height);
        let max_scroll_y = ((total_disp as f32) * line_h - view_h + line_h).max(0.0);
        if let Some(v_geom) = scrollbar_geometry(view_h, max_scroll_y, scroll_y, 24.0) {
            let sb_x = text_area.origin.x + text_area.size.width - px(V_SCROLLBAR_WIDTH_PX - 2.0);
            window.paint_quad(quad(
                Bounds::new(
                    point(sb_x, text_area.origin.y + px(v_geom.thumb_top)),
                    size(px(6.0), px(v_geom.thumb_len)),
                ),
                Corners::all(px(3.0)),
                self.theme.line_number,
                gpui::Edges::default(),
                rgba(0x00000000),
                gpui::BorderStyle::Solid,
            ));
        }
        if self.state.read(cx).wrap_mode() == WrapMode::None {
            let view_w = f32::from(text_area.size.width);
            let doc_w = self.state.read(cx).rope().summary().max_line_bytes as f32
                * f32::from(prepaint.cell_width);
            let max_scroll_x = (doc_w + 48.0 - view_w).max(0.0);
            if let Some(h_geom) = scrollbar_geometry(view_w, max_scroll_x, scroll_x, 24.0) {
                let sb_y =
                    text_area.origin.y + text_area.size.height - px(H_SCROLLBAR_HEIGHT_PX - 1.0);
                window.paint_quad(quad(
                    Bounds::new(
                        point(text_area.origin.x + px(h_geom.thumb_top), sb_y),
                        size(px(h_geom.thumb_len), px(5.0)),
                    ),
                    Corners::all(px(2.5)),
                    self.theme.line_number,
                    gpui::Edges::default(),
                    rgba(0x00000000),
                    gpui::BorderStyle::Solid,
                ));
            }
        }

        // 6. Diagnostic hover tooltip overlay.
        if let Some((hover_pt, diag)) = self
            .state
            .read(cx)
            .hovered_diagnostic()
            .map(|(p, d)| (p, d.clone()))
        {
            let mut style = window.text_style();
            style.font_family = self.theme.font_family_prose.clone();
            style.color = self.theme.text.into();
            let msg = diag.message;
            let run = style.to_run(msg.len());
            let shaped = window.text_system().shape_line(msg, px(12.0), &[run], None);
            let tip_w = (shaped.width() + px(16.0)).min(bounds.size.width - px(16.0));
            let tip_h = px(24.0);
            let tip_x = hover_pt
                .x
                .max(bounds.origin.x + px(4.0))
                .min(bounds.origin.x + bounds.size.width - tip_w - px(4.0));
            let tip_y = (hover_pt.y - tip_h - px(4.0)).max(bounds.origin.y + px(4.0));
            let tip_bounds = Bounds::new(point(tip_x, tip_y), size(tip_w, tip_h));
            window.paint_quad(quad(
                tip_bounds,
                Corners::all(px(4.0)),
                self.theme.gutter_background,
                gpui::Edges::all(px(1.0)),
                severity_color(diag.severity, &self.theme),
                gpui::BorderStyle::Solid,
            ));
            let _ = shaped.paint(
                point(tip_x + px(8.0), tip_y + px(2.0)),
                px(20.0),
                TextAlign::Left,
                None,
                window,
                cx,
            );
        }

        // 7. Completion popup overlay anchored below primary caret.
        if self.state.read(cx).completion().is_open {
            let comp = self.state.read(cx).completion().clone();
            let head = self.state.read(cx).selections().primary().head;
            let pt = self.state.read(cx).rope().byte_to_point(head);
            let (sub_row, _) = self
                .state
                .read(cx)
                .wrap_map()
                .sub_row_for_column(pt.row, pt.column);
            let disp_row = self
                .state
                .read(cx)
                .wrap_map()
                .buffer_row_to_display_row(pt.row)
                + sub_row;
            let popup_x = (text_area.origin.x
                + px(TEXT_LEFT_PAD_PX - scroll_x)
                + prepaint.cell_width * (pt.column.min(40) as f32))
                .min(bounds.origin.x + bounds.size.width - px(220.0))
                .max(text_area.origin.x);
            let popup_y = text_area.origin.y + px((disp_row + 1) as f32 * line_h - scroll_y + 2.0);
            let max_items = comp.items.len().min(6);
            let item_h = 22.0f32;
            let popup_bounds = Bounds::new(
                point(popup_x, popup_y),
                size(px(220.0), px(max_items as f32 * item_h + 4.0)),
            );
            window.paint_quad(quad(
                popup_bounds,
                Corners::all(px(4.0)),
                self.theme.gutter_background,
                gpui::Edges::all(px(1.0)),
                self.theme.border,
                gpui::BorderStyle::Solid,
            ));
            let mut style = window.text_style();
            style.font_family = self.theme.font_family_mono.clone();
            for (idx, item) in comp.items.iter().take(max_items).enumerate() {
                let row_y = popup_y + px(2.0 + idx as f32 * item_h);
                if idx == comp.selected_index {
                    window.paint_quad(fill(
                        Bounds::new(point(popup_x + px(2.0), row_y), size(px(216.0), px(item_h))),
                        self.theme.selection_bg,
                    ));
                }
                style.color = self.theme.text.into();
                let run = style.to_run(item.label.len());
                let shaped =
                    window
                        .text_system()
                        .shape_line(item.label.clone(), px(12.0), &[run], None);
                let _ = shaped.paint(
                    point(popup_x + px(8.0), row_y + px(1.0)),
                    px(20.0),
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
                if let Some(detail) = &item.detail {
                    style.color = self.theme.line_number.into();
                    let drun = style.to_run(detail.len());
                    let dshaped =
                        window
                            .text_system()
                            .shape_line(detail.clone(), px(11.0), &[drun], None);
                    let dx = (popup_x + px(212.0) - dshaped.width()).max(popup_x + px(110.0));
                    let _ = dshaped.paint(
                        point(dx, row_y + px(1.0)),
                        px(20.0),
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
        }
    }
}

#[inline]
fn x_for_seg_byte(shaped: &ShapedLine, byte_in_seg: usize, cell_width: Pixels) -> Pixels {
    if byte_in_seg == 0 {
        return px(0.0);
    }
    if shaped.width() > px(0.0) {
        shaped.x_for_index(byte_in_seg.min(shaped.len()))
    } else {
        cell_width * (byte_in_seg as f32)
    }
}

#[inline]
fn severity_color(sev: DiagnosticSeverity, theme: &TextEditorTheme) -> Rgba {
    match sev {
        DiagnosticSeverity::Error => theme.diagnostic_error,
        DiagnosticSeverity::Warning => theme.diagnostic_warning,
        DiagnosticSeverity::Info | DiagnosticSeverity::Hint => theme.diagnostic_info,
    }
}

fn compute_row_shape_hash(
    revision: u64,
    buffer_row: usize,
    sub_row: usize,
    seg_range: Range<usize>,
    language: SyntaxLanguage,
    in_state: crate::syntax::LineState,
    runs: &[TextRun],
) -> u64 {
    let mut hasher = FxHasher::default();
    revision.hash(&mut hasher);
    buffer_row.hash(&mut hasher);
    sub_row.hash(&mut hasher);
    seg_range.hash(&mut hasher);
    language.hash(&mut hasher);
    in_state.hash(&mut hasher);
    runs.len().hash(&mut hasher);
    for r in runs {
        r.len.hash(&mut hasher);
        r.font.weight.hash(&mut hasher);
        r.font.style.hash(&mut hasher);
        r.underline.is_some().hash(&mut hasher);
    }
    hasher.finish()
}

#[allow(clippy::too_many_arguments)]
fn build_segment_text_runs(
    seg_len: usize,
    seg_in_line: Range<usize>,
    seg_abs: Range<usize>,
    base_font: &Font,
    default_color: Hsla,
    syntax_hl: &[(Range<usize>, gpui::HighlightStyle)],
    diagnostics: &[super::diagnostics::EditorDiagnostic],
    marked_range: Option<&Range<usize>>,
    theme: &TextEditorTheme,
) -> SmallVec<[TextRun; 8]> {
    let mut runs = SmallVec::<[TextRun; 8]>::new();
    if seg_len == 0 {
        return runs;
    }

    // Collect split boundaries within `0..=seg_len`.
    let mut cuts = SmallVec::<[usize; 16]>::new();
    cuts.push(0);
    cuts.push(seg_len);

    for (r, _) in syntax_hl {
        if r.end > seg_in_line.start && r.start < seg_in_line.end {
            cuts.push(r.start.saturating_sub(seg_in_line.start).min(seg_len));
            cuts.push(r.end.saturating_sub(seg_in_line.start).min(seg_len));
        }
    }
    for d in diagnostics {
        if d.range.end > seg_abs.start && d.range.start < seg_abs.end {
            cuts.push(d.range.start.saturating_sub(seg_abs.start).min(seg_len));
            cuts.push(d.range.end.saturating_sub(seg_abs.start).min(seg_len));
        }
    }
    if let Some(m) = marked_range
        && m.end > seg_abs.start
        && m.start < seg_abs.end
    {
        cuts.push(m.start.saturating_sub(seg_abs.start).min(seg_len));
        cuts.push(m.end.saturating_sub(seg_abs.start).min(seg_len));
    }

    cuts.sort_unstable();
    cuts.dedup();

    for pair in cuts.windows(2) {
        let s = pair[0];
        let e = pair[1];
        if s >= e {
            continue;
        }
        let line_s = seg_in_line.start + s;
        let abs_s = seg_abs.start + s;

        let mut color = default_color;
        let mut weight = base_font.weight;
        let mut style = base_font.style;
        let mut underline: Option<UnderlineStyle> = None;

        if let Some((_, hl)) = syntax_hl
            .iter()
            .find(|(r, _)| line_s >= r.start && line_s < r.end)
        {
            if let Some(c) = hl.color {
                color = c;
            }
            if let Some(w) = hl.font_weight {
                weight = w;
            }
            if let Some(st) = hl.font_style {
                style = st;
            }
        }

        if let Some(diag) = diagnostics
            .iter()
            .filter(|d| abs_s >= d.range.start && abs_s < d.range.end)
            .min_by_key(|d| d.severity)
        {
            underline = Some(UnderlineStyle {
                thickness: px(1.5),
                color: Some(severity_color(diag.severity, theme).into()),
                wavy: true,
            });
        }

        if let Some(m) = marked_range
            && abs_s >= m.start
            && abs_s < m.end
        {
            underline = Some(UnderlineStyle {
                thickness: px(1.5),
                color: Some(theme.border_focus.into()),
                wavy: false,
            });
        }

        let mut font = base_font.clone();
        font.weight = weight;
        font.style = style;

        runs.push(TextRun {
            len: e - s,
            font,
            color,
            background_color: None,
            underline,
            strikethrough: None,
        });
    }

    runs
}

/// Multi-line virtualized text editor component (`#[derive(IntoElement)]` `RenderOnce` builder).
#[derive(IntoElement)]
pub struct TextEditor {
    id: ElementId,
    state: Option<Entity<TextEditorState>>,
    uncontrolled_initial: SharedString,
    placeholder: Option<SharedString>,
    mode: Option<EditorMode>,
    language: Option<SyntaxLanguage>,
    wrap_mode: Option<WrapMode>,
    line_numbers: bool,
    folding: bool,
    minimap: bool,
    status_bar: bool,
    read_only: Option<bool>,
    font_size: Pixels,
    line_height: Pixels,
    tab_size: Option<usize>,
    height: Option<Length>,
    min_height: Pixels,
    theme: Option<TextEditorTheme>,
    syntax_theme: Option<SyntaxTheme>,
    on_change: Option<Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>>,
    on_submit: Option<Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
}

impl TextEditor {
    /// Create a controlled [`TextEditor`] bound to `state`.
    pub fn new(id: impl Into<ElementId>, state: Entity<TextEditorState>) -> Self {
        Self {
            id: id.into(),
            state: Some(state),
            uncontrolled_initial: SharedString::default(),
            placeholder: None,
            mode: None,
            language: None,
            wrap_mode: None,
            line_numbers: false,
            folding: false,
            minimap: false,
            status_bar: false,
            read_only: None,
            font_size: px(13.0),
            line_height: px(20.0),
            tab_size: None,
            height: None,
            min_height: px(120.0),
            theme: None,
            syntax_theme: None,
            on_change: None,
            on_submit: None,
            aria_label: None,
        }
    }

    /// Create an uncontrolled [`TextEditor`] retaining state across frames via `window.use_keyed_state`.
    pub fn uncontrolled(id: impl Into<ElementId>, initial_text: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            state: None,
            uncontrolled_initial: initial_text.into(),
            placeholder: None,
            mode: None,
            language: None,
            wrap_mode: Some(WrapMode::SoftWrap),
            line_numbers: false,
            folding: false,
            minimap: false,
            status_bar: false,
            read_only: None,
            font_size: px(13.0),
            line_height: px(20.0),
            tab_size: None,
            height: None,
            min_height: px(120.0),
            theme: None,
            syntax_theme: None,
            on_change: None,
            on_submit: None,
            aria_label: None,
        }
    }

    /// Set placeholder text displayed when buffer is empty.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Override [`EditorMode`].
    pub fn mode(mut self, mode: EditorMode) -> Self {
        self.mode = Some(mode);
        self
    }

    /// Override [`SyntaxLanguage`].
    pub fn language(mut self, language: SyntaxLanguage) -> Self {
        self.language = Some(language);
        self
    }

    /// Override [`WrapMode`].
    pub fn wrap_mode(mut self, wrap_mode: WrapMode) -> Self {
        self.wrap_mode = Some(wrap_mode);
        self
    }

    /// Toggle gutter line numbers.
    pub fn line_numbers(mut self, enabled: bool) -> Self {
        self.line_numbers = enabled;
        self
    }

    /// Toggle gutter code-folding chevrons.
    pub fn folding(mut self, enabled: bool) -> Self {
        self.folding = enabled;
        self
    }

    /// Toggle right-hand code minimap overview.
    pub fn minimap(mut self, enabled: bool) -> Self {
        self.minimap = enabled;
        self
    }

    /// Toggle bottom status bar (`Ln X, Col Y`, cursor count, language, UTF-8).
    pub fn status_bar(mut self, enabled: bool) -> Self {
        self.status_bar = enabled;
        self
    }

    /// Override read-only flag.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = Some(read_only);
        self
    }

    /// Set font size in pixels.
    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.font_size = font_size;
        self
    }

    /// Set visual row line height in pixels.
    pub fn line_height(mut self, line_height: Pixels) -> Self {
        self.line_height = line_height;
        self
    }

    /// Override tab stop width in spaces.
    pub fn tab_size(mut self, tab_size: usize) -> Self {
        self.tab_size = Some(tab_size);
        self
    }

    /// Set explicit container height.
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = Some(height.into());
        self
    }

    /// Set minimum container height in pixels.
    pub fn min_height(mut self, min_height: Pixels) -> Self {
        self.min_height = min_height;
        self
    }

    /// Override [`TextEditorTheme`].
    pub fn theme(mut self, theme: TextEditorTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Override [`SyntaxTheme`].
    pub fn syntax_theme(mut self, syntax_theme: SyntaxTheme) -> Self {
        self.syntax_theme = Some(syntax_theme);
        self
    }

    /// Callback invoked whenever buffer text changes.
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Callback invoked on `Cmd/Ctrl+Enter` submit.
    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// Set explicit ARIA accessible label.
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }
}

impl RenderOnce for TextEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let initial_text = self.uncontrolled_initial.clone();
        let state = self.state.unwrap_or_else(|| {
            window.use_keyed_state(
                ElementId::from((self.id.clone(), "uncontrolled-editor-state")),
                cx,
                move |_, cx| TextEditorState::with_text(initial_text.as_ref(), cx),
            )
        });

        // Apply explicit builder overrides only when they differ from current state.
        if self.mode.is_some()
            || self.language.is_some()
            || self.wrap_mode.is_some()
            || self.read_only.is_some()
            || self.tab_size.is_some()
        {
            state.update(cx, |s, cx| {
                if let Some(m) = self.mode
                    && s.mode() != m
                {
                    s.set_mode(m);
                }
                if let Some(lang) = self.language
                    && s.language() != lang
                {
                    s.set_language(lang, cx);
                }
                if let Some(wm) = self.wrap_mode
                    && s.wrap_mode() != wm
                {
                    s.set_wrap_mode(wm);
                }
                if let Some(ro) = self.read_only
                    && s.is_read_only() != ro
                {
                    s.set_read_only(ro);
                }
                if let Some(ts) = self.tab_size
                    && s.tab_policy().tab_size != ts
                {
                    let mut p = s.tab_policy();
                    p.tab_size = ts;
                    s.set_tab_policy(p);
                }
            });
        }

        // Track revision for `on_change` callback delivery without leaking subscriptions.
        let initial_rev = state.read(cx).revision();
        let rev_tracker = window.use_keyed_state(
            ElementId::from((self.id.clone(), "rev-tracker")),
            cx,
            move |_, _| initial_rev,
        );
        let prev_rev = *rev_tracker.read(cx);
        let cur_rev = state.read(cx).revision();
        if cur_rev != prev_rev {
            rev_tracker.update(cx, |r, _| *r = cur_rev);
            if let Some(on_change) = &self.on_change {
                let text = state.read(cx).text();
                on_change(&text, window, cx);
            }
        }

        let global_theme = cx.theme();
        let theme = self
            .theme
            .unwrap_or_else(|| TextEditorTheme::from(global_theme.as_ref()));
        let syntax_theme = self
            .syntax_theme
            .unwrap_or_else(|| SyntaxTheme::from(global_theme.as_ref()));

        let focus_handle = state.read(cx).focus_handle().clone();
        let is_focused = focus_handle.is_focused(window);
        let is_read_only = state.read(cx).is_read_only();
        let find_open = state.read(cx).find().is_open;

        let effective_label = self
            .aria_label
            .clone()
            .or_else(|| self.placeholder.clone())
            .unwrap_or_else(|| SharedString::new_static("Text editor"));
        let aria_props = AriaProps::with_role(AriaRole::MultilineTextbox)
            .maybe_state(is_read_only, AriaState::Disabled);
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: effective_label.clone(),
            props: aria_props.clone(),
        });

        let border_color = if is_focused {
            theme.border_focus
        } else {
            theme.border
        };

        let debug_id = self.id.to_string();
        let mut frame = div()
            .id(self.id.clone())
            .debug_selector(move || debug_id)
            .flex()
            .flex_col()
            .w_full()
            .min_h(self.min_height)
            .bg(theme.background)
            .border_1()
            .border_color(border_color)
            .rounded_md()
            .overflow_hidden();

        if let Some(h) = self.height {
            frame = frame.h(h);
        } else {
            frame = frame.flex_1();
        }

        // Embedded Find / Replace bar.
        if find_open {
            frame = frame.child(render_find_bar(&self.id, &state, &theme, cx));
        }

        // Interactive surface wrapper handling keyboard, mouse, drag, and wheel events.
        let state_for_key = state.clone();
        let on_submit = self.on_submit.clone();
        let state_for_down = state.clone();
        let folding_enabled = self.folding;
        let state_for_move = state.clone();
        let state_for_up = state.clone();
        let state_for_wheel = state.clone();
        let line_height_px = self.line_height;

        let surface_host = apply_native_accessibility(
            div()
                .id(ElementId::from((self.id.clone(), "surface")))
                .track_focus_element(&focus_handle)
                .focusable()
                .flex_1()
                .w_full()
                .min_h(self.line_height * 2.0)
                .cursor_text()
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let handled = handle_editor_key_down(
                        &state_for_key,
                        event,
                        on_submit.as_ref(),
                        window,
                        cx,
                    );
                    if handled {
                        cx.stop_propagation();
                    }
                })
                .on_mouse_down(
                    MouseButton::Left,
                    move |event: &MouseDownEvent, window, cx| {
                        let fh = state_for_down.read(cx).focus_handle().clone();
                        window.focus(&fh, cx);
                        handle_editor_mouse_down(
                            &state_for_down,
                            event,
                            folding_enabled,
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    },
                )
                .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                    handle_editor_mouse_move(&state_for_move, event, window, cx);
                })
                .on_mouse_up(
                    MouseButton::Left,
                    move |_event: &MouseUpEvent, _window, cx| {
                        state_for_up.update(cx, |s, _| s.set_drag_mode(DragMode::None));
                    },
                )
                .on_scroll_wheel(move |event: &ScrollWheelEvent, _window, cx| {
                    let delta = event.delta.pixel_delta(line_height_px);
                    state_for_wheel.update(cx, |s, cx| {
                        let (sx, sy) = s.scroll_offset();
                        s.set_scroll_offset(sx - f32::from(delta.x), sy - f32::from(delta.y));
                        cx.notify();
                    });
                    cx.stop_propagation();
                }),
            effective_label,
            &aria_props,
        )
        .child(TextEditorSurface {
            state: state.clone(),
            theme: theme.clone(),
            syntax_theme,
            font_size: self.font_size,
            line_height: self.line_height,
            line_numbers: self.line_numbers,
            folding: self.folding,
            minimap: self.minimap,
            placeholder: self.placeholder,
        });

        frame = frame.child(surface_host);

        if self.status_bar {
            frame = frame.child(render_status_bar(&state, &theme, cx));
        }

        frame
    }
}

fn handle_editor_mouse_down(
    state: &Entity<TextEditorState>,
    event: &MouseDownEvent,
    folding_enabled: bool,
    window: &Window,
    cx: &mut App,
) {
    let snap = state.read(cx).layout_snapshot.get();

    // Check gutter click (fold chevron or line click).
    if event.position.x < snap.text_area_bounds.origin.x {
        let line_h = f32::from(snap.line_height).max(1.0);
        let (_, scroll_y) = state.read(cx).scroll_offset();
        let rel_y =
            (f32::from(event.position.y - snap.surface_bounds.origin.y) + scroll_y).max(0.0);
        let disp_row = (rel_y / line_h).floor() as usize;
        let (buf_row, sub_row) = state
            .read(cx)
            .wrap_map()
            .display_row_to_buffer_row(disp_row);
        if folding_enabled
            && sub_row == 0
            && event.position.x >= snap.text_area_bounds.origin.x - px(18.0)
            && state.read(cx).fold_map().is_fold_start(buf_row)
        {
            state.update(cx, |s, cx| {
                s.toggle_fold_at_row(buf_row, cx);
            });
            return;
        }
        state.update(cx, |s, cx| {
            let line_start = s.rope().line_byte_range(buf_row).start;
            s.apply_click_at_byte(line_start, 3, false, false, cx);
        });
        return;
    }

    // Check vertical scrollbar thumb drag.
    let sb_left = snap.text_area_bounds.origin.x + snap.text_area_bounds.size.width
        - px(V_SCROLLBAR_WIDTH_PX);
    if event.position.x >= sb_left
        && event.position.x <= snap.text_area_bounds.origin.x + snap.text_area_bounds.size.width
    {
        let (_, scroll_y) = state.read(cx).scroll_offset();
        state.update(cx, |s, _| {
            s.set_drag_mode(DragMode::VerticalScrollbar {
                grab_y: f32::from(event.position.y),
                start_scroll_y: scroll_y,
            });
        });
        return;
    }

    // Check completion popup click if open.
    if state.read(cx).completion().is_open {
        state.update(cx, |_s, _| {});
    }

    state.update(cx, |s, cx| {
        let byte = s.byte_offset_for_window_point(event.position, window);
        s.apply_click_at_byte(
            byte,
            event.click_count,
            event.modifiers.shift,
            event.modifiers.alt,
            cx,
        );
    });
}

fn handle_editor_mouse_move(
    state: &Entity<TextEditorState>,
    event: &MouseMoveEvent,
    window: &Window,
    cx: &mut App,
) {
    let drag_mode = state.read(cx).drag_mode();
    if event.pressed_button == Some(MouseButton::Left) {
        if let DragMode::VerticalScrollbar {
            grab_y,
            start_scroll_y,
        } = drag_mode
        {
            let snap = state.read(cx).layout_snapshot.get();
            let view_h = f32::from(snap.text_area_bounds.size.height);
            let line_h = f32::from(snap.line_height).max(1.0);
            let total_disp = state.read(cx).wrap_map().total_display_rows();
            let max_y = ((total_disp as f32) * line_h - view_h + line_h).max(0.0);
            let delta_y = f32::from(event.position.y) - grab_y;
            let next_y = offset_for_drag(start_scroll_y, delta_y, view_h, max_y, 24.0);
            state.update(cx, |s, cx| {
                let (sx, _) = s.scroll_offset();
                s.set_scroll_offset(sx, next_y);
                cx.notify();
            });
            return;
        }
        if drag_mode != DragMode::None {
            state.update(cx, |s, cx| {
                let byte = s.byte_offset_for_window_point(event.position, window);
                s.apply_drag_to_byte(byte, event.modifiers.alt && event.modifiers.shift, cx);
            });
            return;
        }
    }

    // Hover diagnostic detection when not dragging.
    if !state.read(cx).diagnostics().is_empty() {
        state.update(cx, |s, cx| {
            let snap = s.layout_snapshot.get();
            if snap.text_area_bounds.contains(&event.position) {
                let byte = s.byte_offset_for_window_point(event.position, window);
                s.update_hover(Some(event.position), Some(byte), cx);
            } else {
                s.update_hover(None, None, cx);
            }
        });
    }
}

fn handle_editor_key_down(
    state: &Entity<TextEditorState>,
    event: &KeyDownEvent,
    on_submit: Option<&Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let ks = &event.keystroke;
    let key = ks.key.as_str();
    let cmd = ks.modifiers.platform || ks.modifiers.control;
    let alt = ks.modifiers.alt;
    let shift = ks.modifiers.shift;

    // Completion popup keyboard interception.
    if state.read(cx).completion().is_open && !cmd && !alt {
        match key {
            "up" => {
                state.update(cx, TextEditorState::completion_select_prev);
                return true;
            }
            "down" => {
                state.update(cx, TextEditorState::completion_select_next);
                return true;
            }
            "enter" | "tab" => {
                let accepted = state.update(cx, TextEditorState::accept_completion);
                if accepted {
                    return true;
                }
            }
            "escape" => {
                state.update(cx, TextEditorState::dismiss_completion);
                return true;
            }
            _ => {}
        }
    }

    // Ctrl+Space triggers completions.
    if ks.modifiers.control && key == "space" {
        state.update(cx, TextEditorState::trigger_completion);
        return true;
    }

    // Cmd/Ctrl shortcuts.
    if cmd {
        match key {
            "z" => {
                state.update(cx, |s, cx| {
                    if shift {
                        s.redo(cx);
                    } else {
                        s.undo(cx);
                    }
                });
                return true;
            }
            "y" => {
                state.update(cx, |s, cx| {
                    s.redo(cx);
                });
                return true;
            }
            "a" => {
                state.update(cx, TextEditorState::select_all);
                return true;
            }
            "c" => {
                state.update(cx, |s, cx| {
                    s.copy_selection(cx);
                });
                return true;
            }
            "x" => {
                state.update(cx, TextEditorState::cut_selection);
                return true;
            }
            "v" => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    state.update(cx, |s, cx| s.paste_text(&text, cx));
                }
                return true;
            }
            "d" => {
                state.update(cx, |s, cx| {
                    if shift {
                        s.duplicate_selection_or_line(cx);
                    } else {
                        let rope = s.rope().clone();
                        let mut sels = s.selections().clone();
                        if sels.add_next_occurrence(&rope) {
                            s.set_selections(sels);
                            s.ensure_primary_cursor_visible();
                            cx.emit(super::state::TextEditorEvent::SelectionChanged);
                            cx.notify();
                        }
                    }
                });
                return true;
            }
            "f" => {
                state.update(cx, |s, cx| s.open_find(false, cx));
                return true;
            }
            "h" => {
                state.update(cx, |s, cx| s.open_find(true, cx));
                return true;
            }
            "s" => {
                state.update(cx, |_, cx| {
                    cx.emit(super::state::TextEditorEvent::Saved);
                });
                return true;
            }
            "/" => {
                state.update(cx, TextEditorState::toggle_comment);
                return true;
            }
            "enter" => {
                let text = state.read(cx).text();
                state.update(cx, |_, cx| {
                    cx.emit(super::state::TextEditorEvent::Submitted);
                });
                if let Some(cb) = on_submit {
                    cb(&text, window, cx);
                }
                return true;
            }
            "up" if alt => {
                state.update(cx, |s, cx| {
                    let rope = s.rope().clone();
                    let mut sels = s.selections().clone();
                    sels.add_cursor_vertical(&rope, -1);
                    s.set_selections(sels);
                    cx.emit(super::state::TextEditorEvent::SelectionChanged);
                    cx.notify();
                });
                return true;
            }
            "down" if alt => {
                state.update(cx, |s, cx| {
                    let rope = s.rope().clone();
                    let mut sels = s.selections().clone();
                    sels.add_cursor_vertical(&rope, 1);
                    s.set_selections(sels);
                    cx.emit(super::state::TextEditorEvent::SelectionChanged);
                    cx.notify();
                });
                return true;
            }
            "left" if ks.modifiers.platform => {
                state.update(cx, |s, cx| {
                    s.move_horizontal(true, MoveGranularity::LineBoundary, shift, cx);
                });
                return true;
            }
            "right" if ks.modifiers.platform => {
                state.update(cx, |s, cx| {
                    s.move_horizontal(false, MoveGranularity::LineBoundary, shift, cx);
                });
                return true;
            }
            "left" => {
                let gran = if alt {
                    MoveGranularity::Subword
                } else {
                    MoveGranularity::Word
                };
                state.update(cx, |s, cx| s.move_horizontal(true, gran, shift, cx));
                return true;
            }
            "right" => {
                let gran = if alt {
                    MoveGranularity::Subword
                } else {
                    MoveGranularity::Word
                };
                state.update(cx, |s, cx| s.move_horizontal(false, gran, shift, cx));
                return true;
            }
            "up" | "home" => {
                state.update(cx, |s, cx| {
                    s.move_horizontal(true, MoveGranularity::Document, shift, cx);
                });
                return true;
            }
            "down" | "end" => {
                state.update(cx, |s, cx| {
                    s.move_horizontal(false, MoveGranularity::Document, shift, cx);
                });
                return true;
            }
            "backspace" => {
                state.update(cx, |s, cx| s.backspace(true, cx));
                return true;
            }
            "delete" => {
                state.update(cx, |s, cx| s.delete_forward(true, cx));
                return true;
            }
            _ => return false,
        }
    }

    // Alt-modified navigation & line movement.
    if alt {
        match key {
            "up" => {
                state.update(cx, TextEditorState::move_lines_up);
                return true;
            }
            "down" => {
                state.update(cx, TextEditorState::move_lines_down);
                return true;
            }
            "left" => {
                state.update(cx, |s, cx| {
                    s.move_horizontal(true, MoveGranularity::Word, shift, cx);
                });
                return true;
            }
            "right" => {
                state.update(cx, |s, cx| {
                    s.move_horizontal(false, MoveGranularity::Word, shift, cx);
                });
                return true;
            }
            "backspace" => {
                state.update(cx, |s, cx| s.backspace(true, cx));
                return true;
            }
            "delete" => {
                state.update(cx, |s, cx| s.delete_forward(true, cx));
                return true;
            }
            _ => {}
        }
    }

    // Unmodified / Shift-modified navigation & editing keys.
    match key {
        "left" => {
            state.update(cx, |s, cx| {
                s.move_horizontal(true, MoveGranularity::Grapheme, shift, cx);
            });
            true
        }
        "right" => {
            state.update(cx, |s, cx| {
                s.move_horizontal(false, MoveGranularity::Grapheme, shift, cx);
            });
            true
        }
        "up" => {
            state.update(cx, |s, cx| s.move_vertical(-1, shift, cx));
            true
        }
        "down" => {
            state.update(cx, |s, cx| s.move_vertical(1, shift, cx));
            true
        }
        "pageup" => {
            let page = page_rows(state, cx);
            state.update(cx, |s, cx| s.move_vertical(-(page as isize), shift, cx));
            true
        }
        "pagedown" => {
            let page = page_rows(state, cx);
            state.update(cx, |s, cx| s.move_vertical(page as isize, shift, cx));
            true
        }
        "home" => {
            state.update(cx, |s, cx| {
                s.move_horizontal(true, MoveGranularity::LineBoundary, shift, cx);
            });
            true
        }
        "end" => {
            state.update(cx, |s, cx| {
                s.move_horizontal(false, MoveGranularity::LineBoundary, shift, cx);
            });
            true
        }
        "enter" => {
            state.update(cx, TextEditorState::insert_newline);
            true
        }
        "tab" => {
            state.update(cx, |s, cx| {
                if shift {
                    s.outdent_selection(cx);
                } else {
                    s.indent_selection(cx);
                }
            });
            true
        }
        "backspace" => {
            state.update(cx, |s, cx| s.backspace(false, cx));
            true
        }
        "delete" => {
            state.update(cx, |s, cx| s.delete_forward(false, cx));
            true
        }
        "f3" => {
            state.update(cx, |s, cx| {
                if shift {
                    s.find_prev(cx);
                } else {
                    s.find_next(cx);
                }
            });
            true
        }
        "escape" => {
            state.update(cx, |s, cx| {
                if s.find().is_open {
                    s.close_find(cx);
                } else if s.selections().is_multi_cursor() || !s.selections().primary().is_empty() {
                    let mut sels = s.selections().clone();
                    sels.collapse_to_primary();
                    let head = sels.primary().head;
                    s.set_selections(super::selection::SelectionSet::caret(head));
                    cx.emit(super::state::TextEditorEvent::SelectionChanged);
                    cx.notify();
                }
            });
            true
        }
        _ => false,
    }
}

fn page_rows(state: &Entity<TextEditorState>, cx: &App) -> usize {
    let snap = state.read(cx).layout_snapshot.get();
    let lh = f32::from(snap.line_height).max(1.0);
    let vh = f32::from(snap.text_area_bounds.size.height);
    ((vh / lh).floor() as usize).max(1)
}

fn render_find_bar(
    editor_id: &ElementId,
    state: &Entity<TextEditorState>,
    theme: &TextEditorTheme,
    cx: &App,
) -> impl IntoElement {
    let find = state.read(cx).find().clone();
    let match_status: SharedString = if find.query.is_empty() {
        SharedString::new_static("0/0")
    } else if find.matches.is_empty() {
        SharedString::new_static("No results")
    } else {
        format!(
            "{}/{}",
            find.active_match.map_or(0, |i| i + 1),
            find.matches.len()
        )
        .into()
    };

    let st_query = state.clone();
    let st_submit = state.clone();
    let st_prev = state.clone();
    let st_next = state.clone();
    let st_case = state.clone();
    let st_regex = state.clone();
    let st_word = state.clone();
    let st_close = state.clone();

    let mut find_row = div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .bg(theme.gutter_background)
        .border_b_1()
        .border_color(theme.border)
        .text_xs()
        .text_color(theme.text)
        .child(
            div().w(px(180.0)).child(
                Input::new(ElementId::from((editor_id.clone(), "find-query")))
                    .size(InputSize::Xs)
                    .placeholder("Find...")
                    .value(SharedString::from(find.query.clone()))
                    .on_text_change(move |q, _, cx| {
                        st_query.update(cx, |s, cx| s.set_find_query(q, cx));
                    })
                    .on_submit(move |_, _, cx| {
                        st_submit.update(cx, |s, cx| {
                            s.find_next(cx);
                        });
                    }),
            ),
        )
        .child(
            mini_bar_button(
                ElementId::from((editor_id.clone(), "find-case")),
                "Aa",
                find.case_sensitive,
                theme,
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_case.update(cx, |s, cx| {
                    s.find_mut().case_sensitive = !s.find().case_sensitive;
                    let hint = s.selections().primary().start();
                    let rope = s.rope().clone();
                    s.find_mut().refresh_matches(&rope, hint);
                    cx.notify();
                });
            }),
        )
        .child(
            mini_bar_button(
                ElementId::from((editor_id.clone(), "find-word")),
                "ab",
                find.whole_word,
                theme,
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_word.update(cx, |s, cx| {
                    s.find_mut().whole_word = !s.find().whole_word;
                    let hint = s.selections().primary().start();
                    let rope = s.rope().clone();
                    s.find_mut().refresh_matches(&rope, hint);
                    cx.notify();
                });
            }),
        )
        .child(
            mini_bar_button(
                ElementId::from((editor_id.clone(), "find-regex")),
                ".*",
                find.use_regex,
                theme,
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_regex.update(cx, |s, cx| {
                    s.find_mut().use_regex = !s.find().use_regex;
                    let hint = s.selections().primary().start();
                    let rope = s.rope().clone();
                    s.find_mut().refresh_matches(&rope, hint);
                    cx.notify();
                });
            }),
        )
        .child(
            div()
                .px_1()
                .text_color(theme.line_number)
                .child(match_status),
        )
        .child(
            mini_bar_button(
                ElementId::from((editor_id.clone(), "find-prev")),
                "↑",
                false,
                theme,
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_prev.update(cx, |s, cx| {
                    s.find_prev(cx);
                });
            }),
        )
        .child(
            mini_bar_button(
                ElementId::from((editor_id.clone(), "find-next")),
                "↓",
                false,
                theme,
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_next.update(cx, |s, cx| {
                    s.find_next(cx);
                });
            }),
        )
        .child(
            mini_bar_button(
                ElementId::from((editor_id.clone(), "find-close")),
                "×",
                false,
                theme,
            )
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                st_close.update(cx, TextEditorState::close_find);
            }),
        );

    if find.show_replace {
        let st_repl = state.clone();
        let st_do_one = state.clone();
        let st_do_all = state.clone();
        find_row = find_row
            .child(
                div().w(px(150.0)).child(
                    Input::new(ElementId::from((editor_id.clone(), "find-replace-input")))
                        .size(InputSize::Xs)
                        .placeholder("Replace...")
                        .value(SharedString::from(find.replacement))
                        .on_text_change(move |r, _, cx| {
                            st_repl.update(cx, |s, cx| s.set_find_replacement(r, cx));
                        }),
                ),
            )
            .child(
                mini_bar_button(
                    ElementId::from((editor_id.clone(), "replace-one")),
                    "Replace",
                    false,
                    theme,
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    st_do_one.update(cx, |s, cx| {
                        s.replace_current_match(cx);
                    });
                }),
            )
            .child(
                mini_bar_button(
                    ElementId::from((editor_id.clone(), "replace-all")),
                    "All",
                    false,
                    theme,
                )
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    st_do_all.update(cx, |s, cx| {
                        s.replace_all_matches(cx);
                    });
                }),
            );
    }

    find_row
}

fn mini_bar_button(
    id: ElementId,
    label: &'static str,
    active: bool,
    theme: &TextEditorTheme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .cursor_pointer()
        .border_1()
        .border_color(if active {
            theme.border_focus
        } else {
            theme.border
        })
        .bg(if active {
            theme.selection_bg
        } else {
            theme.background
        })
        .text_color(theme.text)
        .child(label)
}

fn render_status_bar(
    state: &Entity<TextEditorState>,
    theme: &TextEditorTheme,
    cx: &App,
) -> impl IntoElement {
    let s = state.read(cx);
    let primary = s.selections().primary();
    let pt = s.rope().byte_to_point(primary.head);
    let line = s.rope().line_text(pt.row);
    let char_col = line[..pt.column.min(line.len())].chars().count() + 1;
    let cursor_count = s.selections().len();
    let lang_label = s.language().display_name();
    let read_only = s.is_read_only();

    let pos_text: SharedString = if cursor_count > 1 {
        format!(
            "Ln {}, Col {} ({} cursors)",
            pt.row + 1,
            char_col,
            cursor_count
        )
        .into()
    } else {
        format!("Ln {}, Col {}", pt.row + 1, char_col).into()
    };

    div()
        .flex()
        .items_center()
        .justify_between()
        .px_3()
        .h(px(22.0))
        .bg(theme.gutter_background)
        .border_t_1()
        .border_color(theme.border)
        .font_family(theme.font_family_prose.clone())
        .text_xs()
        .text_color(theme.line_number)
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(pos_text)
                .when(read_only, |d| {
                    d.child(
                        div()
                            .text_color(theme.diagnostic_warning)
                            .child("Read-Only"),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child("UTF-8")
                .child(lang_label),
        )
}

/// Ergonomic source-code editor preset over [`TextEditor`] (`EditorMode::Code`,
/// line numbers, code folding, status bar, `WrapMode::None`, and monospace font).
#[derive(IntoElement)]
pub struct CodeEditor {
    inner: TextEditor,
}

impl CodeEditor {
    /// Create a controlled [`CodeEditor`] bound to `state`.
    pub fn new(id: impl Into<ElementId>, state: Entity<TextEditorState>) -> Self {
        Self {
            inner: TextEditor::new(id, state)
                .mode(EditorMode::Code)
                .line_numbers(true)
                .folding(true)
                .status_bar(true),
        }
    }

    /// Create an uncontrolled [`CodeEditor`] with `initial_text` and `language`.
    pub fn uncontrolled(
        id: impl Into<ElementId>,
        initial_text: impl Into<SharedString>,
        language: SyntaxLanguage,
    ) -> Self {
        Self {
            inner: TextEditor::uncontrolled(id, initial_text)
                .mode(EditorMode::Code)
                .language(language)
                .wrap_mode(WrapMode::None)
                .line_numbers(true)
                .folding(true)
                .status_bar(true),
        }
    }

    /// Set placeholder text displayed when buffer is empty.
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.inner = self.inner.placeholder(placeholder);
        self
    }

    /// Override [`SyntaxLanguage`].
    pub fn language(mut self, language: SyntaxLanguage) -> Self {
        self.inner = self.inner.language(language);
        self
    }

    /// Override [`WrapMode`].
    pub fn wrap_mode(mut self, wrap_mode: WrapMode) -> Self {
        self.inner = self.inner.wrap_mode(wrap_mode);
        self
    }

    /// Toggle gutter line numbers.
    pub fn line_numbers(mut self, enabled: bool) -> Self {
        self.inner = self.inner.line_numbers(enabled);
        self
    }

    /// Toggle gutter code-folding chevrons.
    pub fn folding(mut self, enabled: bool) -> Self {
        self.inner = self.inner.folding(enabled);
        self
    }

    /// Toggle right-hand code minimap overview.
    pub fn minimap(mut self, enabled: bool) -> Self {
        self.inner = self.inner.minimap(enabled);
        self
    }

    /// Toggle bottom status bar.
    pub fn status_bar(mut self, enabled: bool) -> Self {
        self.inner = self.inner.status_bar(enabled);
        self
    }

    /// Override read-only flag.
    pub fn read_only(mut self, read_only: bool) -> Self {
        self.inner = self.inner.read_only(read_only);
        self
    }

    /// Set font size in pixels.
    pub fn font_size(mut self, font_size: Pixels) -> Self {
        self.inner = self.inner.font_size(font_size);
        self
    }

    /// Set visual row line height in pixels.
    pub fn line_height(mut self, line_height: Pixels) -> Self {
        self.inner = self.inner.line_height(line_height);
        self
    }

    /// Override tab stop width in spaces.
    pub fn tab_size(mut self, tab_size: usize) -> Self {
        self.inner = self.inner.tab_size(tab_size);
        self
    }

    /// Set explicit container height.
    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.inner = self.inner.height(height);
        self
    }

    /// Set minimum container height in pixels.
    pub fn min_height(mut self, min_height: Pixels) -> Self {
        self.inner = self.inner.min_height(min_height);
        self
    }

    /// Override [`TextEditorTheme`].
    pub fn theme(mut self, theme: TextEditorTheme) -> Self {
        self.inner = self.inner.theme(theme);
        self
    }

    /// Override [`SyntaxTheme`].
    pub fn syntax_theme(mut self, syntax_theme: SyntaxTheme) -> Self {
        self.inner = self.inner.syntax_theme(syntax_theme);
        self
    }

    /// Callback invoked whenever buffer text changes.
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_change(handler);
        self
    }

    /// Callback invoked on `Cmd/Ctrl+Enter` submit.
    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.inner = self.inner.on_submit(handler);
        self
    }

    /// Set explicit ARIA accessible label.
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.inner = self.inner.aria_label(label);
        self
    }
}

impl RenderOnce for CodeEditor {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.inner.render(window, cx)
    }
}
