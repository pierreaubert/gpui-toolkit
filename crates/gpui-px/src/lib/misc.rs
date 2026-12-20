#[cfg(feature = "gpui")]
use d3rs::axis::{AxisConfig, AxisOrientation, AxisTheme, render_axis};
#[cfg(feature = "gpui")]
use d3rs::scale::Scale;
#[cfg(feature = "gpui")]
use d3rs::text::{
    GlyphTextConfig, HorizontalTextAnchor, VerticalTextAnchor, render_glyph_text,
    render_glyph_text_anchored,
};
#[cfg(feature = "gpui")]
use gpui::prelude::*;
#[cfg(feature = "gpui")]
use gpui::{AnyElement, PathBuilder, Rgba, canvas, div, point, px, relative};
#[cfg(feature = "gpui")]
use std::sync::Arc;

#[cfg(feature = "gpui")]
pub(crate) fn default_design() -> Arc<gpui_design::DesignSystem> {
    static DEFAULT_DESIGN: std::sync::OnceLock<Arc<gpui_design::DesignSystem>> =
        std::sync::OnceLock::new();
    Arc::clone(DEFAULT_DESIGN.get_or_init(|| Arc::new(gpui_design::DesignSystem::neutral())))
}

/// Calculate extent (min, max) with padding from an iterator.
#[cfg(any(feature = "gpui", test))]
pub(crate) fn extent_padded_iter(
    iter: impl Iterator<Item = f64>,
    padding_fraction: f64,
) -> (f64, f64) {
    let (min, max) = iter.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), val| {
        (min.min(val), max.max(val))
    });

    let range = max - min;
    let padding = if range.abs() < f64::EPSILON {
        1.0
    } else {
        range * padding_fraction
    };
    (min - padding, max + padding)
}

/// Calculate a positive extent with multiplicative padding for log scales.
#[cfg(any(feature = "gpui", test))]
pub(crate) fn extent_log_padded_iter(
    iter: impl Iterator<Item = f64>,
    padding_fraction: f64,
) -> (f64, f64) {
    let (min, max) = iter.fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), value| {
        (min.min(value), max.max(value))
    });
    let padding_factor = 1.0 + padding_fraction;
    (min / padding_factor, max * padding_factor)
}

/// Calculate padded domain appropriate for `scale_type` (multiplicative when `requires_positive()`).
#[cfg(any(feature = "gpui", test))]
pub(crate) fn auto_domain_for_scale(
    scale_type: crate::ScaleType,
    iter: impl Iterator<Item = f64>,
    padding_fraction: f64,
) -> (f64, f64) {
    if scale_type.requires_positive() {
        extent_log_padded_iter(iter, padding_fraction)
    } else {
        extent_padded_iter(iter, padding_fraction)
    }
}

/// Calculate extent (min, max) with padding.
#[cfg(any(feature = "gpui", test))]
pub(crate) fn extent_padded(values: &[f64], padding_fraction: f64) -> (f64, f64) {
    extent_padded_iter(values.iter().copied(), padding_fraction)
}

/// Generate explicit `(domain_value, formatted_label)` ticks when a custom
/// [`crate::TickFormatter`] or [`crate::ScaleType::Time`] formatting is active.
#[cfg(feature = "gpui")]
pub(crate) fn axis_ticks_for_scale(
    scale: &crate::PxScale,
    scale_type: crate::ScaleType,
    tick_count: usize,
    formatter: Option<&crate::TickFormatter>,
) -> Option<Vec<(f64, String)>> {
    if let Some(fmt) = formatter {
        return Some(
            scale
                .ticks(tick_count)
                .into_iter()
                .map(|v| (v, fmt.format(v)))
                .collect(),
        );
    }
    if scale_type == crate::ScaleType::Time {
        return Some(
            scale
                .ticks(tick_count)
                .into_iter()
                .map(|v| (v, scale_type.format_tick(v)))
                .collect(),
        );
    }
    None
}

