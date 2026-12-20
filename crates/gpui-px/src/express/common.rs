//! Shared scene primitives, GPUI/Vello/Canvas renderer, and deterministic SVG exporter
//! for `gpui-px::express` chart builders.

use crate::colorbar::Colorbar;
use crate::error::ChartError;
use crate::line::{ChartTheme, LegendPosition};
use crate::StaticSvgOptions;
use crate::{
    ChartAccessibilitySummary, ChartSize, DEFAULT_HEIGHT, DEFAULT_TITLE_FONT_SIZE, DEFAULT_WIDTH,
    TITLE_AREA_HEIGHT, apply_chart_size, default_design, resolved_chart_dimensions,
    validate_dimensions,
};
use d3rs::color::D3Color;
use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::shape::Path as D3Path;
use d3rs::shape::path::{PathBuilder as D3PathBuilder, PathCommand};
use d3rs::text::{GlyphTextConfig, render_glyph_text};
use gpui::prelude::*;
use gpui::{ElementId, IntoElement, PathBuilder, Rgba, canvas, div, hsla, point, px};
use gpui_design::DesignSystem;
use std::fmt::Write;
use std::panic::Location;
use std::sync::Arc;

/// Default 10-color Plotly Express categorical palette.
pub const EXPRESS_PALETTE: [u32; 10] = [
    0x1f77b4, 0xff7f0e, 0x2ca02c, 0xd62728, 0x9467bd, 0x8c564b, 0xe377c2, 0x7f7f7f, 0xbcbd22,
    0x17becf,
];

#[inline]
pub(crate) fn palette_color(custom: Option<&[u32]>, index: usize) -> u32 {
    if let Some(colors) = custom
        && !colors.is_empty()
    {
        return colors[index % colors.len()];
    }
    EXPRESS_PALETTE[index % EXPRESS_PALETTE.len()]
}

#[inline]
pub(crate) fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub(crate) fn validate_svg_options(options: StaticSvgOptions) -> Result<(), ChartError> {
    validate_dimensions(options.width, options.height)?;
    for (field, value) in [
        ("margin_left", options.margin_left),
        ("margin_right", options.margin_right),
        ("margin_top", options.margin_top),
        ("margin_bottom", options.margin_bottom),
    ] {
        if !value.is_finite() || value < 0.0 {
            return Err(ChartError::InvalidDimension { field, value });
        }
    }
    let right = options.width - options.margin_right;
    let bottom = options.height - options.margin_bottom;
    if right <= options.margin_left || bottom <= options.margin_top {
        return Err(ChartError::InvalidDimension {
            field: "width",
            value: options.width,
        });
    }
    Ok(())
}

pub(crate) fn svg_header(options: StaticSvgOptions) -> String {
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.0}\" height=\"{:.0}\" viewBox=\"0 0 {:.0} {:.0}\" role=\"img\">",
        options.width, options.height, options.width, options.height
    );
    if let Some(background) = options.background {
        let _ = writeln!(
            svg,
            "<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>",
            hex_string(background)
        );
    }
    svg
}

pub(crate) fn draw_svg_title(svg: &mut String, title: Option<&str>, width: f32) {
    if let Some(title) = title {
        let escaped = escape_xml(title);
        let _ = writeln!(
            svg,
            "<title>{escaped}</title><text x=\"{:.2}\" y=\"24\" text-anchor=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"16\" fill=\"#222\">{escaped}</text>",
            width / 2.0,
        );
    }
}

#[inline]
pub(crate) fn d3_color_to_u32(color: D3Color) -> u32 {
    let r = (color.r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let g = (color.g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let b = (color.b.clamp(0.0, 1.0) * 255.0).round() as u32;
    (r << 16) | (g << 8) | b
}

#[inline]
pub(crate) fn hex_string(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0x00ff_ffff)
}

#[inline]
pub(crate) fn u32_to_rgba(rgb_hex: u32, alpha: f32) -> Rgba {
    let mut c = D3Color::from_hex(rgb_hex).to_rgba();
    c.a = alpha.clamp(0.0, 1.0);
    c
}

#[inline]
pub(crate) fn darken_u32(rgb_hex: u32, factor: f32) -> u32 {
    let c = D3Color::from_hex(rgb_hex);
    let f = factor.clamp(0.0, 1.0);
    d3_color_to_u32(D3Color {
        r: c.r * f,
        g: c.g * f,
        b: c.b * f,
        a: c.a,
    })
}

/// Common trait implemented by all built `gpui-px::express` chart types.
pub trait ExpressChart: IntoElement + Clone {
    /// Export deterministic SVG markup for this chart.
    fn to_svg(&self) -> String;

    /// Export deterministic SVG markup at an explicit viewport size.
    fn to_svg_sized(&self, width: f32, height: f32) -> Result<String, ChartError>;

    /// Render a GPUI `AnyElement` scaled to fit `(width, height)` (used by `FacetGrid`).
    fn render_sized(&self, width: f32, height: f32) -> gpui::AnyElement;

    /// Structured accessibility summary for screen readers and QA.
    fn accessibility_summary(&self) -> ChartAccessibilitySummary;
}

/// Horizontal text alignment for scene text primitives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum TextAnchor {
    Start,
    Middle,
    End,
}

impl TextAnchor {
    fn svg_attr(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Middle => "middle",
            Self::End => "end",
        }
    }
}

/// Legend entry displayed alongside a chart.
#[derive(Debug, Clone)]
pub(crate) struct LegendEntry {
    pub label: String,
    pub color: u32,
}

/// Vector drawing primitive in plot-local pixel coordinates `[0..plot_width] × [0..plot_height]`.
#[derive(Debug, Clone)]
pub(crate) enum DrawPrimitive {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        rx: f64,
        fill: Option<(u32, f32)>,
        stroke: Option<(u32, f32, f32)>,
        title: Option<String>,
    },
    Circle {
        cx: f64,
        cy: f64,
        r: f64,
        fill: Option<(u32, f32)>,
        stroke: Option<(u32, f32, f32)>,
        title: Option<String>,
    },
    Line {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        stroke: (u32, f32, f32),
        dash: Option<[f64; 2]>,
    },
    Polyline {
        points: Vec<(f64, f64)>,
        closed: bool,
        fill: Option<(u32, f32)>,
        stroke: Option<(u32, f32, f32)>,
        title: Option<String>,
    },
    PolygonRings {
        rings: Vec<Vec<(f64, f64)>>,
        even_odd: bool,
        fill: Option<(u32, f32)>,
        stroke: Option<(u32, f32, f32)>,
        title: Option<String>,
    },
    SvgPath {
        d: String,
        subpaths: Vec<(Vec<(f64, f64)>, bool)>,
        fill: Option<(u32, f32)>,
        stroke: Option<(u32, f32, f32)>,
        title: Option<String>,
    },
    Text {
        x: f64,
        y: f64,
        text: String,
        font_size: f32,
        color: u32,
        opacity: f32,
        anchor: TextAnchor,
    },
}

/// Shared builder configuration across all Express chart builders.
#[derive(Clone)]
pub(crate) struct ExpressStyle {
    pub id: Option<ElementId>,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    pub caller: &'static Location<'static>,
    pub title: Option<String>,
    pub x_label: Option<String>,
    pub y_label: Option<String>,
    pub width: f32,
    pub height: f32,
    pub chart_size: ChartSize,
    pub theme: ChartTheme,
    pub design: Option<Arc<DesignSystem>>,
    pub renderer_2d: Renderer2D,
    pub vello_backend: VelloBackend,
    pub opacity: f32,
    pub show_grid: bool,
    pub show_legend: bool,
    pub legend_position: LegendPosition,
}

impl Default for ExpressStyle {
    #[track_caller]
    fn default() -> Self {
        Self {
            id: None,
            caller: Location::caller(),
            title: None,
            x_label: None,
            y_label: None,
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            chart_size: ChartSize::default(),
            theme: ChartTheme::default(),
            design: None,
            renderer_2d: Renderer2D::default(),
            vello_backend: VelloBackend::default(),
            opacity: 0.85,
            show_grid: true,
            show_legend: true,
            legend_position: LegendPosition::Right,
        }
    }
}

impl ExpressStyle {
    #[track_caller]
    pub fn with_defaults(opacity: f32, show_legend: bool) -> Self {
        Self {
            opacity,
            show_legend,
            ..Self::default()
        }
    }

