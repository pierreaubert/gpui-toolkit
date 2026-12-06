use d3rs::color::D3Color;
use d3rs::scale::Scale;
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{AnyElement, PathBuilder, Rgba, canvas, div, hsla, point, px};
use std::fmt::Write;
use std::sync::Arc;

/// Target position for a chart annotation.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartAnnotationTarget {
    /// Annotation pinned to an x/y chart coordinate.
    Point { x: f64, y: f64 },
    /// Annotation tied to a vertical x-axis marker.
    XValue { x: f64 },
    /// Annotation tied to a horizontal y-axis marker.
    YValue { y: f64 },
    /// Annotation tied to a categorical bar/chart entry.
    Category { category: String },
}

impl ChartAnnotationTarget {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Point { .. } => "point",
            Self::XValue { .. } => "x-value",
            Self::YValue { .. } => "y-value",
            Self::Category { .. } => "category",
        }
    }
}

/// Visual rendering geometry for a [`ChartAnnotation`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ChartAnnotationShape {
    /// Text callout pinned at `(x, y)` (from `Target::Point` or `Target::Category`).
    Text,
    /// Horizontal reference line spanning the full plot width at `y`.
    HLine { y: f64 },
    /// Vertical reference line spanning the full plot height at `x`.
    VLine { x: f64 },
    /// Shaded horizontal reference band spanning `[y0, y1]` across the plot width.
    HRect { y0: f64, y1: f64 },
    /// Shaded vertical reference band spanning `[x0, x1]` across the plot height.
    VRect { x0: f64, x1: f64 },
    /// Arrow callout from `(from_x, from_y)` (label tail) pointing to `(to_x, to_y)`.
    Arrow {
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
    },
}

/// Rendered chart annotation specification (`Text`, `HLine`, `VLine`, `HRect`, `VRect`, `Arrow`, `Category`).
#[derive(Debug, Clone, PartialEq)]
pub struct ChartAnnotation {
    pub id: String,
    pub label: String,
    pub target: ChartAnnotationTarget,
    pub color: Option<u32>,
    pub series_index: Option<usize>,
    pub shape: ChartAnnotationShape,
    pub opacity: Option<f32>,
    pub stroke_width: Option<f32>,
}

impl ChartAnnotation {
    /// Create a text callout annotation pinned at `(x, y)`.
    pub fn point(id: impl Into<String>, label: impl Into<String>, x: f64, y: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::Point { x, y },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::Text,
            opacity: None,
            stroke_width: None,
        }
    }

    /// Alias for [`Self::point`]: create a text callout label at `(x, y)`.
    pub fn text(id: impl Into<String>, label: impl Into<String>, x: f64, y: f64) -> Self {
        Self::point(id, label, x, y)
    }

    /// Create a vertical reference line (`VLine`) at `x`.
    pub fn x_value(id: impl Into<String>, label: impl Into<String>, x: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::XValue { x },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::VLine { x },
            opacity: None,
            stroke_width: None,
        }
    }

    /// Create a vertical reference line (`VLine`) at `x`.
    pub fn vline(id: impl Into<String>, label: impl Into<String>, x: f64) -> Self {
        Self::x_value(id, label, x)
    }

    /// Create a horizontal reference line (`HLine`) at `y`.
    pub fn y_value(id: impl Into<String>, label: impl Into<String>, y: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::YValue { y },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::HLine { y },
            opacity: None,
            stroke_width: None,
        }
    }

    /// Create a horizontal reference line (`HLine`) at `y`.
    pub fn hline(id: impl Into<String>, label: impl Into<String>, y: f64) -> Self {
        Self::y_value(id, label, y)
    }

    /// Create a shaded horizontal reference band (`HRect`) spanning `[y0, y1]`.
    pub fn hrect(id: impl Into<String>, label: impl Into<String>, y0: f64, y1: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::YValue {
                y: f64::midpoint(y0, y1),
            },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::HRect {
                y0: y0.min(y1),
                y1: y0.max(y1),
            },
            opacity: None,
            stroke_width: None,
        }
    }

    /// Create a shaded vertical reference band (`VRect`) spanning `[x0, x1]`.
    pub fn vrect(id: impl Into<String>, label: impl Into<String>, x0: f64, x1: f64) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::XValue {
                x: f64::midpoint(x0, x1),
            },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::VRect {
                x0: x0.min(x1),
                x1: x0.max(x1),
            },
            opacity: None,
            stroke_width: None,
        }
    }

    /// Create an arrow callout from `(from_x, from_y)` (label tail) to `(to_x, to_y)` (arrow tip).
    pub fn arrow(
        id: impl Into<String>,
        label: impl Into<String>,
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::Point { x: to_x, y: to_y },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::Arrow {
                from_x,
                from_y,
                to_x,
                to_y,
            },
            opacity: None,
            stroke_width: None,
        }
    }

    /// Create a category-anchored annotation for bar charts.
    pub fn category(
        id: impl Into<String>,
        label: impl Into<String>,
        category: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            target: ChartAnnotationTarget::Category {
                category: category.into(),
            },
            color: None,
            series_index: None,
            shape: ChartAnnotationShape::Text,
            opacity: None,
            stroke_width: None,
        }
    }

    pub fn color(mut self, color: u32) -> Self {
        self.color = Some(color);
        self
    }

    pub fn series_index(mut self, series_index: usize) -> Self {
        self.series_index = Some(series_index);
        self
    }

    /// Override fill/stroke opacity (`[0.0, 1.0]`).
    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = Some(opacity.clamp(0.0, 1.0));
        self
    }

    /// Override line/arrow stroke width in pixels.
    pub fn stroke_width(mut self, width: f32) -> Self {
        self.stroke_width = Some(width.max(0.5));
        self
    }
}

