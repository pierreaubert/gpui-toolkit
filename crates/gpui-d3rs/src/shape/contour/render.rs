use super::contour_band_element::ContourBandElement;
use super::contour_config::ContourConfig;
use super::contour_element::ContourElement;
use super::heatmap_data::HeatmapData;
use super::heatmap_element::HeatmapElement;
use crate::contour::Contour;
use crate::contour::ContourBand;
use crate::scale::Scale;
use std::sync::Arc;

#[cfg(feature = "vello-gpui")]
use super::misc::split_stroke_points;
#[cfg(feature = "vello-gpui")]
use crate::shape::contour_smoothing::{StrokePoint, smooth_stroke_segment};

#[cfg(feature = "gpui")]
use gpui::prelude::*;

/// Render contours using scales
///
/// # Example
///
/// ```rust,no_run
/// use d3rs::scale::LinearScale;
/// use d3rs::shape::contour::{render_contour, ContourConfig};
/// use d3rs::contour::ContourGenerator;
///
/// let values = vec![0.0; 16]; // 4x4 grid
/// let generator = ContourGenerator::new(4, 4);
/// let contours = generator.contours(&values, &[0.5]);
///
/// let x_scale = LinearScale::new().domain(0.0, 4.0).range(0.0, 400.0);
/// let y_scale = LinearScale::new().domain(0.0, 4.0).range(0.0, 400.0);
///
/// let config = ContourConfig::new()
///     .stroke_width(2.0)
///     .fill(true)
///     .fill_opacity(0.3);
///
/// // render_contour(contours, &x_scale, &y_scale, &config)
/// ```
pub fn render_contour<XS, YS>(
    contours: impl Into<Arc<[Contour]>>,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> ContourElement<XS, YS>
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    ContourElement::new(contours, x_scale.clone(), y_scale.clone()).config(config.clone())
}

/// Render filled contour bands using scales
pub fn render_contour_bands<XS, YS>(
    bands: impl Into<Arc<[ContourBand]>>,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> ContourBandElement<XS, YS>
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    ContourBandElement::new(bands, x_scale.clone(), y_scale.clone()).config(config.clone())
}

/// Render a heatmap (2D grid of colored cells) using scales
#[track_caller]
pub fn render_heatmap<XS, YS>(
    data: HeatmapData,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> HeatmapElement<XS, YS>
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    let element =
        HeatmapElement::new(data, x_scale.clone(), y_scale.clone()).config(config.clone());
    match config.value_range {
        Some((min, max)) => element.value_range(min, max),
        None => element,
    }
}

/// Dispatch contours through the renderer selected on [`ContourConfig`].
/// Explicit `render_contour` and `render_contour_vello` entry points remain
/// available for callers that need to pin a backend for diagnostics.
#[cfg(feature = "gpui")]
#[track_caller]
pub fn render_contour_selected<XS, YS>(
    contours: impl Into<Arc<[Contour]>>,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> gpui::AnyElement
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    let contours = contours.into();
    #[cfg(feature = "vello-gpui")]
    if config.renderer_2d.is_vello() {
        return render_contour_vello(contours, x_scale, y_scale, config, config.vello_backend)
            .into_any_element();
    }
    render_contour(contours, x_scale, y_scale, config).into_any_element()
}

/// Dispatch contour bands through the renderer selected on [`ContourConfig`].
#[cfg(feature = "gpui")]
#[track_caller]
pub fn render_contour_bands_selected<XS, YS>(
    bands: impl Into<Arc<[ContourBand]>>,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> gpui::AnyElement
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    let bands = bands.into();
    #[cfg(feature = "vello-gpui")]
    if config.renderer_2d.is_vello() {
        return render_contour_bands_vello(bands, x_scale, y_scale, config, config.vello_backend)
            .into_any_element();
    }
    render_contour_bands(bands, x_scale, y_scale, config).into_any_element()
}