/// Render an axis supporting either `d3rs::axis::render_axis` or explicit `(domain_pos, label)`
/// ticks (e.g. `BandScale` category strings or closure-based [`crate::TickFormatter`]s).
#[cfg(feature = "gpui")]
pub(crate) fn render_px_axis<S, T>(
    scale: &S,
    config: &AxisConfig,
    size: f32,
    theme: &T,
    custom_ticks: Option<&[(f64, String)]>,
) -> AnyElement
where
    S: Scale<f64, f64>,
    T: AxisTheme,
{
    let Some(labeled_ticks) = custom_ticks else {
        return render_axis(scale, config, size, theme);
    };

    let (range_min, range_max) = scale.range();
    let range_span = range_max - range_min;
    let total_size = config.total_size();
    let angle_rad = config.label_angle * std::f32::consts::PI / 180.0;
    let font_config = GlyphTextConfig {
        font_size: config.label_font_size,
        color: theme.axis_label_color(),
        rotation: angle_rad,
        letter_spacing: 0.1,
    };
    let half_tick = config.domain_line_width * 0.5;

    match config.orientation {
        AxisOrientation::Bottom | AxisOrientation::Top => {
            let is_bottom = config.orientation == AxisOrientation::Bottom;
            let tick_top = if is_bottom {
                config.domain_line_width
            } else {
                total_size - config.domain_line_width - config.tick_size
            };
            let label_top = if is_bottom {
                tick_top + config.tick_size + config.tick_padding
            } else {
                (tick_top - config.tick_padding - config.label_font_size).max(0.0)
            };
            let h_anchor = if config.label_angle.abs() > 0.1 {
                HorizontalTextAnchor::End
            } else {
                HorizontalTextAnchor::Middle
            };

            let mut root = div().w(px(size)).h(px(total_size)).relative();
            if config.show_domain_line {
                let line = div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .h(px(config.domain_line_width))
                    .bg(theme.axis_line_color());
                root = root.child(if is_bottom {
                    line.top_0()
                } else {
                    line.bottom_0()
                });
            }

            for (pos, label) in labeled_ticks {
                let frac = if range_span.abs() <= f64::EPSILON {
                    0.5
                } else {
                    (scale.scale(*pos) - range_min) / range_span
                };
                if !(-0.01..=1.01).contains(&frac) {
                    continue;
                }
                root = root
                    .child(
                        div()
                            .absolute()
                            .left(relative(frac as f32))
                            .ml(px(-half_tick))
                            .top(px(tick_top))
                            .w(px(config.domain_line_width))
                            .h(px(config.tick_size))
                            .bg(theme.axis_line_color()),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(relative(frac as f32))
                            .top(px(label_top))
                            .child(render_glyph_text_anchored(
                                label,
                                &font_config,
                                h_anchor,
                                VerticalTextAnchor::Top,
                            )),
                    );
            }

            if let Some(title) = &config.title {
                let title_cfg =
                    GlyphTextConfig::horizontal(config.title_font_size, theme.axis_label_color());
                root = root.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(2.0))
                        .flex()
                        .justify_center()
                        .child(render_glyph_text(title, &title_cfg)),
                );
            }
            root.into_any_element()
        }
        AxisOrientation::Left | AxisOrientation::Right => {
            let is_left = config.orientation == AxisOrientation::Left;
            let mut root = div().w(px(total_size)).h(px(size)).relative();
            if config.show_domain_line {
                let line = div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(px(config.domain_line_width))
                    .bg(theme.axis_line_color());
                root = root.child(if is_left {
                    line.right_0()
                } else {
                    line.left_0()
                });
            }

            for (pos, label) in labeled_ticks {
                let raw = if range_span.abs() <= f64::EPSILON {
                    0.5
                } else {
                    (scale.scale(*pos) - range_min) / range_span
                };
                // Note: Y scales commonly invert range (plot_height -> 0.0), so
                // `scale(pos)` is already in top-down pixel coordinates `[0, size]`.
                let y_px = if range_min > range_max {
                    scale.scale(*pos) as f32
                } else {
                    (raw as f32) * size
                };
                if y_px < -1.0 || y_px > size + 1.0 {
                    continue;
                }
                let tick_left = if is_left {
                    total_size - config.domain_line_width - config.tick_size
                } else {
                    config.domain_line_width
                };
                let label_x = if is_left {
                    (tick_left - config.tick_padding).max(0.0)
                } else {
                    tick_left + config.tick_size + config.tick_padding
                };
                let anchor = if is_left {
                    HorizontalTextAnchor::End
                } else {
                    HorizontalTextAnchor::Start
                };
                root = root
                    .child(
                        div()
                            .absolute()
                            .left(px(tick_left))
                            .top(px(y_px - half_tick))
                            .w(px(config.tick_size))
                            .h(px(config.domain_line_width))
                            .bg(theme.axis_line_color()),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(label_x))
                            .top(px(y_px))
                            .child(render_glyph_text_anchored(
                                label,
                                &font_config,
                                anchor,
                                VerticalTextAnchor::Middle,
                            )),
                    );
            }

            if let Some(title) = &config.title {
                let title_cfg = GlyphTextConfig {
                    font_size: config.title_font_size,
                    color: theme.axis_label_color(),
                    rotation: -std::f32::consts::FRAC_PI_2,
                    letter_spacing: 0.1,
                };
                let title_x = if is_left { 10.0 } else { total_size - 10.0 };
                root = root.child(
                    div()
                        .absolute()
                        .left(px(title_x))
                        .top(px(size * 0.5))
                        .child(render_glyph_text_anchored(
                            title,
                            &title_cfg,
                            HorizontalTextAnchor::Middle,
                            VerticalTextAnchor::Middle,
                        )),
                );
            }
            root.into_any_element()
        }
    }
}