/// Machine-readable annotation metadata for chart QA and host integrations.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartAnnotationSummary {
    pub chart_type: &'static str,
    pub annotations: Vec<ChartAnnotation>,
    pub description: String,
}

impl ChartAnnotationSummary {
    pub(crate) fn new(chart_type: &'static str, annotations: Vec<ChartAnnotation>) -> Self {
        let count = annotations.len();
        let mut target_kinds = annotations
            .iter()
            .map(|annotation| annotation.target.kind())
            .collect::<Vec<_>>();
        target_kinds.sort_unstable();
        target_kinds.dedup();
        let description = if count == 0 {
            format!("{chart_type} chart has no annotations.")
        } else {
            format!(
                "{chart_type} chart has {count} annotations across {} target types: {}.",
                target_kinds.len(),
                target_kinds.join(", ")
            )
        };

        Self {
            chart_type,
            annotations,
            description,
        }
    }

    pub fn annotation_count(&self) -> usize {
        self.annotations.len()
    }
}

#[derive(Clone)]
struct PreparedArrow {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    color: Rgba,
    stroke_width: f32,
}

/// Render `ChartAnnotation`s as a GPUI overlay inside a plot area of size `(plot_width, plot_height)`.
pub(crate) fn render_annotations_gpui<XS, YS>(
    annotations: &[ChartAnnotation],
    x_scale: &XS,
    y_scale: &YS,
    categories: Option<&[String]>,
    plot_width: f32,
    plot_height: f32,
) -> Option<AnyElement>
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    if annotations.is_empty() || plot_width <= 0.0 || plot_height <= 0.0 {
        return None;
    }

    let mut overlay = div().absolute().inset_0().size_full();
    let mut arrows: Vec<PreparedArrow> = Vec::new();

    for ann in annotations {
        let hex = ann.color.unwrap_or(0x374151);
        let base_rgba = D3Color::from_hex(hex).to_rgba();
        let stroke_w = ann.stroke_width.unwrap_or(1.5);
        let font_cfg = GlyphTextConfig::horizontal(10.0, base_rgba);

        match (&ann.shape, &ann.target) {
            (ChartAnnotationShape::HRect { y0, y1 }, _) => {
                let py0 = (y_scale.scale(*y0) as f32).clamp(0.0, plot_height);
                let py1 = (y_scale.scale(*y1) as f32).clamp(0.0, plot_height);
                let top = py0.min(py1);
                let h = (py0 - py1).abs().max(1.0);
                let mut fill = base_rgba;
                fill.a = ann.opacity.unwrap_or(0.18);
                overlay = overlay.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(top))
                        .w(px(plot_width))
                        .h(px(h))
                        .bg(fill),
                );
                if !ann.label.is_empty() {
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(px(6.0))
                            .top(px((top + 2.0).min((plot_height - 14.0).max(0.0))))
                            .child(render_glyph_text(&ann.label, &font_cfg)),
                    );
                }
            }
            (ChartAnnotationShape::VRect { x0, x1 }, _) => {
                let px0 = (x_scale.scale(*x0) as f32).clamp(0.0, plot_width);
                let px1 = (x_scale.scale(*x1) as f32).clamp(0.0, plot_width);
                let left = px0.min(px1);
                let w = (px0 - px1).abs().max(1.0);
                let mut fill = base_rgba;
                fill.a = ann.opacity.unwrap_or(0.18);
                overlay = overlay.child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top_0()
                        .w(px(w))
                        .h(px(plot_height))
                        .bg(fill),
                );
                if !ann.label.is_empty() {
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(px((left + 4.0).min((plot_width - 20.0).max(0.0))))
                            .top(px(4.0))
                            .child(render_glyph_text(&ann.label, &font_cfg)),
                    );
                }
            }
            (ChartAnnotationShape::HLine { y }, _) | (_, ChartAnnotationTarget::YValue { y }) => {
                let py = y_scale.scale(*y) as f32;
                if py >= 0.0 && py <= plot_height {
                    let mut stroke = base_rgba;
                    stroke.a = ann.opacity.unwrap_or(0.85);
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px((py - stroke_w * 0.5).max(0.0)))
                            .w(px(plot_width))
                            .h(px(stroke_w))
                            .bg(stroke),
                    );
                    if !ann.label.is_empty() {
                        overlay = overlay.child(
                            div()
                                .absolute()
                                .left(px(6.0))
                                .top(px((py - 14.0).max(2.0)))
                                .child(render_glyph_text(&ann.label, &font_cfg)),
                        );
                    }
                }
            }
            (ChartAnnotationShape::VLine { x }, _) | (_, ChartAnnotationTarget::XValue { x }) => {
                let px_x = x_scale.scale(*x) as f32;
                if px_x >= 0.0 && px_x <= plot_width {
                    let mut stroke = base_rgba;
                    stroke.a = ann.opacity.unwrap_or(0.85);
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(px((px_x - stroke_w * 0.5).max(0.0)))
                            .top_0()
                            .w(px(stroke_w))
                            .h(px(plot_height))
                            .bg(stroke),
                    );
                    if !ann.label.is_empty() {
                        overlay = overlay.child(
                            div()
                                .absolute()
                                .left(px((px_x + 4.0).min((plot_width - 24.0).max(0.0))))
                                .top(px(4.0))
                                .child(render_glyph_text(&ann.label, &font_cfg)),
                        );
                    }
                }
            }
            (
                ChartAnnotationShape::Arrow {
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                },
                _,
            ) => {
                let x0 = x_scale.scale(*from_x) as f32;
                let y0 = y_scale.scale(*from_y) as f32;
                let x1 = x_scale.scale(*to_x) as f32;
                let y1 = y_scale.scale(*to_y) as f32;
                let mut stroke = base_rgba;
                stroke.a = ann.opacity.unwrap_or(0.9);
                arrows.push(PreparedArrow {
                    x0,
                    y0,
                    x1,
                    y1,
                    color: stroke,
                    stroke_width: stroke_w,
                });
                if !ann.label.is_empty() {
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(px((x0 + 4.0).clamp(0.0, (plot_width - 20.0).max(0.0))))
                            .top(px((y0 - 14.0).clamp(0.0, (plot_height - 14.0).max(0.0))))
                            .px_1()
                            .bg(hsla(0.0, 0.0, 1.0, 0.85))
                            .rounded(px(2.0))
                            .child(render_glyph_text(&ann.label, &font_cfg)),
                    );
                }
            }
            (ChartAnnotationShape::Text, ChartAnnotationTarget::Point { x, y }) => {
                let px_x = x_scale.scale(*x) as f32;
                let py_y = y_scale.scale(*y) as f32;
                if px_x >= 0.0 && px_x <= plot_width && py_y >= 0.0 && py_y <= plot_height {
                    let mut dot = base_rgba;
                    dot.a = ann.opacity.unwrap_or(0.95);
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(px(px_x - 3.0))
                            .top(px(py_y - 3.0))
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded(px(3.0))
                            .bg(dot),
                    );
                    if !ann.label.is_empty() {
                        overlay = overlay.child(
                            div()
                                .absolute()
                                .left(px((px_x + 5.0).min((plot_width - 20.0).max(0.0))))
                                .top(px((py_y - 14.0).max(0.0)))
                                .px_1()
                                .bg(hsla(0.0, 0.0, 1.0, 0.85))
                                .rounded(px(2.0))
                                .child(render_glyph_text(&ann.label, &font_cfg)),
                        );
                    }
                }
            }
            (ChartAnnotationShape::Text, ChartAnnotationTarget::Category { category }) => {
                if let Some(cats) = categories
                    && let Some(idx) = cats.iter().position(|c| c == category)
                {
                    let slot = plot_width / cats.len().max(1) as f32;
                    let cx = slot * (idx as f32 + 0.5);
                    let mut stroke = base_rgba;
                    stroke.a = ann.opacity.unwrap_or(0.85);
                    overlay = overlay.child(
                        div()
                            .absolute()
                            .left(px((cx - stroke_w * 0.5).max(0.0)))
                            .top_0()
                            .w(px(stroke_w))
                            .h(px(plot_height))
                            .bg(stroke),
                    );
                    if !ann.label.is_empty() {
                        overlay = overlay.child(
                            div()
                                .absolute()
                                .left(px((cx + 4.0).min((plot_width - 24.0).max(0.0))))
                                .top(px(6.0))
                                .px_1()
                                .bg(hsla(0.0, 0.0, 1.0, 0.85))
                                .rounded(px(2.0))
                                .child(render_glyph_text(&ann.label, &font_cfg)),
                        );
                    }
                }
            }
        }
    }

    if !arrows.is_empty() {
        let arrows: Arc<[PreparedArrow]> = arrows.into();
        overlay = overlay.child(
            canvas(
                move |_bounds, _window, _cx| Arc::clone(&arrows),
                move |bounds, arrows, window, _cx| {
                    let ox: f32 = bounds.origin.x.into();
                    let oy: f32 = bounds.origin.y.into();
                    for arrow in arrows.iter() {
                        let mut line_builder = PathBuilder::stroke(px(arrow.stroke_width));
                        line_builder.move_to(point(px(ox + arrow.x0), px(oy + arrow.y0)));
                        line_builder.line_to(point(px(ox + arrow.x1), px(oy + arrow.y1)));
                        if let Ok(path) = line_builder.build() {
                            window.paint_path(path, arrow.color);
                        }

                        let dx = arrow.x1 - arrow.x0;
                        let dy = arrow.y1 - arrow.y0;
                        let len = dx.hypot(dy);
                        if len > 1e-3 {
                            let ux = dx / len;
                            let uy = dy / len;
                            let head_len = 7.0_f32;
                            let head_half_w = 3.5_f32;
                            let bx = arrow.x1 - ux * head_len;
                            let by = arrow.y1 - uy * head_len;
                            let mut head = PathBuilder::fill();
                            head.move_to(point(px(ox + arrow.x1), px(oy + arrow.y1)));
                            head.line_to(point(
                                px(ox + bx - uy * head_half_w),
                                px(oy + by + ux * head_half_w),
                            ));
                            head.line_to(point(
                                px(ox + bx + uy * head_half_w),
                                px(oy + by - ux * head_half_w),
                            ));
                            head.close();
                            if let Ok(path) = head.build() {
                                window.paint_path(path, arrow.color);
                            }
                        }
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
    }

    Some(overlay.into_any_element())
}

/// Append SVG markup for `ChartAnnotation`s inside plot rectangle `(left, top, right, bottom)`.
pub(crate) fn render_annotations_svg(
    svg: &mut String,
    annotations: &[ChartAnnotation],
    map_x: impl Fn(f64) -> f32,
    map_y: impl Fn(f64) -> f32,
    categories: Option<&[String]>,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
) {
    if annotations.is_empty() {
        return;
    }

    let plot_w = (right - left).max(0.0);
    let plot_h = (bottom - top).max(0.0);
    svg.push_str("<g class=\"gpui-px-annotations\">\n");

    for ann in annotations {
        let color_hex = format!("#{:06x}", ann.color.unwrap_or(0x374151) & 0x00ff_ffff);
        let stroke_w = ann.stroke_width.unwrap_or(1.5);
        let escaped_id = crate::static_export::escape_xml(&ann.id);
        let escaped_label = crate::static_export::escape_xml(&ann.label);

        match (&ann.shape, &ann.target) {
            (ChartAnnotationShape::HRect { y0, y1 }, _) => {
                let py0 = map_y(*y0).clamp(top, bottom);
                let py1 = map_y(*y1).clamp(top, bottom);
                let rect_y = py0.min(py1);
                let rect_h = (py0 - py1).abs().max(1.0);
                let opacity = ann.opacity.unwrap_or(0.18);
                let _ = writeln!(
                    svg,
                    "<rect class=\"gpui-px-annotation-hrect\" data-id=\"{escaped_id}\" x=\"{left:.2}\" y=\"{rect_y:.2}\" width=\"{plot_w:.2}\" height=\"{rect_h:.2}\" fill=\"{color_hex}\" opacity=\"{opacity:.3}\"/>"
                );
                if !ann.label.is_empty() {
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                        left + 6.0,
                        rect_y + 12.0
                    );
                }
            }
            (ChartAnnotationShape::VRect { x0, x1 }, _) => {
                let px0 = map_x(*x0).clamp(left, right);
                let px1 = map_x(*x1).clamp(left, right);
                let rect_x = px0.min(px1);
                let rect_w = (px0 - px1).abs().max(1.0);
                let opacity = ann.opacity.unwrap_or(0.18);
                let _ = writeln!(
                    svg,
                    "<rect class=\"gpui-px-annotation-vrect\" data-id=\"{escaped_id}\" x=\"{rect_x:.2}\" y=\"{top:.2}\" width=\"{rect_w:.2}\" height=\"{plot_h:.2}\" fill=\"{color_hex}\" opacity=\"{opacity:.3}\"/>"
                );
                if !ann.label.is_empty() {
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                        rect_x + 4.0,
                        top + 12.0
                    );
                }
            }
            (ChartAnnotationShape::HLine { y }, _) | (_, ChartAnnotationTarget::YValue { y }) => {
                let py = map_y(*y);
                let opacity = ann.opacity.unwrap_or(0.85);
                let _ = writeln!(
                    svg,
                    "<line class=\"gpui-px-annotation-hline\" data-id=\"{escaped_id}\" x1=\"{left:.2}\" y1=\"{py:.2}\" x2=\"{right:.2}\" y2=\"{py:.2}\" stroke=\"{color_hex}\" stroke-width=\"{stroke_w:.2}\" stroke-dasharray=\"4,3\" opacity=\"{opacity:.3}\"/>"
                );
                if !ann.label.is_empty() {
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                        left + 6.0,
                        (py - 4.0).max(top + 10.0)
                    );
                }
            }
            (ChartAnnotationShape::VLine { x }, _) | (_, ChartAnnotationTarget::XValue { x }) => {
                let px_x = map_x(*x);
                let opacity = ann.opacity.unwrap_or(0.85);
                let _ = writeln!(
                    svg,
                    "<line class=\"gpui-px-annotation-vline\" data-id=\"{escaped_id}\" x1=\"{px_x:.2}\" y1=\"{top:.2}\" x2=\"{px_x:.2}\" y2=\"{bottom:.2}\" stroke=\"{color_hex}\" stroke-width=\"{stroke_w:.2}\" stroke-dasharray=\"4,3\" opacity=\"{opacity:.3}\"/>"
                );
                if !ann.label.is_empty() {
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                        px_x + 4.0,
                        top + 12.0
                    );
                }
            }
            (
                ChartAnnotationShape::Arrow {
                    from_x,
                    from_y,
                    to_x,
                    to_y,
                },
                _,
            ) => {
                let x0 = map_x(*from_x);
                let y0 = map_y(*from_y);
                let x1 = map_x(*to_x);
                let y1 = map_y(*to_y);
                let opacity = ann.opacity.unwrap_or(0.9);
                let _ = writeln!(
                    svg,
                    "<line class=\"gpui-px-annotation-arrow\" data-id=\"{escaped_id}\" x1=\"{x0:.2}\" y1=\"{y0:.2}\" x2=\"{x1:.2}\" y2=\"{y1:.2}\" stroke=\"{color_hex}\" stroke-width=\"{stroke_w:.2}\" opacity=\"{opacity:.3}\"/>"
                );
                let dx = x1 - x0;
                let dy = y1 - y0;
                let len = dx.hypot(dy);
                if len > 1e-3 {
                    let ux = dx / len;
                    let uy = dy / len;
                    let bx = x1 - ux * 7.0;
                    let by = y1 - uy * 7.0;
                    let p1x = bx - uy * 3.5;
                    let p1y = by + ux * 3.5;
                    let p2x = bx + uy * 3.5;
                    let p2y = by - ux * 3.5;
                    let _ = writeln!(
                        svg,
                        "<polygon class=\"gpui-px-annotation-arrowhead\" points=\"{x1:.2},{y1:.2} {p1x:.2},{p1y:.2} {p2x:.2},{p2y:.2}\" fill=\"{color_hex}\" opacity=\"{opacity:.3}\"/>"
                    );
                }
                if !ann.label.is_empty() {
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                        x0 + 4.0,
                        y0 - 4.0
                    );
                }
            }
            (ChartAnnotationShape::Text, ChartAnnotationTarget::Point { x, y }) => {
                let px_x = map_x(*x);
                let py_y = map_y(*y);
                let opacity = ann.opacity.unwrap_or(0.95);
                let _ = writeln!(
                    svg,
                    "<circle class=\"gpui-px-annotation-point\" data-id=\"{escaped_id}\" cx=\"{px_x:.2}\" cy=\"{py_y:.2}\" r=\"3\" fill=\"{color_hex}\" opacity=\"{opacity:.3}\"/>"
                );
                if !ann.label.is_empty() {
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                        px_x + 5.0,
                        py_y - 5.0
                    );
                }
            }
            (ChartAnnotationShape::Text, ChartAnnotationTarget::Category { category }) => {
                if let Some(cats) = categories
                    && let Some(idx) = cats.iter().position(|c| c == category)
                {
                    let slot = plot_w / cats.len().max(1) as f32;
                    let cx = left + slot * (idx as f32 + 0.5);
                    let opacity = ann.opacity.unwrap_or(0.85);
                    let _ = writeln!(
                        svg,
                        "<line class=\"gpui-px-annotation-category\" data-id=\"{escaped_id}\" x1=\"{cx:.2}\" y1=\"{top:.2}\" x2=\"{cx:.2}\" y2=\"{bottom:.2}\" stroke=\"{color_hex}\" stroke-width=\"{stroke_w:.2}\" stroke-dasharray=\"4,3\" opacity=\"{opacity:.3}\"/>"
                    );
                    if !ann.label.is_empty() {
                        let _ = writeln!(
                            svg,
                            "<text class=\"gpui-px-annotation-label\" x=\"{:.2}\" y=\"{:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"{color_hex}\">{escaped_label}</text>",
                            cx + 4.0,
                            top + 12.0
                        );
                    }
                }
            }
        }
    }

    svg.push_str("</g>\n");
}