/// Dispatch heatmaps through the renderer selected on [`ContourConfig`].
#[cfg(feature = "gpui")]
#[track_caller]
pub fn render_heatmap_selected<XS, YS>(
    data: HeatmapData,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> gpui::AnyElement
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    #[cfg(feature = "vello-gpui")]
    if config.renderer_2d.is_vello() {
        return render_heatmap_vello(data, x_scale, y_scale, config, config.vello_backend)
            .into_any_element();
    }
    render_heatmap(data, x_scale, y_scale, config).into_any_element()
}

#[cfg(feature = "vello-gpui")]
fn hash_contour_scales_and_config<XS, YS>(
    key: &mut crate::vello2d::SceneCacheKey,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    let (xd0, xd1) = x_scale.domain();
    let (xr0, xr1) = x_scale.range();
    let (yd0, yd1) = y_scale.domain();
    let (yr0, yr1) = y_scale.range();
    key.add(std::any::TypeId::of::<XS>())
        .add(std::any::TypeId::of::<YS>())
        .add_f64(xd0)
        .add_f64(xd1)
        .add_f64(xr0)
        .add_f64(xr1)
        .add_f64(yd0)
        .add_f64(yd1)
        .add_f64(yr0)
        .add_f64(yr1)
        .add_f32(config.stroke_width)
        .add(config.fill)
        .add_f32(config.fill_opacity)
        .add_f32(config.stroke_opacity)
        .add_f32(config.stroke_color.r)
        .add_f32(config.stroke_color.g)
        .add_f32(config.stroke_color.b)
        .add_f32(config.stroke_color.a)
        .add_f32(config.fill_color.r)
        .add_f32(config.fill_color.g)
        .add_f32(config.fill_color.b)
        .add_f32(config.fill_color.a)
        .add(config.smooth_strokes)
        .add(config.smoothing_iterations)
        .add_f32(config.smoothing_max_deviation_px);
    match config.value_range {
        Some((min, max)) => {
            key.add(1_u8).add_f64(min).add_f64(max);
        }
        None => {
            key.add(0_u8);
        }
    }
    match config.color_scale.as_ref() {
        Some(scale) => {
            key.add(1_u8);
            for t in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let c = scale(t);
                key.add_f32(c.r).add_f32(c.g).add_f32(c.b).add_f32(c.a);
            }
        }
        None => {
            key.add(0_u8);
        }
    }
}

#[cfg(feature = "vello-gpui")]
fn contour_scene_cache_key<XS, YS>(
    contours: &[Contour],
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> u64
where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    let mut key = crate::vello2d::SceneCacheKey::new();
    hash_contour_scales_and_config(&mut key, x_scale, y_scale, config);
    key.add(contours.len());
    for contour in contours {
        key.add_f64(contour.value).add(contour.coordinates.len());
        for ring in &contour.coordinates {
            key.add(ring.points.len());
            for pt in &ring.points {
                key.add_f64(pt.x).add_f64(pt.y);
            }
        }
    }
    key.finish()
}

#[cfg(feature = "vello-gpui")]
fn contour_bands_scene_cache_key<XS, YS>(
    bands: &[ContourBand],
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> u64
where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    let mut key = crate::vello2d::SceneCacheKey::new();
    hash_contour_scales_and_config(&mut key, x_scale, y_scale, config);
    key.add(bands.len());
    for band in bands {
        key.add_f64(band.lower)
            .add_f64(band.upper)
            .add(band.polygons.len());
        for ring in &band.polygons {
            key.add(ring.points.len());
            for pt in &ring.points {
                key.add_f64(pt.x).add_f64(pt.y);
            }
        }
    }
    key.finish()
}

