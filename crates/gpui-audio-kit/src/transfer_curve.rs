//! Dynamics transfer curve element and math helpers for compressor/limiter UIs.

use crate::ComponentTheme;
use gpui::prelude::*;
use gpui::*;

/// Visual palette for [`TransferCurveElement`].
#[derive(Debug, Clone, PartialEq, ComponentTheme)]
pub struct TransferCurveTheme {
    /// Active transfer curve stroke and area fill tint.
    #[theme(default = 0x007accff, from = accent)]
    pub accent: Rgba,
    /// Threshold guide line color.
    #[theme(default = 0xf87171ff, from = error)]
    pub compressed_color: Rgba,
    /// Live operating point indicator and crosshair color.
    #[theme(default = 0xf59e0bff, from = warning)]
    pub operating_point_color: Rgba,
    /// Chart background color.
    #[theme(default = 0x1e1e1eff, from = background)]
    pub background: Rgba,
    /// Border and grid line color.
    #[theme(default = 0x3a3a3aff, from = border)]
    pub grid_color: Rgba,
    /// Unity reference line and axis label color.
    #[theme(default = 0x9c9c9cff, from = text_muted)]
    pub text_color: Rgba,
}

impl TransferCurveTheme {
    /// Construct a transfer curve palette from explicit semantic colors.
    #[must_use]
    pub fn from_semantic_colors(
        accent: Rgba,
        compressed_color: Rgba,
        operating_point_color: Rgba,
        background: Rgba,
        grid_color: Rgba,
        text_color: Rgba,
    ) -> Self {
        Self {
            accent,
            compressed_color,
            operating_point_color,
            background,
            grid_color,
            text_color,
        }
    }
}

/// Return the first and last `(x, y)` coordinates of a sampled curve, if non-empty.
#[must_use]
pub fn curve_endpoints(curve_points: &[(f32, f32)]) -> Option<((f32, f32), (f32, f32))> {
    Some((*curve_points.first()?, *curve_points.last()?))
}

/// Compute the output level (dB) for a given input level (dB) along a
/// compressor or limiter transfer curve.
#[must_use]
pub fn compute_transfer_db(
    input_db: f64,
    threshold_db: f64,
    ratio: f64,
    knee_db: f64,
    is_limiter: bool,
) -> f64 {
    if !input_db.is_finite() || !threshold_db.is_finite() {
        return input_db;
    }
    let effective_knee = if knee_db.is_finite() { knee_db } else { 0.0 };
    let effective_ratio = if ratio.is_nan() || ratio <= 0.0 {
        1.0
    } else {
        ratio
    };

    if is_limiter && effective_knee <= 0.0 {
        input_db.min(threshold_db)
    } else if effective_knee <= 0.0 {
        if input_db <= threshold_db {
            input_db
        } else {
            threshold_db + (input_db - threshold_db) / effective_ratio
        }
    } else if input_db < threshold_db - effective_knee / 2.0 {
        input_db
    } else if input_db > threshold_db + effective_knee / 2.0 {
        threshold_db + (input_db - threshold_db) / effective_ratio
    } else {
        let knee_input = input_db - (threshold_db - effective_knee / 2.0);
        let knee_ratio = knee_input / effective_knee;
        input_db + (knee_ratio * knee_ratio / 2.0) * (1.0 / effective_ratio - 1.0) * effective_knee
    }
}

/// Custom element that paints a smooth dynamics transfer curve using `PathBuilder`.
///
/// Features:
/// - Smooth curve (64 sample points, no staircase)
/// - Filled area under curve with low opacity
/// - Grid lines with dB scale (`-48`, `-36`, `-24`, `-12` dB)
/// - Unity gain reference line (diagonal)
/// - Threshold guide line and optional live operating point dot
#[derive(Debug, Clone)]
pub struct TransferCurveElement {
    pub width: f32,
    pub height: f32,
    pub threshold_db: f64,
    pub ratio: f64,
    pub knee_db: f64,
    pub is_limiter: bool,
    pub input_level_db: Option<f64>,
    pub accent: Rgba,
    pub compressed_color: Rgba,
    pub operating_point_color: Rgba,
    pub bg: Rgba,
    pub grid_color: Rgba,
    pub text_color: Rgba,
}

impl TransferCurveElement {
    /// Create a transfer curve element with default dimensions (`200x140`) and
    /// default [`TransferCurveTheme`] colors.
    #[must_use]
    pub fn new(threshold_db: f64, ratio: f64) -> Self {
        let theme = TransferCurveTheme::default();
        Self {
            width: 200.0,
            height: 140.0,
            threshold_db,
            ratio,
            knee_db: 0.0,
            is_limiter: false,
            input_level_db: None,
            accent: theme.accent,
            compressed_color: theme.compressed_color,
            operating_point_color: theme.operating_point_color,
            bg: theme.background,
            grid_color: theme.grid_color,
            text_color: theme.text_color,
        }
    }

