//! Reusable library views for CEA-2034 curves, directivity sonograms, polar/radar plots, and 3D SPL globes.

// Rust guideline compliant 2026-10-09

use crate::api::{ContourPlotData, Curve, DirectivityData};
use crate::render::{freq_spl_plot_margins, render_freq_spl_plot};
use crate::types::{BrushOverlay, Colormap, ContourRenderMode, PlotCurve, SecondaryAxisConfig};
use crate::utils::{
    CEA2034_CURVES, ChartTheme, cea2034_colors, interpolate_spl_at_frequency,
};
use d3rs::color::D3Color;
use d3rs::contour::ContourGenerator;
use d3rs::shape::{
    ContourConfig, HeatmapData, LinePoint, StrokeDashArray, render_contour_bands, render_heatmap,
};
use gpui::prelude::*;
use gpui::{AnyElement, Bounds, Div, MouseButton, PathBuilder, Pixels, div, fill, point, px, size};
use gpui_mesh::{CellType, Cells, DataSet, Field};
use gpui_scene3d::{Actor, TransferFunction};
use gpui_ui_kit::theme::Theme;
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

/// Extracted beamwidth contour curve (`-3 dB` or `-6 dB`) across frequency.
#[derive(Debug, Clone, PartialEq)]
pub struct BeamwidthContour {
    /// Attenuation threshold in dB relative to on-axis (e.g. `-3.0` or `-6.0`).
    pub level_db: f64,
    /// Frequency axis in Hz.
    pub frequencies_hz: Vec<f64>,
    /// Upper half-beamwidth angle in degrees (`>= 0`).
    pub positive_angle_deg: Vec<f64>,
    /// Lower half-beamwidth angle in degrees (`<= 0`).
    pub negative_angle_deg: Vec<f64>,
}

/// Extracts `-3 dB` and `-6 dB` normalized beamwidth contours from an angle-frequency SPL grid.
///
/// `spl_grid` is indexed `[angle_idx * freq_count + freq_idx]` (matching [`ContourPlotData`]),
/// or normalized relative to the on-axis (`0°`) curve when `normalize_on_axis` is true.
#[must_use]
pub fn extract_beamwidth_contours(
    data: &ContourPlotData,
    levels_db: &[f64],
    normalize_on_axis: bool,
) -> Vec<BeamwidthContour> {
    if data.freq.is_empty()
        || data.angles.is_empty()
        || data.freq.len() != data.freq_count
        || data.angles.len() != data.angle_count
        || data.spl.len() != data.freq_count * data.angle_count
    {
        return Vec::new();
    }

    let on_axis_idx = data
        .angles
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
        .map_or(0, |(idx, _)| idx);

    let mut angle_order: Vec<usize> = (0..data.angle_count).collect();
    angle_order.sort_by(|&a, &b| data.angles[a].total_cmp(&data.angles[b]));

    let mut out = Vec::with_capacity(levels_db.len());
    for &level_db in levels_db {
        let mut frequencies_hz = Vec::with_capacity(data.freq_count);
        let mut positive_angle_deg = Vec::with_capacity(data.freq_count);
        let mut negative_angle_deg = Vec::with_capacity(data.freq_count);

        for (fi, &freq) in data.freq.iter().enumerate() {
            let ref_spl = if normalize_on_axis {
                data.spl[on_axis_idx * data.freq_count + fi]
            } else {
                0.0
            };

            let pos_angle = find_crossing_angle(
                data,
                &angle_order,
                fi,
                ref_spl,
                level_db,
                true,
            );
            let neg_angle = find_crossing_angle(
                data,
                &angle_order,
                fi,
                ref_spl,
                level_db,
                false,
            );
            frequencies_hz.push(freq);
            positive_angle_deg.push(pos_angle);
            negative_angle_deg.push(neg_angle);
        }

        out.push(BeamwidthContour {
            level_db,
            frequencies_hz,
            positive_angle_deg,
            negative_angle_deg,
        });
    }
    out
}

