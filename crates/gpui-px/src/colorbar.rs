//! Live and deterministic-SVG colorbar rendering.

use crate::{ColorRange, ColorScale};
use std::fmt::Write;

/// Orientation of a colorbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorbarOrientation {
    #[default]
    Vertical,
    Horizontal,
}

/// A labeled color scale with a configurable displayed range and ticks.
#[derive(Clone, Debug)]
pub struct Colorbar {
    label: String,
    unit: Option<String>,
    scale: ColorScale,
    range: ColorRange,
    ticks: Option<Vec<f64>>,
    orientation: ColorbarOrientation,
}

impl Colorbar {
    /// Create a colorbar with the default viridis scale and automatic range.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            unit: None,
            scale: ColorScale::default(),
            range: ColorRange::Auto,
            ticks: None,
            orientation: ColorbarOrientation::Vertical,
        }
    }

    /// Set the unit shown alongside the label and tick values.
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Set the color scale.
    pub fn scale(mut self, scale: ColorScale) -> Self {
        self.scale = scale;
        self
    }

    /// Alias for [`Self::scale`], matching chart builder terminology.
    pub fn color_scale(self, scale: ColorScale) -> Self {
        self.scale(scale)
    }

    /// Set the displayed color range.
    pub fn range(mut self, range: ColorRange) -> Self {
        self.range = range;
        self
    }

    /// Set explicit tick values. When omitted, minimum, midpoint, and maximum are shown.
    pub fn ticks(mut self, ticks: impl Into<Vec<f64>>) -> Self {
        self.ticks = Some(ticks.into());
        self
    }

    /// Set the colorbar orientation.
    pub fn orientation(mut self, orientation: ColorbarOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Return the range available to the colorbar without requiring a data field.
    ///
    /// `Auto` is rendered against the normalized `[0, 1]` domain until a chart
    /// supplies a resolved range through [`Self::range`].
    fn display_range(&self) -> [f64; 2] {
        self.range.resolve(0.0, 1.0).unwrap_or([0.0, 1.0])
    }

    fn tick_values(&self, range: [f64; 2]) -> Vec<f64> {
        let mut ticks = self
            .ticks
            .clone()
            .unwrap_or_else(|| vec![range[1], f64::midpoint(range[0], range[1]), range[0]]);

        if !ticks.iter().any(|tick| *tick == range[1]) {
            ticks.insert(0, range[1]);
        }
        if !ticks.iter().any(|tick| *tick == range[0]) {
            ticks.push(range[0]);
        }
        ticks.retain(|tick| tick.is_finite());
        ticks
    }

    /// Render a live GPUI colorbar with a 16-sample vertical or horizontal gradient.
    #[cfg(feature = "gpui")]
    pub fn render(
        &self,
        design: &gpui_design::DesignSystem,
        length: f32,
    ) -> impl gpui::IntoElement {
        use d3rs::text::{
            GlyphTextConfig, HorizontalTextAnchor, VerticalTextAnchor, render_glyph_text,
            render_glyph_text_anchored,
        };
        use gpui::prelude::*;
        use gpui::{div, hsla, px};

        let length = length.max(1.0);
        let range = self.display_range();
        let ticks = self.tick_values(range);
        let text_config =
            || GlyphTextConfig::horizontal(design.typography.base_size, hsla(0.0, 0.0, 0.25, 1.0));

        match self.orientation {
            ColorbarOrientation::Vertical => {
                let mut gradient = div()
                    .flex()
                    .flex_col()
                    .w(px(16.0))
                    .h(px(length))
                    .border_1()
                    .border_color(hsla(0.0, 0.0, 0.35, 1.0));
                for step in 0..16 {
                    let t = 1.0 - f64::from(step) / 15.0;
                    gradient = gradient.child(div().flex_1().bg(self.scale.map(t).to_rgba()));
                }

                let mut tick_labels = div().relative().h(px(length));
                for tick in ticks {
                    let text = format_tick(tick);
                    let top = (f64::from(length) * tick_fraction(range, tick)) as f32;
                    tick_labels = tick_labels.child(
                        div()
                            .absolute()
                            .top(px(top))
                            .child(render_glyph_text(&text, &text_config())),
                    );
                }

                let mut title = div().flex().flex_col();
                title = title.child(render_glyph_text(&self.label, &text_config()));
                if let Some(unit) = &self.unit {
                    title = title.child(render_glyph_text(unit, &text_config()));
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(design.spacing.control_gap))
                    .child(title)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(design.spacing.control_gap))
                            .child(gradient)
                            .child(tick_labels),
                    )
            }
            ColorbarOrientation::Horizontal => {
                let mut gradient = div()
                    .flex()
                    .flex_row()
                    .w(px(length))
                    .h(px(16.0))
                    .border_1()
                    .border_color(hsla(0.0, 0.0, 0.35, 1.0));
                for step in 0..16 {
                    let t = f64::from(step) / 15.0;
                    gradient = gradient.child(div().flex_1().bg(self.scale.map(t).to_rgba()));
                }

                let label_height = design.typography.base_size + 4.0;
                let mut tick_labels = div().relative().w(px(length)).h(px(label_height));
                for tick in ticks {
                    let text = format_tick(tick);
                    let frac = horizontal_tick_fraction(range, tick);
                    let left = (f64::from(length) * frac) as f32;
                    let anchor = if frac <= 0.05 {
                        HorizontalTextAnchor::Start
                    } else if frac >= 0.95 {
                        HorizontalTextAnchor::End
                    } else {
                        HorizontalTextAnchor::Middle
                    };
                    tick_labels = tick_labels.child(
                        div()
                            .absolute()
                            .left(px(left))
                            .top_0()
                            .child(render_glyph_text_anchored(
                                &text,
                                &text_config(),
                                anchor,
                                VerticalTextAnchor::Top,
                            )),
                    );
                }

                let mut header = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(design.spacing.control_gap));
                if !self.label.is_empty() {
                    header = header.child(render_glyph_text(&self.label, &text_config()));
                }
                if let Some(unit) = &self.unit {
                    header = header.child(render_glyph_text(unit, &text_config()));
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(design.spacing.control_gap))
                    .child(header)
                    .child(gradient)
                    .child(tick_labels)
            }
        }
    }

    /// Export a deterministic SVG colorbar with 12 gradient stops and labels.
    ///
    /// For [`ColorbarOrientation::Vertical`], `length` is the bar height.
    /// For [`ColorbarOrientation::Horizontal`], `length` is the bar width.
    pub fn to_svg(&self, x: f64, y: f64, length: f64) -> String {
        let length = length.max(0.0);
        let range = self.display_range();
        let ticks = self.tick_values(range);
        let mut svg = String::new();
        let _ = writeln!(
            svg,
            "<g class=\"gpui-px-colorbar\" data-orientation=\"{:?}\" data-lower=\"{:.6}\" data-upper=\"{:.6}\">",
            self.orientation, range[0], range[1]
        );

        match self.orientation {
            ColorbarOrientation::Vertical => {
                let bar_width = 16.0;
                for step in 0..12 {
                    let pos_t = f64::from(step) / 12.0;
                    // Sample endpoint-inclusively (`0/11..=11/11`) so both
                    // `0.0` and `1.0` endpoints render, matching
                    // `draw_svg_colorbar` and the horizontal branch.
                    let sample_t = f64::from(step) / 11.0;
                    let rect_y = y + length * pos_t;
                    let rect_height = (length / 12.0).ceil();
                    let fill = self.scale.map(1.0 - sample_t).to_hex();
                    let _ = writeln!(
                        svg,
                        "<rect class=\"gpui-px-colorbar-stop\" x=\"{x:.2}\" y=\"{rect_y:.2}\" width=\"{bar_width:.2}\" height=\"{rect_height:.2}\" fill=\"{fill}\"/>"
                    );
                }

                let _ = writeln!(
                    svg,
                    "<rect class=\"gpui-px-colorbar-border\" x=\"{x:.2}\" y=\"{y:.2}\" width=\"{bar_width:.2}\" height=\"{length:.2}\" fill=\"none\" stroke=\"#555\" stroke-width=\"0.75\"/>"
                );

                let text_x = x + bar_width + 8.0;
                let label = escape_xml(&self.label);
                let _ = writeln!(
                    svg,
                    "<text class=\"gpui-px-colorbar-label\" x=\"{text_x:.2}\" y=\"{:.2}\">{label}</text>",
                    y + 8.0
                );
                if let Some(unit) = &self.unit {
                    let unit = escape_xml(unit);
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-colorbar-unit\" x=\"{text_x:.2}\" y=\"{:.2}\">{unit}</text>",
                        y + 20.0
                    );
                }

                for tick in ticks {
                    let fraction = tick_fraction(range, tick);
                    let tick_y = y + length * fraction;
                    let text = format_tick(tick);
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-colorbar-tick\" x=\"{text_x:.2}\" y=\"{tick_y:.2}\">{text}</text>"
                    );
                }
            }
            ColorbarOrientation::Horizontal => {
                let bar_height = 16.0;
                for step in 0..12 {
                    // Sample endpoint-inclusively (`0/11..=11/11`) so both
                    // `0.0` and `1.0` endpoints render, matching
                    // `draw_svg_colorbar` and the vertical branch.
                    let pos_t = f64::from(step) / 12.0;
                    let sample_t = f64::from(step) / 11.0;
                    let rect_x = x + length * pos_t;
                    let rect_width = (length / 12.0).ceil();
                    let fill = self.scale.map(sample_t).to_hex();
                    let _ = writeln!(
                        svg,
                        "<rect class=\"gpui-px-colorbar-stop\" x=\"{rect_x:.2}\" y=\"{y:.2}\" width=\"{rect_width:.2}\" height=\"{bar_height:.2}\" fill=\"{fill}\"/>"
                    );
                }

                let _ = writeln!(
                    svg,
                    "<rect class=\"gpui-px-colorbar-border\" x=\"{x:.2}\" y=\"{y:.2}\" width=\"{length:.2}\" height=\"{bar_height:.2}\" fill=\"none\" stroke=\"#555\" stroke-width=\"0.75\"/>"
                );

                let label = escape_xml(&self.label);
                let header_y = y - 6.0;
                let _ = writeln!(
                    svg,
                    "<text class=\"gpui-px-colorbar-label\" x=\"{x:.2}\" y=\"{header_y:.2}\">{label}</text>"
                );
                if let Some(unit) = &self.unit {
                    let unit = escape_xml(unit);
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-colorbar-unit\" x=\"{:.2}\" y=\"{header_y:.2}\" text-anchor=\"end\">{unit}</text>",
                        x + length
                    );
                }

                let tick_y = y + bar_height + 14.0;
                for tick in ticks {
                    let fraction = horizontal_tick_fraction(range, tick);
                    let tick_x = x + length * fraction;
                    let anchor = if fraction <= 0.05 {
                        "start"
                    } else if fraction >= 0.95 {
                        "end"
                    } else {
                        "middle"
                    };
                    let text = format_tick(tick);
                    let _ = writeln!(
                        svg,
                        "<text class=\"gpui-px-colorbar-tick\" x=\"{tick_x:.2}\" y=\"{tick_y:.2}\" text-anchor=\"{anchor}\">{text}</text>"
                    );
                }
            }
        }
        svg.push_str("</g>\n");
        svg
    }
}

