//! Polar, multi-axis Radar, and Geographic (`choropleth`, `scatter_geo`) chart builders.

use super::common::{
    DrawPrimitive, ExpressStyle, LegendEntry, PreparedExpressChart, TextAnchor, d3_color_to_u32,
    darken_u32, format_axis_num, impl_express_builder_methods, impl_express_chart,
    svg_path_to_subpaths,
};
use crate::colorbar::Colorbar;
use crate::error::ChartError;
use crate::{
    ChartAccessibilitySummary, ColorRange, ColorScale, DEFAULT_COLOR, finite_range,
    finite_range_owned, format_range, validate_data_array, validate_data_length, validate_range,
};
use d3rs::geo::{
    Albers, ConicEqualArea, EqualEarth, Equirectangular, GeoJsonGeometry, GeoPath, Graticule,
    Mercator, NaturalEarth1, Orthographic, Projection as GeoProjection, Stereographic,
};
use gpui::IntoElement;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// 1. Polar & Radar Charts
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct PolarSeriesSpec {
    name: Option<String>,
    angles_deg: Option<Arc<[f64]>>,
    radii: Arc<[f64]>,
    color: u32,
}

/// Fluent Plotly Express-style builder for Polar coordinate curves and multi-axis Radar charts.
#[derive(Clone)]
pub struct PolarBuilder {
    radar_axes: Option<Vec<String>>,
    primary_angles_deg: Arc<[f64]>,
    primary: PolarSeriesSpec,
    extra_series: Vec<PolarSeriesSpec>,
    filled: bool,
    closed: bool,
    show_points: bool,
    r_range: Option<[f64; 2]>,
    style: ExpressStyle,
}

/// Built, validated Polar or Radar chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct PolarChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(PolarBuilder);
impl_express_chart!(PolarChart);

/// Create a Polar chart builder from `(angles_deg, radii)` slices (`0°` at 12 o'clock, clockwise).
#[track_caller]
pub fn polar(angles_deg: &[f64], radii: &[f64]) -> PolarBuilder {
    PolarBuilder {
        radar_axes: None,
        primary_angles_deg: Arc::from(angles_deg),
        primary: PolarSeriesSpec {
            name: None,
            angles_deg: None,
            radii: Arc::from(radii),
            color: DEFAULT_COLOR,
        },
        extra_series: Vec::new(),
        filled: false,
        closed: false,
        show_points: false,
        r_range: None,
        style: ExpressStyle::with_defaults(0.35, false),
    }
}

/// Create a multi-axis Radar (spider) chart builder from named spoke axes and radial values.
#[track_caller]
pub fn radar<S: AsRef<str>>(axes: &[S], values: &[f64]) -> PolarBuilder {
    let names: Vec<String> = axes.iter().map(|a| a.as_ref().to_string()).collect();
    let n = names.len().max(1);
    let angles: Vec<f64> = (0..n).map(|i| (i as f64 / n as f64) * 360.0).collect();
    let mut b = polar(&angles, values);
    b.radar_axes = Some(names);
    b.filled = true;
    b.closed = true;
    b.show_points = true;
    b
}

