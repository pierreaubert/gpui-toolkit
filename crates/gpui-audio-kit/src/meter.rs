//! Level meter primitives for audio UIs.

use crate::TickConfig;
use crate::accessibility::AriaRole;
use crate::audio_accessibility::AudioAccessibilitySummary;
use crate::audio_design_tokens::AudioDesignTokens;
use d3rs::render2d::{Renderer2D, VelloBackend};
use gpui::prelude::*;
use gpui::*;
use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::panic;

thread_local! {
    static METER_VALUE_LABEL_CACHE: RefCell<HashSet<SharedString>> =
        RefCell::new(HashSet::new());
}

const METER_VALUE_LABEL_CACHE_CAPACITY: usize = 256;

struct StackLabelBuf {
    bytes: [u8; 32],
    len: usize,
}

impl StackLabelBuf {
    const fn new() -> Self {
        Self {
            bytes: [0; 32],
            len: 0,
        }
    }

    fn as_str(&self) -> &str {
        // Only valid UTF-8 chunks from `fmt::Write::write_str` are written.
        std::str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

impl std::fmt::Write for StackLabelBuf {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let next = self.len.saturating_add(s.len());
        if next > self.bytes.len() {
            return Err(std::fmt::Error);
        }
        self.bytes[self.len..next].copy_from_slice(s.as_bytes());
        self.len = next;
        Ok(())
    }
}

#[cfg(test)]
mod renderer_contract_tests {
    use super::LevelMeterElement;
    use d3rs::render2d::{Renderer2D, VelloBackend};

    #[test]
    fn level_meter_defaults_follow_shared_renderer_contract() {
        let meter = LevelMeterElement::new(-12.0, "L");
        assert_eq!(meter.renderer_2d, Renderer2D::default());
        assert_eq!(meter.vello_backend, VelloBackend::default());
    }
}

/// Format a meter value as a one-decimal string, reusing allocations for
/// commonly occurring values.
pub fn format_meter_value(value: f64) -> SharedString {
    // Floating point casts map NaN to zero, which would incorrectly share
    // the cached label for a real 0.0 reading. Non-finite meter input is
    // exceptional, so format it directly instead of admitting it to the
    // finite-value cache.
    if !value.is_finite() {
        return format!("{value:.1}").into();
    }

    // Format into a stack buffer so we can look up by the exact `{:.1}`
    // string via `Borrow<str>` with zero heap allocation on hits.
    // This avoids both:
    // - bucket-key collisions (decimal ties like -30.04 vs -29.95, and zero
    //   band signs like -0.04 vs +0.04), and
    // - live-meter cache thrashing from bit-exact `f64` keys where every
    //   frame differs in lower decimal places despite producing the same
    //   `{:.1}` label (e.g. -12.3418 vs -12.3392 -> "-12.3").
    let mut buf = StackLabelBuf::new();
    if write!(&mut buf, "{value:.1}").is_err() {
        return format!("{value:.1}").into();
    }
    let formatted = buf.as_str();

    METER_VALUE_LABEL_CACHE.with(|cache| {
        if let Some(cached) = cache.borrow().get(formatted) {
            return cached.clone();
        }
        let s: SharedString = formatted.to_owned().into();
        let mut cache = cache.borrow_mut();
        if cache.len() >= METER_VALUE_LABEL_CACHE_CAPACITY
            && let Some(evicted) = cache.iter().next().cloned()
        {
            cache.remove(&evicted);
        }
        cache.insert(s.clone());
        s
    })
}

/// dB scale positions: maps dB value to visual position (0.0 = bottom, 1.0 = top).
///
/// Non-finite input has no position on the scale: NaN maps to silence (0.0)
/// while infinities clamp to the scale ends through the normal path below.
pub fn db_to_position(db: f64) -> f32 {
    if db.is_nan() {
        return 0.0;
    }
    let normalized = if db <= -60.0 {
        0.0
    } else if db <= -30.0 {
        ((db + 60.0) / 30.0) * 0.33
    } else if db <= -10.0 {
        0.33 + ((db + 30.0) / 20.0) * 0.33
    } else {
        0.66 + ((db + 10.0) / 10.0) * 0.34
    };
    normalized.clamp(0.0, 1.0) as f32
}

/// Colors used by the level meter.
#[derive(Clone)]
pub struct MeterColors {
    pub background: Rgba,
    pub green: Rgba,
    pub yellow: Rgba,
    pub red: Rgba,
    pub peak: Rgba,
    pub text: Rgba,
    pub corner_radius: f32,
    pub use_gradient: bool,
}

impl Default for MeterColors {
    fn default() -> Self {
        Self {
            background: rgba(0x1f1f1fff),
            green: rgba(0x4caf50ff),
            yellow: rgba(0xffc107ff),
            red: rgba(0xf44336ff),
            peak: rgba(0xffffffff),
            text: rgba(0xd0d0d0ff),
            corner_radius: 2.0,
            use_gradient: false,
        }
    }
}

/// Theme for reusable horizontal meter bars.
#[derive(Clone)]
pub struct HorizontalMeterTheme {
    pub color_normal: Rgba,
    pub color_warning: Rgba,
    pub color_critical: Rgba,
    pub color_info: Rgba,
    pub color_background: Rgba,
    pub color_border: Rgba,
    pub color_text: Rgba,
    pub bar_height: f32,
    pub border_radius: f32,
    pub border_width: f32,
    pub label_width: f32,
    pub value_width: f32,
    pub warning_threshold: f32,
    pub critical_threshold: f32,
    pub use_gradient: bool,
    pub text_size: Rems,
    pub gap: Pixels,
}

impl Default for HorizontalMeterTheme {
    fn default() -> Self {
        Self {
            color_normal: rgba(0x4caf50ff),
            color_warning: rgba(0xffc107ff),
            color_critical: rgba(0xf44336ff),
            color_info: rgba(0x38bdf8ff),
            color_background: rgba(0x1f1f1fff),
            color_border: rgba(0x3f3f46ff),
            color_text: rgba(0xd0d0d0ff),
            bar_height: 20.0,
            border_radius: 2.0,
            border_width: 1.0,
            label_width: 32.0,
            value_width: 50.0,
            warning_threshold: 0.75,
            critical_threshold: 0.90,
            use_gradient: false,
            text_size: rems(0.75),
            gap: px(4.0),
        }
    }
}

impl HorizontalMeterTheme {
    /// Get the semantic meter color for a fill ratio from 0.0 to 1.0.
    pub fn color_for_ratio(&self, ratio: f32) -> Rgba {
        if ratio >= self.critical_threshold {
            self.color_critical
        } else if ratio >= self.warning_threshold {
            self.color_warning
        } else {
            self.color_normal
        }
    }