#[cfg(feature = "vello-gpui")]
fn heatmap_scene_cache_key<XS, YS>(
    data: &HeatmapData,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
) -> u64
where
    XS: Scale<f64, f64> + 'static,
    YS: Scale<f64, f64> + 'static,
{
    let mut key = crate::vello2d::SceneCacheKey::new();
    hash_contour_scales_and_config(&mut key, x_scale, y_scale, config);
    key.add(data.width)
        .add(data.height)
        .add(data.x_values.len())
        .add(data.y_values.len())
        .add(data.values.len());
    for &x in &data.x_values {
        key.add_f64(x);
    }
    for &y in &data.y_values {
        key.add_f64(y);
    }
    for &v in data.values.iter() {
        key.add_f64(v);
    }
    key.finish()
}

#[cfg(feature = "vello-gpui")]
#[track_caller]
pub fn render_contour_vello<XS, YS>(
    contours: impl Into<Arc<[Contour]>>,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    backend: crate::vello2d::RasterBackend,
) -> impl IntoElement
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    let contours: Arc<[Contour]> = contours.into();
    let cache_key = contour_scene_cache_key(&contours, x_scale, y_scale, config);
    let x_scale = x_scale.clone();
    let y_scale = y_scale.clone();
    let config = config.clone();
    crate::vello2d::VelloChartElement::with_builder(move |width, height| {
        contour_chart_scene(&contours, &x_scale, &y_scale, &config, width, height)
    })
    .cache_key(cache_key)
    .backend(backend)
    .absolute()
}

/// Build a backend-neutral Vello scene for contour lines and fills.
#[cfg(feature = "vello-gpui")]
pub fn contour_chart_scene<XS, YS>(
    contours: &[Contour],
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    width: f32,
    height: f32,
) -> crate::vello2d::ChartScene
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    use crate::vello2d::kurbo::{BezPath, PathEl, Stroke};
    use crate::vello2d::peniko::{Brush, Color};

    let value_range = (
        contours
            .iter()
            .map(|contour| contour.value)
            .fold(f64::INFINITY, f64::min),
        contours
            .iter()
            .map(|contour| contour.value)
            .fold(f64::NEG_INFINITY, f64::max),
    );
    let (x0, x1) = x_scale.range();
    let (y0, y1) = y_scale.range();
    let x_span = (x1 - x0).abs().max(f64::EPSILON);
    let y_span = (y1 - y0).abs().max(f64::EPSILON);
    let value_span = (value_range.1 - value_range.0).abs();
    let color_for = |value: f64, fallback: crate::color::D3Color, alpha: f32| {
        let t = if value_span < 1e-10 {
            0.5
        } else {
            (value - value_range.0) / value_span
        };
        let color = config
            .color_scale
            .as_ref()
            .map_or(fallback, |scale| scale(t));
        let rgba = color.to_rgba();
        Brush::Solid(Color::new([rgba.r, rgba.g, rgba.b, rgba.a * alpha]))
    };
    let mut scene = crate::vello2d::ChartScene::new();
    for contour in contours {
        let stroke_brush = color_for(contour.value, config.stroke_color, config.stroke_opacity);
        let fill_brush = color_for(contour.value, config.fill_color, config.fill_opacity);
        for ring in &contour.coordinates {
            if ring.points.len() < 2 {
                continue;
            }
            let screen_points: Vec<_> = ring
                .points
                .iter()
                .map(|point| {
                    let x = ((x_scale.scale(point.x) - x0.min(x1)) / x_span) * f64::from(width);
                    let y = ((y_scale.scale(point.y) - y0.min(y1)) / y_span) * f64::from(height);
                    StrokePoint::new(x as f32, y as f32)
                })
                .collect();
            let closed = contour_ring_is_closed(&screen_points);
            let x_jump_threshold = width * 0.15;
            let y_jump_threshold = height * 0.15;
            if config.fill
                && closed
                && !contour_ring_has_jump(&screen_points, x_jump_threshold, y_jump_threshold)
            {
                let mut path = BezPath::new();
                for (index, point) in screen_points.iter().enumerate() {
                    path.push(if index == 0 {
                        PathEl::MoveTo((f64::from(point.x), f64::from(point.y)).into())
                    } else {
                        PathEl::LineTo((f64::from(point.x), f64::from(point.y)).into())
                    });
                }
                path.push(PathEl::ClosePath);
                scene.fill_path(path, fill_brush.clone());
            }
            if config.stroke_width > 0.0 && config.stroke_opacity > 0.0 {
                let draw_points = if closed && screen_points.len() >= 2 {
                    &screen_points[..screen_points.len() - 1]
                } else {
                    &*screen_points
                };
                let segments = split_stroke_points(draw_points, x_jump_threshold, y_jump_threshold);
                let closes_single_segment = closed && segments.len() == 1;
                let mut path = BezPath::new();
                for segment in segments {
                    let smoothed = smooth_stroke_segment(
                        &segment,
                        closes_single_segment && segment.len() >= 3,
                        config.smooth_strokes,
                        config.smoothing_iterations,
                        config.smoothing_max_deviation_px,
                    );
                    if smoothed.len() < 2 {
                        continue;
                    }
                    path.push(PathEl::MoveTo(
                        (f64::from(smoothed[0].x), f64::from(smoothed[0].y)).into(),
                    ));
                    for point in &smoothed[1..] {
                        path.push(PathEl::LineTo(
                            (f64::from(point.x), f64::from(point.y)).into(),
                        ));
                    }
                    if closes_single_segment && segment.len() >= 3 {
                        path.push(PathEl::LineTo(
                            (f64::from(smoothed[0].x), f64::from(smoothed[0].y)).into(),
                        ));
                    }
                }
                if !path.is_empty() {
                    scene.stroke_path(
                        path,
                        Stroke::new(f64::from(config.stroke_width)),
                        stroke_brush.clone(),
                    );
                }
            }
        }
    }
    scene
}

