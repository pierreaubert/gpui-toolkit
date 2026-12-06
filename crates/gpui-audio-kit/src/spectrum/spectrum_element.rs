use super::peak_hold::SpectrumPeakHold;
use super::spectrum_colors::SpectrumColors;
use crate::audio_design_tokens::AudioDesignTokens;
use gpui::prelude::*;
use gpui::*;
use std::cell::RefCell;
use std::panic;
use std::rc::Rc;
use std::sync::Arc;
// std Instant panics on wasm32-unknown-unknown ("time not implemented");
// web-time backs it with the JS clock there and std elsewhere.
use web_time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
struct SpectrumBarSpan {
    x0: f32,
    x1: f32,
    height: f32,
}

struct SpectrumPaintState {
    scratch: Vec<f32>,
    bars: Vec<SpectrumBarSpan>,
    peaks_scratch: Vec<f32>,
    peaks: SpectrumPeakHold,
    started: Instant,
    frequency_range: (f32, f32),
}

use d3rs::render2d::{Renderer2D, VelloBackend};

fn bar_x_bounds(total_width: f32, bar_count: usize, gap: f32, index: usize) -> (f32, f32) {
    let step_width = total_width / bar_count as f32;
    let half_gap = gap.clamp(0.0, step_width) * 0.5;
    (
        step_width * index as f32 + half_gap,
        step_width * (index + 1) as f32 - half_gap,
    )
}

fn inset_bar_span(raw_x0: f32, raw_x1: f32, gap: f32) -> (f32, f32) {
    let span = (raw_x1 - raw_x0).max(0.0);
    let half_gap = gap.clamp(0.0, span) * 0.5;
    (raw_x0 + half_gap, raw_x1 - half_gap)
}

/// Map uniform linear FFT bins `0..heights.len()` covering `[min_freq, max_freq]`
/// onto logarithmic screen X spans `[0, total_width]`, matching
/// `render_spectrum_frequency_axis`.
///
/// - Low-frequency bins stretch across their true logarithmic octave width
///   `[x(f_k), x(f_{k+1})]` so e.g. a 1 kHz bin lines up with the 1 kHz axis tick.
/// - High-frequency bins narrower than one visual column are grouped together with
///   max-pooling so narrowband tones are never lost or collapsed to zero width.
/// - Invalid frequency ranges (`min_freq <= 0.0 || max_freq <= min_freq` or NaN/Inf)
///   fall back cleanly to linear column projection.
fn project_spectrum_bars(
    heights: &[f32],
    total_width: f32,
    min_freq: f32,
    max_freq: f32,
    gap: f32,
    out: &mut Vec<SpectrumBarSpan>,
) {
    out.clear();
    let bin_count = heights.len();
    if bin_count == 0 || !total_width.is_finite() || total_width <= 0.0 {
        return;
    }

    let min_col_width = (gap.max(0.0) + 1.0).min(total_width.max(1.0));
    let use_log =
        min_freq.is_finite() && max_freq.is_finite() && min_freq > 0.0 && max_freq > min_freq;

    if !use_log {
        let step_width = total_width / bin_count as f32;
        if step_width >= min_col_width {
            out.reserve(bin_count);
            for (index, &height) in heights.iter().enumerate() {
                let (x0, x1) = bar_x_bounds(total_width, bin_count, gap, index);
                out.push(SpectrumBarSpan { x0, x1, height });
            }
        } else {
            let col_count = ((total_width / min_col_width).floor() as usize).clamp(1, bin_count);
            out.reserve(col_count);
            for col in 0..col_count {
                let start = col * bin_count / col_count;
                let end = ((col + 1) * bin_count / col_count).max(start + 1);
                let max_h = heights[start..end]
                    .iter()
                    .copied()
                    .fold(0.0_f32, f32::max);
                let (x0, x1) = bar_x_bounds(total_width, col_count, gap, col);
                out.push(SpectrumBarSpan {
                    x0,
                    x1,
                    height: max_h,
                });
            }
        }
        return;
    }

    let ln_min = min_freq.ln();
    let inv_ln_span = 1.0 / (max_freq.ln() - ln_min);
    let freq_span = max_freq - min_freq;
    let inv_bins = 1.0 / bin_count as f32;
    let edge_x = |bin_edge: usize| -> f32 {
        if bin_edge == 0 {
            0.0
        } else if bin_edge >= bin_count {
            total_width
        } else {
            let freq = min_freq + freq_span * (bin_edge as f32 * inv_bins);
            (((freq.ln() - ln_min) * inv_ln_span).clamp(0.0, 1.0)) * total_width
        }
    };

    let mut index = 0;
    let mut cur_x0 = edge_x(0);
    while index < bin_count {
        let next_x = edge_x(index + 1);
        if next_x - cur_x0 >= min_col_width || index + 1 == bin_count {
            let (x0, x1) = inset_bar_span(cur_x0, next_x, gap);
            out.push(SpectrumBarSpan {
                x0,
                x1,
                height: heights[index],
            });
            cur_x0 = next_x;
            index += 1;
        } else {
            let mut max_h = heights[index];
            let mut end = index + 1;
            let mut col_x1 = next_x;
            while end < bin_count && (col_x1 - cur_x0) < min_col_width {
                max_h = max_h.max(heights[end]);
                end += 1;
                col_x1 = edge_x(end);
            }
            let (x0, x1) = inset_bar_span(cur_x0, col_x1, gap);
            out.push(SpectrumBarSpan {
                x0,
                x1,
                height: max_h,
            });
            cur_x0 = col_x1;
            index = end;
        }
    }
}