    /// Apply platform design tokens to the theme geometry (bar corner radius
    /// and gradient mode). Colors and layout constants are left untouched.
    pub fn apply_design_tokens(&mut self, tokens: &AudioDesignTokens) {
        self.border_radius = tokens.meter_corner_radius;
        self.use_gradient = tokens.meter_use_gradient;
    }
}

/// Render a horizontal meter bar using a tick config for value positioning.
#[track_caller]
pub fn render_horizontal_meter_bar(
    label: impl Into<SharedString>,
    value: f64,
    tick_config: &TickConfig,
    theme: HorizontalMeterTheme,
) -> impl IntoElement {
    let ratio = tick_config.value_to_position(value);
    let bar_color = theme.color_for_ratio(ratio);
    render_horizontal_meter_bar_with(label, ratio, bar_color, format_meter_value(value), theme)
}

/// Return non-rendering accessibility metadata for a horizontal meter bar.
pub fn horizontal_meter_accessibility_summary(
    label: impl Into<SharedString>,
    value: f64,
    tick_config: &TickConfig,
) -> AudioAccessibilitySummary {
    let label = label.into();
    let ratio = tick_config.value_to_position(value).clamp(0.0, 1.0);
    let value_text = format_meter_value(value);
    let description = SharedString::new(format!(
        "{label}: horizontal meter at {value_text}, {:.0}% of scale.",
        ratio * 100.0
    ));

    AudioAccessibilitySummary {
        control_type: "horizontal_meter",
        label,
        role: AriaRole::Progressbar,
        value_now: Some(value),
        value_min: None,
        value_max: None,
        value_text: Some(value_text),
        unit: None,
        normalized: Some(f64::from(ratio)),
        scale: None,
        selected: false,
        disabled: false,
        muted: false,
        peak_value: None,
        description,
    }
}

#[cfg(feature = "vello")]
mod vello_cache {
    use super::{MeterColors, db_to_position, meter_gradient_endpoints_and_alphas};
    use d3rs::vello2d::ChartScene;
    use d3rs::vello2d::kurbo::{Rect, RoundedRect, RoundedRectRadii, Shape};
    use d3rs::vello2d::peniko::{Brush, Color, Gradient};
    use gpui::Rgba;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Arc;

    pub(super) const GRADIENT_METER_SCENE_CACHE_CAPACITY: usize = 128;
    pub(super) const LEVEL_METER_SCENE_CACHE_CAPACITY: usize = 128;