fn find_crossing_angle(
    data: &ContourPlotData,
    angle_order: &[usize],
    freq_idx: usize,
    ref_spl: f64,
    level_db: f64,
    positive_side: bool,
) -> f64 {
    let mut prev: Option<(f64, f64)> = None;
    let iter_indices: Box<dyn Iterator<Item = usize>> = if positive_side {
        Box::new(
            angle_order
                .iter()
                .copied()
                .filter(|&idx| data.angles[idx] >= 0.0),
        )
    } else {
        Box::new(
            angle_order
                .iter()
                .copied()
                .rev()
                .filter(|&idx| data.angles[idx] <= 0.0),
        )
    };

    for idx in iter_indices {
        let angle = data.angles[idx];
        let rel = data.spl[idx * data.freq_count + freq_idx] - ref_spl;
        if let Some((prev_a, prev_rel)) = prev
            && prev_rel >= level_db
            && rel < level_db
        {
            let denom = prev_rel - rel;
            let frac = if denom.abs() > 1e-12 {
                ((prev_rel - level_db) / denom).clamp(0.0, 1.0)
            } else {
                0.5
            };
            return prev_a + (angle - prev_a) * frac;
        }
        prev = Some((angle, rel));
    }
    prev.map_or(0.0, |(angle, _)| angle)
}

/// Reusable CEA-2034 Spinorama curve chart view.
#[derive(Debug, Clone)]
pub struct Cea2034View {
    /// Curves keyed by canonical CEA-2034 name (`On Axis`, `Listening Window`, etc.).
    pub curves: HashMap<String, Curve>,
    /// Optional frequency cursor hairline in Hz.
    pub cursor_hz: Option<f64>,
    /// Chart width in pixels.
    pub width: f32,
    /// Chart height in pixels.
    pub height: f32,
    /// Visible frequency range in Hz.
    pub freq_range: (f64, f64),
    /// Visible SPL range in dB.
    pub spl_range: (f64, f64),
}

impl Cea2034View {
    /// Creates a CEA-2034 view with standard audio ranges (`20..20_000 Hz`, `-40..10 dB`).
    #[must_use]
    pub fn new(curves: HashMap<String, Curve>, width: f32, height: f32) -> Self {
        Self {
            curves,
            cursor_hz: None,
            width,
            height,
            freq_range: (20.0, 20_000.0),
            spl_range: (-40.0, 10.0),
        }
    }

    /// Sets the active linked frequency cursor hairline in Hz.
    #[must_use]
    pub fn cursor_hz(mut self, freq_hz: Option<f64>) -> Self {
        self.cursor_hz = freq_hz;
        self
    }

    /// Renders the CEA-2034 chart into a GPUI `Div`.
    pub fn render(&self, theme: &Theme) -> Div {
        let colors = cea2034_colors();
        let margins = freq_spl_plot_margins(self.width, true);
        let plot_curves: Vec<PlotCurve> = CEA2034_CURVES
            .iter()
            .filter_map(|&name| {
                let curve = self.curves.get(name)?;
                let color = colors
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| D3Color::from_hex(0x3b82f6));
                let points: Vec<LinePoint> = curve
                    .freq
                    .iter()
                    .zip(curve.spl.iter())
                    .filter(|(f, s)| f.is_finite() && **f > 0.0 && s.is_finite())
                    .map(|(&f, &s)| LinePoint::new(f, s))
                    .collect();
                if points.is_empty() {
                    return None;
                }
                let is_di = name.contains("DI");
                let mut curve_plot = PlotCurve::new(points, color)
                    .name(name)
                    .stroke_width(if name == "On Axis" { 2.5 } else { 1.8 });
                if is_di {
                    curve_plot = curve_plot
                        .dash_array(StrokeDashArray::Dashed)
                        .secondary_axis();
                }
                Some(curve_plot)
            })
            .collect();

        let _chart_theme = ChartTheme::from_theme(theme);
        let brush = self.cursor_hz.map(|hz| BrushOverlay {
            selection: d3rs::brush::BrushSelection {
                x0: hz * 0.985,
                x1: hz * 1.015,
                y0: self.spl_range.0,
                y1: self.spl_range.1,
            },
        });
        let plot = render_freq_spl_plot(
            plot_curves,
            self.freq_range,
            self.spl_range,
            None,
            Some(SecondaryAxisConfig {
                domain: (-10.0, 20.0),
                title: "DI (dB)",
                tick_values: vec![-10.0, -5.0, 0.0, 5.0, 10.0, 15.0, 20.0],
            }),
            self.width - margins.left_axis_width - margins.right_axis_width,
            self.height,
            brush,
            theme,
        );
        div().w(px(self.width)).h(px(self.height)).child(plot)
    }
}