#[cfg(feature = "vello-gpui")]
fn contour_ring_is_closed(points: &[StrokePoint]) -> bool {
    points.len() >= 2
        && (points[0].x - points[points.len() - 1].x).abs() < 1.0
        && (points[0].y - points[points.len() - 1].y).abs() < 1.0
}

#[cfg(feature = "vello-gpui")]
fn contour_ring_has_jump(points: &[StrokePoint], x_threshold: f32, y_threshold: f32) -> bool {
    split_stroke_points(points, x_threshold, y_threshold).len() > 1
}

#[cfg(feature = "vello-gpui")]
#[track_caller]
pub fn render_contour_bands_vello<XS, YS>(
    bands: impl Into<Arc<[ContourBand]>>,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    backend: crate::vello2d::RasterBackend,
) -> impl IntoElement
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    let bands: Arc<[ContourBand]> = bands.into();
    let cache_key = contour_bands_scene_cache_key(&bands, x_scale, y_scale, config);
    let x_scale = x_scale.clone();
    let y_scale = y_scale.clone();
    let config = config.clone();
    crate::vello2d::VelloChartElement::with_builder(move |width, height| {
        contour_bands_chart_scene(&bands, &x_scale, &y_scale, &config, width, height)
    })
    .cache_key(cache_key)
    .backend(backend)
    .absolute()
}