    fn quantize_f32(value: f32, scale: f32) -> i32 {
        if value.is_nan() {
            return i32::MIN;
        }
        if value.is_infinite() {
            return if value.is_sign_positive() {
                i32::MAX
            } else {
                i32::MIN + 1
            };
        }
        (value * scale).round() as i32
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

    fn rgba_bits(color: Rgba) -> [u32; 4] {
        [
            canonical_f32_bits(color.r),
            canonical_f32_bits(color.g),
            canonical_f32_bits(color.b),
            canonical_f32_bits(color.a),
        ]
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(super) struct GradientMeterSceneCacheKey {
        width_q: i32,
        height_q: i32,
        bar_color: [u32; 4],
        vertical: bool,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(super) struct LevelMeterSceneCacheKey {
        width_q: i32,
        height_q: i32,
        bar_radius_q: i32,
        fill_ratio_q: i32,
        peak_pos_q: Option<i32>,
        is_clipping: bool,
        background: [u32; 4],
        green: [u32; 4],
        yellow: [u32; 4],
        red: [u32; 4],
        peak: [u32; 4],
    }

    thread_local! {
        pub(super) static GRADIENT_METER_SCENE_CACHE: RefCell<
            HashMap<GradientMeterSceneCacheKey, Arc<ChartScene>>,
        > = RefCell::new(HashMap::new());
        pub(super) static LEVEL_METER_SCENE_CACHE: RefCell<
            HashMap<LevelMeterSceneCacheKey, Arc<ChartScene>>,
        > = RefCell::new(HashMap::new());
    }

    pub(super) fn cached_gradient_meter_scene(
        width: f32,
        height: f32,
        bar_color: Rgba,
        vertical: bool,
    ) -> Arc<ChartScene> {
        let key = GradientMeterSceneCacheKey {
            width_q: quantize_f32(width, 4.0),
            height_q: quantize_f32(height, 4.0),
            bar_color: rgba_bits(bar_color),
            vertical,
        };
        GRADIENT_METER_SCENE_CACHE.with(|cache| {
            if let Some(scene) = cache.borrow().get(&key) {
                return Arc::clone(scene);
            }
            let mut scene = ChartScene::new();
            let color =
                |alpha| Color::new([bar_color.r, bar_color.g, bar_color.b, bar_color.a * alpha]);
            let (start, end, start_alpha, end_alpha) =
                meter_gradient_endpoints_and_alphas(width, height, vertical);
            scene.fill_rect(
                Rect::new(0.0, 0.0, f64::from(width), f64::from(height)),
                Brush::Gradient(
                    Gradient::new_linear(start, end)
                        .with_stops([(0.0, color(start_alpha)), (1.0, color(end_alpha))]),
                ),
            );
            let scene = Arc::new(scene);
            let mut cache = cache.borrow_mut();
            if cache.len() >= GRADIENT_METER_SCENE_CACHE_CAPACITY
                && let Some(evicted_key) = cache.keys().next().copied()
            {
                cache.remove(&evicted_key);
            }
            cache.insert(key, Arc::clone(&scene));
            scene
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn cached_level_meter_gradient_scene(
        meter_w_f: f32,
        meter_height_f: f32,
        bar_radius: f32,
        fill_ratio: f32,
        yellow_threshold: f32,
        red_threshold: f32,
        peak_db: Option<f64>,
        is_clipping: bool,
        colors: &MeterColors,
    ) -> Arc<ChartScene> {
        let peak_pos = peak_db.map(db_to_position);
        let key = LevelMeterSceneCacheKey {
            width_q: quantize_f32(meter_w_f, 4.0),
            height_q: quantize_f32(meter_height_f, 4.0),
            bar_radius_q: quantize_f32(bar_radius, 16.0),
            fill_ratio_q: quantize_f32(fill_ratio, 512.0),
            peak_pos_q: peak_pos.map(|pos| quantize_f32(pos, 512.0)),
            is_clipping,
            background: rgba_bits(colors.background),
            green: rgba_bits(colors.green),
            yellow: rgba_bits(colors.yellow),
            red: rgba_bits(colors.red),
            peak: rgba_bits(colors.peak),
        };
        LEVEL_METER_SCENE_CACHE.with(|cache| {
            if let Some(scene) = cache.borrow().get(&key) {
                return Arc::clone(scene);
            }
            let mut scene = ChartScene::new();
            let brush = |color: Rgba, alpha: f32| {
                Brush::Solid(Color::new([color.r, color.g, color.b, color.a * alpha]))
            };
            // Mirror the CPU path: rounded background plus bottom-rounded
            // lowest segment so backend output and design tokens agree.
            let radius = f64::from(bar_radius);
            scene.fill_rounded_rect(
                Rect::new(0.0, 0.0, f64::from(meter_w_f), f64::from(meter_height_f)),
                radius,
                brush(colors.background, 1.0),
            );
            let segments = [
                (0.0_f32, fill_ratio.min(yellow_threshold), colors.green),
                (
                    yellow_threshold,
                    (fill_ratio - yellow_threshold).min(red_threshold - yellow_threshold)
                        + yellow_threshold,
                    colors.yellow,
                ),
                (red_threshold, fill_ratio, colors.red),
            ];
            for (bottom, top, color) in segments {
                if top <= bottom {
                    continue;
                }
                let y0 = meter_height_f * (1.0 - top.clamp(0.0, 1.0));
                let y1 = meter_height_f * (1.0 - bottom.clamp(0.0, 1.0));
                let rect = Rect::new(0.0, f64::from(y0), f64::from(meter_w_f), f64::from(y1));
                // Only the segment touching the bar bottom rounds its lower
                // corners, matching the CPU `paint_segment(is_bottom)` path.
                let path = if bottom <= 0.0 && radius > 0.0 {
                    RoundedRect::from_rect(rect, RoundedRectRadii::new(0.0, 0.0, radius, radius))
                        .to_path(0.1)
                } else {
                    rect.to_path(0.1)
                };
                // A single GPU gradient replaces the twelve solid fill
                // strips previously used to approximate this fade.
                scene.fill_path(
                    path,
                    Brush::Gradient(
                        Gradient::new_linear((0.0, f64::from(y0)), (0.0, f64::from(y1)))
                            .with_stops([
                                (0.0, Color::new([color.r, color.g, color.b, color.a])),
                                (1.0, Color::new([color.r, color.g, color.b, color.a * 0.4])),
                            ]),
                    ),
                );
            }
            if let Some(peak_pos) = peak_pos {
                let y = meter_height_f * (1.0 - peak_pos);
                let color = if is_clipping { colors.red } else { colors.peak };
                scene.fill_rect(
                    Rect::new(
                        0.0,
                        f64::from((y - 1.0).max(0.0)),
                        f64::from(meter_w_f),
                        f64::from(y + 1.0),
                    ),
                    brush(color, 1.0),
                );
            }
            let scene = Arc::new(scene);
            let mut cache = cache.borrow_mut();
            if cache.len() >= LEVEL_METER_SCENE_CACHE_CAPACITY
                && let Some(evicted_key) = cache.keys().next().copied()
            {
                cache.remove(&evicted_key);
            }
            cache.insert(key, Arc::clone(&scene));
            scene
        })
    }
}

/// Single-element gradient fill for horizontal or vertical meter bars.
///
/// Paints the gradient directly instead of creating a child `div` per strip,
/// removing per-frame allocations for the gradient meter path.
struct GradientMeterFillElement {
    id: ElementId,
    source_location: &'static panic::Location<'static>,
    bar_color: Rgba,
    strips: usize,
    vertical: bool,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    renderer_2d: Renderer2D,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    vello_backend: VelloBackend,
    #[cfg(feature = "vello")]
    painter: d3rs::vello2d::VelloScenePainter,
}

#[cfg_attr(not(feature = "vello"), allow(dead_code))]
fn meter_gradient_endpoints_and_alphas(
    width: f32,
    height: f32,
    vertical: bool,
) -> ((f64, f64), (f64, f64), f32, f32) {
    if vertical {
        // Vertical meter: full alpha at top (y=0), 0.35 alpha at bottom (y=height).
        ((0.0, 0.0), (0.0, f64::from(height)), 1.0, 0.35)
    } else {
        // Horizontal meter: 0.35 alpha at left (x=0), full alpha at right (x=width),
        // matching the CPU strip loop `alpha = 0.35 + 0.65 * t`.
        ((0.0, 0.0), (f64::from(width), 0.0), 0.35, 1.0)
    }
}

impl IntoElement for GradientMeterFillElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for GradientMeterFillElement {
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
                size: Size {
                    width: relative(1.0).into(),
                    height: relative(1.0).into(),
                },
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
        #[cfg(not(feature = "vello"))]
        let _ = id;

        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();

        #[cfg(feature = "vello")]
        if self.renderer_2d == Renderer2D::Vello {
            let scene = vello_cache::cached_gradient_meter_scene(
                width,
                height,
                self.bar_color,
                self.vertical,
            );
            self.painter.set_backend(self.vello_backend);
            self.painter
                .paint_retained(id, scene.as_ref(), bounds, window);
            return;
        }

        let strips = self.strips.max(1);
        if self.vertical {
            let strip_height = height / strips as f32;
            for index in 0..strips {
                let t = (index as f32 + 0.5) / strips as f32;
                let alpha = 1.0 - 0.65 * t;
                let strip_color = Rgba {
                    r: self.bar_color.r,
                    g: self.bar_color.g,
                    b: self.bar_color.b,
                    a: self.bar_color.a * alpha,
                };
                let y = bounds.origin.y + px(strip_height * index as f32);
                window.paint_quad(PaintQuad {
                    bounds: Bounds {
                        origin: point(bounds.origin.x, y),
                        size: size(px(width), px(strip_height)),
                    },
                    corner_radii: Corners::default(),
                    background: strip_color.into(),
                    border_widths: Edges::default(),
                    border_color: Hsla::transparent_black(),
                    border_style: Default::default(),
                });
            }
            return;
        }
        let strip_width = width / strips as f32;
        for index in 0..strips {
            let t = (index as f32 + 0.5) / strips as f32;
            let alpha = 0.35 + 0.65 * t;
            let strip_color = Rgba {
                r: self.bar_color.r,
                g: self.bar_color.g,
                b: self.bar_color.b,
                a: self.bar_color.a * alpha,
            };
            let x = bounds.origin.x + px(strip_width * index as f32);
            window.paint_quad(PaintQuad {
                bounds: Bounds {
                    origin: point(x, bounds.origin.y),
                    size: size(px(strip_width), px(height)),
                },
                corner_radii: Corners::default(),
                background: strip_color.into(),
                border_widths: Edges::default(),
                border_color: Hsla::transparent_black(),
                border_style: Default::default(),
            });
        }
    }
}

/// Render a horizontal meter bar with explicit fill ratio, color, and value text.
pub fn render_horizontal_meter_bar_with(
    label: impl Into<SharedString>,
    ratio: f32,
    bar_color: Rgba,
    value_text: impl Into<SharedString>,
    theme: HorizontalMeterTheme,
) -> impl IntoElement {
    render_horizontal_meter_bar_with_renderer(
        label,
        ratio,
        bar_color,
        value_text,
        theme,
        Renderer2D::default(),
        VelloBackend::default(),
    )
}

/// Renderer-aware horizontal meter variant. The original function remains
/// source-compatible and selects the default Vello renderer.
#[track_caller]
pub fn render_horizontal_meter_bar_with_renderer(
    label: impl Into<SharedString>,
    ratio: f32,
    bar_color: Rgba,
    value_text: impl Into<SharedString>,
    theme: HorizontalMeterTheme,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))] renderer_2d: Renderer2D,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))] vello_backend: VelloBackend,
) -> impl IntoElement {
    let label: SharedString = label.into();
    let source_location = panic::Location::caller();
    let gradient_id = ElementId::NamedChild(
        std::sync::Arc::new(ElementId::CodeLocation(*source_location)),
        label.clone(),
    );
    let ratio = ratio.clamp(0.0, 1.0);
    let fill: Div = if theme.use_gradient {
        div()
            .h_full()
            .w(relative(ratio))
            .flex()
            .child(GradientMeterFillElement {
                id: gradient_id,
                source_location,
                bar_color,
                strips: 10,
                vertical: false,
                renderer_2d,
                vello_backend,
                #[cfg(feature = "vello")]
                painter: d3rs::vello2d::VelloScenePainter::new().backend(vello_backend),
            })
    } else {
        div().h_full().w(relative(ratio)).bg(bar_color)
    };

    div()
        .flex()
        .items_center()
        .gap(theme.gap)
        .child(
            div()
                .w(px(theme.label_width))
                .text_size(theme.text_size)
                .text_color(theme.color_text)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .h(px(theme.bar_height))
                .rounded(px(theme.border_radius))
                .border(px(theme.border_width))
                .border_color(theme.color_border)
                .bg(theme.color_background)
                .overflow_hidden()
                .child(fill),
        )
        .child(
            div()
                .w(px(theme.value_width))
                .text_size(theme.text_size)
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.color_text)
                .text_align(TextAlign::Right)
                .child(value_text.into()),
        )
}