    pub fn layout_dimensions(&self) -> Result<(f32, f32), ChartError> {
        let (w, h) = resolved_chart_dimensions(self.chart_size);
        validate_dimensions(w, h)?;
        Ok((w, h))
    }

    pub fn plot_dimensions(&self, has_colorbar: bool) -> Result<(f32, f32, f32), ChartError> {
        let (w, h) = self.layout_dimensions()?;
        let title_h = if self.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };
        let colorbar_w = if has_colorbar { 76.0 } else { 0.0 };
        let plot_w = (w - colorbar_w).max(20.0);
        let plot_h = (h - title_h).max(20.0);
        Ok((plot_w, plot_h, title_h))
    }
}

/// Plot-area coordinate box inside `[0..plot_width] × [0..plot_height]`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlotBox {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

impl PlotBox {
    pub fn from_plot_size(
        plot_width: f32,
        plot_height: f32,
        has_x_label: bool,
        has_y_label: bool,
        has_legend: bool,
    ) -> Self {
        let pw = f64::from(plot_width);
        let ph = f64::from(plot_height);
        let left = (if has_y_label { 64.0_f64 } else { 50.0_f64 }).min(pw * 0.3);
        let right_pad = (if has_legend { 96.0_f64 } else { 20.0_f64 }).min(pw * 0.35);
        let top = 16.0_f64.min(ph * 0.2);
        let bottom_pad = (if has_x_label { 48.0_f64 } else { 34.0_f64 }).min(ph * 0.3);
        let right = (pw - right_pad).max(left + 16.0);
        let bottom = (ph - bottom_pad).max(top + 16.0);
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[inline]
    pub fn width(self) -> f64 {
        (self.right - self.left).max(1.0)
    }

    #[inline]
    pub fn height(self) -> f64 {
        (self.bottom - self.top).max(1.0)
    }

    #[inline]
    pub fn map_x(self, value: f64, domain: (f64, f64)) -> f64 {
        let span = domain.1 - domain.0;
        if span.abs() <= f64::EPSILON {
            f64::midpoint(self.left, self.right)
        } else {
            self.left + ((value - domain.0) / span) * self.width()
        }
    }

    #[inline]
    pub fn map_y(self, value: f64, domain: (f64, f64)) -> f64 {
        let span = domain.1 - domain.0;
        if span.abs() <= f64::EPSILON {
            f64::midpoint(self.top, self.bottom)
        } else {
            self.bottom - ((value - domain.0) / span) * self.height()
        }
    }
}

#[inline]
pub(crate) fn format_axis_num(value: f64) -> String {
    if value.abs() < 1e-9 {
        "0".to_string()
    } else if value.abs() >= 1_000.0 || value.abs() < 0.01 {
        format!("{value:.2e}")
    } else if (value - value.round()).abs() < 1e-6 {
        format!("{:.0}", value.round())
    } else {
        format!("{value:.2}")
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_cartesian_axes(
    prims: &mut Vec<DrawPrimitive>,
    pbox: PlotBox,
    x_domain: Option<(f64, f64)>,
    x_categories: Option<&[String]>,
    y_domain: Option<(f64, f64)>,
    y_categories: Option<&[String]>,
    x_label: Option<&str>,
    y_label: Option<&str>,
    show_grid: bool,
) {
    let grid_stroke = (0xe2e8f0, 1.0_f32, 1.0_f32);
    let axis_stroke = (0x64748b, 1.0_f32, 1.0_f32);
    let label_color = 0x475569;

    if let Some((y0, y1)) = y_domain {
        for step in 0..=4 {
            let t = f64::from(step) / 4.0;
            let val = y0 + (y1 - y0) * t;
            let py = pbox.map_y(val, (y0, y1));
            if show_grid {
                prims.push(DrawPrimitive::Line {
                    x1: pbox.left,
                    y1: py,
                    x2: pbox.right,
                    y2: py,
                    stroke: grid_stroke,
                    dash: None,
                });
            }
            prims.push(DrawPrimitive::Text {
                x: pbox.left - 6.0,
                y: py,
                text: format_axis_num(val),
                font_size: 10.0,
                color: label_color,
                opacity: 1.0,
                anchor: TextAnchor::End,
            });
        }
    } else if let Some(cats) = y_categories {
        let n = cats.len().max(1) as f64;
        for (idx, cat) in cats.iter().enumerate() {
            let py = pbox.top + ((idx as f64 + 0.5) / n) * pbox.height();
            if show_grid {
                prims.push(DrawPrimitive::Line {
                    x1: pbox.left,
                    y1: py,
                    x2: pbox.right,
                    y2: py,
                    stroke: grid_stroke,
                    dash: None,
                });
            }
            prims.push(DrawPrimitive::Text {
                x: pbox.left - 8.0,
                y: py,
                text: cat.clone(),
                font_size: 10.0,
                color: label_color,
                opacity: 1.0,
                anchor: TextAnchor::End,
            });
        }
    }

    if let Some((x0, x1)) = x_domain {
        for step in 0..=4 {
            let t = f64::from(step) / 4.0;
            let val = x0 + (x1 - x0) * t;
            let px_x = pbox.map_x(val, (x0, x1));
            if show_grid {
                prims.push(DrawPrimitive::Line {
                    x1: px_x,
                    y1: pbox.top,
                    x2: px_x,
                    y2: pbox.bottom,
                    stroke: grid_stroke,
                    dash: None,
                });
            }
            prims.push(DrawPrimitive::Text {
                x: px_x,
                y: pbox.bottom + 15.0,
                text: format_axis_num(val),
                font_size: 10.0,
                color: label_color,
                opacity: 1.0,
                anchor: TextAnchor::Middle,
            });
        }
    } else if let Some(cats) = x_categories {
        let n = cats.len().max(1) as f64;
        for (idx, cat) in cats.iter().enumerate() {
            let px_x = pbox.left + ((idx as f64 + 0.5) / n) * pbox.width();
            prims.push(DrawPrimitive::Text {
                x: px_x,
                y: pbox.bottom + 15.0,
                text: cat.clone(),
                font_size: 10.0,
                color: label_color,
                opacity: 1.0,
                anchor: TextAnchor::Middle,
            });
        }
    }

    // Bottom & Left axis lines
    prims.push(DrawPrimitive::Line {
        x1: pbox.left,
        y1: pbox.bottom,
        x2: pbox.right,
        y2: pbox.bottom,
        stroke: axis_stroke,
        dash: None,
    });
    prims.push(DrawPrimitive::Line {
        x1: pbox.left,
        y1: pbox.top,
        x2: pbox.left,
        y2: pbox.bottom,
        stroke: axis_stroke,
        dash: None,
    });

    if let Some(xl) = x_label
        && !xl.is_empty()
    {
        prims.push(DrawPrimitive::Text {
            x: f64::midpoint(pbox.left, pbox.right),
            y: pbox.bottom + 32.0,
            text: xl.to_string(),
            font_size: 11.0,
            color: 0x1e293b,
            opacity: 1.0,
            anchor: TextAnchor::Middle,
        });
    }
    if let Some(yl) = y_label
        && !yl.is_empty()
    {
        prims.push(DrawPrimitive::Text {
            x: 8.0,
            y: pbox.top - 6.0,
            text: yl.to_string(),
            font_size: 11.0,
            color: 0x1e293b,
            opacity: 1.0,
            anchor: TextAnchor::Start,
        });
    }
}

/// Convert an SVG path string `d` into flattened `(points, closed)` subpaths for GPUI `canvas`.
pub(crate) fn svg_path_to_subpaths(d: &str) -> Vec<(Vec<(f64, f64)>, bool)> {
    let Ok(parsed) = D3Path::from_svg_path(d) else {
        return Vec::new();
    };
    d3_path_to_subpaths(&parsed, 0.75)
}

/// Convert a `d3rs::shape::Path` into flattened `(points, closed)` subpaths.
pub(crate) fn d3_path_to_subpaths(path: &D3Path, tolerance: f64) -> Vec<(Vec<(f64, f64)>, bool)> {
    let mut subpaths = Vec::new();
    let mut builder: Option<D3PathBuilder> = None;
    let mut current_closed = false;

    let flush = |b: Option<D3PathBuilder>,
                 closed: bool,
                 out: &mut Vec<(Vec<(f64, f64)>, bool)>| {
        if let Some(pb) = b {
            let pts: Vec<(f64, f64)> = pb
                .build()
                .flatten(tolerance)
                .into_iter()
                .filter(|p| p.x.is_finite() && p.y.is_finite())
                .map(|p| (p.x, p.y))
                .collect();
            if pts.len() >= 2 {
                out.push((pts, closed));
            }
        }
    };

    for &cmd in path.commands() {
        match cmd {
            PathCommand::MoveTo { x, y } => {
                flush(builder.take(), current_closed, &mut subpaths);
                current_closed = false;
                builder = Some(D3PathBuilder::new().move_to(x, y));
            }
            PathCommand::LineTo { x, y } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.line_to(x, y));
                }
            }
            PathCommand::HorizontalLineTo { x } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.horizontal_line_to(x));
                }
            }
            PathCommand::VerticalLineTo { y } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.vertical_line_to(y));
                }
            }
            PathCommand::QuadraticCurveTo { x1, y1, x, y } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.quadratic_curve_to(x1, y1, x, y));
                }
            }
            PathCommand::CubicCurveTo {
                x1,
                y1,
                x2,
                y2,
                x,
                y,
            } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.cubic_curve_to(x1, y1, x2, y2, x, y));
                }
            }
            PathCommand::Arc {
                x,
                y,
                radius,
                start_angle,
                end_angle,
                anticlockwise,
            } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.arc(x, y, radius, start_angle, end_angle, anticlockwise));
                } else {
                    builder = Some(
                        D3PathBuilder::new().arc(
                            x,
                            y,
                            radius,
                            start_angle,
                            end_angle,
                            anticlockwise,
                        ),
                    );
                }
            }
            PathCommand::EllipticalArc {
                rx,
                ry,
                x_axis_rotation,
                large_arc,
                sweep,
                x,
                y,
            } => {
                if let Some(pb) = builder.take() {
                    builder = Some(pb.elliptical_arc(
                        rx,
                        ry,
                        x_axis_rotation,
                        large_arc,
                        sweep,
                        x,
                        y,
                    ));
                }
            }
            PathCommand::Rect {
                x,
                y,
                width,
                height,
            } => {
                flush(builder.take(), current_closed, &mut subpaths);
                subpaths.push((
                    vec![
                        (x, y),
                        (x + width, y),
                        (x + width, y + height),
                        (x, y + height),
                        (x, y),
                    ],
                    true,
                ));
                current_closed = false;
            }
            PathCommand::ClosePath => {
                if let Some(pb) = builder.take() {
                    current_closed = true;
                    builder = Some(pb.close_path());
                }
            }
        }
    }
    flush(builder.take(), current_closed, &mut subpaths);
    subpaths
}

