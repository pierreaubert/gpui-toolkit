//! XY-style screen-bounded scatter rendering.
//!
//! A [`DensityPyramid`] is built once when the element is created. Painting a
//! dense trace then composes only a viewport-sized grid, instead of submitting
//! every original point to the GPU.

use super::misc::to_color4;
use crate::color::D3Color;
#[cfg(not(feature = "vello-gpui"))]
use crate::gpu2d::element::Chart2DElement;
#[cfg(not(feature = "vello-gpui"))]
use crate::gpu2d::primitives::Rect;
use crate::lod::{DensityPyramid, LodBounds};
use crate::scale::Scale;
use crate::shape::ScatterPoint;
use gpui::IntoElement;
#[cfg(not(feature = "vello-gpui"))]
use gpui::{Bounds, Pixels};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Rendering policy for [`render_lod_scatter`].
#[derive(Debug, Clone)]
pub struct LodScatterConfig {
    /// Constant colour used for direct points and the density surface.
    pub color: D3Color,
    /// Maximum alpha at the densest cell.
    pub opacity: f32,
    /// Radius of exact, direct-rendered points.
    pub point_radius: f32,
    /// Number of visible points below which exact circles are rendered.
    pub direct_point_budget: usize,
    /// Edge dimension of the cached, power-of-two density base grid.
    pub pyramid_dimension: usize,
    /// Finest-level stretch allowed before `DensityPyramid::compose` declines
    /// a view. The current element uses the full scale domain; callers using
    /// the pyramid API directly can exact-bin a deeper visible window.
    pub max_upsample: usize,
    /// Viewport in normalized scale space. `LodBounds::new(0, 1, 0, 1)` shows
    /// the complete trace; narrower bounds compose a zoomed density view.
    pub viewport: LodBounds,
}

impl Default for LodScatterConfig {
    fn default() -> Self {
        Self {
            color: D3Color::from_hex(0x4f46e5),
            opacity: 0.88,
            point_radius: 3.0,
            direct_point_budget: 20_000,
            pyramid_dimension: 512,
            max_upsample: 2,
            viewport: LodBounds::new(0.0, 1.0, 0.0, 1.0).expect("unit viewport is valid"),
        }
    }
}

impl LodScatterConfig {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn color(mut self, color: D3Color) -> Self {
        self.color = color;
        self
    }

    pub fn opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn direct_point_budget(mut self, budget: usize) -> Self {
        self.direct_point_budget = budget;
        self
    }

    pub fn pyramid_dimension(mut self, dimension: usize) -> Self {
        self.pyramid_dimension = dimension;
        self
    }

    pub fn viewport(mut self, viewport: LodBounds) -> Self {
        self.viewport = viewport;
        self
    }
}

const MAX_DENSITY_DIMENSION: usize = 1024;

/// Retained, normalized scatter data plus its derived density cache.
///
/// Construct this once for data that survives chart updates, then call
/// [`Self::render`] with changed visual policy or viewport values. Painting
/// never rebuilds the pyramid.
#[derive(Clone)]
pub struct LodScatter {
    normalized: Arc<[(f64, f64)]>,
    pyramid: Option<Arc<DensityPyramid>>,
    data_hash: u64,
}

impl LodScatter {
    /// Create a retained cache from scale-normalized coordinates.
    pub fn from_normalized(points: Vec<(f64, f64)>, pyramid_dimension: usize) -> Self {
        let normalized: Arc<[(f64, f64)]> = points
            .into_iter()
            .filter(|(x, y)| x.is_finite() && y.is_finite())
            .collect::<Vec<_>>()
            .into();
        let mut hasher = DefaultHasher::new();
        normalized.len().hash(&mut hasher);
        for &(x, y) in normalized.iter() {
            x.to_bits().hash(&mut hasher);
            y.to_bits().hash(&mut hasher);
        }
        pyramid_dimension.hash(&mut hasher);
        let data_hash = hasher.finish();
        let (x, y): (Vec<_>, Vec<_>) = normalized.iter().copied().unzip();
        let pyramid = DensityPyramid::build(
            &x,
            &y,
            LodBounds::new(0.0, 1.0, 0.0, 1.0).expect("unit bounds are valid"),
            pyramid_dimension,
        )
        .ok()
        .map(Arc::new);
        Self {
            normalized,
            pyramid,
            data_hash,
        }
    }

    pub fn len(&self) -> usize {
        self.normalized.len()
    }