/// dB values labeled beside a vertical level meter, highest first.
///
/// Spacing follows [`db_to_position`], so marks sit on the same segmented
/// scale as the bar fill. `-12` is omitted: at typical bar heights it would
/// collide with the `-6` label, the same overlap the spectrum axis had with
/// `+3` over `0`.
pub const LEVEL_METER_DB_TICKS: [f64; 5] = [0.0, -6.0, -20.0, -40.0, -60.0];

/// Render a vertical dB tick column aligned with a `LevelMeterElement` bar.
///
/// The column stretches to its parent's height, so place it in a fixed-height
/// row next to the bar. Mirrors [`crate::ticks::render_tick_row`] for horizontal meters.
pub fn render_level_meter_ticks(tick_color: Rgba, text_color: Rgba) -> impl IntoElement {
    div()
        .w(px(30.0))
        .h_full()
        .relative()
        .children(LEVEL_METER_DB_TICKS.iter().map(move |db| {
            let top = relative(1.0 - db_to_position(*db));
            div()
                .absolute()
                .top(top)
                .right_0()
                .w(px(6.0))
                .h(px(1.0))
                .bg(tick_color)
        }))
        .children(LEVEL_METER_DB_TICKS.iter().map(move |db| {
            let top = relative(1.0 - db_to_position(*db));
            div()
                .absolute()
                .top(top)
                .right(px(8.0))
                .text_xs()
                .text_color(text_color)
                .child(div().mt(px(-5.0)).child(format!("{db:.0}")))
        }))
}

/// GPU-accelerated vertical level meter element.
pub struct LevelMeterElement {
    id: ElementId,
    source_location: &'static panic::Location<'static>,
    level_db: f64,
    peak_db: Option<f64>,
    channel_name: SharedString,
    is_clipping: bool,
    bar_width: Pixels,
    colors: MeterColors,
    renderer_2d: Renderer2D,
    vello_backend: VelloBackend,
    /// Optional platform design tokens. When set, the meter corner radius and
    /// gradient mode come from the tokens instead of [`MeterColors`].
    design_tokens: Option<AudioDesignTokens>,
    #[cfg(feature = "vello")]
    painter: d3rs::vello2d::VelloScenePainter,
}

impl LevelMeterElement {
    #[track_caller]
    pub fn new(level_db: f64, channel_name: impl Into<SharedString>) -> Self {
        let channel_name = channel_name.into();
        let source_location = panic::Location::caller();
        Self {
            id: ElementId::NamedChild(
                std::sync::Arc::new(ElementId::CodeLocation(*source_location)),
                channel_name.clone(),
            ),
            source_location,
            level_db,
            peak_db: None,
            channel_name,
            is_clipping: level_db > -0.1,
            bar_width: px(16.0),
            colors: MeterColors::default(),
            renderer_2d: Renderer2D::default(),
            vello_backend: VelloBackend::default(),
            design_tokens: None,
            #[cfg(feature = "vello")]
            painter: d3rs::vello2d::VelloScenePainter::new(),
        }
    }

    /// Set platform design tokens for meter geometry. Explicit tokens take
    /// precedence over the corner radius and gradient mode in [`MeterColors`].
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