impl PolarBuilder {
    /// Set the primary series color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.primary.color = color;
        self
    }

    /// Set the primary series legend label.
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.primary.name = Some(label.into());
        self.style.show_legend = true;
        self
    }

    /// Add an overlaid series sharing the primary angular coordinates / radar axes.
    pub fn add_series(mut self, name: impl Into<String>, values: &[f64], color: u32) -> Self {
        self.extra_series.push(PolarSeriesSpec {
            name: Some(name.into()),
            angles_deg: None,
            radii: Arc::from(values),
            color,
        });
        self.style.show_legend = true;
        self
    }

    /// Add an overlaid polar series with its own explicit `angles_deg` and `radii`.
    pub fn add_polar_series(
        mut self,
        name: impl Into<String>,
        angles_deg: &[f64],
        radii: &[f64],
        color: u32,
    ) -> Self {
        self.extra_series.push(PolarSeriesSpec {
            name: Some(name.into()),
            angles_deg: Some(Arc::from(angles_deg)),
            radii: Arc::from(radii),
            color,
        });
        self.style.show_legend = true;
        self
    }

    /// Toggle filled area inside the polar/radar polygon.
    pub fn filled(mut self, filled: bool) -> Self {
        self.filled = filled;
        self
    }

    /// Toggle closing the polyline loop from the last point back to the first.
    pub fn closed(mut self, closed: bool) -> Self {
        self.closed = closed;
        self
    }

    /// Toggle vertex markers along each polar/radar curve.
    pub fn show_points(mut self, show: bool) -> Self {
        self.show_points = show;
        self
    }

    /// Set explicit radial domain `[r_min, r_max]`.
    pub fn r_range(mut self, min: f64, max: f64) -> Self {
        self.r_range = Some([min, max]);
        self
    }

    /// Return structured accessibility metadata for this Polar/Radar chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        let kind = if self.radar_axes.is_some() {
            "radar"
        } else {
            "polar"
        };
        ChartAccessibilitySummary {
            chart_type: kind,
            title: self.style.title.clone(),
            series_count: 1 + self.extra_series.len(),
            datum_count: self.primary.radii.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: vec!["Series 1".to_string()],
            description: format!("Invalid {kind} chart"),
        }
    }

    /// Validate angles & radii, project onto polar coordinates, and build [`PolarChart`].
    pub fn build(self) -> Result<PolarChart, ChartError> {
        let is_radar = self.radar_axes.is_some();
        if let Some(ref axes) = self.radar_axes {
            if axes.is_empty() {
                return Err(ChartError::EmptyData { field: "axes" });
            }
            if axes.len() < 3 {
                return Err(ChartError::InvalidData {
                    field: "axes",
                    reason: "radar chart requires at least 3 axes",
                });
            }
            validate_data_array(&self.primary.radii, "values")?;
            validate_data_length(axes.len(), self.primary.radii.len(), "axes", "values")?;
        } else {
            validate_data_array(&self.primary_angles_deg, "angles_deg")?;
            validate_data_array(&self.primary.radii, "radii")?;
            validate_data_length(
                self.primary_angles_deg.len(),
                self.primary.radii.len(),
                "angles_deg",
                "radii",
            )?;
        }

        for extra in &self.extra_series {
            validate_data_array(&extra.radii, "series.radii")?;
            if let Some(ref angs) = extra.angles_deg {
                validate_data_array(angs, "series.angles_deg")?;
                validate_data_length(
                    angs.len(),
                    extra.radii.len(),
                    "series.angles_deg",
                    "series.radii",
                )?;
            } else {
                validate_data_length(
                    self.primary_angles_deg.len(),
                    extra.radii.len(),
                    if is_radar { "axes" } else { "angles_deg" },
                    "series.values",
                )?;
            }
        }

        let mut all_series = Vec::with_capacity(1 + self.extra_series.len());
        all_series.push(&self.primary);
        for s in &self.extra_series {
            all_series.push(s);
        }

        let (r_min, r_max) = if let Some([lo, hi]) = self.r_range {
            validate_range(lo, hi, "r_range")?;
            (lo, hi)
        } else {
            let lo = all_series
                .iter()
                .flat_map(|s| s.radii.iter().copied())
                .fold(f64::INFINITY, f64::min);
            let hi = all_series
                .iter()
                .flat_map(|s| s.radii.iter().copied())
                .fold(f64::NEG_INFINITY, f64::max);
            let base_lo = if lo >= 0.0 { 0.0 } else { lo };
            let span = (hi - base_lo).abs();
            if span <= f64::EPSILON {
                (base_lo, base_lo + 1.0)
            } else {
                (base_lo, hi + span * 0.06)
            }
        };

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;
        let pw = f64::from(plot_w);
        let ph = f64::from(plot_h);
        let legend_pad = if self.style.show_legend && all_series.len() > 1 {
            84.0_f64.min(pw * 0.25)
        } else {
            0.0
        };
        let cx = (pw - legend_pad) * 0.5;
        let cy = ph * 0.5;
        let max_r = (((pw - legend_pad).min(ph)) * 0.5 - 38.0).max(20.0);

        let mut prims = Vec::new();

        // 1. Concentric radial rings + radial tick labels
        if self.style.show_grid {
            for ring in 1..=4 {
                let frac = f64::from(ring) / 4.0;
                let rr = max_r * frac;
                prims.push(DrawPrimitive::Circle {
                    cx,
                    cy,
                    r: rr,
                    fill: None,
                    stroke: Some((0xcbd5e1, 1.0, 0.85)),
                    title: None,
                });
                let rv = r_min + (r_max - r_min) * frac;
                prims.push(DrawPrimitive::Text {
                    x: cx + 4.0,
                    y: cy - rr,
                    text: format_axis_num(rv),
                    font_size: 9.0,
                    color: 0x64748b,
                    opacity: 1.0,
                    anchor: TextAnchor::Start,
                });
            }
        }

        // 2. Angular spokes + axis labels
        if let Some(ref axes) = self.radar_axes {
            let m = axes.len();
            for (i, axis_name) in axes.iter().enumerate() {
                let ang = (i as f64 / m as f64) * TAU - PI * 0.5;
                let sx = cx + max_r * ang.cos();
                let sy = cy + max_r * ang.sin();
                if self.style.show_grid {
                    prims.push(DrawPrimitive::Line {
                        x1: cx,
                        y1: cy,
                        x2: sx,
                        y2: sy,
                        stroke: (0xcbd5e1, 1.0, 0.9),
                        dash: None,
                    });
                }
                let lx = cx + (max_r + 14.0) * ang.cos();
                let ly = cy + (max_r + 14.0) * ang.sin();
                let anchor = if ang.cos() > 0.25 {
                    TextAnchor::Start
                } else if ang.cos() < -0.25 {
                    TextAnchor::End
                } else {
                    TextAnchor::Middle
                };
                prims.push(DrawPrimitive::Text {
                    x: lx,
                    y: ly,
                    text: axis_name.clone(),
                    font_size: 10.0,
                    color: 0x334155,
                    opacity: 1.0,
                    anchor,
                });
            }
        } else if self.style.show_grid {
            for deg in (0..360_u16).step_by(30) {
                let ang = f64::from(deg).to_radians() - PI * 0.5;
                let sx = cx + max_r * ang.cos();
                let sy = cy + max_r * ang.sin();
                prims.push(DrawPrimitive::Line {
                    x1: cx,
                    y1: cy,
                    x2: sx,
                    y2: sy,
                    stroke: (0xe2e8f0, 1.0, 0.9),
                    dash: None,
                });
                let lx = cx + (max_r + 13.0) * ang.cos();
                let ly = cy + (max_r + 13.0) * ang.sin();
                prims.push(DrawPrimitive::Text {
                    x: lx,
                    y: ly,
                    text: format!("{deg}°"),
                    font_size: 9.0,
                    color: 0x64748b,
                    opacity: 1.0,
                    anchor: TextAnchor::Middle,
                });
            }
        }

        // 3. Polar / radar data series
        let mut legend = Vec::new();
        let mut series_labels = Vec::new();
        for (s_idx, s) in all_series.iter().enumerate() {
            let name = s
                .name
                .clone()
                .unwrap_or_else(|| format!("Series {}", s_idx + 1));
            series_labels.push(name.clone());
            if self.style.show_legend {
                legend.push(LegendEntry {
                    label: name.clone(),
                    color: s.color,
                });
            }
            let angs = s.angles_deg.as_ref().unwrap_or(&self.primary_angles_deg);
            let pts: Vec<(f64, f64)> = angs
                .iter()
                .zip(s.radii.iter())
                .map(|(&deg, &rv)| {
                    let t = ((rv - r_min) / (r_max - r_min).max(1e-12)).clamp(0.0, 1.0);
                    let rr = t * max_r;
                    let rad = deg.to_radians() - PI * 0.5;
                    (cx + rr * rad.cos(), cy + rr * rad.sin())
                })
                .collect();

            prims.push(DrawPrimitive::Polyline {
                points: pts.clone(),
                closed: self.closed,
                fill: self.filled.then_some((s.color, self.style.opacity)),
                stroke: Some((s.color, 2.0, 0.96)),
                title: Some(name),
            });

            if self.show_points {
                for &(px_x, px_y) in &pts {
                    prims.push(DrawPrimitive::Circle {
                        cx: px_x,
                        cy: px_y,
                        r: 3.0,
                        fill: Some((s.color, 1.0)),
                        stroke: Some((0xffffff, 1.0, 1.0)),
                        title: None,
                    });
                }
            }
        }

        let chart_kind = if is_radar { "radar" } else { "polar" };
        let datum_count: usize = all_series.iter().map(|s| s.radii.len()).sum();
        let value_range = finite_range_owned(all_series.iter().flat_map(|s| s.radii.iter().copied()));
        let title_str = self.style.title.as_deref().unwrap_or(if is_radar {
            "Radar chart"
        } else {
            "Polar chart"
        });
        let summary = ChartAccessibilitySummary {
            chart_type: chart_kind,
            title: self.style.title.clone(),
            series_count: all_series.len(),
            datum_count,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels,
            description: format!(
                "{title_str}: {chart_kind} chart with {} series ({datum_count} samples). {}.",
                all_series.len(),
                format_range("Radius", value_range)
            ),
        };

        Ok(PolarChart {
            prepared: PreparedExpressChart {
                chart_class: chart_kind,
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: legend.into(),
                colorbar: None,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 2. Geographic Projections: `choropleth` & `scatter_geo` (`GeoChart`)
// ---------------------------------------------------------------------------

/// Named `GeoJSON` feature polygon/region for [`choropleth`] maps.
#[derive(Debug, Clone)]
pub struct GeoFeature {
    /// Region identifier or display name (e.g. `"France"` or `"US-CA"`).
    pub id: String,
    /// `GeoJSON` geometry in `(longitude_deg, latitude_deg)` coordinates.
    pub geometry: GeoJsonGeometry,
}

impl GeoFeature {
    /// Construct a [`GeoFeature`] from an identifier and any [`GeoJsonGeometry`].
    pub fn new(id: impl Into<String>, geometry: GeoJsonGeometry) -> Self {
        Self {
            id: id.into(),
            geometry,
        }
    }

    /// Convenience constructor for a single exterior `(lon, lat)` polygon ring.
    pub fn polygon(id: impl Into<String>, exterior_ring: Vec<(f64, f64)>) -> Self {
        Self {
            id: id.into(),
            geometry: GeoJsonGeometry::Polygon(vec![exterior_ring]),
        }
    }
}

/// Supported map projections backed by `d3rs::geo`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum GeoProjectionKind {
    /// Equal-area world pseudocylindrical projection (`d3.geoEqualEarth`, default).
    #[default]
    EqualEarth,
    /// Compromise world projection (`d3.geoNaturalEarth1`).
    NaturalEarth1,
    /// Conformal cylindrical projection (`d3.geoMercator`).
    Mercator,
    /// Equirectangular plate carrée projection (`d3.geoEquirectangular`).
    Equirectangular,
    /// Spherical globe centered at `(lon, lat)` in degrees (`d3.geoOrthographic`).
    Orthographic { lon: f64, lat: f64 },
    /// Equal-area conic projection (`d3.geoAlbers`).
    Albers,
    /// Conformal azimuthal projection (`d3.geoStereographic`).
    Stereographic,
    /// General conic equal-area projection (`d3.geoConicEqualArea`).
    ConicEqualArea,
}

fn render_with_projection<R>(
    kind: GeoProjectionKind,
    plot_w: f64,
    plot_h: f64,
    custom_scale: Option<f64>,
    custom_center: Option<(f64, f64)>,
    f: impl FnOnce(&dyn GeoProjectionAdapter) -> R,
) -> R {
    let tx = plot_w * 0.5;
    let ty = plot_h * 0.5;
    let fit = plot_w.min(plot_h * 1.85);
    match kind {
        GeoProjectionKind::EqualEarth => {
            let mut p = EqualEarth::new()
                .scale(custom_scale.unwrap_or(fit * 0.17))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_center(lon, lat);
            }
            f(&ProjWrap(p))
        }
        GeoProjectionKind::NaturalEarth1 => {
            let mut p = NaturalEarth1::new()
                .scale(custom_scale.unwrap_or(fit * 0.17))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_center(lon, lat);
            }
            f(&ProjWrap(p))
        }
        GeoProjectionKind::Mercator => {
            let mut p = Mercator::new()
                .scale(custom_scale.unwrap_or(plot_w.min(plot_h) * 0.15))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_center(lon, lat);
            }
            f(&ProjWrap(p))
        }
        GeoProjectionKind::Equirectangular => {
            let mut p = Equirectangular::new()
                .scale(custom_scale.unwrap_or(fit * 0.155))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_center(lon, lat);
            }
            f(&ProjWrap(p))
        }
        GeoProjectionKind::Orthographic { lon, lat } => {
            let mut p = Orthographic::new()
                .scale(custom_scale.unwrap_or(plot_w.min(plot_h) * 0.43))
                .translate(tx, ty);
            p.set_rotate(-lon, -lat, 0.0);
            f(&ProjWrap(p))
        }
        GeoProjectionKind::Albers => {
            let mut p = Albers::new()
                .scale(custom_scale.unwrap_or(plot_w.min(plot_h) * 0.28))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_center(lon, lat);
            }
            f(&ProjWrap(p))
        }
        GeoProjectionKind::Stereographic => {
            let mut p = Stereographic::new()
                .scale(custom_scale.unwrap_or(plot_w.min(plot_h) * 0.25))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_rotate(-lon, -lat, 0.0);
            }
            f(&ProjWrap(p))
        }
        GeoProjectionKind::ConicEqualArea => {
            let mut p = ConicEqualArea::new()
                .scale(custom_scale.unwrap_or(plot_w.min(plot_h) * 0.24))
                .translate(tx, ty);
            if let Some((lon, lat)) = custom_center {
                p.set_center(lon, lat);
            }
            f(&ProjWrap(p))
        }
    }
}