/// Maps a horizontal pointer coordinate on a log-frequency sonogram to Hz.
#[must_use]
pub fn map_sonogram_x_to_frequency_hz(
    x_px: f32,
    bounds_origin_x: f32,
    bounds_width: f32,
    f_min: f64,
    f_max: f64,
) -> Option<f64> {
    if !f_min.is_finite() || !f_max.is_finite() || f_min <= 0.0 || f_max <= f_min {
        return None;
    }
    let t = f64::from(((x_px - bounds_origin_x) / bounds_width.max(1.0)).clamp(0.0, 1.0));
    Some(f_min * (f_max / f_min).powf(t))
}

/// Reusable directivity contour sonogram with `-3 dB` / `-6 dB` beamwidth contours.
#[derive(Clone)]
pub struct DirectivitySonogram {
    /// Gridded angle-frequency SPL contour payload.
    pub data: ContourPlotData,
    /// Render mode (`Isoline`, `Surface`, `Heatmap`).
    pub mode: ContourRenderMode,
    /// Color scale for contour bands or heatmap.
    pub colormap: Colormap,
    /// SPL range in dB relative to on-axis.
    pub spl_range: (f64, f64),
    /// Whether `-3 dB` and `-6 dB` beamwidth contours are computed and exposed.
    pub show_beamwidth_contours: bool,
    /// Optional frequency hairline in Hz.
    pub cursor_hz: Option<f64>,
    /// Optional pointer click/drag callback updating frequency in Hz.
    pub on_cursor_change: Option<Rc<dyn Fn(f64, &mut gpui::Window, &mut gpui::App)>>,
    /// Plot width in pixels.
    pub width: f32,
    /// Plot height in pixels.
    pub height: f32,
}