    fn effective_corner_radius(&self) -> f32 {
        self.design_tokens
            .as_ref()
            .map_or(self.colors.corner_radius, |tokens| {
                tokens.meter_corner_radius
            })
    }

    fn effective_use_gradient(&self) -> bool {
        self.design_tokens
            .as_ref()
            .map_or(self.colors.use_gradient, |tokens| tokens.meter_use_gradient)
    }

    /// Solid-color meters paint directly with native GPUI quads (at most 5
    /// quads per channel) to avoid launching an offscreen Vello pass per
    /// meter; Vello is reserved for gradient fills where it replaces the
    /// multi-strip fade with a single GPU linear gradient.
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    fn uses_vello_path(&self) -> bool {
        cfg!(feature = "vello")
            && self.renderer_2d == Renderer2D::Vello
            && self.effective_use_gradient()
    }

    pub fn peak(mut self, peak_db: f64) -> Self {
        self.peak_db = Some(peak_db);
        self
    }

    /// Override the stable default ID when rendering repeated channel labels
    /// from one call site.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    pub fn width(mut self, width: Pixels) -> Self {
        self.bar_width = width;
        self
    }

    pub fn colors(mut self, colors: MeterColors) -> Self {
        self.colors = colors;
        self
    }

    /// Select the high-level 2D renderer.
    pub fn renderer_2d(mut self, renderer: Renderer2D) -> Self {
        self.renderer_2d = renderer;
        self
    }

    /// Select the Vello WGPU/CPU backend.
    pub fn vello_backend(mut self, backend: VelloBackend) -> Self {
        self.vello_backend = backend;
        #[cfg(feature = "vello")]
        self.painter.set_backend(backend);
        self
    }

    fn fill_ratio(&self) -> f32 {
        db_to_position(self.level_db)
    }

    fn yellow_threshold(&self) -> f32 {
        db_to_position(-6.0)
    }

    fn red_threshold(&self) -> f32 {
        db_to_position(-1.0)
    }

    /// Return non-rendering accessibility metadata for this channel meter.
    pub fn accessibility_summary(&self) -> AudioAccessibilitySummary {
        let value_text = SharedString::new(format!("{:.1} dB", self.level_db));
        let clipping = if self.is_clipping { " Clipping." } else { "" };
        let peak = self
            .peak_db
            .map_or_default(|peak| format!(" Peak {peak:.1} dB."));
        let description = SharedString::new(format!(
            "{}: level meter at {value_text}.{peak}{clipping}",
            self.channel_name
        ));

        AudioAccessibilitySummary {
            control_type: "level_meter",
            label: self.channel_name.clone(),
            role: AriaRole::Progressbar,
            value_now: Some(self.level_db),
            value_min: Some(-60.0),
            value_max: Some(0.0),
            value_text: Some(value_text),
            unit: Some("dB".into()),
            normalized: Some(f64::from(self.fill_ratio())),
            scale: None,
            selected: false,
            disabled: false,
            muted: false,
            peak_value: self.peak_db,
            description,
        }
    }
}

impl IntoElement for LevelMeterElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for LevelMeterElement {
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
                size: size(self.bar_width.into(), relative(1.0).into()),
                min_size: size(self.bar_width.into(), px(60.0).into()),
                flex_grow: 1.0,
                flex_shrink: 0.0,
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
        #[cfg(not(feature = "vello"))]
        let _ = id;

        let fill_ratio = self.fill_ratio();
        let yellow_threshold = self.yellow_threshold();
        let red_threshold = self.red_threshold();
        let text_height = px(16.0);
        let meter_bounds = Bounds {
            origin: bounds.origin,
            size: size(bounds.size.width, bounds.size.height - text_height),
        };

        let meter_w_f: f32 = meter_bounds.size.width.into();
        let meter_height_f: f32 = meter_bounds.size.height.into();
        let meter_origin_y_f: f32 = meter_bounds.origin.y.into();
        let bar_radius = self
            .effective_corner_radius()
            .clamp(0.0, (meter_w_f / 2.0).min(8.0));
        let corner_radii = Corners::all(px(bar_radius));

        #[cfg(feature = "vello")]
        if self.uses_vello_path() {
            let scene = vello_cache::cached_level_meter_gradient_scene(
                meter_w_f,
                meter_height_f,
                bar_radius,
                fill_ratio,
                yellow_threshold,
                red_threshold,
                self.peak_db,
                self.is_clipping,
                &self.colors,
            );
            self.painter.set_backend(self.vello_backend);
            self.painter
                .paint_retained(id, scene.as_ref(), meter_bounds, window);
            return;
        }

        window.paint_quad(PaintQuad {
            bounds: meter_bounds,
            corner_radii,
            background: self.colors.background.into(),
            border_widths: Edges::default(),
            border_color: Hsla::transparent_black(),
            border_style: Default::default(),
        });

        let green_height = fill_ratio.min(yellow_threshold);
        let yellow_height = if fill_ratio > yellow_threshold {
            (fill_ratio - yellow_threshold).min(red_threshold - yellow_threshold)
        } else {
            0.0
        };
        let red_height = if fill_ratio > red_threshold {
            fill_ratio - red_threshold
        } else {
            0.0
        };