    /// Set explicit width and height in pixels.
    #[must_use]
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Set element width in pixels.
    #[must_use]
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Set element height in pixels.
    #[must_use]
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    /// Set knee width in dB (`0.0` for hard knee).
    #[must_use]
    pub fn knee_db(mut self, knee_db: f64) -> Self {
        self.knee_db = knee_db;
        self
    }

    /// Configure brickwall limiter curve behavior.
    #[must_use]
    pub fn limiter(mut self, is_limiter: bool) -> Self {
        self.is_limiter = is_limiter;
        self
    }

    /// Set an optional live input level (dB) to render the operating point dot.
    #[must_use]
    pub fn input_level_db(mut self, input_level_db: Option<f64>) -> Self {
        self.input_level_db = input_level_db;
        self
    }

    /// Apply a [`TransferCurveTheme`] palette.
    #[must_use]
    pub fn theme(mut self, theme: TransferCurveTheme) -> Self {
        self.accent = theme.accent;
        self.compressed_color = theme.compressed_color;
        self.operating_point_color = theme.operating_point_color;
        self.bg = theme.background;
        self.grid_color = theme.grid_color;
        self.text_color = theme.text_color;
        self
    }
}

impl IntoElement for TransferCurveElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for TransferCurveElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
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
                    width: px(self.width.max(16.0)).into(),
                    height: px(self.height.max(16.0)).into(),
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
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        let ox = bounds.origin.x;
        let oy = bounds.origin.y;
        let w = self.width;
        let h = self.height;
        let pad = 4.0_f32;
        if !w.is_finite() || !h.is_finite() || w <= 2.0 * pad || h <= 2.0 * pad {
            return;
        }

        // Background
        window.paint_quad(PaintQuad {
            bounds,
            corner_radii: Corners::all(px(8.0)),
            background: self.bg.into(),
            border_widths: Edges::all(px(1.0)),
            border_color: self.grid_color.into(),
            border_style: BorderStyle::default(),
        });

        // Input range: -60 to 0 dB -> x: pad to w-pad
        // Output range: -60 to 0 dB -> y: h-pad (bottom) to pad (top)
        let db_to_x = |db: f64| -> f32 {
            let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
            pad + norm * (w - 2.0 * pad)
        };
        let db_to_y = |db: f64| -> f32 {
            let norm = ((db + 60.0) / 60.0).clamp(0.0, 1.0) as f32;
            (h - pad) - norm * (h - 2.0 * pad)
        };

        // Grid lines (-48, -36, -24, -12 dB)
        let grid_line_color = Rgba {
            r: self.grid_color.r,
            g: self.grid_color.g,
            b: self.grid_color.b,
            a: 0.3,
        };
        for &db in &[-48.0, -36.0, -24.0, -12.0] {
            let y_pos = db_to_y(db);
            window.paint_quad(PaintQuad {
                bounds: Bounds {
                    origin: point(ox + px(pad), oy + px(y_pos)),
                    size: size(px(w - 2.0 * pad), px(1.0)),
                },
                corner_radii: Corners::default(),
                background: grid_line_color.into(),
                border_widths: Edges::default(),
                border_color: gpui::transparent_black(),
                border_style: BorderStyle::default(),
            });
            let x_pos = db_to_x(db);
            window.paint_quad(PaintQuad {
                bounds: Bounds {
                    origin: point(ox + px(x_pos), oy + px(pad)),
                    size: size(px(1.0), px(h - 2.0 * pad)),
                },
                corner_radii: Corners::default(),
                background: grid_line_color.into(),
                border_widths: Edges::default(),
                border_color: gpui::transparent_black(),
                border_style: BorderStyle::default(),
            });
        }

        // Unity gain reference line (diagonal from -60,-60 to 0,0)
        let unity_color = Rgba {
            r: self.text_color.r,
            g: self.text_color.g,
            b: self.text_color.b,
            a: 0.2,
        };
        {
            let mut builder = PathBuilder::fill();
            let line_w = 1.0_f32;
            builder.move_to(point(ox + px(db_to_x(-60.0)), oy + px(db_to_y(-60.0))));
            builder.line_to(point(
                ox + px(db_to_x(-60.0) + line_w),
                oy + px(db_to_y(-60.0)),
            ));
            builder.line_to(point(ox + px(db_to_x(0.0) + line_w), oy + px(db_to_y(0.0))));
            builder.line_to(point(ox + px(db_to_x(0.0)), oy + px(db_to_y(0.0))));
            if let Ok(path) = builder.build() {
                window.paint_path(path, unity_color);
            }
        }

        // Transfer curve -- smooth line with filled area underneath
        let num_points = 64;
        let mut curve_points: Vec<(f32, f32)> = Vec::with_capacity(num_points + 1);
        for i in 0..=num_points {
            let input_db = -60.0 + (i as f64 / num_points as f64) * 60.0;
            let output_db = compute_transfer_db(
                input_db,
                self.threshold_db,
                self.ratio,
                self.knee_db,
                self.is_limiter,
            );
            curve_points.push((db_to_x(input_db), db_to_y(output_db)));
        }
        let Some(((first_x, first_y), (last_x, _))) = curve_endpoints(&curve_points) else {
            return;
        };

        // Filled area under curve (accent color at low opacity)
        {
            let fill_color = Rgba {
                r: self.accent.r,
                g: self.accent.g,
                b: self.accent.b,
                a: 0.15,
            };
            let mut builder = PathBuilder::fill();
            builder.move_to(point(ox + px(first_x), oy + px(h - pad)));
            builder.line_to(point(ox + px(first_x), oy + px(first_y)));
            for &(cx_pt, cy_pt) in &curve_points[1..] {
                builder.line_to(point(ox + px(cx_pt), oy + px(cy_pt)));
            }
            builder.line_to(point(ox + px(last_x), oy + px(h - pad)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, fill_color);
            }
        }

        // Curve stroke (thin filled band)
        {
            let stroke_width = 2.0_f32;
            let mut builder = PathBuilder::fill();
            builder.move_to(point(
                ox + px(first_x),
                oy + px(first_y - stroke_width / 2.0),
            ));
            for &(cx_pt, cy_pt) in &curve_points[1..] {
                builder.line_to(point(ox + px(cx_pt), oy + px(cy_pt - stroke_width / 2.0)));
            }
            for &(cx_pt, cy_pt) in curve_points.iter().rev() {
                builder.line_to(point(ox + px(cx_pt), oy + px(cy_pt + stroke_width / 2.0)));
            }
            if let Ok(path) = builder.build() {
                window.paint_path(path, self.accent);
            }
        }

        // Threshold indicator -- vertical dashed line at threshold
        if self.threshold_db.is_finite() {
            let thresh_x = db_to_x(self.threshold_db);
            let thresh_color = Rgba {
                r: self.compressed_color.r,
                g: self.compressed_color.g,
                b: self.compressed_color.b,
                a: 0.5,
            };
            let dash_len = 4.0_f32;
            let gap_len = 3.0_f32;
            let mut y_cur = pad;
            while y_cur < h - pad {
                let seg_h = dash_len.min(h - pad - y_cur);
                window.paint_quad(PaintQuad {
                    bounds: Bounds {
                        origin: point(ox + px(thresh_x), oy + px(y_cur)),
                        size: size(px(1.0), px(seg_h)),
                    },
                    corner_radii: Corners::default(),
                    background: thresh_color.into(),
                    border_widths: Edges::default(),
                    border_color: gpui::transparent_black(),
                    border_style: BorderStyle::default(),
                });
                y_cur += dash_len + gap_len;
            }
        }

        // Operating point dot
        if let Some(input_db) = self.input_level_db.filter(|v| v.is_finite()) {
            let output_db = compute_transfer_db(
                input_db,
                self.threshold_db,
                self.ratio,
                self.knee_db,
                self.is_limiter,
            );
            let dot_x = db_to_x(input_db);
            let dot_y = db_to_y(output_db);
            let dot_r = 5.0_f32;

            let glow_color = Rgba {
                r: self.operating_point_color.r,
                g: self.operating_point_color.g,
                b: self.operating_point_color.b,
                a: 0.3,
            };
            window.paint_quad(PaintQuad {
                bounds: Bounds {
                    origin: point(ox + px(dot_x - dot_r - 2.0), oy + px(dot_y - dot_r - 2.0)),
                    size: size(px((dot_r + 2.0) * 2.0), px((dot_r + 2.0) * 2.0)),
                },
                corner_radii: Corners::all(px(dot_r + 2.0)),
                background: glow_color.into(),
                border_widths: Edges::default(),
                border_color: gpui::transparent_black(),
                border_style: BorderStyle::default(),
            });

            window.paint_quad(PaintQuad {
                bounds: Bounds {
                    origin: point(ox + px(dot_x - dot_r), oy + px(dot_y - dot_r)),
                    size: size(px(dot_r * 2.0), px(dot_r * 2.0)),
                },
                corner_radii: Corners::all(px(dot_r)),
                background: self.operating_point_color.into(),
                border_widths: Edges::all(px(1.5)),
                border_color: Rgba {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.8,
                }
                .into(),
                border_style: BorderStyle::default(),
            });

            let crosshair_color = Rgba {
                r: self.operating_point_color.r,
                g: self.operating_point_color.g,
                b: self.operating_point_color.b,
                a: 0.25,
            };
            let vert_line_h = (h - pad) - dot_y - dot_r;
            if vert_line_h > 1.0 {
                window.paint_quad(PaintQuad {
                    bounds: Bounds {
                        origin: point(ox + px(dot_x), oy + px(dot_y + dot_r)),
                        size: size(px(1.0), px(vert_line_h)),
                    },
                    corner_radii: Corners::default(),
                    background: crosshair_color.into(),
                    border_widths: Edges::default(),
                    border_color: gpui::transparent_black(),
                    border_style: BorderStyle::default(),
                });
            }
            let horiz_line_w = dot_x - pad - dot_r;
            if horiz_line_w > 1.0 {
                window.paint_quad(PaintQuad {
                    bounds: Bounds {
                        origin: point(ox + px(pad), oy + px(dot_y)),
                        size: size(px(horiz_line_w), px(1.0)),
                    },
                    corner_radii: Corners::default(),
                    background: crosshair_color.into(),
                    border_widths: Edges::default(),
                    border_color: gpui::transparent_black(),
                    border_style: BorderStyle::default(),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TransferCurveElement, TransferCurveTheme, compute_transfer_db, curve_endpoints};
    use crate::theme::Theme;

    #[test]
    fn hard_knee_threshold_and_sampled_curve_are_finite() {
        for threshold in [-60.0, -45.0, -30.0, 0.0] {
            assert_eq!(
                compute_transfer_db(threshold, threshold, 10.0, 0.0, false),
                threshold
            );
            for sample in 0..=64 {
                let input = -60.0 + f64::from(sample) * 60.0 / 64.0;
                let expected = if input <= threshold {
                    input
                } else {
                    threshold + (input - threshold) / 10.0
                };
                let output = compute_transfer_db(input, threshold, 10.0, 0.0, false);
                assert!(output.is_finite());
                assert!((output - expected).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn soft_knee_meets_hard_regions_continuously() {
        assert!((compute_transfer_db(-23.0, -20.0, 4.0, 6.0, false) + 23.0).abs() < 1e-12);
        assert!((compute_transfer_db(-17.0, -20.0, 4.0, 6.0, false) + 19.25).abs() < 1e-12);
        assert_eq!(
            compute_transfer_db(-20.0, -20.0, f64::INFINITY, 0.0, true),
            -20.0
        );
    }

    #[test]
    fn limiter_soft_knee_matches_one_db_gain_computer() {
        for (input, output) in [
            (-20.5, -20.5),
            (-20.0, -20.125),
            (-19.5, -20.0),
            (-10.0, -20.0),
        ] {
            assert!(
                (compute_transfer_db(input, -20.0, f64::INFINITY, 1.0, true) - output).abs()
                    < 1e-12
            );
        }
    }

    #[test]
    fn compute_transfer_handles_non_positive_or_nan_ratio() {
        assert_eq!(compute_transfer_db(-10.0, -20.0, 0.0, 0.0, false), -10.0);
        assert_eq!(
            compute_transfer_db(-10.0, -20.0, f64::NAN, 0.0, false),
            -10.0
        );
        assert!(compute_transfer_db(f64::NAN, -20.0, 4.0, 0.0, false).is_nan());
    }

    #[test]
    fn curve_endpoints_returns_first_and_last() {
        assert_eq!(curve_endpoints(&[]), None);
        assert_eq!(
            curve_endpoints(&[(1.0, 2.0), (3.0, 4.0)]),
            Some(((1.0, 2.0), (3.0, 4.0)))
        );
    }

    #[test]
    fn transfer_curve_theme_and_builder_apply_ui_theme() {
        let ui_theme = Theme::light();
        let curve_theme = TransferCurveTheme::from(&ui_theme);
        assert_eq!(curve_theme.accent, ui_theme.accent);
        assert_eq!(curve_theme.background, ui_theme.background);
        assert_eq!(curve_theme.grid_color, ui_theme.border);

        let el = TransferCurveElement::new(-18.0, 4.0)
            .size(260.0, 150.0)
            .knee_db(6.0)
            .limiter(false)
            .input_level_db(Some(-12.0))
            .theme(curve_theme.clone());
        assert_eq!(el.width, 260.0);
        assert_eq!(el.height, 150.0);
        assert_eq!(el.threshold_db, -18.0);
        assert_eq!(el.ratio, 4.0);
        assert_eq!(el.knee_db, 6.0);
        assert_eq!(el.input_level_db, Some(-12.0));
        assert_eq!(el.accent, curve_theme.accent);
        assert_eq!(el.bg, curve_theme.background);
    }
}