impl fmt::Debug for DirectivitySonogram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DirectivitySonogram")
            .field("cursor_hz", &self.cursor_hz)
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl DirectivitySonogram {
    /// Creates a sonogram from gridded contour data.
    #[must_use]
    pub fn new(data: ContourPlotData, width: f32, height: f32) -> Self {
        Self {
            data,
            mode: ContourRenderMode::Heatmap,
            colormap: Colormap::Spinorama,
            spl_range: (-30.0, 3.0),
            show_beamwidth_contours: true,
            cursor_hz: None,
            on_cursor_change: None,
            width,
            height,
        }
    }

    /// Sets the active frequency hairline in Hz.
    #[must_use]
    pub fn cursor_hz(mut self, freq_hz: Option<f64>) -> Self {
        self.cursor_hz = freq_hz;
        self
    }

    /// Registers an interactive click/drag callback updating frequency in Hz.
    #[must_use]
    pub fn on_cursor_change(
        mut self,
        cb: impl Fn(f64, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> Self {
        self.on_cursor_change = Some(Rc::new(cb));
        self
    }

    /// Computes the `-3 dB` and `-6 dB` beamwidth contours for this sonogram.
    #[must_use]
    pub fn beamwidth_contours(&self) -> Vec<BeamwidthContour> {
        if self.show_beamwidth_contours {
            extract_beamwidth_contours(&self.data, &[-3.0, -6.0], true)
        } else {
            Vec::new()
        }
    }

    /// Renders the sonogram using `d3rs` contour bands or heatmap primitives.
    pub fn render(&self) -> Div {
        if self.data.freq.is_empty() || self.data.angles.is_empty() {
            return div().w(px(self.width)).h(px(self.height));
        }
        let log_freqs: Vec<f64> = self
            .data
            .freq
            .iter()
            .map(|&f| f.max(1.0).log10())
            .collect();
        let x_scale = d3rs::scale::LinearScale::new()
            .domain(
                *log_freqs.first().unwrap_or(&1.3),
                *log_freqs.last().unwrap_or(&4.3),
            )
            .range(0.0, f64::from(self.width));
        let y_min = self
            .data
            .angles
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min);
        let y_max = self
            .data
            .angles
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        let y_scale = d3rs::scale::LinearScale::new()
            .domain(y_min, y_max)
            .range(f64::from(self.height), 0.0);
        let color_scale = self.colormap.color_scale();

        let content: AnyElement = match self.mode {
            ContourRenderMode::Heatmap => {
                let heatmap = HeatmapData::new(
                    log_freqs,
                    self.data.angles.clone(),
                    self.data.spl.clone(),
                );
                let config = ContourConfig::new()
                    .color_scale(color_scale)
                    .fill(true)
                    .fill_opacity(1.0)
                    .value_range(self.spl_range.0, self.spl_range.1);
                render_heatmap(heatmap, &x_scale, &y_scale, &config).into_any_element()
            }
            ContourRenderMode::Surface | ContourRenderMode::Isoline => {
                let thresholds: Vec<f64> = (0..=11)
                    .map(|i| {
                        self.spl_range.0
                            + (self.spl_range.1 - self.spl_range.0) * (f64::from(i) / 11.0)
                    })
                    .collect();
                let generator = ContourGenerator::new(self.data.freq_count, self.data.angle_count)
                    .x_values(log_freqs)
                    .y_values(self.data.angles.clone());
                let bands = generator.contour_bands(&self.data.spl, &thresholds);
                let config = ContourConfig::new()
                    .color_scale(color_scale)
                    .fill(true)
                    .fill_opacity(1.0)
                    .value_range(self.spl_range.0, self.spl_range.1);
                render_contour_bands(bands, &x_scale, &y_scale, &config).into_any_element()
            }
        };

        let f_min = self
            .data
            .freq
            .iter()
            .copied()
            .filter(|f| f.is_finite() && *f > 0.0)
            .fold(f64::INFINITY, f64::min);
        let f_max = self
            .data
            .freq
            .iter()
            .copied()
            .filter(|f| f.is_finite() && *f > 0.0)
            .fold(0.0_f64, f64::max);
        let bounds_slot = Rc::new(RefCell::new(None::<Bounds<Pixels>>));
        let bounds_paint = Rc::clone(&bounds_slot);
        let cursor_hz = self.cursor_hz;
        let width_f = self.width;
        let height_f = self.height;
        let hairline_overlay = gpui::canvas(
            move |bounds, _, _| {
                *bounds_paint.borrow_mut() = Some(bounds);
            },
            move |bounds, (), window, _| {
                if let Some(hz) = cursor_hz
                    && hz.is_finite()
                    && hz > 0.0
                    && f_min.is_finite()
                    && f_max > f_min
                {
                    let t = ((hz.clamp(f_min, f_max).log10() - f_min.log10())
                        / (f_max.log10() - f_min.log10()))
                    .clamp(0.0, 1.0) as f32;
                    let rect = Bounds {
                        origin: point(
                            bounds.origin.x + px(t * width_f - 1.0),
                            bounds.origin.y,
                        ),
                        size: size(px(2.0), px(height_f)),
                    };
                    window.paint_quad(fill(
                        rect,
                        gpui::Rgba {
                            r: 0.33,
                            g: 0.84,
                            b: 0.74,
                            a: 0.9,
                        },
                    ));
                }
            },
        )
        .absolute()
        .inset_0();

        let mut container = div()
            .relative()
            .w(px(self.width))
            .h(px(self.height))
            .child(content)
            .child(hairline_overlay);
        if let Some(cb) = &self.on_cursor_change {
            let bounds_down = Rc::clone(&bounds_slot);
            let bounds_move = Rc::clone(&bounds_slot);
            let cb_down = Rc::clone(cb);
            let cb_move = Rc::clone(cb);
            container = container
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    if let Some(b) = *bounds_down.borrow()
                        && let Some(freq) = map_sonogram_x_to_frequency_hz(
                            f32::from(ev.position.x),
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f_min,
                            f_max,
                        )
                    {
                        cb_down(freq, window, cx);
                    }
                })
                .on_mouse_move(move |ev, window, cx| {
                    if ev.pressed_button == Some(MouseButton::Left)
                        && let Some(b) = *bounds_move.borrow()
                        && let Some(freq) = map_sonogram_x_to_frequency_hz(
                            f32::from(ev.position.x),
                            f32::from(b.origin.x),
                            f32::from(b.size.width),
                            f_min,
                            f_max,
                        )
                    {
                        cb_move(freq, window, cx);
                    }
                });
        }
        container
    }
}

