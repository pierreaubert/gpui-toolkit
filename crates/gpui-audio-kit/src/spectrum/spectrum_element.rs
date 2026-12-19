use super::peak_hold::SpectrumPeakHold;
use super::spectrum_colors::SpectrumColors;
use crate::audio_design_tokens::AudioDesignTokens;
use gpui::prelude::*;
use gpui::*;
use std::cell::RefCell;
use std::collections::HashMap;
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

#[derive(Clone, Copy, Debug, PartialEq)]
struct SpectrumColumnMap {
    bin_start: usize,
    bin_end: usize,
    x0: f32,
    x1: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct SpectrumMappingKey {
    bin_count: usize,
    width_bits: u32,
    min_freq_bits: u32,
    max_freq_bits: u32,
    gap_bits: u32,
}

fn canonical_f32_bits(value: f32) -> u32 {
    if value.is_nan() {
        f32::NAN.to_bits()
    } else if value == 0.0 {
        0.0_f32.to_bits()
    } else {
        value.to_bits()
    }
}

#[cfg(feature = "vello")]
fn rgba_bits(color: Rgba) -> [u32; 4] {
    [
        canonical_f32_bits(color.r),
        canonical_f32_bits(color.g),
        canonical_f32_bits(color.b),
        canonical_f32_bits(color.a),
    ]
}

impl SpectrumMappingKey {
    fn new(bin_count: usize, total_width: f32, min_freq: f32, max_freq: f32, gap: f32) -> Self {
        Self {
            bin_count,
            width_bits: canonical_f32_bits(total_width),
            min_freq_bits: canonical_f32_bits(min_freq),
            max_freq_bits: canonical_f32_bits(max_freq),
            gap_bits: canonical_f32_bits(gap),
        }
    }
}

const SPECTRUM_MAPPING_CACHE_CAPACITY: usize = 32;

thread_local! {
    static SPECTRUM_MAPPING_CACHE: RefCell<HashMap<SpectrumMappingKey, Arc<[SpectrumColumnMap]>>> =
        RefCell::new(HashMap::new());
}

#[cfg(feature = "vello")]
#[derive(Clone, Copy, PartialEq, Eq)]
struct SpectrumSceneStyleKey {
    width_bits: u32,
    height_bits: u32,
    corner_radius_bits: u32,
    peak_height_bits: u32,
    peak_hold: bool,
    background: [u32; 4],
    low: [u32; 4],
    mid: [u32; 4],
    high: [u32; 4],
    peak: [u32; 4],
}

#[cfg(feature = "vello")]
struct CachedSpectrumScene {
    style: SpectrumSceneStyleKey,
    bars: Vec<SpectrumBarSpan>,
    peaks: Vec<f32>,
    scene: d3rs::vello2d::ChartScene,
}

struct SpectrumPaintState {
    scratch: Vec<f32>,
    bars: Vec<SpectrumBarSpan>,
    peaks_scratch: Vec<f32>,
    peaks: SpectrumPeakHold,
    started: Instant,
    frequency_range: (f32, f32),
    mapping_key: Option<SpectrumMappingKey>,
    mapping: Arc<[SpectrumColumnMap]>,
    #[cfg(feature = "vello")]
    band_paths: [d3rs::vello2d::kurbo::BezPath; 3],
    #[cfg(feature = "vello")]
    peak_path: d3rs::vello2d::kurbo::BezPath,
    #[cfg(feature = "vello")]
    paths_capacitated_for: usize,
    #[cfg(feature = "vello")]
    cached_scene: Option<CachedSpectrumScene>,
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

fn build_spectrum_column_mapping(
    bin_count: usize,
    total_width: f32,
    min_freq: f32,
    max_freq: f32,
    gap: f32,
) -> Arc<[SpectrumColumnMap]> {
    if bin_count == 0 || !total_width.is_finite() || total_width <= 0.0 {
        return Arc::from([]);
    }

    let min_col_width = (gap.max(0.0) + 1.0).min(total_width.max(1.0));
    let use_log =
        min_freq.is_finite() && max_freq.is_finite() && min_freq > 0.0 && max_freq > min_freq;

    if !use_log {
        let step_width = total_width / bin_count as f32;
        if step_width >= min_col_width {
            let mut cols = Vec::with_capacity(bin_count);
            for index in 0..bin_count {
                let (x0, x1) = bar_x_bounds(total_width, bin_count, gap, index);
                cols.push(SpectrumColumnMap {
                    bin_start: index,
                    bin_end: index + 1,
                    x0,
                    x1,
                });
            }
            return Arc::from(cols);
        }
        let col_count = ((total_width / min_col_width).floor() as usize).clamp(1, bin_count);
        let mut cols = Vec::with_capacity(col_count);
        for col in 0..col_count {
            let start = col * bin_count / col_count;
            let end = ((col + 1) * bin_count / col_count).max(start + 1);
            let (x0, x1) = bar_x_bounds(total_width, col_count, gap, col);
            cols.push(SpectrumColumnMap {
                bin_start: start,
                bin_end: end,
                x0,
                x1,
            });
        }
        return Arc::from(cols);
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

    let estimated_cols = ((total_width / min_col_width).ceil() as usize)
        .min(bin_count)
        .max(1);
    let mut cols = Vec::with_capacity(estimated_cols);
    let mut index = 0;
    let mut cur_x0 = edge_x(0);
    while index < bin_count {
        let next_x = edge_x(index + 1);
        if next_x - cur_x0 >= min_col_width || index + 1 == bin_count {
            let (x0, x1) = inset_bar_span(cur_x0, next_x, gap);
            cols.push(SpectrumColumnMap {
                bin_start: index,
                bin_end: index + 1,
                x0,
                x1,
            });
            cur_x0 = next_x;
            index += 1;
        } else {
            let mut end = index + 1;
            let mut col_x1 = next_x;
            while end < bin_count && (col_x1 - cur_x0) < min_col_width {
                end += 1;
                col_x1 = edge_x(end);
            }
            let (x0, x1) = inset_bar_span(cur_x0, col_x1, gap);
            cols.push(SpectrumColumnMap {
                bin_start: index,
                bin_end: end,
                x0,
                x1,
            });
            cur_x0 = col_x1;
            index = end;
        }
    }
    Arc::from(cols)
}

fn get_spectrum_column_mapping(
    bin_count: usize,
    total_width: f32,
    min_freq: f32,
    max_freq: f32,
    gap: f32,
) -> Arc<[SpectrumColumnMap]> {
    if bin_count == 0 || !total_width.is_finite() || total_width <= 0.0 {
        return Arc::from([]);
    }
    let key = SpectrumMappingKey::new(bin_count, total_width, min_freq, max_freq, gap);
    SPECTRUM_MAPPING_CACHE.with(|cache| {
        if let Some(mapping) = cache.borrow().get(&key) {
            return Arc::clone(mapping);
        }
        let mapping =
            build_spectrum_column_mapping(bin_count, total_width, min_freq, max_freq, gap);
        let mut cache = cache.borrow_mut();
        if cache.len() >= SPECTRUM_MAPPING_CACHE_CAPACITY
            && let Some(evicted_key) = cache.keys().next().copied()
        {
            cache.remove(&evicted_key);
        }
        cache.insert(key, Arc::clone(&mapping));
        mapping
    })
}

fn project_spectrum_bars_with_mapping(
    heights: &[f32],
    columns: &[SpectrumColumnMap],
    out: &mut Vec<SpectrumBarSpan>,
) {
    out.clear();
    if columns.is_empty() || heights.is_empty() {
        return;
    }
    if out.capacity() < columns.len() {
        out.reserve(columns.len() - out.capacity());
    }
    for col in columns {
        let slice = &heights[col.bin_start..col.bin_end];
        let mut max_h = slice[0];
        for &h in &slice[1..] {
            max_h = max_h.max(h);
        }
        out.push(SpectrumBarSpan {
            x0: col.x0,
            x1: col.x1,
            height: max_h,
        });
    }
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
#[cfg_attr(not(test), allow(dead_code))]
fn project_spectrum_bars(
    heights: &[f32],
    total_width: f32,
    min_freq: f32,
    max_freq: f32,
    gap: f32,
    out: &mut Vec<SpectrumBarSpan>,
) {
    let mapping = get_spectrum_column_mapping(heights.len(), total_width, min_freq, max_freq, gap);
    project_spectrum_bars_with_mapping(heights, &mapping, out);
}

#[cfg(feature = "vello")]
#[allow(clippy::too_many_arguments)]
fn build_spectrum_vello_scene(
    bars: &[SpectrumBarSpan],
    peak_heights: &[f32],
    width: f32,
    height: f32,
    corner_radius: f32,
    yellow_threshold: f32,
    red_threshold: f32,
    peak_hold: bool,
    peak_height: f32,
    colors: &SpectrumColors,
    peak_color: Rgba,
    band_paths: &mut [d3rs::vello2d::kurbo::BezPath; 3],
    peak_path: &mut d3rs::vello2d::kurbo::BezPath,
    paths_capacitated_for: &mut usize,
) -> d3rs::vello2d::ChartScene {
    use d3rs::vello2d::ChartScene;
    use d3rs::vello2d::kurbo::{BezPath, PathEl, Rect};
    use d3rs::vello2d::peniko::{Brush, Color};

    if bars.len() > *paths_capacitated_for {
        let needed = bars.len().saturating_mul(5);
        for path in band_paths.iter_mut() {
            *path = BezPath::from_vec(Vec::with_capacity(needed));
        }
        *peak_path = BezPath::from_vec(Vec::with_capacity(needed));
        *paths_capacitated_for = bars.len();
    } else {
        for path in band_paths.iter_mut() {
            path.truncate(0);
        }
        peak_path.truncate(0);
    }

    let mut scene = ChartScene::new();
    let color_brush = |color: Rgba| Brush::Solid(Color::new([color.r, color.g, color.b, color.a]));
    scene.fill_rounded_rect(
        Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
        f64::from(corner_radius),
        color_brush(colors.background),
    );

    let y = |value: f32| f64::from(height - height * value);
    for bar in bars {
        let x0 = f64::from(bar.x0);
        let x1 = f64::from(bar.x1);
        let ratio = bar.height;
        let segments = [
            (0usize, ratio.min(yellow_threshold)),
            (
                1usize,
                (ratio - yellow_threshold).clamp(0.0, red_threshold - yellow_threshold),
            ),
            (2usize, (ratio - red_threshold).max(0.0)),
        ];
        for (band, amount) in segments {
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
            let yb = y(bottom);
            let yt = y(top);
            let path = &mut band_paths[band];
            path.push(PathEl::MoveTo((x0, yb).into()));
            path.push(PathEl::LineTo((x1, yb).into()));
            path.push(PathEl::LineTo((x1, yt).into()));
            path.push(PathEl::LineTo((x0, yt).into()));
            path.push(PathEl::ClosePath);
        }
    }

    for (path, color) in band_paths.iter().zip([colors.low, colors.mid, colors.high]) {
        if !path.elements().is_empty() {
            scene.fill_path(path.clone(), color_brush(color));
        }
    }

    if peak_hold {
        let max_y = (height - peak_height).max(0.0);
        for (bar, &peak) in bars.iter().zip(peak_heights.iter()) {
            let y0 = f64::from((height * (1.0 - peak)).clamp(0.0, max_y));
            let y1 = y0 + f64::from(peak_height);
            let x0 = f64::from(bar.x0);
            let x1 = f64::from(bar.x1);
            peak_path.push(PathEl::MoveTo((x0, y0).into()));
            peak_path.push(PathEl::LineTo((x1, y0).into()));
            peak_path.push(PathEl::LineTo((x1, y1).into()));
            peak_path.push(PathEl::LineTo((x0, y1).into()));
            peak_path.push(PathEl::ClosePath);
        }
        if !peak_path.elements().is_empty() {
            scene.fill_path(peak_path.clone(), color_brush(peak_color));
        }
    }

    scene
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
        // buffer, cached column mapping, reusable BezPaths, and last scene
        // under the element's GlobalElementId so backing allocations survive
        // reconstructions and GPUI releases them with the element.
        let make_state = || {
            Rc::new(RefCell::new(SpectrumPaintState {
                scratch: Vec::new(),
                bars: Vec::new(),
                peaks_scratch: Vec::new(),
                peaks: SpectrumPeakHold::default(),
                started: Instant::now(),
                frequency_range: (self.min_freq, self.max_freq),
                mapping_key: None,
                mapping: Arc::from([]),
                #[cfg(feature = "vello")]
                band_paths: [
                    d3rs::vello2d::kurbo::BezPath::new(),
                    d3rs::vello2d::kurbo::BezPath::new(),
                    d3rs::vello2d::kurbo::BezPath::new(),
                ],
                #[cfg(feature = "vello")]
                peak_path: d3rs::vello2d::kurbo::BezPath::new(),
                #[cfg(feature = "vello")]
                paths_capacitated_for: 0,
                #[cfg(feature = "vello")]
                cached_scene: None,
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
        let SpectrumPaintState {
            scratch,
            bars,
            mapping_key,
            mapping,
            ..
        } = &mut *state;
        self.update_scratch_heights(scratch);
        let desired_key =
            SpectrumMappingKey::new(scratch.len(), width, self.min_freq, self.max_freq, gap);
        if *mapping_key != Some(desired_key) {
            *mapping = get_spectrum_column_mapping(
                scratch.len(),
                width,
                self.min_freq,
                self.max_freq,
                gap,
            );
            *mapping_key = Some(desired_key);
        }
        project_spectrum_bars_with_mapping(scratch, mapping, bars);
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

        #[cfg(feature = "vello")]
        if self.renderer_2d.is_vello() {
            let height: f32 = bounds.size.height.into();
            let corner_radius = self.effective_corner_radius();
            let peak_color = self.peak_color.unwrap_or(self.colors.high);
            let style_key = SpectrumSceneStyleKey {
                width_bits: canonical_f32_bits(width),
                height_bits: canonical_f32_bits(height),
                corner_radius_bits: canonical_f32_bits(corner_radius),
                peak_height_bits: canonical_f32_bits(peak_height),
                peak_hold: self.peak_hold,
                background: rgba_bits(self.colors.background),
                low: rgba_bits(self.colors.low),
                mid: rgba_bits(self.colors.mid),
                high: rgba_bits(self.colors.high),
                peak: rgba_bits(peak_color),
            };
            let SpectrumPaintState {
                bars,
                peaks,
                band_paths,
                peak_path,
                paths_capacitated_for,
                cached_scene,
                ..
            } = &mut *state;
            let cache_hit = cached_scene.as_ref().is_some_and(|cached| {
                cached.style == style_key
                    && cached.bars == *bars
                    && (!self.peak_hold || cached.peaks == peaks.heights)
            });
            if !cache_hit {
                let scene = build_spectrum_vello_scene(
                    bars,
                    &peaks.heights,
                    width,
                    height,
                    corner_radius,
                    yellow_threshold,
                    red_threshold,
                    self.peak_hold,
                    peak_height,
                    &self.colors,
                    peak_color,
                    band_paths,
                    peak_path,
                    paths_capacitated_for,
                );
                if let Some(cached) = cached_scene.as_mut() {
                    cached.style = style_key;
                    cached.bars.clear();
                    cached.bars.extend_from_slice(bars);
                    cached.peaks.clear();
                    if self.peak_hold {
                        cached.peaks.extend_from_slice(&peaks.heights);
                    }
                    cached.scene = scene;
                } else {
                    *cached_scene = Some(CachedSpectrumScene {
                        style: style_key,
                        bars: bars.clone(),
                        peaks: if self.peak_hold {
                            peaks.heights.clone()
                        } else {
                            Vec::new()
                        },
                        scene,
                    });
                }
            }
            if let Some(cached) = cached_scene.as_ref() {
                self.painter.set_backend(self.vello_backend);
                self.painter
                    .paint_retained(id, &cached.scene, bounds, window);
            }
            return;
        }

        let bars = &state.bars;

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

    #[test]
    fn column_mapping_cache_reuses_arc_and_is_bounded() {
        use super::{
            SPECTRUM_MAPPING_CACHE, SPECTRUM_MAPPING_CACHE_CAPACITY, get_spectrum_column_mapping,
        };
        use std::sync::Arc;

        let map_a = get_spectrum_column_mapping(1024, 600.0, 20.0, 20_000.0, 1.0);
        let map_b = get_spectrum_column_mapping(1024, 600.0, 20.0, 20_000.0, 1.0);
        assert!(Arc::ptr_eq(&map_a, &map_b));
        assert!(!map_a.is_empty());

        let map_c = get_spectrum_column_mapping(1024, 800.0, 20.0, 20_000.0, 1.0);
        assert!(!Arc::ptr_eq(&map_a, &map_c));

        for step in 0..=(SPECTRUM_MAPPING_CACHE_CAPACITY + 8) {
            let width = 300.0 + step as f32;
            let _ = get_spectrum_column_mapping(512, width, 20.0, 20_000.0, 1.0);
        }
        SPECTRUM_MAPPING_CACHE.with(|cache| {
            assert!(cache.borrow().len() <= SPECTRUM_MAPPING_CACHE_CAPACITY);
        });
    }

    #[cfg(feature = "vello")]
    #[test]
    fn vello_spectrum_batches_peak_caps_and_reuses_bezpath_buffers() {
        use super::{SpectrumBarSpan, build_spectrum_vello_scene};
        use d3rs::vello2d::kurbo::BezPath;

        let bars: Vec<SpectrumBarSpan> = (0..64)
            .map(|i| SpectrumBarSpan {
                x0: i as f32 * 8.0 + 0.5,
                x1: (i + 1) as f32 * 8.0 - 0.5,
                height: 0.99,
            })
            .collect();
        let peaks = vec![0.99_f32; 64];
        let colors = SpectrumColors::default();
        let mut band_paths = [BezPath::new(), BezPath::new(), BezPath::new()];
        let mut peak_path = BezPath::new();
        let mut cap_for = 0;

        let scene1 = build_spectrum_vello_scene(
            &bars,
            &peaks,
            512.0,
            120.0,
            4.0,
            0.91,
            0.96,
            true,
            2.0,
            &colors,
            colors.high,
            &mut band_paths,
            &mut peak_path,
            &mut cap_for,
        );
        // 1 background rounded rect + 3 band fills + 1 batched peak-hold fill = 5 commands
        // (instead of 1 + 3 + 64 = 68 commands before batching).
        assert_eq!(scene1.len(), 5);
        assert_eq!(cap_for, 64);
        assert_eq!(peak_path.elements().len(), 64 * 5);

        let scene2 = build_spectrum_vello_scene(
            &bars,
            &peaks,
            512.0,
            120.0,
            4.0,
            0.91,
            0.96,
            true,
            2.0,
            &colors,
            colors.high,
            &mut band_paths,
            &mut peak_path,
            &mut cap_for,
        );
        assert_eq!(scene2.len(), 5);
        assert_eq!(cap_for, 64);
        assert_eq!(peak_path.elements().len(), 64 * 5);
    }
}