/// GPU-accelerated spectrum analyzer element.
pub struct SpectrumElement {
    id: ElementId,
    source_location: &'static panic::Location<'static>,
    pub(super) magnitudes: Arc<[f32]>,
    pub(super) min_freq: f32,
    pub(super) max_freq: f32,
    pub(super) smoothing: f32,
    pub(super) previous_magnitudes: Option<Arc<[f32]>>,
    pub(super) colors: SpectrumColors,
    pub(super) height: Pixels,
    pub(super) bar_gap: Pixels,
    peak_hold: bool,
    peak_color: Option<Rgba>,
    /// Optional platform design tokens. When set, the bar gap, background
    /// corner radius, and peak cap height come from the tokens instead of the
    /// builder fields and defaults.
    design_tokens: Option<AudioDesignTokens>,
    renderer_2d: Renderer2D,
    vello_backend: VelloBackend,
    #[cfg(feature = "vello")]
    painter: d3rs::vello2d::VelloScenePainter,
}

impl SpectrumElement {
    #[track_caller]
    pub fn new(magnitudes: impl Into<Arc<[f32]>>) -> Self {
        let source_location = panic::Location::caller();
        Self {
            id: ElementId::CodeLocation(*source_location),
            source_location,
            magnitudes: magnitudes.into(),
            min_freq: 20.0,
            max_freq: 20000.0,
            smoothing: 0.3,
            previous_magnitudes: None,
            colors: SpectrumColors::default(),
            height: px(120.0),
            bar_gap: px(1.0),
            peak_hold: false,
            peak_color: None,
            design_tokens: None,
            renderer_2d: Renderer2D::default(),
            vello_backend: VelloBackend::default(),
            #[cfg(feature = "vello")]
            painter: d3rs::vello2d::VelloScenePainter::new(),
        }
    }

    /// Set platform design tokens for spectrum geometry. Explicit tokens take
    /// precedence over [`Self::bar_gap`] and the default background radius
    /// and peak cap height.
    pub fn design_tokens(mut self, tokens: AudioDesignTokens) -> Self {
        self.design_tokens = Some(tokens);
        self
    }

    /// Set platform design defaults through the shared design system.
    pub fn design(mut self, design: impl Into<std::sync::Arc<gpui_design::DesignSystem>>) -> Self {
        let design = design.into();
        self.design_tokens = Some(AudioDesignTokens::from(design.as_ref()));
        self
    }

    fn effective_bar_gap(&self) -> f32 {
        self.design_tokens
            .as_ref()
            .map_or_else(|| self.bar_gap.into(), |tokens| tokens.spectrum_bar_gap)
    }

    fn effective_corner_radius(&self) -> f32 {
        self.design_tokens
            .as_ref()
            .map_or(4.0, |tokens| tokens.spectrum_corner_radius)
    }

    fn effective_peak_height(&self) -> f32 {
        self.design_tokens
            .as_ref()
            .map_or(2.0, |tokens| tokens.spectrum_peak_height)
    }