trait GeoProjectionAdapter {
    fn render_geometry(&self, geom: &GeoJsonGeometry) -> String;
    fn project_visible(&self, lon: f64, lat: f64) -> Option<(f64, f64)>;
}

struct ProjWrap<P: GeoProjection>(P);

impl<P: GeoProjection> GeoProjectionAdapter for ProjWrap<P> {
    fn render_geometry(&self, geom: &GeoJsonGeometry) -> String {
        GeoPath::new(self.0.clone()).digits(2).render(geom)
    }

    fn project_visible(&self, lon: f64, lat: f64) -> Option<(f64, f64)> {
        if !self.0.is_visible(lon, lat) {
            return None;
        }
        let (x, y) = self.0.project(lon, lat);
        (x.is_finite() && y.is_finite()).then_some((x, y))
    }
}

fn emit_graticule(prims: &mut Vec<DrawPrimitive>, adapter: &dyn GeoProjectionAdapter) {
    let grat = Graticule::new().step_minor([30.0, 30.0]);
    let outline = GeoJsonGeometry::Polygon(vec![grat.outline()]);
    let outline_d = adapter.render_geometry(&outline);
    if !outline_d.is_empty() {
        let subpaths = svg_path_to_subpaths(&outline_d);
        prims.push(DrawPrimitive::SvgPath {
            d: outline_d,
            subpaths,
            fill: Some((0xf1f5f9, 0.75)),
            stroke: Some((0x94a3b8, 1.0, 0.9)),
            title: None,
        });
    }

    let lines_geom = GeoJsonGeometry::MultiLineString(grat.lines());
    let grat_d = adapter.render_geometry(&lines_geom);
    if !grat_d.is_empty() {
        let subpaths = svg_path_to_subpaths(&grat_d);
        prims.push(DrawPrimitive::SvgPath {
            d: grat_d,
            subpaths,
            fill: None,
            stroke: Some((0xcbd5e1, 0.7, 0.75)),
            title: None,
        });
    }
}