        let use_gradient = self.effective_use_gradient();
        let mut paint_segment = |y_top: f32, y_bottom: f32, color: Rgba, is_bottom: bool| {
            if y_bottom - y_top < 0.5 {
                return;
            }
            let seg_corner = if is_bottom {
                Corners {
                    top_left: px(0.0),
                    top_right: px(0.0),
                    bottom_left: px(bar_radius),
                    bottom_right: px(bar_radius),
                }
            } else {
                Corners::default()
            };

            if use_gradient {
                let strips = 12usize;
                let total_h = (y_bottom - y_top).max(0.0);
                for i in 0..strips {
                    let t0 = i as f32 / strips as f32;
                    let t1 = (i + 1) as f32 / strips as f32;
                    let strip_top = y_top + total_h * t0;
                    let strip_bot = y_top + total_h * t1;
                    let mid = f32::midpoint(strip_top, strip_bot);
                    let local_pos = if meter_height_f > 0.0 {
                        ((meter_origin_y_f + meter_height_f - mid) / meter_height_f).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let alpha = 0.4 + 0.6 * local_pos;
                    let stripe_color = Rgba {
                        r: color.r,
                        g: color.g,
                        b: color.b,
                        a: color.a * alpha,
                    };
                    window.paint_quad(PaintQuad {
                        bounds: Bounds {
                            origin: point(meter_bounds.origin.x, px(strip_top)),
                            size: size(meter_bounds.size.width, px(strip_bot - strip_top)),
                        },
                        corner_radii: if is_bottom && i == strips - 1 {
                            seg_corner
                        } else {
                            Corners::default()
                        },
                        background: stripe_color.into(),
                        border_widths: Edges::default(),
                        border_color: Hsla::transparent_black(),
                        border_style: Default::default(),
                    });
                }
            } else {
                window.paint_quad(PaintQuad {
                    bounds: Bounds {
                        origin: point(meter_bounds.origin.x, px(y_top)),
                        size: size(meter_bounds.size.width, px(y_bottom - y_top)),
                    },
                    corner_radii: seg_corner,
                    background: color.into(),
                    border_widths: Edges::default(),
                    border_color: Hsla::transparent_black(),
                    border_style: Default::default(),
                });
            }
        };

        let bar_bottom_y = meter_origin_y_f + meter_height_f;
        if green_height > 0.001 {
            let segment_height = meter_height_f * green_height;
            paint_segment(
                bar_bottom_y - segment_height,
                bar_bottom_y,
                self.colors.green,
                true,
            );
        }
        if yellow_height > 0.001 {
            let segment_height = meter_height_f * yellow_height;
            let segment_bottom = meter_height_f * yellow_threshold;
            let y_top = bar_bottom_y - segment_bottom - segment_height;
            paint_segment(y_top, y_top + segment_height, self.colors.yellow, false);
        }
        if red_height > 0.001 {
            let segment_height = meter_height_f * red_height;
            let segment_bottom = meter_height_f * red_threshold;
            let y_top = bar_bottom_y - segment_bottom - segment_height;
            paint_segment(y_top, y_top + segment_height, self.colors.red, false);
        }

        if let Some(peak_db) = self.peak_db {
            let peak_pos = db_to_position(peak_db);
            let peak_thickness = 2.0_f32;
            let peak_center_y = meter_origin_y_f + meter_height_f * (1.0 - peak_pos);
            let peak_color = if self.is_clipping {
                self.colors.red
            } else {
                self.colors.peak
            };

            window.paint_quad(PaintQuad {
                bounds: Bounds {
                    origin: point(
                        meter_bounds.origin.x,
                        px((peak_center_y - peak_thickness / 2.0).max(meter_origin_y_f)),
                    ),
                    size: size(meter_bounds.size.width, px(peak_thickness)),
                },
                corner_radii: Corners::default(),
                background: peak_color.into(),
                border_widths: Edges::default(),
                border_color: Hsla::transparent_black(),
                border_style: Default::default(),
            });
        }
    }
}