    /// Build an element from the latest frame published to a [`super::MeterFifo`].
    ///
    /// Snapshots into the caller-owned `scratch` buffer (keep it in view
    /// state and reuse it across frames) so the audio thread can publish
    /// without the UI thread allocating per frame or touching
    /// `Rc<RefCell<...>>` element state.
    pub fn new_shared(fifo: &super::MeterFifo, scratch: &mut Vec<f32>) -> Self {
        Self::new(fifo.snapshot_shared(scratch))
    }

    pub fn frequency_range(mut self, min: f32, max: f32) -> Self {
        self.min_freq = min;
        self.max_freq = max;
        self
    }

    /// Blend the current magnitudes with [`Self::previous`].
    ///
    /// For audio-rate updates, keep the previous magnitudes in an `Arc<[f32]>`
    /// (or update a [`super::MeterData`] in place) and reuse that buffer across
    /// frames; passing a freshly allocated vector each repaint defeats the
    /// spectrum's allocation-free smoothing path.
    pub fn smoothing(mut self, smoothing: f32) -> Self {
        self.smoothing = smoothing.clamp(0.0, 0.99);
        self
    }

    pub fn previous(mut self, previous: impl Into<Arc<[f32]>>) -> Self {
        self.previous_magnitudes = Some(previous.into());
        self
    }

    pub fn colors(mut self, colors: SpectrumColors) -> Self {
        self.colors = colors;
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = height;
        self
    }

    pub fn bar_gap(mut self, gap: Pixels) -> Self {
        self.bar_gap = gap;
        self
    }

    /// Show per-bar peaks held for one second, then falling at 20 dB/s.
    pub fn peak_hold(mut self, enabled: bool) -> Self {
        self.peak_hold = enabled;
        self
    }

    /// Set the peak marker color to contrast with the live bars.
    pub fn peak_color(mut self, color: Rgba) -> Self {
        self.peak_color = Some(color);
        self
    }

    /// Select the high-level 2D renderer. Vello is the default.
    pub fn renderer_2d(mut self, renderer: Renderer2D) -> Self {
        self.renderer_2d = renderer;
        self
    }

    /// Select the Vello WGPU/CPU backend.
    pub fn vello_backend(mut self, backend: VelloBackend) -> Self {
        self.vello_backend = backend;
        #[cfg(feature = "vello")]
        // Braces required: `#[cfg] stmt;` on a non-block statement is E0658,
        // so the lint-suggested collapse does not compile.
        #[allow(clippy::unnecessary_operation, clippy::semicolon_if_nothing_returned)]
        {
            self.painter.set_backend(backend)
        };
        self
    }

    pub(super) fn db_to_height(&self, db: f32) -> f32 {
        ((db + 100.0) / 103.0).clamp(0.0, 1.0)
    }

    fn update_scratch_heights(&self, scratch: &mut Vec<f32>) {
        scratch.clear();
        scratch.extend(
            self.magnitudes
                .iter()
                .enumerate()
                .map(|(index, &magnitude)| {
                    let smoothed_magnitude = if let Some(ref previous) = self.previous_magnitudes {
                        previous.get(index).map_or(magnitude, |previous| {
                            previous * self.smoothing + magnitude * (1.0 - self.smoothing)
                        })
                    } else {
                        magnitude
                    };
                    self.db_to_height(smoothed_magnitude)
                }),
        );
    }
}