fn validate_lon_lat(lons: &[f64], lats: &[f64]) -> Result<(), ChartError> {
    validate_data_array(lons, "lons")?;
    validate_data_array(lats, "lats")?;
    validate_data_length(lons.len(), lats.len(), "lons", "lats")?;
    if lats.iter().any(|&lat| !(-90.0..=90.0).contains(&lat)) {
        return Err(ChartError::InvalidData {
            field: "lats",
            reason: "latitudes must lie within [-90, 90] degrees",
        });
    }
    Ok(())
}

/// Built, validated Geographic map chart (`choropleth` or `scatter_geo`) implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct GeoChart {
    prepared: PreparedExpressChart,
}

impl_express_chart!(GeoChart);

/// Fluent Plotly Express-style builder for Choropleth thematic polygon maps.
#[derive(Clone)]
pub struct ChoroplethBuilder {
    features: Vec<GeoFeature>,
    values: Arc<[f64]>,
    projection: GeoProjectionKind,
    custom_scale: Option<f64>,
    custom_center: Option<(f64, f64)>,
    show_graticule: bool,
    color_scale: ColorScale,
    show_colorbar: bool,
    style: ExpressStyle,
}

impl_express_builder_methods!(ChoroplethBuilder);

/// Create a Choropleth thematic map builder from [`GeoFeature`] regions and scalar values.
#[track_caller]
pub fn choropleth(features: &[GeoFeature], values: &[f64]) -> ChoroplethBuilder {
    ChoroplethBuilder {
        features: features.to_vec(),
        values: Arc::from(values),
        projection: GeoProjectionKind::EqualEarth,
        custom_scale: None,
        custom_center: None,
        show_graticule: true,
        color_scale: ColorScale::Viridis,
        show_colorbar: true,
        style: ExpressStyle::with_defaults(0.88, false),
    }
}