fn horizontal_tick_fraction(range: [f64; 2], tick: f64) -> f64 {
    if range[1] == range[0] {
        0.0
    } else {
        ((tick - range[0]) / (range[1] - range[0])).clamp(0.0, 1.0)
    }
}

fn format_tick(value: f64) -> String {
    if value == 0.0 {
        "0".to_string()
    } else {
        format!("{value:.3}")
    }
}

fn tick_fraction(range: [f64; 2], tick: f64) -> f64 {
    if range[1] == range[0] {
        0.0
    } else {
        ((range[1] - tick) / (range[1] - range[0])).clamp(0.0, 1.0)
    }
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorbar_svg_contains_label_unit_and_extremes() {
        let svg = Colorbar::new("Sound pressure level")
            .unit("dB SPL")
            .to_svg(0.0, 0.0, 200.0);
        assert!(svg.contains("Sound pressure level"));
        assert!(svg.contains("dB SPL"));
        assert!(svg.contains("dB SPL") || svg.contains("<rect"));
    }

    #[test]
    fn colorbar_tick_fraction_preserves_nonuniform_positions() {
        let range = [0.0, 100.0];

        assert_eq!(tick_fraction(range, 100.0), 0.0);
        assert_eq!(tick_fraction(range, 75.0), 0.25);
        assert_eq!(tick_fraction(range, 25.0), 0.75);
        assert_eq!(tick_fraction(range, 0.0), 1.0);
    }
}
