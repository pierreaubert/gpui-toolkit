//! Analog VU meter with -20 to +3 dB VU scale and red over-zero arc.
//!
//! Designed for vintage/analog plugin editors alongside [`crate::Potentiometer`].

use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole};
use gpui::prelude::*;
use gpui::*;
use std::f32::consts::PI;

/// Visual palette for [`VuMeter`].
#[derive(Debug, Clone, PartialEq)]
pub struct VuMeterTheme {
    pub bezel: Rgba,
    pub face: Rgba,
    pub ink: Rgba,
    pub red_zone: Rgba,
    pub needle: Rgba,
    pub label: Rgba,
}

impl Default for VuMeterTheme {
    fn default() -> Self {
        Self::vintage_cream()
    }
}

impl From<&crate::theme::Theme> for VuMeterTheme {
    fn from(theme: &crate::theme::Theme) -> Self {
        Self::from_theme(theme)
    }
}

impl VuMeterTheme {
    /// Classic warm amber-cream analog VU meter face.
    #[must_use]
    pub fn vintage_cream() -> Self {
        Self {
            bezel: rgb(0x2a2622),
            face: rgb(0xf4ead2),
            ink: rgb(0x26201a),
            red_zone: rgb(0xb8291e),
            needle: rgb(0x1f1914),
            label: rgb(0x52463a),
        }
    }

    /// Construct a VU meter palette from a `gpui-ui-kit` theme.
    #[must_use]
    pub fn from_theme(theme: &crate::theme::Theme) -> Self {
        Self::from_semantic_colors(
            theme.background,
            theme.surface,
            theme.text_primary,
            theme.error,
            theme.accent,
            theme.text_secondary,
        )
    }

    /// Construct a VU meter palette from semantic UI colors.
    #[must_use]
    pub fn from_semantic_colors(
        bezel: Rgba,
        face: Rgba,
        ink: Rgba,
        red_zone: Rgba,
        needle: Rgba,
        label: Rgba,
    ) -> Self {
        Self {
            bezel,
            face,
            ink,
            red_zone,
            needle,
            label,
        }
    }
}

/// Convert a VU reading in `[-20.0, +3.0]` dB to a normalized position `[0.0, 1.0]`.
///
/// The spacing matches the classic non-linear VU ballistics arc where `0 VU`
/// sits at roughly 74% across the dial so the `+3 VU` red zone stands out.
#[must_use]
pub fn vu_db_to_normalized(db: f64) -> f32 {
    if !db.is_finite() {
        return 0.0;
    }
    let clamped = db.clamp(-20.0, 3.0);
    // Anchor points approximating a classic Simpson / Weston VU meter scale.
    const ANCHORS: &[(f64, f64)] = &[
        (-20.0, 0.0),
        (-10.0, 0.25),
        (-7.0, 0.36),
        (-5.0, 0.45),
        (-3.0, 0.56),
        (-1.0, 0.68),
        (0.0, 0.74),
        (1.0, 0.83),
        (2.0, 0.92),
        (3.0, 1.0),
    ];
    for pair in ANCHORS.windows(2) {
        let (d0, t0) = pair[0];
        let (d1, t1) = pair[1];
        if clamped >= d0 && clamped <= d1 {
            let alpha = (clamped - d0) / (d1 - d0);
            return (t0 + alpha * (t1 - t0)) as f32;
        }
    }
    0.0
}

/// Compute the needle angle in radians for a normalized position `[0.0, 1.0]`.
/// Sweep spans `-0.785` rad (-45°) to `+0.785` rad (+45°) from vertical up.
#[must_use]
pub fn vu_needle_angle(normalized: f32) -> f32 {
    let t = normalized.clamp(0.0, 1.0);
    let half_sweep = PI * 0.24;
    -half_sweep + t * (2.0 * half_sweep)
}