impl ChoroplethBuilder {
    /// Select geographic map projection (`EqualEarth`, `NaturalEarth1`, `Mercator`, `Orthographic`, etc.).
    pub fn projection(mut self, projection: GeoProjectionKind) -> Self {
        self.projection = projection;
        self
    }

    /// Override map projection scale factor (`> 0.0`).
    pub fn projection_scale(mut self, scale: f64) -> Self {
        self.custom_scale = Some(scale);
        self
    }

    /// Center map projection at `(lon_deg, lat_deg)`.
    pub fn center(mut self, lon: f64, lat: f64) -> Self {
        self.custom_center = Some((lon, lat));
        self
    }

    /// Toggle latitude/longitude graticule grid (default `true`).
    pub fn show_graticule(mut self, show: bool) -> Self {
        self.show_graticule = show;
        self
    }

    /// Set polygon fill [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggle vertical colorbar legend (default `true`).
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Return structured accessibility metadata for this Choropleth map.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "choropleth",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.features.len(),
            x_range: None,
            y_range: None,
            value_range: finite_range(self.values.iter()),
            x_scale: None,
            y_scale: None,
            series_labels: self.features.iter().map(|f| f.id.clone()).collect(),
            description: "Invalid Choropleth map".to_string(),
        }
    }

    /// Validate features & values, project polygons via `d3rs::geo::GeoPath`, and build [`GeoChart`].
    pub fn build(self) -> Result<GeoChart, ChartError> {
        if self.features.is_empty() {
            return Err(ChartError::EmptyData { field: "features" });
        }
        validate_data_array(&self.values, "values")?;
        validate_data_length(
            self.features.len(),
            self.values.len(),
            "features",
            "values",
        )?;
        if let Some(s) = self.custom_scale
            && (!s.is_finite() || s <= 0.0)
        {
            return Err(ChartError::InvalidData {
                field: "projection_scale",
                reason: "projection scale must be finite and positive",
            });
        }
        if let GeoProjectionKind::Orthographic { lon, lat } = self.projection
            && (!lon.is_finite() || !lat.is_finite())
        {
            return Err(ChartError::InvalidData {
                field: "projection",
                reason: "orthographic center coordinates must be finite",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(self.show_colorbar)?;
        let lo = self.values.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = self
            .values
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let (c_lo, c_hi) = if (hi - lo).abs() <= f64::EPSILON {
            (lo - 0.5, hi + 0.5)
        } else {
            (lo, hi)
        };

        let mut prims = Vec::new();
        render_with_projection(
            self.projection,
            f64::from(plot_w),
            f64::from(plot_h),
            self.custom_scale,
            self.custom_center,
            |adapter| {
                if self.show_graticule {
                    emit_graticule(&mut prims, adapter);
                }
                for (feat, &val) in self.features.iter().zip(self.values.iter()) {
                    let d = adapter.render_geometry(&feat.geometry);
                    if d.is_empty() {
                        continue;
                    }
                    let t = ((val - c_lo) / (c_hi - c_lo).max(1e-12)).clamp(0.0, 1.0);
                    let fill_c = d3_color_to_u32(self.color_scale.map(t));
                    let stroke_c = darken_u32(fill_c, 0.65);
                    let subpaths = svg_path_to_subpaths(&d);
                    prims.push(DrawPrimitive::SvgPath {
                        d,
                        subpaths,
                        fill: Some((fill_c, self.style.opacity)),
                        stroke: Some((stroke_c, 0.9, 0.95)),
                        title: Some(format!("{}: {val:.3}", feat.id)),
                    });
                }
            },
        );

        let colorbar = self.show_colorbar.then(|| {
            Colorbar::new("Value")
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: c_lo,
                    max: c_hi,
                })
        });

        let value_range = Some([lo, hi]);
        let name = self.style.title.as_deref().unwrap_or("Choropleth map");
        let summary = ChartAccessibilitySummary {
            chart_type: "choropleth",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.features.len(),
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: self.features.iter().map(|f| f.id.clone()).collect(),
            description: format!(
                "{name}: {:?} choropleth map over {} geographic features. {}.",
                self.projection,
                self.features.len(),
                format_range("Value", value_range)
            ),
        };

        Ok(GeoChart {
            prepared: PreparedExpressChart {
                chart_class: "choropleth",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar,
                summary,
            },
        })
    }
}