/// Batched X/Y error-bar segment in plot-local pixel coordinates.
#[cfg(feature = "gpui")]
#[derive(Clone, Copy)]
pub(crate) struct ErrorBarQuad {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub cap_dx: f32,
    pub cap_dy: f32,
}

/// Render batched error-bar whiskers with end-caps inside a GPUI plot area.
#[cfg(feature = "gpui")]
pub(crate) fn render_error_bars_gpui(
    bars: Vec<ErrorBarQuad>,
    color: Rgba,
    stroke_width: f32,
) -> Option<AnyElement> {
    if bars.is_empty() {
        return None;
    }
    let bars: Arc<[ErrorBarQuad]> = bars.into();
    let sw = stroke_width.max(1.0);
    Some(
        canvas(
            move |_bounds, _window, _cx| Arc::clone(&bars),
            move |bounds, bars, window, _cx| {
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = bounds.origin.y.into();
                let mut builder = PathBuilder::stroke(px(sw));
                for eb in bars.iter() {
                    builder.move_to(point(px(ox + eb.x0), px(oy + eb.y0)));
                    builder.line_to(point(px(ox + eb.x1), px(oy + eb.y1)));
                    if eb.cap_dx > 0.0 || eb.cap_dy > 0.0 {
                        builder.move_to(point(px(ox + eb.x0 - eb.cap_dx), px(oy + eb.y0 - eb.cap_dy)));
                        builder.line_to(point(px(ox + eb.x0 + eb.cap_dx), px(oy + eb.y0 + eb.cap_dy)));
                        builder.move_to(point(px(ox + eb.x1 - eb.cap_dx), px(oy + eb.y1 - eb.cap_dy)));
                        builder.line_to(point(px(ox + eb.x1 + eb.cap_dx), px(oy + eb.y1 + eb.cap_dy)));
                    }
                }
                if let Ok(path) = builder.build() {
                    window.paint_path(path, color);
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element(),
    )
}

/// Resolve a stable, non-colliding GPUI [`gpui::ElementId`] for a chart's Vello
/// surface.
///
/// Uses `explicit_id` directly for primary slot `0` (and derives a deterministic
/// `NamedInteger` for secondary slots `> 0`), or hashes `(tag, caller, title, slot)`
/// so sibling charts at different call sites or with different titles never
/// overwrite each other's retained Vello backend state.
#[cfg(feature = "gpui")]
pub(crate) fn resolved_chart_element_id(
    explicit_id: Option<&gpui::ElementId>,
    caller: &'static std::panic::Location<'static>,
    title: Option<&str>,
    tag: &'static str,
    slot: u64,
) -> gpui::ElementId {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    if let Some(id) = explicit_id {
        if slot == 0 {
            return id.clone();
        }
        let mut hasher = DefaultHasher::new();
        tag.hash(&mut hasher);
        id.hash(&mut hasher);
        slot.hash(&mut hasher);
        return gpui::ElementId::NamedInteger(
            gpui::SharedString::new_static(tag),
            hasher.finish(),
        );
    }

    let mut hasher = DefaultHasher::new();
    tag.hash(&mut hasher);
    caller.file().hash(&mut hasher);
    caller.line().hash(&mut hasher);
    caller.column().hash(&mut hasher);
    title.hash(&mut hasher);
    slot.hash(&mut hasher);
    gpui::ElementId::NamedInteger(gpui::SharedString::new_static(tag), hasher.finish())
}

/// Append an axis-aligned rectangle directly into a kurbo `BezPath` without
/// allocating an intermediate `Shape::to_path` buffer.
#[cfg(feature = "vello")]
pub(crate) fn push_rect_path(
    path: &mut d3rs::vello2d::kurbo::BezPath,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) {
    use d3rs::vello2d::kurbo::PathEl;
    path.push(PathEl::MoveTo((x0, y0).into()));
    path.push(PathEl::LineTo((x1, y0).into()));
    path.push(PathEl::LineTo((x1, y1).into()));
    path.push(PathEl::LineTo((x0, y1).into()));
    path.push(PathEl::ClosePath);
}

/// Append a rounded rectangle directly into a kurbo `BezPath` using four cubic
/// corner arcs without allocating an intermediate `RoundedRect::to_path` buffer.
#[cfg(feature = "vello")]
pub(crate) fn push_rounded_rect_path(
    path: &mut d3rs::vello2d::kurbo::BezPath,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    radius: f64,
) {
    use d3rs::vello2d::kurbo::PathEl;
    const KAPPA: f64 = 0.552_284_749_830_793_6;

    let (left, right) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    let (top, bottom) = if y0 <= y1 { (y0, y1) } else { (y1, y0) };
    if !radius.is_finite() || radius <= 0.0 {
        push_rect_path(path, left, top, right, bottom);
        return;
    }
    let r = radius
        .min((right - left) * 0.5)
        .min((bottom - top) * 0.5);
    if r <= 0.0 {
        push_rect_path(path, left, top, right, bottom);
        return;
    }
    let rk = r * (1.0 - KAPPA);
    path.push(PathEl::MoveTo((left + r, top).into()));
    path.push(PathEl::LineTo((right - r, top).into()));
    path.push(PathEl::CurveTo(
        (right - rk, top).into(),
        (right, top + rk).into(),
        (right, top + r).into(),
    ));
    path.push(PathEl::LineTo((right, bottom - r).into()));
    path.push(PathEl::CurveTo(
        (right, bottom - rk).into(),
        (right - rk, bottom).into(),
        (right - r, bottom).into(),
    ));
    path.push(PathEl::LineTo((left + r, bottom).into()));
    path.push(PathEl::CurveTo(
        (left + rk, bottom).into(),
        (left, bottom - rk).into(),
        (left, bottom - r).into(),
    ));
    path.push(PathEl::LineTo((left, top + r).into()));
    path.push(PathEl::CurveTo(
        (left, top + rk).into(),
        (left + rk, top).into(),
        (left + r, top).into(),
    ));
    path.push(PathEl::ClosePath);
}

/// Append a circle directly into a kurbo `BezPath` using four cubic Bezier
/// quarter-arcs without calling `Circle::to_path`.
#[cfg(feature = "vello")]
pub(crate) fn push_circle_path(
    path: &mut d3rs::vello2d::kurbo::BezPath,
    cx: f64,
    cy: f64,
    r: f64,
) {
    use d3rs::vello2d::kurbo::PathEl;
    const KAPPA: f64 = 0.552_284_749_830_793_6;

    if !r.is_finite() || r <= 0.0 {
        return;
    }
    let k = r * KAPPA;
    path.push(PathEl::MoveTo((cx + r, cy).into()));
    path.push(PathEl::CurveTo(
        (cx + r, cy + k).into(),
        (cx + k, cy + r).into(),
        (cx, cy + r).into(),
    ));
    path.push(PathEl::CurveTo(
        (cx - k, cy + r).into(),
        (cx - r, cy + k).into(),
        (cx - r, cy).into(),
    ));
    path.push(PathEl::CurveTo(
        (cx - r, cy - k).into(),
        (cx - k, cy - r).into(),
        (cx, cy - r).into(),
    ));
    path.push(PathEl::CurveTo(
        (cx + k, cy - r).into(),
        (cx + r, cy - k).into(),
        (cx + r, cy).into(),
    ));
    path.push(PathEl::ClosePath);
}