/// Reusable polar directivity chart at selected frequencies.
#[derive(Debug, Clone)]
pub struct PolarDirectivityView {
    /// Horizontal and vertical directivity curves.
    pub data: DirectivityData,
    /// Frequencies to plot in Hz.
    pub frequencies_hz: Vec<f64>,
    /// True for horizontal plane, false for vertical plane.
    pub horizontal: bool,
    /// Outer diameter in pixels.
    pub size: f32,
}

impl PolarDirectivityView {
    /// Renders polar curves onto a GPUI canvas.
    pub fn render(&self, theme: &Theme) -> AnyElement {
        let size = self.size;
        let center = size * 0.5;
        let outer_radius = (center - 32.0).max(20.0);
        let palette = [
            D3Color::from_hex(0x38bdf8),
            D3Color::from_hex(0x34d399),
            D3Color::from_hex(0xfbbf24),
            D3Color::from_hex(0xf472b6),
            D3Color::from_hex(0xa78bfa),
        ];
        let mut series = Vec::new();
        for (idx, &freq) in self.frequencies_hz.iter().take(palette.len()).enumerate() {
            let pairs = interpolate_spl_at_frequency(&self.data, freq, self.horizontal);
            if pairs.is_empty() {
                continue;
            }
            let pts: Vec<(f32, f32)> = pairs
                .into_iter()
                .map(|(angle_deg, spl)| {
                    let rad = (angle_deg - 90.0).to_radians();
                    let norm = ((spl + 30.0) / 30.0).clamp(0.0, 1.0) as f32;
                    let r = norm * outer_radius;
                    (center + r * rad.cos() as f32, center + r * rad.sin() as f32)
                })
                .collect();
            series.push((pts, palette[idx]));
        }
        let border: gpui::Hsla = theme.border.into();
        gpui::canvas(
            move |_, _, _| (),
            move |bounds, (), window, _| {
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = bounds.origin.y.into();
                for ring in [0.25f32, 0.5, 0.75, 1.0] {
                    let r = outer_radius * ring;
                    let mut pb = PathBuilder::stroke(px(1.0));
                    for step in 0..=64 {
                        let theta = (step as f32 / 64.0) * std::f32::consts::TAU;
                        let pt = point(px(ox + center + r * theta.cos()), px(oy + center + r * theta.sin()));
                        if step == 0 {
                            pb.move_to(pt);
                        } else {
                            pb.line_to(pt);
                        }
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, border);
                    }
                }
                for (pts, color) in &series {
                    let mut pb = PathBuilder::stroke(px(2.0));
                    for (i, &(x, y)) in pts.iter().enumerate() {
                        let pt = point(px(ox + x), px(oy + y));
                        if i == 0 {
                            pb.move_to(pt);
                        } else {
                            pb.line_to(pt);
                        }
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, color.to_rgba());
                    }
                }
            },
        )
        .w(px(size))
        .h(px(size))
        .into_any_element()
    }
}

/// One series in a reusable radar / spider plot.
#[derive(Debug, Clone, PartialEq)]
pub struct RadarSeries {
    /// Display name.
    pub label: String,
    /// Normalized `[0, 1]` values aligned with `RadarView::axes`.
    pub values: Vec<f64>,
    /// Series stroke color.
    pub color: D3Color,
}

/// Reusable multi-axis radar / spider chart.
#[derive(Debug, Clone)]
pub struct RadarView {
    /// Axis labels around the perimeter.
    pub axes: Vec<String>,
    /// Plotted series.
    pub series: Vec<RadarSeries>,
    /// Outer diameter in pixels.
    pub size: f32,
}