/// Fluent Plotly Express-style builder for projected `(longitude, latitude)` geographic scatter/bubble maps.
#[derive(Clone)]
pub struct ScatterGeoBuilder {
    lons: Arc<[f64]>,
    lats: Arc<[f64]>,
    sizes: Option<Arc<[f64]>>,
    values: Option<Arc<[f64]>>,
    labels: Option<Vec<String>>,
    projection: GeoProjectionKind,
    custom_scale: Option<f64>,
    custom_center: Option<(f64, f64)>,
    show_graticule: bool,
    color: u32,
    color_scale: ColorScale,
    show_colorbar: bool,
    style: ExpressStyle,
}

impl_express_builder_methods!(ScatterGeoBuilder);

/// Create a geographic scatter/bubble map builder from `(longitudes_deg, latitudes_deg)` arrays.
#[track_caller]
pub fn scatter_geo(lons: &[f64], lats: &[f64]) -> ScatterGeoBuilder {
    ScatterGeoBuilder {
        lons: Arc::from(lons),
        lats: Arc::from(lats),
        sizes: None,
        values: None,
        labels: None,
        projection: GeoProjectionKind::EqualEarth,
        custom_scale: None,
        custom_center: None,
        show_graticule: true,
        color: DEFAULT_COLOR,
        color_scale: ColorScale::Viridis,
        show_colorbar: false,
        style: ExpressStyle::with_defaults(0.85, false),
    }
}