/// Prepared, validated, cloneable chart backing all Express chart types.
#[derive(Clone)]
pub(crate) struct PreparedExpressChart {
    pub chart_class: &'static str,
    pub style: ExpressStyle,
    pub plot_width: f32,
    pub plot_height: f32,
    pub title_height: f32,
    pub primitives: Arc<[DrawPrimitive]>,
    pub legend: Arc<[LegendEntry]>,
    pub colorbar: Option<Colorbar>,
    pub summary: ChartAccessibilitySummary,
}

#[cfg(feature = "vello")]
fn hash_optional_fill(key: &mut d3rs::vello2d::SceneCacheKey, fill: Option<(u32, f32)>) {
    match fill {
        Some((color, alpha)) => {
            key.add(1u8).add(color).add_f32(alpha);
        }
        None => {
            key.add(0u8);
        }
    }
}

#[cfg(feature = "vello")]
fn hash_optional_stroke(key: &mut d3rs::vello2d::SceneCacheKey, stroke: Option<(u32, f32, f32)>) {
    match stroke {
        Some((color, width, alpha)) => {
            key.add(1u8).add(color).add_f32(width).add_f32(alpha);
        }
        None => {
            key.add(0u8);
        }
    }
}

#[cfg(feature = "vello")]
fn hash_draw_primitive(key: &mut d3rs::vello2d::SceneCacheKey, prim: &DrawPrimitive) {
    match prim {
        DrawPrimitive::Rect {
            x,
            y,
            w,
            h,
            rx,
            fill,
            stroke,
            ..
        } => {
            key.add(0u8)
                .add_f64(*x)
                .add_f64(*y)
                .add_f64(*w)
                .add_f64(*h)
                .add_f64(*rx);
            hash_optional_fill(key, *fill);
            hash_optional_stroke(key, *stroke);
        }
        DrawPrimitive::Circle {
            cx,
            cy,
            r,
            fill,
            stroke,
            ..
        } => {
            key.add(1u8).add_f64(*cx).add_f64(*cy).add_f64(*r);
            hash_optional_fill(key, *fill);
            hash_optional_stroke(key, *stroke);
        }
        DrawPrimitive::Line {
            x1,
            y1,
            x2,
            y2,
            stroke,
            dash,
        } => {
            key.add(2u8)
                .add_f64(*x1)
                .add_f64(*y1)
                .add_f64(*x2)
                .add_f64(*y2);
            hash_optional_stroke(key, Some(*stroke));
            match dash {
                Some([d0, d1]) => {
                    key.add(1u8).add_f64(*d0).add_f64(*d1);
                }
                None => {
                    key.add(0u8);
                }
            }
        }
        DrawPrimitive::Polyline {
            points,
            closed,
            fill,
            stroke,
            ..
        } => {
            key.add(3u8).add(points.len()).add(*closed);
            for &(px_x, px_y) in points {
                key.add_f64(px_x).add_f64(px_y);
            }
            hash_optional_fill(key, *fill);
            hash_optional_stroke(key, *stroke);
        }
        DrawPrimitive::PolygonRings {
            rings,
            even_odd,
            fill,
            stroke,
            ..
        } => {
            key.add(4u8).add(rings.len()).add(*even_odd);
            for ring in rings {
                key.add(ring.len());
                for &(px_x, px_y) in ring {
                    key.add_f64(px_x).add_f64(px_y);
                }
            }
            hash_optional_fill(key, *fill);
            hash_optional_stroke(key, *stroke);
        }
        DrawPrimitive::SvgPath {
            d,
            subpaths,
            fill,
            stroke,
            ..
        } => {
            key.add(5u8);
            if d.is_empty() {
                key.add(0u8).add(subpaths.len());
                for (pts, closed) in subpaths {
                    key.add(pts.len()).add(*closed);
                    for &(px_x, px_y) in pts {
                        key.add_f64(px_x).add_f64(px_y);
                    }
                }
            } else {
                key.add(1u8).add(d.as_str());
            }
            hash_optional_fill(key, *fill);
            hash_optional_stroke(key, *stroke);
        }
        DrawPrimitive::Text {
            x,
            y,
            text,
            font_size,
            color,
            opacity,
            anchor,
        } => {
            key.add(6u8)
                .add_f64(*x)
                .add_f64(*y)
                .add(text.as_str())
                .add_f32(*font_size)
                .add(*color)
                .add_f32(*opacity)
                .add(*anchor);
        }
    }
}

impl PreparedExpressChart {
    /// Content-derived Vello scene cache key hashing `(chart_class, plot_w, plot_h, prims)`.
    #[cfg(feature = "vello")]
    pub(crate) fn scene_cache_key(&self) -> u64 {
        let mut cache_key = d3rs::vello2d::SceneCacheKey::new();
        cache_key
            .add(self.chart_class)
            .add_f32(self.plot_width)
            .add_f32(self.plot_height)
            .add(self.primitives.len());
        for prim in self.primitives.iter() {
            hash_draw_primitive(&mut cache_key, prim);
        }
        cache_key.finish()
    }

    /// Stable GPUI element ID: explicit `.id(...)` if provided, otherwise
    /// derived from call-site location, chart class, title, and scene content
    /// so identical re-renders hit the cache while sibling charts do not collide.
    #[cfg(feature = "vello")]
    pub(crate) fn resolved_element_id(&self, scene_key: u64) -> ElementId {
        if let Some(id) = &self.style.id {
            return id.clone();
        }
        let mut id_hasher = d3rs::vello2d::SceneCacheKey::new();
        id_hasher
            .add(self.chart_class)
            .add(self.style.caller.file())
            .add(self.style.caller.line())
            .add(self.style.caller.column())
            .add(self.style.title.as_deref())
            .add(scene_key);
        ElementId::NamedInteger(
            gpui::SharedString::new_static("gpui-px-express"),
            id_hasher.finish(),
        )
    }