    pub fn is_empty(&self) -> bool {
        self.normalized.is_empty()
    }

    /// Render with a configurable direct/density tier policy.
    #[cfg(not(feature = "vello-gpui"))]
    pub fn render(&self, config: &LodScatterConfig) -> Chart2DElement {
        render_cached_scatter(self.normalized.clone(), self.pyramid.clone(), config)
    }

    #[cfg(feature = "vello-gpui")]
    #[track_caller]
    pub fn render(&self, config: &LodScatterConfig) -> crate::vello2d::VelloChartElement {
        render_cached_scatter_vello(
            self.normalized.clone(),
            self.pyramid.clone(),
            self.data_hash,
            config,
        )
    }
}

#[cfg(not(feature = "vello-gpui"))]
fn render_cached_scatter(
    normalized: Arc<[(f64, f64)]>,
    pyramid: Option<Arc<DensityPyramid>>,
    config: &LodScatterConfig,
) -> Chart2DElement {
    let direct = normalized.len() <= config.direct_point_budget || pyramid.is_none();
    let color = to_color4(&config.color, config.opacity);
    let point_radius = config.point_radius.max(0.0);
    let viewport = config.viewport;
    let max_upsample = config.max_upsample.max(1);

    Chart2DElement::new(move |renderer, bounds: Bounds<Pixels>| {
        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        if direct {
            for &(x, y) in normalized.iter() {
                if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                    renderer.draw_circle(
                        x as f32 * width,
                        (1.0 - y as f32) * height,
                        point_radius,
                        color,
                    );
                }
            }
            return;
        }

        let grid_width = width.ceil().clamp(1.0, MAX_DENSITY_DIMENSION as f32) as usize;
        let grid_height = height.ceil().clamp(1.0, MAX_DENSITY_DIMENSION as f32) as usize;
        let Some(grid) = pyramid
            .as_ref()
            .and_then(|pyramid| pyramid.compose(viewport, grid_width, grid_height, max_upsample))
        else {
            // The view out-resolves the finest aggregate level. Drill into
            // canonical points in this window rather than showing a blank or
            // blurred density image; the retained cache keeps this scan local
            // to the visible data-space window.
            let x_span = viewport.x1 - viewport.x0;
            let y_span = viewport.y1 - viewport.y0;
            for &(x, y) in normalized.iter() {
                if x < viewport.x0 || x > viewport.x1 || y < viewport.y0 || y > viewport.y1 {
                    continue;
                }
                renderer.draw_circle(
                    ((x - viewport.x0) / x_span) as f32 * width,
                    (1.0 - (y - viewport.y0) as f32 / y_span as f32) * height,
                    point_radius.max(1.5),
                    color,
                );
            }
            return;
        };
        let maximum = grid.values.iter().copied().fold(0.0_f32, f32::max);
        if maximum <= 0.0 {
            return;
        }
        let denominator = (1.0 + maximum).ln();
        let cell_width = width / grid.width as f32;
        let cell_height = height / grid.height as f32;
        for (index, count) in grid.values.iter().copied().enumerate() {
            if count <= 0.0 {
                continue;
            }
            let column = index % grid.width;
            let row = grid.height - index / grid.width - 1;
            let alpha = color[3] * ((1.0 + count).ln() / denominator);
            renderer.draw_rect(
                Rect::new(
                    column as f32 * cell_width,
                    row as f32 * cell_height,
                    cell_width.ceil(),
                    cell_height.ceil(),
                ),
                [color[0], color[1], color[2], alpha],
                0.0,
            );
        }
    })
    .transparent()
    .absolute()
}

#[cfg(feature = "vello-gpui")]
fn lod_scatter_scene_cache_key(
    data_hash: u64,
    has_pyramid: bool,
    config: &LodScatterConfig,
) -> u64 {
    let color = to_color4(&config.color, config.opacity);
    let mut key = crate::vello2d::SceneCacheKey::new();
    key.add(data_hash)
        .add(has_pyramid)
        .add_f32(color[0])
        .add_f32(color[1])
        .add_f32(color[2])
        .add_f32(color[3])
        .add_f32(config.point_radius.max(0.0))
        .add(config.direct_point_budget)
        .add(config.max_upsample.max(1))
        .add_f64(config.viewport.x0)
        .add_f64(config.viewport.x1)
        .add_f64(config.viewport.y0)
        .add_f64(config.viewport.y1);
    key.finish()
}