impl ScatterGeoBuilder {
    /// Select geographic projection (`EqualEarth`, `NaturalEarth1`, `Mercator`, `Orthographic`, etc.).
    pub fn projection(mut self, projection: GeoProjectionKind) -> Self {
        self.projection = projection;
        self
    }

    /// Override map projection scale factor (`> 0.0`).
    pub fn projection_scale(mut self, scale: f64) -> Self {
        self.custom_scale = Some(scale);
        self
    }

    /// Center map projection at `(lon_deg, lat_deg)`.
    pub fn center(mut self, lon: f64, lat: f64) -> Self {
        self.custom_center = Some((lon, lat));
        self
    }

    /// Toggle latitude/longitude graticule grid (default `true`).
    pub fn show_graticule(mut self, show: bool) -> Self {
        self.show_graticule = show;
        self
    }

    /// Set uniform marker color (`0xRRGGBB`) when `.values(...)` is unset.
    pub fn color(mut self, color: u32) -> Self {
        self.color = color;
        self
    }

    /// Set per-point bubble radii (`> 0.0`).
    pub fn sizes(mut self, sizes: &[f64]) -> Self {
        self.sizes = Some(Arc::from(sizes));
        self
    }

    /// Color markers continuously from scalar values via [`ColorScale`].
    pub fn values(mut self, values: &[f64]) -> Self {
        self.values = Some(Arc::from(values));
        self.show_colorbar = true;
        self
    }

    /// Attach text labels to geographic points.
    pub fn labels<S: AsRef<str>>(mut self, labels: &[S]) -> Self {
        self.labels = Some(labels.iter().map(|s| s.as_ref().to_string()).collect());
        self
    }