    pub fn into_gpui_element(self) -> gpui::Div {
        let design = self.style.design.clone().unwrap_or_else(default_design);
        let (layout_width, _) = resolved_chart_dimensions(self.style.chart_size);
        let plot_w = self.plot_width;
        let plot_h = self.plot_height;
        let prims = Arc::clone(&self.primitives);

        let build_legacy_canvas = |legacy_prims: Arc<[DrawPrimitive]>| {
            canvas(
                move |bounds, _, _| (Arc::clone(&legacy_prims), bounds),
                move |_, (prims, bounds), window, _| {
                    let ox = f64::from(f32::from(bounds.origin.x));
                    let oy = f64::from(f32::from(bounds.origin.y));
                    let bw = f64::from(f32::from(bounds.size.width)).max(1.0);
                    let bh = f64::from(f32::from(bounds.size.height)).max(1.0);
                    let sx = if plot_w > 0.0 {
                        bw / f64::from(plot_w)
                    } else {
                        1.0
                    };
                    let sy = if plot_h > 0.0 {
                        bh / f64::from(plot_h)
                    } else {
                        1.0
                    };
                    paint_primitives_gpui_canvas(&prims, ox, oy, sx, sy, window);
                },
            )
            .size_full()
            .into_any_element()
        };

        let vector_layer: gpui::AnyElement = {
            #[cfg(feature = "vello")]
            if self.style.renderer_2d == Renderer2D::Vello {
                let key = self.scene_cache_key();
                let elem_id = self.resolved_element_id(key);
                let vello_prims = Arc::clone(&prims);
                d3rs::vello2d::VelloChartElement::with_builder(move |width, height| {
                    build_vello_scene(&vello_prims, plot_w, plot_h, width, height)
                })
                .id(elem_id)
                .cache_key(key)
                .backend(self.style.vello_backend)
                .absolute()
                .into_any_element()
            } else {
                build_legacy_canvas(Arc::clone(&prims))
            }
            #[cfg(not(feature = "vello"))]
            {
                build_legacy_canvas(Arc::clone(&prims))
            }
        };

        let mut plot_div = div()
            .w(px(plot_w))
            .h(px(plot_h))
            .relative()
            .overflow_hidden()
            .bg(self.style.theme.plot_background)
            .child(vector_layer);

        // Position text labels as lightweight GPUI divs over the plot layer.
        for prim in prims.iter() {
            if let DrawPrimitive::Text {
                x,
                y,
                text,
                font_size,
                color,
                opacity,
                anchor,
            } = prim
            {
                if text.is_empty() || !x.is_finite() || !y.is_finite() {
                    continue;
                }
                let approx_w = (text.chars().count() as f32) * (*font_size * 0.56);
                let left = match anchor {
                    TextAnchor::Start => *x as f32,
                    TextAnchor::Middle => (*x as f32 - approx_w * 0.5).max(0.0),
                    TextAnchor::End => (*x as f32 - approx_w).max(0.0),
                };
                let top = (*y as f32 - *font_size * 0.55).max(0.0);
                let rgba = u32_to_rgba(*color, *opacity);
                let cfg = GlyphTextConfig::horizontal(*font_size, rgba);
                plot_div = plot_div.child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .child(render_glyph_text(text, &cfg)),
                );
            }
        }

        // Overlay legend if requested and non-empty.
        if self.style.show_legend && !self.legend.is_empty() {
            let mut legend_box = div()
                .absolute()
                .top(px(8.0))
                .right(px(8.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .p(px(6.0))
                .rounded(px(4.0))
                .bg(hsla(0.0, 0.0, 1.0, 0.88))
                .border_1()
                .border_color(hsla(0.0, 0.0, 0.82, 1.0));
            let text_cfg = GlyphTextConfig::horizontal(10.0, self.style.theme.legend_text_color);
            for item in self.legend.iter().take(12) {
                legend_box = legend_box.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded(px(2.0))
                                .bg(D3Color::from_hex(item.color).to_rgba()),
                        )
                        .child(render_glyph_text(&item.label, &text_cfg)),
                );
            }
            plot_div = plot_div.child(legend_box);
        }

        let body_row = if let Some(colorbar) = &self.colorbar {
            div()
                .w(px(layout_width))
                .h(px(plot_h))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .child(plot_div)
                .child(colorbar.render(&design, (plot_h - 32.0).max(40.0)))
        } else {
            div().w(px(layout_width)).h(px(plot_h)).child(plot_div)
        };

        let mut container = apply_chart_size(div(), self.style.chart_size)
            .relative()
            .flex()
            .flex_col();

        if let Some(title) = &self.style.title {
            let font_config = GlyphTextConfig::horizontal(
                design.typography.large_size.max(DEFAULT_TITLE_FONT_SIZE),
                self.style.theme.title_color,
            );
            container = container.child(
                div()
                    .w_full()
                    .h(px(self.title_height))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(render_glyph_text(title, &font_config)),
            );
        }

        container.child(body_row)
    }

    pub fn to_svg(&self) -> String {
        let (w, h) = resolved_chart_dimensions(self.style.chart_size);
        self.to_svg_with_options(StaticSvgOptions::new(w, h))
            .unwrap_or_else(|_| {
                "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"600\" height=\"400\"></svg>"
                    .to_string()
            })
    }

    pub fn to_svg_with_options(&self, options: StaticSvgOptions) -> Result<String, ChartError> {
        validate_svg_options(options)?;

        let mut svg = svg_header(options);
        draw_svg_title(&mut svg, self.style.title.as_deref(), options.width);

        let top_offset = if self.style.title.is_some() {
            TITLE_AREA_HEIGHT
        } else {
            0.0
        };
        let colorbar_w = if self.colorbar.is_some() { 76.0 } else { 0.0 };
        let avail_w = (options.width - colorbar_w).max(20.0);
        let avail_h = (options.height - top_offset).max(20.0);

        let sx = if self.plot_width > 0.0 {
            f64::from(avail_w) / f64::from(self.plot_width)
        } else {
            1.0
        };
        let sy = if self.plot_height > 0.0 {
            f64::from(avail_h) / f64::from(self.plot_height)
        } else {
            1.0
        };
        let ox = 0.0_f64;
        let oy = f64::from(top_offset);

        let _ = writeln!(svg, "<g class=\"gpui-px-{}\">", self.chart_class);

        for prim in self.primitives.iter() {
            write_primitive_svg(&mut svg, prim, ox, oy, sx, sy);
        }

        svg.push_str("</g>\n");

        if self.style.show_legend && !self.legend.is_empty() {
            let lx = f64::from(avail_w) - 90.0;
            let mut ly = oy + 18.0;
            svg.push_str("<g class=\"gpui-px-legend\">\n");
            for entry in self.legend.iter().take(12) {
                let color = hex_string(entry.color);
                let label = escape_xml(&entry.label);
                let _ = writeln!(
                    svg,
                    "<rect x=\"{lx:.2}\" y=\"{:.2}\" width=\"10\" height=\"10\" rx=\"2\" fill=\"{color}\"/>",
                    ly - 8.0
                );
                let _ = writeln!(
                    svg,
                    "<text x=\"{:.2}\" y=\"{ly:.2}\" font-family=\"system-ui, sans-serif\" font-size=\"10\" fill=\"#334155\">{label}</text>",
                    lx + 14.0
                );
                ly += 15.0;
            }
            svg.push_str("</g>\n");
        }

        if let Some(colorbar) = &self.colorbar {
            let cb_x = f64::from(avail_w) + 6.0;
            let cb_y = oy + 16.0;
            let cb_h = (f64::from(avail_h) - 32.0).max(40.0);
            svg.push_str(&colorbar.to_svg(cb_x, cb_y, cb_h));
        }

        svg.push_str("</svg>\n");
        Ok(svg)
    }
}