impl IntoElement for SpectrumElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SpectrumElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static panic::Location<'static>> {
        Some(self.source_location)
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = window.request_layout(
            Style {
                size: size(relative(1.0).into(), self.height.into()),
                min_size: size(px(100.0).into(), px(60.0).into()),
                ..Default::default()
            },
            [],
            cx,
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let bar_count = self.magnitudes.len();
        if bar_count == 0 {
            return;
        }

        let yellow_threshold = self.db_to_height(-6.0);
        let red_threshold = self.db_to_height(-1.0);
        let meter_height = bounds.size.height;
        let width: f32 = bounds.size.width.into();
        let gap = self.effective_bar_gap();
        let peak_height = self.effective_peak_height();

        // Elements are recreated on every view render. Retain the scratch
        // buffer under the element's GlobalElementId so the backing allocation
        // survives those reconstructions and GPUI releases it with the element.
        let make_state = || {
            Rc::new(RefCell::new(SpectrumPaintState {
                scratch: Vec::new(),
                bars: Vec::new(),
                peaks_scratch: Vec::new(),
                peaks: SpectrumPeakHold::default(),
                started: Instant::now(),
                frequency_range: (self.min_freq, self.max_freq),
            }))
        };
        let state = if let Some(id) = id {
            window.with_element_state::<Rc<RefCell<SpectrumPaintState>>, _>(id, |state, _window| {
                let state = state.unwrap_or_else(make_state);
                (Rc::clone(&state), state)
            })
        } else {
            make_state()
        };
        let mut state = state.borrow_mut();
        let SpectrumPaintState { scratch, bars, .. } = &mut *state;
        self.update_scratch_heights(scratch);
        project_spectrum_bars(scratch, width, self.min_freq, self.max_freq, gap, bars);
        if state.frequency_range != (self.min_freq, self.max_freq) || !self.peak_hold {
            state.peaks = SpectrumPeakHold::default();
            state.frequency_range = (self.min_freq, self.max_freq);
        }
        if self.peak_hold {
            let now = state.started.elapsed().as_secs_f64();
            let SpectrumPaintState {
                bars,
                peaks_scratch,
                peaks,
                ..
            } = &mut *state;
            peaks_scratch.clear();
            peaks_scratch.extend(bars.iter().map(|bar| bar.height));
            peaks.update(peaks_scratch, now);
        }
        let bars = &state.bars;

        #[cfg(feature = "vello")]
        if self.renderer_2d.is_vello() {
            use d3rs::vello2d::ChartScene;
            use d3rs::vello2d::kurbo::{BezPath, PathEl, Rect};
            use d3rs::vello2d::peniko::{Brush, Color};

            let height: f32 = bounds.size.height.into();
            let mut scene = ChartScene::new();
            let color_brush =
                |color: Rgba| Brush::Solid(Color::new([color.r, color.g, color.b, color.a]));
            scene.fill_rounded_rect(
                Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
                f64::from(self.effective_corner_radius()),
                color_brush(self.colors.background),
            );

            let mut bands = [BezPath::new(), BezPath::new(), BezPath::new()];
            for bar in bars {
                let (x0, x1, ratio) = (bar.x0, bar.x1, bar.height);
                let y = |value: f32| height - height * value;
                let segments = [
                    (0usize, ratio.min(yellow_threshold), self.colors.low),
                    (
                        1usize,
                        (ratio - yellow_threshold).clamp(0.0, red_threshold - yellow_threshold),
                        self.colors.mid,
                    ),
                    (2usize, (ratio - red_threshold).max(0.0), self.colors.high),
                ];
                for (band, amount, _) in segments {
                    if amount <= 0.0 {
                        continue;
                    }
                    let bottom = match band {
                        0 => 0.0,
                        1 => yellow_threshold,
                        _ => red_threshold,
                    };
                    let top = match band {
                        0 => amount,
                        1 => yellow_threshold + amount,
                        _ => red_threshold + amount,
                    };
                    bands[band].push(PathEl::MoveTo((f64::from(x0), f64::from(y(bottom))).into()));
                    bands[band].push(PathEl::LineTo((f64::from(x1), f64::from(y(bottom))).into()));
                    bands[band].push(PathEl::LineTo((f64::from(x1), f64::from(y(top))).into()));
                    bands[band].push(PathEl::LineTo((f64::from(x0), f64::from(y(top))).into()));
                    bands[band].push(PathEl::ClosePath);
                }
            }
            for (path, color) in
                bands
                    .into_iter()
                    .zip([self.colors.low, self.colors.mid, self.colors.high])
            {
                if !path.elements().is_empty() {
                    scene.fill_path(path, color_brush(color));
                }
            }
            if self.peak_hold {
                for (bar, &peak) in bars.iter().zip(state.peaks.heights.iter()) {
                    let y = (height * (1.0 - peak)).clamp(0.0, (height - peak_height).max(0.0));
                    scene.fill_rect(
                        Rect::new(
                            f64::from(bar.x0),
                            f64::from(y),
                            f64::from(bar.x1),
                            f64::from(y + peak_height),
                        ),
                        color_brush(self.peak_color.unwrap_or(self.colors.high)),
                    );
                }
            }
            self.painter.set_backend(self.vello_backend);
            self.painter.paint_retained(id, &scene, bounds, window);
            return;
        }

        window.paint_quad(PaintQuad {
            bounds,
            corner_radii: Corners::all(px(self.effective_corner_radius())),
            background: self.colors.background.into(),
            border_widths: Edges::default(),
            border_color: Hsla::transparent_black(),
            border_style: Default::default(),
        });

        let mut green_path = PathBuilder::fill();
        let mut yellow_path = PathBuilder::fill();
        let mut red_path = PathBuilder::fill();

        for bar in bars {
            let (x0, x1, height_ratio) = (
                bounds.origin.x + px(bar.x0),
                bounds.origin.x + px(bar.x1),
                bar.height,
            );
            let green_height = height_ratio.min(yellow_threshold);
            let green_y = bounds.origin.y + meter_height - (meter_height * green_height);
            green_path.move_to(point(x0, bounds.origin.y + meter_height));
            green_path.line_to(point(x1, bounds.origin.y + meter_height));
            green_path.line_to(point(x1, green_y));
            green_path.line_to(point(x0, green_y));
            green_path.close();

            if height_ratio > yellow_threshold {
                let yellow_height =
                    (height_ratio - yellow_threshold).min(red_threshold - yellow_threshold);
                let yellow_top = yellow_threshold + yellow_height;
                let yellow_y = bounds.origin.y + meter_height - (meter_height * yellow_top);
                let yellow_bottom_y =
                    bounds.origin.y + meter_height - (meter_height * yellow_threshold);
                yellow_path.move_to(point(x0, yellow_bottom_y));
                yellow_path.line_to(point(x1, yellow_bottom_y));
                yellow_path.line_to(point(x1, yellow_y));
                yellow_path.line_to(point(x0, yellow_y));
                yellow_path.close();
            }

            if height_ratio > red_threshold {
                let red_height = height_ratio - red_threshold;
                let red_top = red_threshold + red_height;
                let red_y = bounds.origin.y + meter_height - (meter_height * red_top);
                let red_bottom_y = bounds.origin.y + meter_height - (meter_height * red_threshold);
                red_path.move_to(point(x0, red_bottom_y));
                red_path.line_to(point(x1, red_bottom_y));
                red_path.line_to(point(x1, red_y));
                red_path.line_to(point(x0, red_y));
                red_path.close();
            }
        }

        if let Ok(path) = green_path.build() {
            window.paint_path(path, self.colors.low);
        }

        if let Ok(path) = yellow_path.build() {
            window.paint_path(path, self.colors.mid);
        }

        if let Ok(path) = red_path.build() {
            window.paint_path(path, self.colors.high);
        }
        if self.peak_hold {
            for (bar, &peak) in bars.iter().zip(state.peaks.heights.iter()) {
                let height: f32 = meter_height.into();
                let y = (height * (1.0 - peak)).clamp(0.0, (height - peak_height).max(0.0));
                window.paint_quad(PaintQuad {
                    bounds: Bounds::new(
                        point(bounds.origin.x + px(bar.x0), bounds.origin.y + px(y)),
                        size(px(bar.x1 - bar.x0), px(peak_height)),
                    ),
                    corner_radii: Corners::default(),
                    background: self.peak_color.unwrap_or(self.colors.high).into(),
                    border_widths: Edges::default(),
                    border_color: Hsla::transparent_black(),
                    border_style: Default::default(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SpectrumElement, bar_x_bounds, project_spectrum_bars};
    use crate::spectrum::{SpectrumColors, logarithmic_frequency_position};
    use d3rs::render2d::{Renderer2D, VelloBackend};
    use gpui::{Element, IntoElement, px};

    #[test]
    fn scratch_height_update_reuses_the_caller_buffer() {
        let element = SpectrumElement::new(vec![-30.0_f32, -60.0, -10.0]);
        let mut scratch = Vec::new();

        for _ in 0..3 {
            element.update_scratch_heights(&mut scratch);
            assert_eq!(scratch.len(), element.magnitudes.len());
        }

        assert!(scratch.capacity() >= 3);
    }

    #[test]
    fn builder_setters_chain() {
        let prev: Vec<f32> = vec![-40.0, -50.0];
        let element = SpectrumElement::new(vec![-30.0, -60.0])
            .frequency_range(20.0, 20_000.0)
            .smoothing(0.5)
            .previous(prev.clone())
            .colors(SpectrumColors::default())
            .height(px(100.0))
            .bar_gap(px(2.0));

        assert_eq!(element.min_freq, 20.0);
        assert_eq!(element.max_freq, 20_000.0);
        assert_eq!(element.smoothing, 0.5);
        assert!(element.previous_magnitudes.is_some());
        assert_eq!(element.height, px(100.0));
        assert_eq!(element.bar_gap, px(2.0));
    }

    #[test]
    fn bar_gap_bounds_are_centered_and_never_invert() {
        assert_eq!(bar_x_bounds(60.0, 3, 2.0, 0), (1.0, 19.0));
        assert_eq!(bar_x_bounds(60.0, 3, 2.0, 1), (21.0, 39.0));
        assert_eq!(bar_x_bounds(60.0, 3, -2.0, 2), (40.0, 60.0));

        let (start, end) = bar_x_bounds(60.0, 3, 100.0, 1);
        assert_eq!(start, end);
    }

    #[test]
    fn smoothing_is_clamped_to_valid_range() {
        let low = SpectrumElement::new(vec![0.0]).smoothing(-0.5);
        assert_eq!(low.smoothing, 0.0);

        let high = SpectrumElement::new(vec![0.0]).smoothing(1.5);
        assert_eq!(high.smoothing, 0.99);
    }

    #[test]
    fn db_to_height_is_bounded() {
        let element = SpectrumElement::new(vec![]);
        assert_eq!(element.db_to_height(-100.0), 0.0);
        assert_eq!(element.db_to_height(3.0), 1.0);
        assert!(element.db_to_height(-50.0) > 0.0 && element.db_to_height(-50.0) < 1.0);
    }

    #[test]
    fn element_trait_methods_are_callable() {
        let element = SpectrumElement::new(vec![-30.0, -60.0]);
        let same = element.into_element();
        assert!(same.id().is_some());
    }

    #[test]
    fn default_renderer_contract_is_vello_when_available() {
        let element = SpectrumElement::new(vec![0.0]);
        assert_eq!(element.renderer_2d, Renderer2D::default());
        assert_eq!(element.vello_backend, VelloBackend::default());
    }

    #[test]
    fn log_projection_aligns_1khz_bin_with_axis_and_preserves_narrowband_tones() {
        let bin_count = 1024;
        let min_freq = 20.0_f32;
        let max_freq = 20_000.0_f32;
        let width = 600.0_f32;

        // Place unit-height spikes at ~1 kHz and ~10 kHz, zeros elsewhere.
        let mut heights = vec![0.0_f32; bin_count];
        let bin_for_freq =
            |f: f32| (((f - min_freq) / (max_freq - min_freq)) * bin_count as f32) as usize;
        let k_1k = bin_for_freq(1_000.0);
        let k_10k = bin_for_freq(10_000.0);
        heights[k_1k] = 0.85;
        heights[k_10k] = 0.95;

        let mut bars = Vec::new();
        project_spectrum_bars(&heights, width, min_freq, max_freq, 1.0, &mut bars);

        // 1 kHz bar must overlap the 1 kHz logarithmic axis coordinate (within 2 px).
        let axis_1k_x = logarithmic_frequency_position(1_000.0, min_freq, max_freq) * width;
        let bar_1k = bars
            .iter()
            .find(|b| (b.height - 0.85).abs() < 1e-6)
            .expect("1 kHz spike preserved");
        assert!(
            bar_1k.x0 - 2.0 <= axis_1k_x && axis_1k_x <= bar_1k.x1 + 2.0,
            "1 kHz bar [{}, {}] must align with axis x={axis_1k_x}",
            bar_1k.x0,
            bar_1k.x1
        );

        // 10 kHz narrowband spike must survive high-frequency column max-pooling with >0 width.
        let axis_10k_x = logarithmic_frequency_position(10_000.0, min_freq, max_freq) * width;
        let bar_10k = bars
            .iter()
            .find(|b| (b.height - 0.95).abs() < 1e-6)
            .expect("10 kHz narrowband spike preserved via max-pooling");
        assert!(bar_10k.x1 > bar_10k.x0);
        assert!(
            bar_10k.x0 - 2.0 <= axis_10k_x && axis_10k_x <= bar_10k.x1 + 2.0,
            "10 kHz bar [{}, {}] must align with axis x={axis_10k_x}",
            bar_10k.x0,
            bar_10k.x1
        );

        // Degenerate/non-positive frequency range falls back cleanly to linear spacing.
        project_spectrum_bars(&[0.2, 0.4, 0.6], 60.0, 0.0, 20_000.0, 2.0, &mut bars);
        assert_eq!(bars.len(), 3);
        assert_eq!((bars[0].x0, bars[0].x1), (1.0, 19.0));
        assert_eq!((bars[1].x0, bars[1].x1), (21.0, 39.0));
    }
}