#[cfg(feature = "vello-gpui")]
#[inline]
fn push_rect_elements(
    path: &mut crate::vello2d::kurbo::BezPath,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
) {
    use crate::vello2d::kurbo::PathEl;
    path.push(PathEl::MoveTo((x0, y0).into()));
    path.push(PathEl::LineTo((x1, y0).into()));
    path.push(PathEl::LineTo((x1, y1).into()));
    path.push(PathEl::LineTo((x0, y1).into()));
    path.push(PathEl::ClosePath);
}

#[cfg(feature = "vello-gpui")]
fn lod_scatter_chart_scene(
    normalized: &[(f64, f64)],
    pyramid: Option<&DensityPyramid>,
    color: [f32; 4],
    point_radius: f32,
    direct: bool,
    viewport: LodBounds,
    max_upsample: usize,
    width: f32,
    height: f32,
) -> crate::vello2d::ChartScene {
    use crate::vello2d::kurbo::{BezPath, Circle, Shape};
    use crate::vello2d::peniko::{Brush, Color};

    let mut scene = crate::vello2d::ChartScene::new();
    let brush = |rgba: [f32; 4]| Brush::Solid(Color::new(rgba));
    if direct {
        if point_radius > 0.0 {
            let mut path = BezPath::new();
            let radius = f64::from(point_radius);
            let w = f64::from(width);
            let h = f64::from(height);
            for &(x, y) in normalized {
                if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) {
                    path.extend(Circle::new((x * w, (1.0 - y) * h), radius).path_elements(0.1));
                }
            }
            if !path.is_empty() {
                scene.fill_path(path, brush(color));
            }
        }
        return scene;
    }

    let grid_width = width.ceil().clamp(1.0, MAX_DENSITY_DIMENSION as f32) as usize;
    let grid_height = height.ceil().clamp(1.0, MAX_DENSITY_DIMENSION as f32) as usize;
    let Some(grid) =
        pyramid.and_then(|pyramid| pyramid.compose(viewport, grid_width, grid_height, max_upsample))
    else {
        let x_span = viewport.x1 - viewport.x0;
        let y_span = viewport.y1 - viewport.y0;
        let radius = f64::from(point_radius.max(1.5));
        let w = f64::from(width);
        let h = f64::from(height);
        let mut path = BezPath::new();
        for &(x, y) in normalized {
            if x < viewport.x0 || x > viewport.x1 || y < viewport.y0 || y > viewport.y1 {
                continue;
            }
            let cx = (x - viewport.x0) / x_span * w;
            let cy = (1.0 - (y - viewport.y0) / y_span) * h;
            path.extend(Circle::new((cx, cy), radius).path_elements(0.1));
        }
        if !path.is_empty() {
            scene.fill_path(path, brush(color));
        }
        return scene;
    };
    let maximum = grid.values.iter().copied().fold(0.0_f32, f32::max);
    if maximum <= 0.0 {
        return scene;
    }
    let denominator = (1.0 + maximum).ln();
    let cell_width = width / grid.width as f32;
    let cell_height = height / grid.height as f32;
    let cell_w_ceil = f64::from(cell_width.ceil());
    let cell_h_ceil = f64::from(cell_height.ceil());

    // Batch density rects by quantized 8-bit alpha (at most 255 fill commands)
    // and merge contiguous horizontal runs of equal alpha within each row.
    let mut alpha_buckets: Vec<Option<BezPath>> = vec![None; 256];
    for grid_row in 0..grid.height {
        let row = grid.height - grid_row - 1;
        let y0 = f64::from(row as f32 * cell_height);
        let y1 = y0 + cell_h_ceil;
        let row_offset = grid_row * grid.width;

        let mut run_alpha: u8 = 0;
        let mut run_start_col: usize = 0;
        let mut run_end_col: usize = 0;

        for column in 0..grid.width {
            let count = grid.values[row_offset + column];
            let alpha_u8 = if count <= 0.0 {
                0
            } else {
                let alpha = color[3] * ((1.0 + count).ln() / denominator);
                (alpha.clamp(0.0, 1.0) * 255.0).round() as u8
            };

            if alpha_u8 == run_alpha {
                if run_alpha != 0 {
                    run_end_col = column;
                }
            } else {
                if run_alpha != 0 {
                    let x0 = f64::from(run_start_col as f32 * cell_width);
                    let x1 = f64::from(run_end_col as f32 * cell_width) + cell_w_ceil;
                    let path = alpha_buckets[usize::from(run_alpha)].get_or_insert_with(BezPath::new);
                    push_rect_elements(path, x0, y0, x1, y1);
                }
                run_alpha = alpha_u8;
                run_start_col = column;
                run_end_col = column;
            }
        }

        if run_alpha != 0 {
            let x0 = f64::from(run_start_col as f32 * cell_width);
            let x1 = f64::from(run_end_col as f32 * cell_width) + cell_w_ceil;
            let path = alpha_buckets[usize::from(run_alpha)].get_or_insert_with(BezPath::new);
            push_rect_elements(path, x0, y0, x1, y1);
        }
    }

    for (alpha_u8, bucket) in alpha_buckets.into_iter().enumerate().skip(1) {
        if let Some(path) = bucket
            && !path.is_empty()
        {
            let alpha = alpha_u8 as f32 / 255.0;
            scene.fill_path(path, brush([color[0], color[1], color[2], alpha]));
        }
    }
    scene
}