/// Analog VU needle meter component.
#[derive(IntoElement)]
pub struct VuMeter {
    id: ElementId,
    level_db: f64,
    label: SharedString,
    width: f32,
    height: f32,
    theme: VuMeterTheme,
    aria_label: Option<SharedString>,
}

impl VuMeter {
    /// Create a new analog VU meter.
    pub fn new(id: impl Into<ElementId>, level_db: f64) -> Self {
        Self {
            id: id.into(),
            level_db,
            label: "VU".into(),
            width: 152.0,
            height: 92.0,
            theme: VuMeterTheme::vintage_cream(),
            aria_label: None,
        }
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width.max(80.0);
        self.height = height.max(52.0);
        self
    }

    pub fn theme(mut self, theme: VuMeterTheme) -> Self {
        self.theme = theme;
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }
}

impl RenderOnce for VuMeter {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let level_db = if self.level_db.is_finite() {
            self.level_db.clamp(-20.0, 3.0)
        } else {
            -20.0
        };
        let norm = vu_db_to_normalized(level_db);
        let angle = vu_needle_angle(norm);
        let aria = self.aria_label.unwrap_or_else(|| {
            let display_db = if level_db.abs() < 0.05 { 0.0 } else { level_db };
            format!("{} meter {display_db:+.1} dB", self.label).into()
        });
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: aria,
            props: AriaProps::with_role(AriaRole::Progressbar).value_range(level_db, -20.0, 3.0),
        });

        let w = self.width;
        let h = self.height;
        let ink = self.theme.ink;
        let red_zone = self.theme.red_zone;
        let needle_color = self.theme.needle;
        let label_color = self.theme.label;
        let label = self.label;
        let readout = if level_db <= -19.95 {
            "−∞".to_string()
        } else if level_db.abs() < 0.05 {
            "0.0".to_string()
        } else {
            format!("{level_db:+.1}")
        };

        let dial = canvas(
            |_bounds, _window, _cx| (),
            move |bounds, _data, window, _cx| {
                let bw: f32 = bounds.size.width.into();
                let bh: f32 = bounds.size.height.into();
                let ox: f32 = bounds.origin.x.into();
                let oy: f32 = bounds.origin.y.into();
                let pivot_x = ox + bw * 0.5;
                let pivot_y = oy + bh * 1.06;
                let radius = bh * 0.86;

                // Draw tick marks from -20 to +3 VU.
                const TICKS: &[f64] = &[-20.0, -10.0, -7.0, -5.0, -3.0, -1.0, 0.0, 1.0, 2.0, 3.0];
                for &db in TICKS {
                    let t = vu_db_to_normalized(db);
                    let a = vu_needle_angle(t);
                    let sin_a = a.sin();
                    let cos_a = a.cos();
                    let r_outer = radius;
                    let r_inner = if db == 0.0 || db == -20.0 || db == 3.0 || db == -10.0 {
                        radius - 9.0
                    } else {
                        radius - 5.0
                    };
                    let mut path = PathBuilder::stroke(px(if db >= 0.0 { 2.0 } else { 1.25 }));
                    path.move_to(point(px(pivot_x + sin_a * r_inner), px(pivot_y - cos_a * r_inner)));
                    path.line_to(point(px(pivot_x + sin_a * r_outer), px(pivot_y - cos_a * r_outer)));
                    if let Ok(built) = path.build() {
                        let color = if db >= 0.0 { red_zone } else { ink };
                        window.paint_path(built, color);
                    }
                }

                // Draw arc line segmented into ink (-20..0) and red (0..+3).
                let steps = 28;
                let zero_t = vu_db_to_normalized(0.0);
                for i in 0..steps {
                    let t0 = i as f32 / steps as f32;
                    let t1 = (i + 1) as f32 / steps as f32;
                    let a0 = vu_needle_angle(t0);
                    let a1 = vu_needle_angle(t1);
                    let is_red = t0 >= zero_t;
                    let mut seg = PathBuilder::stroke(px(if is_red { 3.0 } else { 1.5 }));
                    seg.move_to(point(
                        px(pivot_x + a0.sin() * (radius - 2.0)),
                        px(pivot_y - a0.cos() * (radius - 2.0)),
                    ));
                    seg.line_to(point(
                        px(pivot_x + a1.sin() * (radius - 2.0)),
                        px(pivot_y - a1.cos() * (radius - 2.0)),
                    ));
                    if let Ok(built) = seg.build() {
                        window.paint_path(built, if is_red { red_zone } else { ink });
                    }
                }

                // Draw needle.
                let tip_x = pivot_x + angle.sin() * (radius + 2.0);
                let tip_y = pivot_y - angle.cos() * (radius + 2.0);
                let mut needle = PathBuilder::stroke(px(1.75));
                needle.move_to(point(px(pivot_x), px(pivot_y)));
                needle.line_to(point(px(tip_x), px(tip_y)));
                if let Ok(built) = needle.build() {
                    window.paint_path(built, needle_color);
                }
            },
        )
        .w_full()
        .h_full();

        div()
            .id(self.id)
            .w(px(w))
            .h(px(h))
            .p(px(4.0))
            .rounded(px(6.0))
            .bg(self.theme.bezel)
            .child(
                div()
                    .relative()
                    .w_full()
                    .h_full()
                    .rounded(px(4.0))
                    .bg(self.theme.face)
                    .overflow_hidden()
                    .child(dial)
                    .child(
                        div()
                            .absolute()
                            .bottom(px(6.0))
                            .left_0()
                            .right_0()
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(label_color)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(ink)
                                    .child(format!("{readout} dB")),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{VuMeterTheme, vu_db_to_normalized, vu_needle_angle};
    use crate::theme::Theme;
    use gpui::rgb;

    #[test]
    fn vu_scale_is_monotonic_and_places_zero_near_three_quarters() {
        let low = vu_db_to_normalized(-20.0);
        let mid = vu_db_to_normalized(-7.0);
        let zero = vu_db_to_normalized(0.0);
        let high = vu_db_to_normalized(3.0);
        assert_eq!(low, 0.0);
        assert_eq!(high, 1.0);
        assert!(low < mid && mid < zero && zero < high);
        assert!((zero - 0.74).abs() < 0.01);
    }

    #[test]
    fn vu_scale_handles_non_finite_input() {
        assert_eq!(vu_db_to_normalized(f64::NAN), 0.0);
        assert_eq!(vu_db_to_normalized(f64::NEG_INFINITY), 0.0);
    }

    #[test]
    fn vu_needle_angle_is_symmetric() {
        let left = vu_needle_angle(0.0);
        let center = vu_needle_angle(0.5);
        let right = vu_needle_angle(1.0);
        assert!(left < center && center.abs() < 1e-5 && right > center);
        assert!((left + right).abs() < 1e-5);
    }

    #[test]
    fn vu_meter_theme_maps_from_ui_theme_and_semantic_colors() {
        let ui_theme = Theme::dark();
        let from_method = VuMeterTheme::from_theme(&ui_theme);
        let from_trait: VuMeterTheme = (&ui_theme).into();
        assert_eq!(from_method, from_trait);
        assert_eq!(from_method.bezel, ui_theme.background);
        assert_eq!(from_method.face, ui_theme.surface);
        assert_eq!(from_method.ink, ui_theme.text_primary);
        assert_eq!(from_method.red_zone, ui_theme.error);
        assert_eq!(from_method.needle, ui_theme.accent);
        assert_eq!(from_method.label, ui_theme.text_secondary);

        let custom = VuMeterTheme::from_semantic_colors(
            rgb(0x111111),
            rgb(0x222222),
            rgb(0x333333),
            rgb(0x444444),
            rgb(0x555555),
            rgb(0x666666),
        );
        assert_eq!(custom.bezel, rgb(0x111111));
        assert_eq!(custom.needle, rgb(0x555555));
    }
}