fn rgba(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 24) & 0xff) as f32 / 255.0,
        g: ((hex >> 16) & 0xff) as f32 / 255.0,
        b: ((hex >> 8) & 0xff) as f32 / 255.0,
        a: (hex & 0xff) as f32 / 255.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render_tick_row;

    #[::core::prelude::v1::test]
    fn horizontal_meter_theme_uses_threshold_colors() {
        let theme = HorizontalMeterTheme::default();
        assert_eq!(theme.color_for_ratio(0.25), theme.color_normal);
        assert_eq!(theme.color_for_ratio(0.80), theme.color_warning);
        assert_eq!(theme.color_for_ratio(0.95), theme.color_critical);
    }

    #[::core::prelude::v1::test]
    fn horizontal_meter_bar_helper_is_constructible() {
        let theme = HorizontalMeterTheme::default();
        let config = TickConfig::lufs();
        let _bar = render_horizontal_meter_bar("L", -18.0, &config, theme.clone());
        let _custom = render_horizontal_meter_bar_with("W", 0.72, theme.color_info, "72%", theme);
    }

    #[::core::prelude::v1::test]
    fn horizontal_meter_accessibility_summary_reports_ratio() {
        let config = TickConfig::percentage();
        let summary = horizontal_meter_accessibility_summary("Wet", 50.0, &config);

        assert_eq!(summary.control_type, "horizontal_meter");
        assert_eq!(summary.label, "Wet");
        assert_eq!(summary.role, AriaRole::Progressbar);
        assert_eq!(summary.value_now, Some(50.0));
        assert_eq!(summary.value_text, Some("50.0".into()));
        assert!(summary.normalized.unwrap() > 0.0);
        assert!(summary.description.contains("horizontal meter"));
    }

    #[::core::prelude::v1::test]
    fn format_meter_value_caches_strings() {
        let a = format_meter_value(-18.0);
        let b = format_meter_value(-18.0);
        assert_eq!(a, b);

        let c = format_meter_value(-18.1);
        assert_ne!(a, c);
        assert_eq!(c, "-18.1");
    }

    // AQ-001/AQ-004 regression pins: the label cache key must uniquely
    // determine the `{:.1}` label. The old bucket key `(value * 10.0).round()`
    // shared one key across values whose correct labels differ.

    #[::core::prelude::v1::test]
    fn format_meter_value_cache_key_distinguishes_decimal_ties() {
        // Control: the first reading formats correctly (cache miss).
        let first = format_meter_value(-30.04);
        assert_eq!(first, "-30.0");

        // Regression: -29.95 shares the old cache key (-300) with -30.04 but
        // its correct label is "-29.9", not the cached "-30.0".
        let second = format_meter_value(-29.95);
        assert_eq!(second, "-29.9");
    }

    #[::core::prelude::v1::test]
    fn format_meter_value_cache_key_distinguishes_zero_band_signs() {
        // Control: -0.04 formats correctly (cache miss under the old key 0).
        let neg = format_meter_value(-0.04);
        assert_eq!(neg, "-0.0");

        // Regression: +0.04 also keyed 0 under the old bucket; its correct
        // label is "0.0", not the cached "-0.0".
        let pos = format_meter_value(0.04);
        assert_eq!(pos, "0.0");
    }

    #[::core::prelude::v1::test]
    fn format_meter_value_keeps_non_finite_values_out_of_the_finite_cache() {
        assert_eq!(format_meter_value(f64::NAN), "NaN");
        assert_eq!(format_meter_value(0.0), "0.0");
        assert_eq!(format_meter_value(f64::INFINITY), "inf");
        assert_eq!(format_meter_value(f64::NEG_INFINITY), "-inf");
    }

    #[::core::prelude::v1::test]
    fn meter_value_label_cache_is_bounded() {
        for value in 0..=(METER_VALUE_LABEL_CACHE_CAPACITY as i64 + 1) {
            format_meter_value(value as f64);
        }
        METER_VALUE_LABEL_CACHE.with(|cache| {
            assert!(cache.borrow().len() <= METER_VALUE_LABEL_CACHE_CAPACITY);
        });
    }

    #[::core::prelude::v1::test]
    fn format_meter_value_reuses_single_cache_entry_across_sub_tenth_jitter() {
        METER_VALUE_LABEL_CACHE.with(|cache| cache.borrow_mut().clear());
        let a = format_meter_value(-12.3418);
        let b = format_meter_value(-12.3392);
        let c = format_meter_value(-12.3001);
        assert_eq!(a, "-12.3");
        assert_eq!(b, "-12.3");
        assert_eq!(c, "-12.3");
        METER_VALUE_LABEL_CACHE.with(|cache| {
            assert_eq!(cache.borrow().len(), 1);
        });
    }

    #[::core::prelude::v1::test]
    fn gradient_meter_bar_is_constructible() {
        let theme = HorizontalMeterTheme {
            use_gradient: true,
            ..Default::default()
        };
        let _custom = render_horizontal_meter_bar_with("G", 0.5, theme.color_info, "50%", theme);
    }

    #[::core::prelude::v1::test]
    fn db_to_position_covers_all_regions() {
        assert_eq!(db_to_position(-80.0), 0.0);
        assert_eq!(db_to_position(-60.0), 0.0);
        assert!((db_to_position(-45.0) - 0.165).abs() < 0.01);
        assert!((db_to_position(-30.0) - 0.33).abs() < 0.01);
        assert!((db_to_position(-20.0) - 0.495).abs() < 0.01);
        assert!((db_to_position(-10.0) - 0.66).abs() < 0.01);
        assert!((db_to_position(-5.0) - 0.83).abs() < 0.01);
        assert_eq!(db_to_position(0.0), 1.0);
        assert_eq!(db_to_position(6.0), 1.0);
    }

    #[::core::prelude::v1::test]
    fn db_to_position_handles_non_finite_input() {
        assert_eq!(db_to_position(f64::NAN), 0.0);
        assert_eq!(db_to_position(f64::NEG_INFINITY), 0.0);
        assert_eq!(db_to_position(f64::INFINITY), 1.0);
    }

    #[::core::prelude::v1::test]
    fn meter_colors_default_is_constructible() {
        let colors = MeterColors::default();
        assert!(colors.corner_radius >= 0.0);
        assert!(!colors.use_gradient);
    }

    #[::core::prelude::v1::test]
    fn horizontal_meter_theme_defaults_are_sensible() {
        let theme = HorizontalMeterTheme::default();
        assert!(theme.warning_threshold < theme.critical_threshold);
        assert!(theme.bar_height > 0.0);
        assert!(theme.label_width > 0.0);
        assert!(theme.value_width > 0.0);
    }

    fn meter_from_one_call_site(channel_name: &str) -> LevelMeterElement {
        LevelMeterElement::new(-12.0, channel_name)
    }

    #[::core::prelude::v1::test]
    fn meter_default_ids_are_stable_and_channel_scoped() {
        assert_eq!(
            meter_from_one_call_site("L").id,
            meter_from_one_call_site("L").id
        );
        assert_ne!(
            meter_from_one_call_site("L").id,
            meter_from_one_call_site("R").id
        );
        assert_eq!(
            LevelMeterElement::new(-12.0, "L").id("explicit-meter").id,
            ElementId::from("explicit-meter")
        );
    }

    #[::core::prelude::v1::test]
    fn level_meter_element_builder_chains() {
        let colors = MeterColors::default();
        let meter = LevelMeterElement::new(-6.0, "L")
            .peak(-1.0)
            .width(px(24.0))
            .colors(colors.clone());
        assert!(meter.fill_ratio() > 0.0 && meter.fill_ratio() <= 1.0);
        assert!(meter.yellow_threshold() < meter.red_threshold());

        let clipping = LevelMeterElement::new(0.0, "R");
        assert!(clipping.is_clipping);

        let quiet = LevelMeterElement::new(-12.0, "R");
        assert!(!quiet.is_clipping);
    }

    #[::core::prelude::v1::test]
    fn level_meter_accessibility_summary_includes_peak_and_clipping() {
        let summary = LevelMeterElement::new(0.0, "Master")
            .peak(-0.5)
            .accessibility_summary();

        assert_eq!(summary.control_type, "level_meter");
        assert_eq!(summary.label, "Master");
        assert_eq!(summary.role, AriaRole::Progressbar);
        assert_eq!(summary.value_now, Some(0.0));
        assert_eq!(summary.value_min, Some(-60.0));
        assert_eq!(summary.value_max, Some(0.0));
        assert_eq!(summary.value_text, Some("0.0 dB".into()));
        assert_eq!(summary.peak_value, Some(-0.5));
        assert!(summary.description.contains("Peak -0.5 dB"));
        assert!(summary.description.contains("Clipping"));
    }

    #[::core::prelude::v1::test]
    fn render_horizontal_meter_bar_with_clamps_ratio() {
        let theme = HorizontalMeterTheme::default();
        let _below =
            render_horizontal_meter_bar_with("B", -0.5, theme.color_normal, "-50%", theme.clone());
        let _above =
            render_horizontal_meter_bar_with("A", 1.5, theme.color_critical, "150%", theme);
    }

    #[::core::prelude::v1::test]
    fn tick_configs_render_tick_row_constructible() {
        for config in [
            TickConfig::lufs(),
            TickConfig::true_peak(),
            TickConfig::percentage(),
        ] {
            let _row = render_tick_row(&config, 32.0, 50.0);
        }
    }

    #[::core::prelude::v1::test]
    fn rgba_helper_unpacks_components() {
        let c = rgba(0x12345678);
        assert!((c.r - 0x12 as f32 / 255.0).abs() < 1e-6);
        assert!((c.g - 0x34 as f32 / 255.0).abs() < 1e-6);
        assert!((c.b - 0x56 as f32 / 255.0).abs() < 1e-6);
        assert!((c.a - 0x78 as f32 / 255.0).abs() < 1e-6);
    }

    #[::core::prelude::v1::test]
    fn meter_colors_and_theme_can_be_customized() {
        let colors = MeterColors {
            background: rgba(0x000000ff),
            green: rgba(0x00ff00ff),
            yellow: rgba(0xffff00ff),
            red: rgba(0xff0000ff),
            peak: rgba(0xffffffff),
            text: rgba(0xccccccff),
            corner_radius: 4.0,
            use_gradient: true,
        };
        let _meter = LevelMeterElement::new(-10.0, "L").colors(colors);

        let theme = HorizontalMeterTheme {
            color_normal: rgba(0x4caf50ff),
            color_warning: rgba(0xffc107ff),
            color_critical: rgba(0xf44336ff),
            color_info: rgba(0x38bdf8ff),
            color_background: rgba(0x1f1f1fff),
            color_border: rgba(0x3f3f46ff),
            color_text: rgba(0xd0d0d0ff),
            bar_height: 20.0,
            border_radius: 2.0,
            border_width: 1.0,
            label_width: 32.0,
            value_width: 50.0,
            warning_threshold: 0.75,
            critical_threshold: 0.90,
            use_gradient: false,
            text_size: gpui::rems(0.75),
            gap: gpui::px(4.0),
        };
        assert_eq!(theme.color_for_ratio(0.5), theme.color_normal);
        assert_eq!(theme.color_for_ratio(0.8), theme.color_warning);
        assert_eq!(theme.color_for_ratio(0.95), theme.color_critical);
    }

    #[::core::prelude::v1::test]
    fn gradient_meter_fill_endpoints_respect_orientation() {
        let (h_start, h_end, h_a0, h_a1) =
            super::meter_gradient_endpoints_and_alphas(200.0, 20.0, false);
        assert_eq!(h_start, (0.0, 0.0));
        assert_eq!(h_end, (200.0, 0.0));
        assert!((h_a0 - 0.35).abs() < 1e-6);
        assert!((h_a1 - 1.0).abs() < 1e-6);

        let (v_start, v_end, v_a0, v_a1) =
            super::meter_gradient_endpoints_and_alphas(20.0, 200.0, true);
        assert_eq!(v_start, (0.0, 0.0));
        assert_eq!(v_end, (0.0, 200.0));
        assert!((v_a0 - 1.0).abs() < 1e-6);
        assert!((v_a1 - 0.35).abs() < 1e-6);
    }

    #[::core::prelude::v1::test]
    fn solid_level_meter_defaults_to_native_gpui_quads_and_gradient_uses_vello() {
        let solid = LevelMeterElement::new(-12.0, "L");
        assert!(!solid.effective_use_gradient());
        assert!(!solid.uses_vello_path());

        let gradient = LevelMeterElement::new(-12.0, "R").colors(MeterColors {
            use_gradient: true,
            ..Default::default()
        });
        assert!(gradient.effective_use_gradient());
        assert_eq!(gradient.uses_vello_path(), cfg!(feature = "vello"));

        let gradient_legacy = LevelMeterElement::new(-12.0, "C")
            .colors(MeterColors {
                use_gradient: true,
                ..Default::default()
            })
            .renderer_2d(Renderer2D::Legacy);
        assert!(!gradient_legacy.uses_vello_path());
    }

    #[cfg(feature = "vello")]
    #[::core::prelude::v1::test]
    fn gradient_meter_and_level_meter_scenes_cache_revisions_and_stay_bounded() {
        use super::vello_cache::{
            GRADIENT_METER_SCENE_CACHE, GRADIENT_METER_SCENE_CACHE_CAPACITY,
            LEVEL_METER_SCENE_CACHE, LEVEL_METER_SCENE_CACHE_CAPACITY, cached_gradient_meter_scene,
            cached_level_meter_gradient_scene,
        };
        use std::sync::Arc;

        let color = rgba(0x38bdf8ff);
        let grad_a = cached_gradient_meter_scene(120.0, 16.0, color, false);
        let grad_b = cached_gradient_meter_scene(120.0, 16.0, color, false);
        assert!(Arc::ptr_eq(&grad_a, &grad_b));
        assert_eq!(grad_a.revision(), grad_b.revision());
        let grad_c = cached_gradient_meter_scene(140.0, 16.0, color, false);
        assert!(!Arc::ptr_eq(&grad_a, &grad_c));
        assert_ne!(grad_a.revision(), grad_c.revision());

        for step in 0..=(GRADIENT_METER_SCENE_CACHE_CAPACITY + 8) {
            let _ = cached_gradient_meter_scene(10.0 + step as f32, 16.0, color, false);
        }
        GRADIENT_METER_SCENE_CACHE.with(|cache| {
            assert!(cache.borrow().len() <= GRADIENT_METER_SCENE_CACHE_CAPACITY);
        });

        let colors = MeterColors {
            use_gradient: true,
            ..Default::default()
        };
        let yellow = db_to_position(-6.0);
        let red = db_to_position(-1.0);
        let lvl_a = cached_level_meter_gradient_scene(
            16.0,
            180.0,
            2.0,
            0.7,
            yellow,
            red,
            Some(-3.0),
            false,
            &colors,
        );
        let lvl_b = cached_level_meter_gradient_scene(
            16.0,
            180.0,
            2.0,
            0.7,
            yellow,
            red,
            Some(-3.0),
            false,
            &colors,
        );
        assert!(Arc::ptr_eq(&lvl_a, &lvl_b));
        assert_eq!(lvl_a.revision(), lvl_b.revision());

        let lvl_c = cached_level_meter_gradient_scene(
            16.0,
            180.0,
            2.0,
            0.85,
            yellow,
            red,
            Some(-3.0),
            false,
            &colors,
        );
        assert!(!Arc::ptr_eq(&lvl_a, &lvl_c));
        assert_ne!(lvl_a.revision(), lvl_c.revision());

        for step in 0..=(LEVEL_METER_SCENE_CACHE_CAPACITY + 8) {
            let ratio = step as f32 / (LEVEL_METER_SCENE_CACHE_CAPACITY as f32 + 16.0);
            let _ = cached_level_meter_gradient_scene(
                16.0, 180.0, 2.0, ratio, yellow, red, None, false, &colors,
            );
        }
        LEVEL_METER_SCENE_CACHE.with(|cache| {
            assert!(cache.borrow().len() <= LEVEL_METER_SCENE_CACHE_CAPACITY);
        });
    }
}