/// Build a backend-neutral Vello scene for filled contour bands.
#[cfg(feature = "vello-gpui")]
pub fn contour_bands_chart_scene<XS, YS>(
    bands: &[ContourBand],
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    width: f32,
    height: f32,
) -> crate::vello2d::ChartScene
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    use crate::vello2d::kurbo::{BezPath, PathEl, Stroke};
    use crate::vello2d::peniko::{Brush, Color};

    let value_range = (
        bands
            .iter()
            .map(|band| band.lower)
            .fold(f64::INFINITY, f64::min),
        bands
            .iter()
            .map(|band| band.upper)
            .fold(f64::NEG_INFINITY, f64::max),
    );
    let (x0, x1) = x_scale.range();
    let (y0, y1) = y_scale.range();
    let x_span = (x1 - x0).abs().max(f64::EPSILON);
    let y_span = (y1 - y0).abs().max(f64::EPSILON);
    let value_span = (value_range.1 - value_range.0).abs();
    let mut scene = crate::vello2d::ChartScene::new();
    for band in bands {
        let t = if value_span < 1e-10 {
            0.5
        } else {
            (band.mid_value() - value_range.0) / value_span
        };
        let color = config
            .color_scale
            .as_ref()
            .map_or(config.fill_color, |scale| scale(t));
        let rgba = color.to_rgba();
        for ring in &band.polygons {
            if ring.points.len() < 3 {
                continue;
            }
            let mut path = BezPath::new();
            for (index, point) in ring.points.iter().enumerate() {
                let x = ((x_scale.scale(point.x) - x0.min(x1)) / x_span) * f64::from(width);
                let y = ((y_scale.scale(point.y) - y0.min(y1)) / y_span) * f64::from(height);
                path.push(if index == 0 {
                    PathEl::MoveTo((x, y).into())
                } else {
                    PathEl::LineTo((x, y).into())
                });
            }
            path.push(PathEl::ClosePath);
            scene.fill_path(
                path.clone(),
                Brush::Solid(Color::new([
                    rgba.r,
                    rgba.g,
                    rgba.b,
                    rgba.a * config.fill_opacity,
                ])),
            );
            if config.stroke_width > 0.0 && config.stroke_opacity > 0.0 {
                scene.stroke_path(
                    path,
                    Stroke::new(f64::from(config.stroke_width)),
                    Brush::Solid(Color::new([
                        rgba.r,
                        rgba.g,
                        rgba.b,
                        rgba.a * config.stroke_opacity,
                    ])),
                );
            }
        }
    }
    scene
}

#[cfg(feature = "vello-gpui")]
#[track_caller]
pub fn render_heatmap_vello<XS, YS>(
    data: HeatmapData,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    backend: crate::vello2d::RasterBackend,
) -> impl IntoElement
where
    XS: Scale<f64, f64> + Clone + 'static,
    YS: Scale<f64, f64> + Clone + 'static,
{
    let cache_key = heatmap_scene_cache_key(&data, x_scale, y_scale, config);
    let x_scale = x_scale.clone();
    let y_scale = y_scale.clone();
    let config = config.clone();
    crate::vello2d::VelloChartElement::with_builder(move |width, height| {
        heatmap_chart_scene(&data, &x_scale, &y_scale, &config, width, height)
    })
    .cache_key(cache_key)
    .backend(backend)
    .absolute()
}