fn write_primitive_svg(
    svg: &mut String,
    prim: &DrawPrimitive,
    ox: f64,
    oy: f64,
    sx: f64,
    sy: f64,
) {
    let s = sx.min(sy);
    match prim {
        DrawPrimitive::Rect {
            x,
            y,
            w,
            h,
            rx,
            fill,
            stroke,
            title,
        } => {
            let rx_px = (*rx * s).max(0.0);
            let fill_attr = match fill {
                Some((c, a)) => {
                    format!("fill=\"{}\" fill-opacity=\"{:.3}\"", hex_string(*c), a.clamp(0.0, 1.0))
                }
                None => "fill=\"none\"".to_string(),
            };
            let stroke_attr = match stroke {
                Some((c, sw, a)) => format!(
                    " stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\"",
                    hex_string(*c),
                    (f64::from(*sw) * s).max(0.25),
                    a.clamp(0.0, 1.0)
                ),
                None => String::new(),
            };
            let rx_attr = if rx_px > 0.0 {
                format!(" rx=\"{rx_px:.2}\"")
            } else {
                String::new()
            };
            if let Some(t) = title {
                let _ = writeln!(
                    svg,
                    "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\"{rx_attr} {fill_attr}{stroke_attr}><title>{}</title></rect>",
                    ox + x * sx,
                    oy + y * sy,
                    (w * sx).max(0.0),
                    (h * sy).max(0.0),
                    escape_xml(t)
                );
            } else {
                let _ = writeln!(
                    svg,
                    "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\"{rx_attr} {fill_attr}{stroke_attr}/>",
                    ox + x * sx,
                    oy + y * sy,
                    (w * sx).max(0.0),
                    (h * sy).max(0.0)
                );
            }
        }
        DrawPrimitive::Circle {
            cx,
            cy,
            r,
            fill,
            stroke,
            title,
        } => {
            let fill_attr = match fill {
                Some((c, a)) => {
                    format!("fill=\"{}\" fill-opacity=\"{:.3}\"", hex_string(*c), a.clamp(0.0, 1.0))
                }
                None => "fill=\"none\"".to_string(),
            };
            let stroke_attr = match stroke {
                Some((c, sw, a)) => format!(
                    " stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\"",
                    hex_string(*c),
                    (f64::from(*sw) * s).max(0.25),
                    a.clamp(0.0, 1.0)
                ),
                None => String::new(),
            };
            let radius = (r * s).max(0.5);
            if let Some(t) = title {
                let _ = writeln!(
                    svg,
                    "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{radius:.2}\" {fill_attr}{stroke_attr}><title>{}</title></circle>",
                    ox + cx * sx,
                    oy + cy * sy,
                    escape_xml(t)
                );
            } else {
                let _ = writeln!(
                    svg,
                    "<circle cx=\"{:.2}\" cy=\"{:.2}\" r=\"{radius:.2}\" {fill_attr}{stroke_attr}/>",
                    ox + cx * sx,
                    oy + cy * sy
                );
            }
        }
        DrawPrimitive::Line {
            x1,
            y1,
            x2,
            y2,
            stroke: (c, sw, a),
            dash,
        } => {
            let dash_attr = dash.map_or_else(String::new, |[d0, d1]| {
                format!(" stroke-dasharray=\"{d0:.1},{d1:.1}\"")
            });
            let _ = writeln!(
                svg,
                "<line x1=\"{:.2}\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\"{dash_attr}/>",
                ox + x1 * sx,
                oy + y1 * sy,
                ox + x2 * sx,
                oy + y2 * sy,
                hex_string(*c),
                (f64::from(*sw) * s).max(0.25),
                a.clamp(0.0, 1.0)
            );
        }
        DrawPrimitive::Polyline {
            points,
            closed,
            fill,
            stroke,
            title,
        } => {
            if points.len() < 2 {
                return;
            }
            let pts_str = points
                .iter()
                .map(|(px_x, px_y)| format!("{:.2},{:.2}", ox + px_x * sx, oy + px_y * sy))
                .collect::<Vec<_>>()
                .join(" ");
            let fill_attr = match fill {
                Some((c, a)) => {
                    format!("fill=\"{}\" fill-opacity=\"{:.3}\"", hex_string(*c), a.clamp(0.0, 1.0))
                }
                None => "fill=\"none\"".to_string(),
            };
            let stroke_attr = match stroke {
                Some((c, sw, a)) => format!(
                    " stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"",
                    hex_string(*c),
                    (f64::from(*sw) * s).max(0.25),
                    a.clamp(0.0, 1.0)
                ),
                None => String::new(),
            };
            let tag = if *closed || fill.is_some() {
                "polygon"
            } else {
                "polyline"
            };
            if let Some(t) = title {
                let _ = writeln!(
                    svg,
                    "<{tag} points=\"{pts_str}\" {fill_attr}{stroke_attr}><title>{}</title></{tag}>",
                    escape_xml(t)
                );
            } else {
                let _ = writeln!(svg, "<{tag} points=\"{pts_str}\" {fill_attr}{stroke_attr}/>");
            }
        }
        DrawPrimitive::PolygonRings {
            rings,
            even_odd,
            fill,
            stroke,
            title,
        } => {
            let mut d = String::new();
            for ring in rings {
                if ring.len() < 2 {
                    continue;
                }
                let _ = write!(d, "M{:.2},{:.2}", ox + ring[0].0 * sx, oy + ring[0].1 * sy);
                for &(px_x, px_y) in &ring[1..] {
                    let _ = write!(d, "L{:.2},{:.2}", ox + px_x * sx, oy + px_y * sy);
                }
                d.push('Z');
            }
            if d.is_empty() {
                return;
            }
            let rule = if *even_odd {
                " fill-rule=\"evenodd\""
            } else {
                ""
            };
            let fill_attr = match fill {
                Some((c, a)) => format!(
                    "fill=\"{}\" fill-opacity=\"{:.3}\"{rule}",
                    hex_string(*c),
                    a.clamp(0.0, 1.0)
                ),
                None => "fill=\"none\"".to_string(),
            };
            let stroke_attr = match stroke {
                Some((c, sw, a)) => format!(
                    " stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\"",
                    hex_string(*c),
                    (f64::from(*sw) * s).max(0.25),
                    a.clamp(0.0, 1.0)
                ),
                None => String::new(),
            };
            if let Some(t) = title {
                let _ = writeln!(
                    svg,
                    "<path d=\"{d}\" {fill_attr}{stroke_attr}><title>{}</title></path>",
                    escape_xml(t)
                );
            } else {
                let _ = writeln!(svg, "<path d=\"{d}\" {fill_attr}{stroke_attr}/>");
            }
        }
        DrawPrimitive::SvgPath {
            d,
            subpaths,
            fill,
            stroke,
            title,
        } => {
            let fill_attr = match fill {
                Some((c, a)) => {
                    format!("fill=\"{}\" fill-opacity=\"{:.3}\"", hex_string(*c), a.clamp(0.0, 1.0))
                }
                None => "fill=\"none\"".to_string(),
            };
            let stroke_attr = match stroke {
                Some((c, sw, a)) => format!(
                    " stroke=\"{}\" stroke-width=\"{:.2}\" stroke-opacity=\"{:.3}\"",
                    hex_string(*c),
                    (f64::from(*sw) * s).max(0.25),
                    a.clamp(0.0, 1.0)
                ),
                None => String::new(),
            };
            let transform = if (ox.abs() > 1e-4)
                || (oy.abs() > 1e-4)
                || ((sx - 1.0).abs() > 1e-4)
                || ((sy - 1.0).abs() > 1e-4)
            {
                format!(" transform=\"translate({ox:.2},{oy:.2}) scale({sx:.4},{sy:.4})\"")
            } else {
                String::new()
            };
            let path_d = if d.is_empty() {
                let mut out = String::new();
                for (pts, closed) in subpaths {
                    if let Some(&(x0, y0)) = pts.first() {
                        let _ = write!(out, "M{x0:.2},{y0:.2}");
                        for &(px_x, px_y) in &pts[1..] {
                            let _ = write!(out, "L{px_x:.2},{px_y:.2}");
                        }
                        if *closed {
                            out.push('Z');
                        }
                    }
                }
                out
            } else {
                d.clone()
            };
            if path_d.is_empty() {
                return;
            }
            if let Some(t) = title {
                let _ = writeln!(
                    svg,
                    "<path d=\"{path_d}\"{transform} {fill_attr}{stroke_attr}><title>{}</title></path>",
                    escape_xml(t)
                );
            } else {
                let _ = writeln!(svg, "<path d=\"{path_d}\"{transform} {fill_attr}{stroke_attr}/>");
            }
        }
        DrawPrimitive::Text {
            x,
            y,
            text,
            font_size,
            color,
            opacity,
            anchor,
        } => {
            if text.is_empty() {
                return;
            }
            let _ = writeln!(
                svg,
                "<text x=\"{:.2}\" y=\"{:.2}\" text-anchor=\"{}\" dominant-baseline=\"middle\" font-family=\"system-ui, sans-serif\" font-size=\"{:.1}\" fill=\"{}\" fill-opacity=\"{:.3}\">{}</text>",
                ox + x * sx,
                oy + y * sy,
                anchor.svg_attr(),
                (f64::from(*font_size) * s).clamp(7.0, 24.0),
                hex_string(*color),
                opacity.clamp(0.0, 1.0),
                escape_xml(text)
            );
        }
    }
}