#[cfg(feature = "vello-gpui")]
#[track_caller]
fn render_cached_scatter_vello(
    normalized: Arc<[(f64, f64)]>,
    pyramid: Option<Arc<DensityPyramid>>,
    data_hash: u64,
    config: &LodScatterConfig,
) -> crate::vello2d::VelloChartElement {
    let direct = normalized.len() <= config.direct_point_budget || pyramid.is_none();
    let color = to_color4(&config.color, config.opacity);
    let point_radius = config.point_radius.max(0.0);
    let viewport = config.viewport;
    let max_upsample = config.max_upsample.max(1);
    let cache_key = lod_scatter_scene_cache_key(data_hash, pyramid.is_some(), config);

    crate::vello2d::VelloChartElement::with_builder(move |width, height| {
        lod_scatter_chart_scene(
            &normalized,
            pyramid.as_deref(),
            color,
            point_radius,
            direct,
            viewport,
            max_upsample,
            width,
            height,
        )
    })
    .cache_key(cache_key)
    .absolute()
}

/// Render a scatter trace using exact circles for small datasets and a cached
/// density pyramid for large datasets.
///
/// The scales are applied once at construction, so logarithmic and other
/// continuous scales receive visually uniform density cells. The returned
/// element is deliberately stateless: construct a new element when changing
/// scales or viewport, while the public [`DensityPyramid`] API is available
/// for retained pan/zoom controllers.
#[track_caller]
pub fn render_lod_scatter<XS, YS>(
    x_scale: &XS,
    y_scale: &YS,
    data: &[ScatterPoint],
    config: &LodScatterConfig,
) -> impl IntoElement
where
    XS: Scale<f64, f64>,
    YS: Scale<f64, f64>,
{
    let (x_min, x_max) = x_scale.range();
    let (y_min, y_max) = y_scale.range();
    let x_span = x_max - x_min;
    let y_span = y_max - y_min;
    let mut normalized = Vec::with_capacity(data.len());
    for point in data {
        let x = if x_span == 0.0 {
            0.5
        } else {
            (x_scale.scale(point.x) - x_min) / x_span
        };
        let y = if y_span == 0.0 {
            0.5
        } else {
            (y_scale.scale(point.y) - y_min) / y_span
        };
        if x.is_finite() && y.is_finite() {
            normalized.push((x, y));
        }
    }

    LodScatter::from_normalized(normalized, config.pyramid_dimension).render(config)
}

#[cfg(feature = "vello-gpui")]
impl LodScatter {
    /// Integration-test hook returning the batched `ChartScene` built for `config`.
    #[doc(hidden)]
    pub fn build_scene_for_testing(
        &self,
        config: &LodScatterConfig,
        width: f32,
        height: f32,
    ) -> crate::vello2d::ChartScene {
        let direct = self.normalized.len() <= config.direct_point_budget || self.pyramid.is_none();
        let color = to_color4(&config.color, config.opacity);
        let point_radius = config.point_radius.max(0.0);
        lod_scatter_chart_scene(
            &self.normalized,
            self.pyramid.as_deref(),
            color,
            point_radius,
            direct,
            config.viewport,
            config.max_upsample.max(1),
            width,
            height,
        )
    }

    /// Integration-test hook returning the content-derived cache key for `config`.
    #[doc(hidden)]
    pub fn scene_cache_key_for_testing(&self, config: &LodScatterConfig) -> u64 {
        lod_scatter_scene_cache_key(self.data_hash, self.pyramid.is_some(), config)
    }
}