/// Build a backend-neutral Vello scene for a heatmap.
///
/// Cells are batched by quantized 8-bit RGBA color into shared `BezPath`s, and
/// contiguous horizontal runs of equal quantized color are merged into wider
/// rectangles, reducing `ChartScene` command counts from $O(W \cdot H)$ to at
/// most the number of distinct quantized colors present in the heatmap.
#[cfg(feature = "vello-gpui")]
pub fn heatmap_chart_scene<XS, YS>(
    data: &HeatmapData,
    x_scale: &XS,
    y_scale: &YS,
    config: &ContourConfig,
    width: f32,
    height: f32,
) -> crate::vello2d::ChartScene
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    use crate::vello2d::kurbo::{BezPath, PathEl};
    use crate::vello2d::peniko::{Brush, Color};
    use std::collections::HashMap;

    let mut scene = crate::vello2d::ChartScene::new();
    if data.width == 0 || data.height == 0 {
        return scene;
    }

    let value_range = config.value_range.unwrap_or_else(|| {
        (
            data.values.iter().copied().fold(f64::INFINITY, f64::min),
            data.values
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max),
        )
    });
    let (x0, x1) = x_scale.range();
    let (y0, y1) = y_scale.range();
    let x_min_range = x0.min(x1);
    let y_min_range = y0.min(y1);
    let x_span = (x1 - x0).abs().max(f64::EPSILON);
    let y_span = (y1 - y0).abs().max(f64::EPSILON);
    let value_span = (value_range.1 - value_range.0).abs();
    let width_f64 = f64::from(width);
    let height_f64 = f64::from(height);

    // Precompute screen-space column and row edges once (W + H scale calls
    // instead of 2 * W * H).
    let x_edges: Vec<(f64, f64)> = (0..data.width)
        .map(|column| {
            let x_data = data.x_values[column];
            let x_next = data
                .x_values
                .get(column + 1)
                .copied()
                .unwrap_or(x_data + 1.0);
            let xa = ((x_scale.scale(x_data) - x_min_range) / x_span) * width_f64;
            let xb = ((x_scale.scale(x_next) - x_min_range) / x_span) * width_f64;
            (xa.min(xb), xa.max(xb))
        })
        .collect();

    let y_edges: Vec<(f64, f64)> = (0..data.height)
        .map(|row| {
            let y_data = data.y_values[row];
            let y_next = data.y_values.get(row + 1).copied().unwrap_or(y_data + 1.0);
            let ya = ((y_scale.scale(y_data) - y_min_range) / y_span) * height_f64;
            let yb = ((y_scale.scale(y_next) - y_min_range) / y_span) * height_f64;
            (ya.min(yb), ya.max(yb))
        })
        .collect();

    let quantize_rgba8 = |r: f32, g: f32, b: f32, a: f32| -> [u8; 4] {
        [
            (r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    };

    // Deterministic insertion-ordered color buckets: u32 key -> index in `batches`.
    let mut bucket_index: HashMap<u32, usize> = HashMap::new();
    let mut batches: Vec<([u8; 4], BezPath)> = Vec::new();

    let mut flush_run = |rgba8: [u8; 4], x_lo: f64, y_lo: f64, x_hi: f64, y_hi: f64| {
        let key = u32::from_ne_bytes(rgba8);
        let idx = *bucket_index.entry(key).or_insert_with(|| {
            let next = batches.len();
            batches.push((rgba8, BezPath::new()));
            next
        });
        // Expand by half a pixel on every side: exactly abutting rects leave
        // anti-aliased hairline seams between cells, which reads as a fine mesh
        // over smooth fields. Later cells simply paint over the overlap.
        let rx0 = x_lo - 0.5;
        let ry0 = y_lo - 0.5;
        let rx1 = x_hi + 0.5;
        let ry1 = y_hi + 0.5;
        let path = &mut batches[idx].1;
        path.push(PathEl::MoveTo((rx0, ry0).into()));
        path.push(PathEl::LineTo((rx1, ry0).into()));
        path.push(PathEl::LineTo((rx1, ry1).into()));
        path.push(PathEl::LineTo((rx0, ry1).into()));
        path.push(PathEl::ClosePath);
    };

    for (row, &(y_lo, y_hi)) in y_edges.iter().enumerate() {
        let mut active_run: Option<([u8; 4], f64, f64)> = None;

        for (column, &(x_lo, x_hi)) in x_edges.iter().enumerate() {
            let Some(value) = data.get(column, row) else {
                if let Some((run_color, rx0, rx1)) = active_run.take() {
                    flush_run(run_color, rx0, y_lo, rx1, y_hi);
                }
                continue;
            };
            if !value.is_finite() {
                if let Some((run_color, rx0, rx1)) = active_run.take() {
                    flush_run(run_color, rx0, y_lo, rx1, y_hi);
                }
                continue;
            }
            let t = if value_span < 1e-10 {
                0.5
            } else {
                (value - value_range.0) / value_span
            };
            let color = config
                .color_scale
                .as_ref()
                .map_or(config.fill_color, |scale| scale(t));
            let rgba = color.to_rgba();
            let rgba8 = quantize_rgba8(rgba.r, rgba.g, rgba.b, rgba.a * config.fill_opacity);
            if rgba8[3] == 0 {
                if let Some((run_color, rx0, rx1)) = active_run.take() {
                    flush_run(run_color, rx0, y_lo, rx1, y_hi);
                }
                continue;
            }

            if let Some((run_color, rx0, rx1)) = active_run {
                if run_color == rgba8 && x_lo <= rx1 + 1e-6 && x_hi >= rx0 - 1e-6 {
                    active_run = Some((run_color, rx0.min(x_lo), rx1.max(x_hi)));
                } else {
                    flush_run(run_color, rx0, y_lo, rx1, y_hi);
                    active_run = Some((rgba8, x_lo, x_hi));
                }
            } else {
                active_run = Some((rgba8, x_lo, x_hi));
            }
        }

        if let Some((run_color, rx0, rx1)) = active_run {
            flush_run(run_color, rx0, y_lo, rx1, y_hi);
        }
    }

    for (rgba8, path) in batches {
        if !path.is_empty() {
            scene.fill_path(
                path,
                Brush::Solid(Color::new([
                    f32::from(rgba8[0]) / 255.0,
                    f32::from(rgba8[1]) / 255.0,
                    f32::from(rgba8[2]) / 255.0,
                    f32::from(rgba8[3]) / 255.0,
                ])),
            );
        }
    }
    scene
}

#[cfg(all(test, feature = "vello-gpui"))]
mod cache_key_tests {
    use super::{
        ContourConfig, HeatmapData, contour_bands_scene_cache_key, contour_scene_cache_key,
        heatmap_scene_cache_key,
    };
    use crate::contour::ContourGenerator;
    use crate::scale::{LinearScale, LogScale};

    #[test]
    fn contour_and_heatmap_cache_keys_are_stable_and_content_sensitive() {
        let values = vec![
            0.0, 0.2, 0.4, 0.2, //
            0.2, 0.8, 0.9, 0.3, //
            0.4, 0.9, 1.0, 0.4, //
            0.1, 0.2, 0.3, 0.1,
        ];
        let generator = ContourGenerator::new(4, 4);
        let contours = generator.contours(&values, &[0.5]);
        let bands = generator.contour_bands(&values, &[0.2, 0.5, 0.8]);
        let x_scale = LinearScale::new().domain(1.0, 4.0).range(0.0, 200.0);
        let y_scale = LinearScale::new().domain(1.0, 4.0).range(0.0, 200.0);
        let config = ContourConfig::new();

        // Identical inputs yield identical cache keys.
        let c1 = contour_scene_cache_key(&contours, &x_scale, &y_scale, &config);
        let c2 = contour_scene_cache_key(&contours, &x_scale, &y_scale, &config);
        assert_eq!(c1, c2);

        // Changing config or scale type changes the cache key.
        let thick = ContourConfig::new().stroke_width(4.0);
        assert_ne!(
            c1,
            contour_scene_cache_key(&contours, &x_scale, &y_scale, &thick)
        );
        let log_x = LogScale::new().domain(1.0, 4.0).range(0.0, 200.0);
        assert_ne!(
            c1,
            contour_scene_cache_key(&contours, &log_x, &y_scale, &config)
        );

        let b1 = contour_bands_scene_cache_key(&bands, &x_scale, &y_scale, &config);
        let b2 = contour_bands_scene_cache_key(&bands, &x_scale, &y_scale, &config);
        assert_eq!(b1, b2);
        assert_ne!(
            b1,
            contour_bands_scene_cache_key(&bands, &x_scale, &y_scale, &thick)
        );

        let heatmap = HeatmapData::new(vec![1.0, 2.0], vec![1.0, 2.0], vec![0.1, 0.2, 0.3, 0.4]);
        let h1 = heatmap_scene_cache_key(&heatmap, &x_scale, &y_scale, &config);
        let h2 = heatmap_scene_cache_key(&heatmap, &x_scale, &y_scale, &config);
        assert_eq!(h1, h2);
        let changed_heatmap =
            HeatmapData::new(vec![1.0, 2.0], vec![1.0, 2.0], vec![0.1, 0.2, 0.3, 0.9]);
        assert_ne!(
            h1,
            heatmap_scene_cache_key(&changed_heatmap, &x_scale, &y_scale, &config)
        );
    }
}