fn paint_primitives_gpui_canvas(
    prims: &[DrawPrimitive],
    ox: f64,
    oy: f64,
    sx: f64,
    sy: f64,
    window: &mut gpui::Window,
) {
    let s = sx.min(sy) as f32;
    for prim in prims {
        match prim {
            DrawPrimitive::Rect {
                x,
                y,
                w,
                h,
                fill,
                stroke,
                ..
            } => {
                let x0 = (ox + x * sx) as f32;
                let y0 = (oy + y * sy) as f32;
                let x1 = (ox + (x + w) * sx) as f32;
                let y1 = (oy + (y + h) * sy) as f32;
                let corners = [
                    point(px(x0), px(y0)),
                    point(px(x1), px(y0)),
                    point(px(x1), px(y1)),
                    point(px(x0), px(y1)),
                ];
                if let Some((c, a)) = fill {
                    let mut pb = PathBuilder::fill();
                    pb.move_to(corners[0]);
                    for &pt in &corners[1..] {
                        pb.line_to(pt);
                    }
                    pb.close();
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, u32_to_rgba(*c, *a));
                    }
                }
                if let Some((c, sw, a)) = stroke {
                    let mut pb = PathBuilder::stroke(px((*sw * s).max(0.5)));
                    pb.move_to(corners[0]);
                    for &pt in &corners[1..] {
                        pb.line_to(pt);
                    }
                    pb.close();
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, u32_to_rgba(*c, *a));
                    }
                }
            }
            DrawPrimitive::Circle {
                cx,
                cy,
                r,
                fill,
                stroke,
                ..
            } => {
                let rad = (r * sx.min(sy)).max(0.75);
                let steps = 16usize;
                let center_x = ox + cx * sx;
                let center_y = oy + cy * sy;
                let pts: Vec<_> = (0..steps)
                    .map(|k| {
                        let ang = (k as f64 / steps as f64) * std::f64::consts::TAU;
                        point(
                            px((center_x + rad * ang.cos()) as f32),
                            px((center_y + rad * ang.sin()) as f32),
                        )
                    })
                    .collect();
                if let Some((c, a)) = fill {
                    let mut pb = PathBuilder::fill();
                    pb.move_to(pts[0]);
                    for &pt in &pts[1..] {
                        pb.line_to(pt);
                    }
                    pb.close();
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, u32_to_rgba(*c, *a));
                    }
                }
                if let Some((c, sw, a)) = stroke {
                    let mut pb = PathBuilder::stroke(px((*sw * s).max(0.5)));
                    pb.move_to(pts[0]);
                    for &pt in &pts[1..] {
                        pb.line_to(pt);
                    }
                    pb.close();
                    if let Ok(p) = pb.build() {
                        window.paint_path(p, u32_to_rgba(*c, *a));
                    }
                }
            }
            DrawPrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                stroke: (c, sw, a),
                ..
            } => {
                let mut pb = PathBuilder::stroke(px((*sw * s).max(0.5)));
                pb.move_to(point(px((ox + x1 * sx) as f32), px((oy + y1 * sy) as f32)));
                pb.line_to(point(px((ox + x2 * sx) as f32), px((oy + y2 * sy) as f32)));
                if let Ok(p) = pb.build() {
                    window.paint_path(p, u32_to_rgba(*c, *a));
                }
            }
            DrawPrimitive::Polyline {
                points,
                closed,
                fill,
                stroke,
                ..
            } => {
                paint_point_slice_gpui(points, *closed, *fill, *stroke, ox, oy, sx, sy, s, window);
            }
            DrawPrimitive::PolygonRings {
                rings,
                fill,
                stroke,
                ..
            } => {
                for ring in rings {
                    paint_point_slice_gpui(ring, true, *fill, *stroke, ox, oy, sx, sy, s, window);
                }
            }
            DrawPrimitive::SvgPath {
                subpaths,
                fill,
                stroke,
                ..
            } => {
                for (pts, closed) in subpaths {
                    paint_point_slice_gpui(pts, *closed, *fill, *stroke, ox, oy, sx, sy, s, window);
                }
            }
            DrawPrimitive::Text { .. } => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_point_slice_gpui(
    points: &[(f64, f64)],
    closed: bool,
    fill: Option<(u32, f32)>,
    stroke: Option<(u32, f32, f32)>,
    ox: f64,
    oy: f64,
    sx: f64,
    sy: f64,
    s: f32,
    window: &mut gpui::Window,
) {
    if points.len() < 2 {
        return;
    }
    if let Some((c, a)) = fill {
        let mut pb = PathBuilder::fill();
        pb.move_to(point(
            px((ox + points[0].0 * sx) as f32),
            px((oy + points[0].1 * sy) as f32),
        ));
        for &(px_x, px_y) in &points[1..] {
            pb.line_to(point(
                px((ox + px_x * sx) as f32),
                px((oy + px_y * sy) as f32),
            ));
        }
        pb.close();
        if let Ok(p) = pb.build() {
            window.paint_path(p, u32_to_rgba(c, a));
        }
    }
    if let Some((c, sw, a)) = stroke {
        let mut pb = PathBuilder::stroke(px((sw * s).max(0.5)));
        pb.move_to(point(
            px((ox + points[0].0 * sx) as f32),
            px((oy + points[0].1 * sy) as f32),
        ));
        for &(px_x, px_y) in &points[1..] {
            pb.line_to(point(
                px((ox + px_x * sx) as f32),
                px((oy + px_y * sy) as f32),
            ));
        }
        if closed {
            pb.close();
        }
        if let Ok(p) = pb.build() {
            window.paint_path(p, u32_to_rgba(c, a));
        }
    }
}

#[cfg(feature = "vello")]
fn vello_brush(rgb_hex: u32, alpha: f32) -> d3rs::vello2d::peniko::Brush {
    use d3rs::vello2d::peniko::{Brush, Color};
    let c = u32_to_rgba(rgb_hex, alpha);
    Brush::Solid(Color::new([c.r, c.g, c.b, c.a]))
}