    /// Set [`ColorScale`] for scalar marker coloring.
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = scale;
        self
    }

    /// Toggle vertical colorbar legend when `.values(...)` is supplied.
    pub fn show_colorbar(mut self, show: bool) -> Self {
        self.show_colorbar = show;
        self
    }

    /// Return structured accessibility metadata for this geographic scatter map.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "scatter_geo",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.lons.len(),
            x_range: finite_range(self.lons.iter()),
            y_range: finite_range(self.lats.iter()),
            value_range: self.values.as_ref().and_then(|v| finite_range(v.iter())),
            x_scale: None,
            y_scale: None,
            series_labels: vec!["Geo points".to_string()],
            description: "Invalid scatter_geo chart".to_string(),
        }
    }

    /// Validate `(lons, lats)`, project coordinates via `d3rs::geo`, and build [`GeoChart`].
    pub fn build(self) -> Result<GeoChart, ChartError> {
        validate_lon_lat(&self.lons, &self.lats)?;
        if let Some(ref sz) = self.sizes {
            validate_data_array(sz, "sizes")?;
            validate_data_length(self.lons.len(), sz.len(), "lons", "sizes")?;
            if sz.iter().any(|&s| s <= 0.0) {
                return Err(ChartError::InvalidData {
                    field: "sizes",
                    reason: "scatter_geo sizes must be positive",
                });
            }
        }
        if let Some(ref vals) = self.values {
            validate_data_array(vals, "values")?;
            validate_data_length(self.lons.len(), vals.len(), "lons", "values")?;
        }
        if let Some(ref lbls) = self.labels {
            validate_data_length(self.lons.len(), lbls.len(), "lons", "labels")?;
        }
        if let GeoProjectionKind::Orthographic { lon, lat } = self.projection
            && (!lon.is_finite() || !lat.is_finite())
        {
            return Err(ChartError::InvalidData {
                field: "projection",
                reason: "orthographic center coordinates must be finite",
            });
        }

        let has_cb = self.show_colorbar && self.values.is_some();
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(has_cb)?;
        let (v_lo, v_hi) = if let Some(ref vals) = self.values {
            let lo = vals.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            if (hi - lo).abs() <= f64::EPSILON {
                (lo - 0.5, hi + 0.5)
            } else {
                (lo, hi)
            }
        } else {
            (0.0, 1.0)
        };

        let mut prims = Vec::new();
        let mut visible_count = 0usize;
        render_with_projection(
            self.projection,
            f64::from(plot_w),
            f64::from(plot_h),
            self.custom_scale,
            self.custom_center,
            |adapter| {
                if self.show_graticule {
                    emit_graticule(&mut prims, adapter);
                }
                for i in 0..self.lons.len() {
                    let Some((px_x, px_y)) = adapter.project_visible(self.lons[i], self.lats[i])
                    else {
                        continue;
                    };
                    visible_count += 1;
                    let r = self
                        .sizes
                        .as_ref()
                        .map_or(5.0, |sz| sz[i].clamp(1.5, 32.0));
                    let c = if let Some(ref vals) = self.values {
                        let t = ((vals[i] - v_lo) / (v_hi - v_lo).max(1e-12)).clamp(0.0, 1.0);
                        d3_color_to_u32(self.color_scale.map(t))
                    } else {
                        self.color
                    };
                    let lbl = self.labels.as_ref().map_or_else(
                        || format!("({:.2}°, {:.2}°)", self.lons[i], self.lats[i]),
                        |l| l[i].clone(),
                    );
                    prims.push(DrawPrimitive::Circle {
                        cx: px_x,
                        cy: px_y,
                        r,
                        fill: Some((c, self.style.opacity)),
                        stroke: Some((0xffffff, 1.1, 0.95)),
                        title: Some(lbl.clone()),
                    });
                    if let Some(ref lbls) = self.labels {
                        prims.push(DrawPrimitive::Text {
                            x: px_x,
                            y: (px_y - r - 6.0).max(8.0),
                            text: lbls[i].clone(),
                            font_size: 9.5,
                            color: 0x1e293b,
                            opacity: 1.0,
                            anchor: TextAnchor::Middle,
                        });
                    }
                }
            },
        );

        let value_range = self.values.as_ref().and_then(|v| finite_range(v.iter()));
        let colorbar = has_cb.then(|| {
            Colorbar::new("Value")
                .color_scale(self.color_scale.clone())
                .range(ColorRange::Fixed {
                    min: v_lo,
                    max: v_hi,
                })
        });

        let name = self.style.title.as_deref().unwrap_or("Geographic scatter map");
        let summary = ChartAccessibilitySummary {
            chart_type: "scatter_geo",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.lons.len(),
            x_range: finite_range(self.lons.iter()),
            y_range: finite_range(self.lats.iter()),
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: vec![format!("{visible_count} visible points")],
            description: format!(
                "{name}: {:?} geographic scatter map with {} locations ({visible_count} visible). {}.",
                self.projection,
                self.lons.len(),
                format_range("Value", value_range)
            ),
        };

        Ok(GeoChart {
            prepared: PreparedExpressChart {
                chart_class: "scatter-geo",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar,
                summary,
            },
        })
    }
}