impl RadarView {
    /// Renders the radar chart onto a GPUI canvas.
    pub fn render(&self, theme: &Theme) -> AnyElement {
        let size = self.size;
        let center = size * 0.5;
        let radius = (center - 24.0).max(16.0);
        let n = self.axes.len().max(3);
        let series = self.series.clone();
        let border: gpui::Hsla = theme.border.into();
        gpui::canvas(
            move |_, _, _| (),
            move |bounds, (), window, _| {
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = bounds.origin.y.into();
                for ring in [0.33f32, 0.66, 1.0] {
                    let r = radius * ring;
                    let mut pb = PathBuilder::stroke(px(1.0));
                    for i in 0..=n {
                        let a = -std::f32::consts::FRAC_PI_2
                            + (i % n) as f32 * std::f32::consts::TAU / n as f32;
                        let pt = point(px(ox + center + r * a.cos()), px(oy + center + r * a.sin()));
                        if i == 0 {
                            pb.move_to(pt);
                        } else {
                            pb.line_to(pt);
                        }
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, border);
                    }
                }
                for item in &series {
                    if item.values.is_empty() {
                        continue;
                    }
                    let mut pb = PathBuilder::stroke(px(2.0));
                    for i in 0..=n {
                        let val = item.values[i % item.values.len()].clamp(0.0, 1.0) as f32;
                        let r = radius * val;
                        let a = -std::f32::consts::FRAC_PI_2
                            + (i % n) as f32 * std::f32::consts::TAU / n as f32;
                        let pt = point(px(ox + center + r * a.cos()), px(oy + center + r * a.sin()));
                        if i == 0 {
                            pb.move_to(pt);
                        } else {
                            pb.line_to(pt);
                        }
                    }
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, item.color.to_rgba());
                    }
                }
            },
        )
        .w(px(size))
        .h(px(size))
        .into_any_element()
    }
}

/// Configuration for building a 3D SPL radiation globe [`DataSet`] / [`Actor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplGlobeSpec {
    /// Target frequency in Hz.
    pub frequency_hz: f64,
    /// Minimum SPL floor in dB (mapped to zero radius).
    pub spl_floor_db: f64,
    /// Maximum SPL ceiling in dB (mapped to `max_radius`).
    pub spl_ceil_db: f64,
    /// Maximum deformed radius in world units.
    pub max_radius: f64,
    /// Number of azimuthal subdivisions around the equator.
    pub n_phi: usize,
    /// Number of polar subdivisions from pole to pole.
    pub n_theta: usize,
}

impl Default for SplGlobeSpec {
    fn default() -> Self {
        Self {
            frequency_hz: 1_000.0,
            spl_floor_db: -30.0,
            spl_ceil_db: 6.0,
            max_radius: 1.0,
            n_phi: 48,
            n_theta: 24,
        }
    }
}