#[cfg(feature = "vello")]
fn build_vello_scene(
    prims: &[DrawPrimitive],
    source_w: f32,
    source_h: f32,
    width: f32,
    height: f32,
) -> d3rs::vello2d::ChartScene {
    use d3rs::vello2d::kurbo::{Affine, BezPath, PathEl, Stroke};

    let sx = if source_w > 0.0 {
        f64::from(width) / f64::from(source_w)
    } else {
        1.0
    };
    let sy = if source_h > 0.0 {
        f64::from(height) / f64::from(source_h)
    } else {
        1.0
    };
    let s = sx.min(sy);
    let mut scene = d3rs::vello2d::ChartScene::new();

    for prim in prims {
        match prim {
            DrawPrimitive::Rect {
                x,
                y,
                w,
                h,
                rx,
                fill,
                stroke,
                ..
            } => {
                if fill.is_none() && stroke.is_none() {
                    continue;
                }
                let x0 = x * sx;
                let y0 = y * sy;
                let x1 = (x + w) * sx;
                let y1 = (y + h) * sy;
                let mut bp = BezPath::new();
                crate::push_rounded_rect_path(&mut bp, x0, y0, x1, y1, rx * s);
                match (fill, stroke) {
                    (Some((fc, fa)), Some((sc, sw, sa))) => {
                        scene.fill_path(bp.clone(), vello_brush(*fc, *fa));
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (Some((fc, fa)), None) => {
                        scene.fill_path(bp, vello_brush(*fc, *fa));
                    }
                    (None, Some((sc, sw, sa))) => {
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (None, None) => {}
                }
            }
            DrawPrimitive::Circle {
                cx,
                cy,
                r,
                fill,
                stroke,
                ..
            } => {
                if fill.is_none() && stroke.is_none() {
                    continue;
                }
                let rad = (r * s).max(0.5);
                let mut bp = BezPath::new();
                crate::push_circle_path(&mut bp, cx * sx, cy * sy, rad);
                match (fill, stroke) {
                    (Some((fc, fa)), Some((sc, sw, sa))) => {
                        scene.fill_path(bp.clone(), vello_brush(*fc, *fa));
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (Some((fc, fa)), None) => {
                        scene.fill_path(bp, vello_brush(*fc, *fa));
                    }
                    (None, Some((sc, sw, sa))) => {
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (None, None) => {}
                }
            }
            DrawPrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                stroke: (c, sw, a),
                dash,
            } => {
                let mut st = Stroke::new((f64::from(*sw) * s).max(0.5));
                if let Some([d0, d1]) = dash {
                    st = st.with_dashes(0.0, [d0 * s, d1 * s]);
                }
                scene.stroke_polyline(
                    &[(x1 * sx, y1 * sy), (x2 * sx, y2 * sy)],
                    st,
                    vello_brush(*c, *a),
                );
            }
            DrawPrimitive::Polyline {
                points,
                closed,
                fill,
                stroke,
                ..
            } => {
                if points.len() < 2 || (fill.is_none() && stroke.is_none()) {
                    continue;
                }
                let mut bp = BezPath::new();
                bp.push(PathEl::MoveTo((points[0].0 * sx, points[0].1 * sy).into()));
                for &(px_x, px_y) in &points[1..] {
                    bp.push(PathEl::LineTo((px_x * sx, px_y * sy).into()));
                }
                if *closed || fill.is_some() {
                    bp.push(PathEl::ClosePath);
                }
                match (fill, stroke) {
                    (Some((fc, fa)), Some((sc, sw, sa))) => {
                        scene.fill_path(bp.clone(), vello_brush(*fc, *fa));
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (Some((fc, fa)), None) => {
                        scene.fill_path(bp, vello_brush(*fc, *fa));
                    }
                    (None, Some((sc, sw, sa))) => {
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (None, None) => {}
                }
            }
            DrawPrimitive::PolygonRings {
                rings,
                even_odd,
                fill,
                stroke,
                ..
            } => {
                if fill.is_none() && stroke.is_none() {
                    continue;
                }
                let mut bp = BezPath::new();
                for ring in rings {
                    if ring.len() < 2 {
                        continue;
                    }
                    bp.push(PathEl::MoveTo((ring[0].0 * sx, ring[0].1 * sy).into()));
                    for &(px_x, px_y) in &ring[1..] {
                        bp.push(PathEl::LineTo((px_x * sx, px_y * sy).into()));
                    }
                    bp.push(PathEl::ClosePath);
                }
                if bp.is_empty() {
                    continue;
                }
                match (fill, stroke) {
                    (Some((fc, fa)), Some((sc, sw, sa))) => {
                        if *even_odd {
                            scene.fill_path_even_odd(bp.clone(), vello_brush(*fc, *fa));
                        } else {
                            scene.fill_path(bp.clone(), vello_brush(*fc, *fa));
                        }
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (Some((fc, fa)), None) => {
                        if *even_odd {
                            scene.fill_path_even_odd(bp, vello_brush(*fc, *fa));
                        } else {
                            scene.fill_path(bp, vello_brush(*fc, *fa));
                        }
                    }
                    (None, Some((sc, sw, sa))) => {
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (None, None) => {}
                }
            }
            DrawPrimitive::SvgPath {
                d,
                subpaths,
                fill,
                stroke,
                ..
            } => {
                if fill.is_none() && stroke.is_none() {
                    continue;
                }
                let bp = if !d.is_empty()
                    && let Ok(mut parsed) = BezPath::from_svg(d)
                {
                    if (sx - 1.0).abs() > 1e-5 || (sy - 1.0).abs() > 1e-5 {
                        parsed.apply_affine(Affine::scale_non_uniform(sx, sy));
                    }
                    parsed
                } else {
                    let mut fallback = BezPath::new();
                    for (pts, closed) in subpaths {
                        if pts.len() < 2 {
                            continue;
                        }
                        fallback.push(PathEl::MoveTo((pts[0].0 * sx, pts[0].1 * sy).into()));
                        for &(px_x, px_y) in &pts[1..] {
                            fallback.push(PathEl::LineTo((px_x * sx, px_y * sy).into()));
                        }
                        if *closed {
                            fallback.push(PathEl::ClosePath);
                        }
                    }
                    fallback
                };
                if bp.is_empty() {
                    continue;
                }
                match (fill, stroke) {
                    (Some((fc, fa)), Some((sc, sw, sa))) => {
                        scene.fill_path(bp.clone(), vello_brush(*fc, *fa));
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (Some((fc, fa)), None) => {
                        scene.fill_path(bp, vello_brush(*fc, *fa));
                    }
                    (None, Some((sc, sw, sa))) => {
                        scene.stroke_path(
                            bp,
                            Stroke::new((f64::from(*sw) * s).max(0.5)),
                            vello_brush(*sc, *sa),
                        );
                    }
                    (None, None) => {}
                }
            }
            DrawPrimitive::Text { .. } => {}
        }
    }

    scene
}

/// Generate standard fluent builder methods on a builder struct containing `style: ExpressStyle`.
macro_rules! impl_express_builder_methods {
    ($Builder:ident) => {
        impl $Builder {
            /// Set an explicit GPUI element ID for retained Vello scene caching.
            ///
            /// When omitted, a stable ID is derived from the call site and chart
            /// content so identical re-renders hit the cache while sibling charts
            /// remain distinct.
            pub fn id(mut self, id: impl Into<gpui::ElementId>) -> Self {
                self.style.id = Some(id.into());
                self
            }

            /// Set the chart title displayed at the top of the chart.
            pub fn title(mut self, title: impl Into<String>) -> Self {
                self.style.title = Some(title.into());
                self
            }

            /// Set fixed pixel chart dimensions.
            pub fn size(mut self, width: f32, height: f32) -> Self {
                self.style.width = width;
                self.style.height = height;
                self.style.chart_size = crate::ChartSize::fixed(width, height);
                self
            }

            /// Enable responsive fill sizing using the current minimum dimensions.
            pub fn responsive(mut self) -> Self {
                self.style.chart_size =
                    crate::ChartSize::fill().min_size(self.style.width, self.style.height);
                self
            }

            /// Alias for [`Self::responsive`], matching `PieChart` and `Treemap`.
            pub fn fill(self) -> Self {
                self.responsive()
            }

            /// Set minimum dimensions for responsive fill sizing.
            pub fn min_size(mut self, width: f32, height: f32) -> Self {
                self.style.width = width;
                self.style.height = height;
                self.style.chart_size = self.style.chart_size.min_size(width, height);
                self
            }

            /// Set preferred aspect ratio for responsive fill layouts.
            pub fn aspect_ratio(mut self, ratio: f32) -> Self {
                self.style.chart_size = self.style.chart_size.aspect_ratio(ratio);
                self
            }

            /// Override the chart color/grid/axis theme.
            pub fn theme(mut self, theme: crate::ChartTheme) -> Self {
                self.style.theme = theme;
                self
            }

            /// Override the design system used for chart typography/spacing defaults.
            pub fn design(
                mut self,
                design: impl Into<std::sync::Arc<gpui_design::DesignSystem>>,
            ) -> Self {
                self.style.design = Some(design.into());
                self
            }

            /// Select the high-level 2D renderer (`Vello` or legacy GPUI canvas).
            pub fn renderer_2d(mut self, renderer: d3rs::render2d::Renderer2D) -> Self {
                self.style.renderer_2d = renderer;
                self
            }

            /// Select the Vello rasterization backend (`Auto`, `Wgpu`, `Metal`, `Cpu`).
            pub fn vello_backend(mut self, backend: d3rs::render2d::VelloBackend) -> Self {
                self.style.vello_backend = backend;
                self
            }

            /// Set fill opacity in `[0.0, 1.0]`.
            pub fn opacity(mut self, opacity: f32) -> Self {
                self.style.opacity = opacity.clamp(0.0, 1.0);
                self
            }

            /// Toggle background gridlines.
            pub fn show_grid(mut self, show: bool) -> Self {
                self.style.show_grid = show;
                self
            }

            /// Toggle the series/category legend.
            pub fn show_legend(mut self, show: bool) -> Self {
                self.style.show_legend = show;
                self
            }

            /// Set the legend position.
            pub fn legend_position(mut self, pos: crate::LegendPosition) -> Self {
                self.style.legend_position = pos;
                self.style.show_legend = true;
                self
            }

            /// Export deterministic SVG directly from the builder.
            pub fn to_svg(&self) -> Result<String, crate::ChartError> {
                Ok(self.clone().build()?.to_svg())
            }

            /// Export deterministic SVG with explicit [`crate::StaticSvgOptions`].
            pub fn to_svg_with_options(
                &self,
                options: crate::StaticSvgOptions,
            ) -> Result<String, crate::ChartError> {
                self.clone().build()?.to_svg_with_options(options)
            }
        }
    };
}

/// Generate `IntoElement`, `RenderOnce`, and [`ExpressChart`] implementations for a built chart struct.
macro_rules! impl_express_chart {
    ($Chart:ident) => {
        impl $Chart {
            /// Export deterministic SVG markup for this chart.
            pub fn to_svg(&self) -> String {
                self.prepared.to_svg()
            }

            /// Export deterministic SVG markup with explicit [`crate::StaticSvgOptions`].
            pub fn to_svg_with_options(
                &self,
                options: crate::StaticSvgOptions,
            ) -> Result<String, crate::ChartError> {
                self.prepared.to_svg_with_options(options)
            }

            /// Return structured accessibility metadata for this chart.
            pub fn accessibility_summary(&self) -> crate::ChartAccessibilitySummary {
                self.prepared.summary.clone()
            }

            #[cfg(all(test, feature = "vello"))]
            #[allow(dead_code)]
            pub(crate) fn vello_cache_identity(&self) -> (u64, gpui::ElementId) {
                let key = self.prepared.scene_cache_key();
                let id = self.prepared.resolved_element_id(key);
                (key, id)
            }
        }

        impl $crate::express::common::ExpressChart for $Chart {
            fn to_svg(&self) -> String {
                self.prepared.to_svg()
            }

            fn to_svg_sized(&self, width: f32, height: f32) -> Result<String, crate::ChartError> {
                self.prepared
                    .to_svg_with_options(crate::StaticSvgOptions::new(width, height))
            }

            fn render_sized(&self, width: f32, height: f32) -> gpui::AnyElement {
                use gpui::IntoElement as _;
                let mut resized = self.prepared.clone();
                resized.style.width = width.max(20.0);
                resized.style.height = height.max(20.0);
                resized.style.chart_size =
                    crate::ChartSize::fixed(resized.style.width, resized.style.height);
                let cb_w = if resized.colorbar.is_some() { 76.0 } else { 0.0 };
                resized.plot_width = (resized.style.width - cb_w).max(16.0);
                resized.plot_height = (resized.style.height - resized.title_height).max(16.0);
                resized.into_gpui_element().into_any_element()
            }

            fn accessibility_summary(&self) -> crate::ChartAccessibilitySummary {
                self.prepared.summary.clone()
            }
        }

        impl gpui::RenderOnce for $Chart {
            fn render(self, _window: &mut gpui::Window, _cx: &mut gpui::App) -> impl gpui::IntoElement {
                self.prepared.into_gpui_element()
            }
        }
    };
}

pub(crate) use impl_express_builder_methods;
pub(crate) use impl_express_chart;

#[cfg(all(test, feature = "vello"))]
mod tests {
    use super::*;
    use crate::express::{HistogramChart, histogram};

    fn build_histogram_from_single_callsite(values: &[f64]) -> HistogramChart {
        histogram(values)
            .size(320.0, 200.0)
            .build()
            .expect("valid histogram")
    }

    #[test]
    fn express_vello_cache_key_and_element_id_are_stable_across_rerenders() {
        let data = [1.0, 2.0, 2.5, 3.0, 4.0, 4.5, 5.0];
        let (key1, id1) = build_histogram_from_single_callsite(&data).vello_cache_identity();
        let (key2, id2) = build_histogram_from_single_callsite(&data).vello_cache_identity();

        assert_eq!(
            key1, key2,
            "identical chart rebuilds must produce the exact same SceneCacheKey"
        );
        assert_eq!(
            id1, id2,
            "identical re-renders from the same call site must keep the same ElementId"
        );
    }

    #[test]
    fn express_vello_siblings_do_not_collide_across_data_or_callsites() {
        let data_a = [1.0, 2.0, 3.0, 4.0];
        let data_b = [10.0, 20.0, 30.0, 40.0];

        // Same call site, different data (e.g., loop rendering)
        let (key_a, id_a) = build_histogram_from_single_callsite(&data_a).vello_cache_identity();
        let (key_b, id_b) = build_histogram_from_single_callsite(&data_b).vello_cache_identity();
        assert_ne!(
            key_a, key_b,
            "different data must produce different SceneCacheKeys"
        );
        assert_ne!(
            id_a, id_b,
            "sibling charts with different data from the same call site must not collide"
        );

        // Two distinct call sites, identical data
        let (site_key_1, site_id_1) = histogram(&data_a)
            .size(320.0, 200.0)
            .build()
            .unwrap()
            .vello_cache_identity();
        let (site_key_2, site_id_2) = histogram(&data_a)
            .size(320.0, 200.0)
            .build()
            .unwrap()
            .vello_cache_identity();
        assert_eq!(
            site_key_1, site_key_2,
            "identical chart content must hash to the same SceneCacheKey"
        );
        assert_ne!(
            site_id_1, site_id_2,
            "distinct call sites with identical data must derive distinct ElementIds"
        );
    }

    #[test]
    fn express_explicit_id_is_preserved_while_cache_key_tracks_content() {
        let data_a = [1.0, 2.0, 3.0, 4.0];
        let data_b = [5.0, 6.0, 7.0, 8.0];
        let (key_a, id_a) = histogram(&data_a)
            .id("my-live-histogram")
            .size(320.0, 200.0)
            .build()
            .unwrap()
            .vello_cache_identity();
        let (key_b, id_b) = histogram(&data_b)
            .id("my-live-histogram")
            .size(320.0, 200.0)
            .build()
            .unwrap()
            .vello_cache_identity();
        assert_ne!(key_a, key_b);
        assert_eq!(id_a, ElementId::Name("my-live-histogram".into()));
        assert_eq!(id_b, ElementId::Name("my-live-histogram".into()));
    }

    #[test]
    fn express_vello_scene_handles_fill_only_stroke_only_and_both_primitives() {
        let prims = vec![
            DrawPrimitive::Rect {
                x: 0.0,
                y: 0.0,
                w: 20.0,
                h: 10.0,
                rx: 2.0,
                fill: Some((0x1f77b4, 0.8)),
                stroke: None,
                title: None,
            },
            DrawPrimitive::Rect {
                x: 30.0,
                y: 0.0,
                w: 20.0,
                h: 10.0,
                rx: 0.0,
                fill: Some((0xff7f0e, 0.8)),
                stroke: Some((0x333333, 1.0, 1.0)),
                title: None,
            },
            DrawPrimitive::Circle {
                cx: 50.0,
                cy: 50.0,
                r: 8.0,
                fill: None,
                stroke: Some((0x2ca02c, 1.5, 1.0)),
                title: None,
            },
            DrawPrimitive::Polyline {
                points: vec![(0.0, 0.0), (10.0, 20.0), (20.0, 5.0)],
                closed: false,
                fill: None,
                stroke: None,
                title: None,
            },
            DrawPrimitive::PolygonRings {
                rings: vec![vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0)]],
                even_odd: true,
                fill: Some((0xd62728, 0.5)),
                stroke: None,
                title: None,
            },
        ];
        let scene = build_vello_scene(&prims, 100.0, 100.0, 100.0, 100.0);
        // 1 (fill-only rect) + 2 (fill+stroke rect) + 1 (stroke-only circle) + 0 (no-op polyline) + 1 (fill-only polygon) = 5 cmds
        assert_eq!(scene.commands().len(), 5);
    }
}