/// Builds a [`DataSet`] and [`Actor`] for a 3D SPL radiation globe at `spec.frequency_hz`.
#[must_use]
pub fn build_spl_globe_dataset(data: &DirectivityData, spec: SplGlobeSpec) -> (DataSet, Actor) {
    let n_phi = spec.n_phi.max(8);
    let n_theta = spec.n_theta.max(6);
    let h_pairs = interpolate_spl_at_frequency(data, spec.frequency_hz, true);
    let v_pairs = interpolate_spl_at_frequency(data, spec.frequency_hz, false);
    let sample_plane = |pairs: &[(f64, f64)], angle_deg: f64| -> f64 {
        if pairs.is_empty() {
            return spec.spl_floor_db;
        }
        let wrapped = ((angle_deg + 180.0).rem_euclid(360.0)) - 180.0;
        let idx = pairs.partition_point(|&(a, _)| a < wrapped);
        if idx == 0 {
            pairs[0].1
        } else if idx >= pairs.len() {
            pairs[pairs.len() - 1].1
        } else {
            let (a0, s0) = pairs[idx - 1];
            let (a1, s1) = pairs[idx];
            let t = if (a1 - a0).abs() > 1e-12 {
                ((wrapped - a0) / (a1 - a0)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            s0 + (s1 - s0) * t
        }
    };
    let on_axis = sample_plane(&h_pairs, 0.0);

    let mut positions = Vec::with_capacity((n_theta + 1) * (n_phi + 1));
    let mut spl_values = Vec::with_capacity((n_theta + 1) * (n_phi + 1));
    let span = (spec.spl_ceil_db - spec.spl_floor_db).max(1.0);

    for it in 0..=n_theta {
        let theta = std::f64::consts::PI * (it as f64 / n_theta as f64);
        let sin_t = theta.sin();
        let cos_t = theta.cos();
        for ip in 0..=n_phi {
            let phi = std::f64::consts::TAU * (ip as f64 / n_phi as f64);
            let dir = [sin_t * phi.cos(), sin_t * phi.sin(), cos_t];
            let h_angle = dir[1].atan2(dir[2]).to_degrees();
            let v_angle = dir[0].atan2(dir[2]).to_degrees();
            let spl_h = sample_plane(&h_pairs, h_angle);
            let spl_v = sample_plane(&v_pairs, v_angle);
            let spl = 0.5 * (spl_h + spl_v) - on_axis * 0.0;
            let norm = ((spl - spec.spl_floor_db) / span).clamp(0.05, 1.0);
            let r = norm * spec.max_radius;
            positions.push([r * dir[0], r * dir[1], r * dir[2]]);
            spl_values.push(spl);
        }
    }

    let mut cells = Vec::with_capacity(n_theta * n_phi * 2);
    let stride = (n_phi + 1) as u32;
    for it in 0..n_theta {
        for ip in 0..n_phi {
            let a = (it as u32) * stride + ip as u32;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            cells.push((CellType::Triangle, vec![a, c, b]));
            cells.push((CellType::Triangle, vec![b, c, d]));
        }
    }
    let cell_refs: Vec<(CellType, &[u32])> =
        cells.iter().map(|(t, v)| (*t, v.as_slice())).collect();
    let dataset = DataSet::new("spl-globe", positions, Cells::from_cells(&cell_refs)).with_field(
        Field::scalar("spl_db", spl_values).labelled("SPL", "dB"),
    );
    let transfer = TransferFunction::viridis([spec.spl_floor_db, spec.spl_ceil_db]);
    let actor = Actor::new(dataset.clone()).coloured_by("spl_db", transfer);
    (dataset, actor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::DirectivityCurve;
    use ndarray::Array1;

    #[test]
    fn beamwidth_contour_extracts_minus_3_and_6_db_crossings() {
        let angles = vec![-60.0, -30.0, 0.0, 30.0, 60.0];
        let freq = vec![500.0, 2000.0];
        // At 500 Hz: 0 -> 0 dB, +-30 -> -3 dB, +-60 -> -6 dB
        // At 2000 Hz: 0 -> 0 dB, +-30 -> -6 dB, +-60 -> -12 dB
        let spl = vec![
            -6.0, -12.0, // -60
            -3.0, -6.0, // -30
            0.0, 0.0, // 0
            -3.0, -6.0, // +30
            -6.0, -12.0, // +60
        ];
        let contour = ContourPlotData {
            freq,
            angles,
            spl,
            freq_count: 2,
            angle_count: 5,
        };
        let bw = extract_beamwidth_contours(&contour, &[-3.0, -6.0], true);
        assert_eq!(bw.len(), 2);
        assert!((bw[0].positive_angle_deg[1] - 15.0).abs() < 1e-6);
        assert!((bw[0].negative_angle_deg[1] + 15.0).abs() < 1e-6);
    }

    #[test]
    fn spl_globe_dataset_validates_for_scene3d() {
        let directivity = DirectivityData {
            horizontal: vec![
                DirectivityCurve {
                    angle: -90.0,
                    freq: Array1::from(vec![100.0, 1000.0]),
                    spl: Array1::from(vec![-6.0, -12.0]),
                },
                DirectivityCurve {
                    angle: 0.0,
                    freq: Array1::from(vec![100.0, 1000.0]),
                    spl: Array1::from(vec![0.0, 0.0]),
                },
                DirectivityCurve {
                    angle: 90.0,
                    freq: Array1::from(vec![100.0, 1000.0]),
                    spl: Array1::from(vec![-6.0, -12.0]),
                },
            ],
            vertical: vec![
                DirectivityCurve {
                    angle: 0.0,
                    freq: Array1::from(vec![100.0, 1000.0]),
                    spl: Array1::from(vec![0.0, 0.0]),
                },
            ],
        };
        let (ds, _actor) = build_spl_globe_dataset(&directivity, SplGlobeSpec::default());
        assert_eq!(ds.validate(), Ok(()));
        assert!(ds.point_count() > 0);
        assert!(ds.cell_count() > 0);
    }

    #[test]
    fn sonogram_x_mapping_recovers_log_frequency() {
        let f_mid = map_sonogram_x_to_frequency_hz(350.0, 0.0, 700.0, 20.0, 20_000.0).unwrap();
        assert!((f_mid - (20.0_f64 * 20_000.0).sqrt()).abs() < 1e-6);
    }
}
