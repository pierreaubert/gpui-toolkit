//! `ParamSlider` composite control for plugin and app parameters.
//!
//! Renders a consistent left-aligned row:
//! `[label] [slider (drag / wheel / bipolar / double-click reset)] [value + unit / inline edit]`.

use crate::number_input::{NumberInput, NumberInputSize, NumberInputTheme};
use crate::slider::{Slider, SliderSize, SliderTheme};
use crate::theme::ThemeExt;
use gpui::prelude::*;
use gpui::{
    App, ElementId, FontWeight, IntoElement, RenderOnce, Rgba, SharedString, Window, div, px,
};
use std::rc::Rc;

/// Theme colors for [`ParamSlider`].
#[derive(Debug, Clone)]
pub struct ParamSliderTheme {
    pub label: Rgba,
    pub value: Rgba,
    pub unit: Rgba,
    pub slider: SliderTheme,
    pub number_input: NumberInputTheme,
}

impl From<&crate::theme::Theme> for ParamSliderTheme {
    fn from(theme: &crate::theme::Theme) -> Self {
        Self {
            label: theme.text_secondary,
            value: theme.text_primary,
            unit: theme.text_muted,
            slider: SliderTheme::from(theme),
            number_input: NumberInputTheme::from(theme),
        }
    }
}

/// A left-aligned labeled slider paired with an inline editable numeric readout.
#[derive(IntoElement)]
pub struct ParamSlider {
    id: ElementId,
    label: SharedString,
    value: f64,
    min: f64,
    max: f64,
    step: f64,
    decimals: usize,
    default_value: Option<f64>,
    unit: SharedString,
    formatted_value: Option<SharedString>,
    label_width: f32,
    slider_width: f32,
    logarithmic: bool,
    bipolar: bool,
    disabled: bool,
    scroll_requires_alt: bool,
    editing: bool,
    theme: Option<ParamSliderTheme>,
    aria_label: Option<SharedString>,
    on_change: Option<Rc<dyn Fn(f64, &mut Window, &mut App) + 'static>>,
    on_reset: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
}

impl ParamSlider {
    /// Create a new parameter slider.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            id: id.into(),
            label,
            value: 0.0,
            min: 0.0,
            max: 1.0,
            step: 0.01,
            decimals: 2,
            default_value: None,
            unit: "".into(),
            formatted_value: None,
            label_width: 120.0,
            slider_width: 160.0,
            logarithmic: false,
            bipolar: false,
            disabled: false,
            scroll_requires_alt: true,
            editing: false,
            theme: None,
            aria_label: None,
            on_change: None,
            on_reset: None,
        }
    }

    pub fn value(mut self, value: f64) -> Self {
        self.value = value;
        self
    }

    pub fn range(mut self, min: f64, max: f64) -> Self {
        self.min = min;
        self.max = max;
        self
    }

    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    pub fn decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    pub fn default_value(mut self, default_value: f64) -> Self {
        self.default_value = Some(default_value);
        self
    }

    pub fn unit(mut self, unit: impl Into<SharedString>) -> Self {
        self.unit = unit.into();
        self
    }

    pub fn formatted_value(mut self, formatted: impl Into<SharedString>) -> Self {
        self.formatted_value = Some(formatted.into());
        self
    }

    pub fn label_width(mut self, width: f32) -> Self {
        self.label_width = width.max(0.0);
        self
    }

    pub fn slider_width(mut self, width: f32) -> Self {
        self.slider_width = width.max(40.0);
        self
    }

    pub fn logarithmic(mut self, logarithmic: bool) -> Self {
        self.logarithmic = logarithmic;
        self
    }

    pub fn bipolar(mut self, bipolar: bool) -> Self {
        self.bipolar = bipolar;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn scroll_requires_alt(mut self, required: bool) -> Self {
        self.scroll_requires_alt = required;
        self
    }

    /// Show inline `NumberInput` stepper when active/focused.
    pub fn editing(mut self, editing: bool) -> Self {
        self.editing = editing;
        self
    }

    pub fn theme(mut self, theme: ParamSliderTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    pub fn on_change(mut self, handler: impl Fn(f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    pub fn on_reset(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_reset = Some(Rc::new(handler));
        self
    }

    fn effective_display(&self) -> String {
        if let Some(formatted) = &self.formatted_value {
            return formatted.to_string();
        }
        let val = if self.value.abs() < 0.5 * 10_f64.powi(-(self.decimals as i32)) {
            0.0
        } else {
            self.value
        };
        let num = format!("{val:.*}", self.decimals);
        if self.unit.is_empty() {
            num
        } else {
            format!("{num} {}", self.unit)
        }
    }
}

impl RenderOnce for ParamSlider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let global_theme = cx.theme();
        let fallback = ParamSliderTheme::from(global_theme.as_ref());
        let theme = self.theme.as_ref().unwrap_or(&fallback);
        let aria = self
            .aria_label
            .clone()
            .unwrap_or_else(|| self.label.clone());
        let display_text = self.effective_display();
        let id_str = self.id.to_string();
        let slider_id = ElementId::from((self.id.clone(), "slider"));
        let input_id = ElementId::from((self.id.clone(), "input"));
        let is_bipolar = self.bipolar && self.min < 0.0 && self.max > 0.0;

        let mut slider = Slider::new(slider_id)
            .value(self.value as f32)
            .range(self.min as f32, self.max as f32)
            .step(self.step.abs() as f32)
            .logarithmic(self.logarithmic && self.min > 0.0)
            .bipolar(is_bipolar)
            .scroll_requires_alt(self.scroll_requires_alt)
            .width(self.slider_width)
            .size(SliderSize::Sm)
            .disabled(self.disabled)
            .theme(theme.slider.clone())
            .aria_label(aria.clone());
        if let Some(on_change) = self.on_change.clone() {
            slider = slider.on_change(move |value, window, cx| {
                on_change(f64::from(value), window, cx);
            });
        }
        if let Some(on_reset) = self.on_reset.clone() {
            slider = slider.on_reset(move |window, cx| on_reset(window, cx));
        } else if let (Some(default_val), Some(on_change)) =
            (self.default_value, self.on_change.clone())
        {
            slider = slider.on_reset(move |window, cx| {
                on_change(default_val, window, cx);
            });
        }

        let design = crate::design::resolve_design(None, cx);
        let value_el = if self.editing && !self.disabled {
            let mut input = NumberInput::new(input_id)
                .value(self.value)
                .min(self.min)
                .max(self.max)
                .step(self.step)
                .decimals(self.decimals)
                .size(NumberInputSize::Xs)
                .theme(theme.number_input.clone())
                .aria_label(aria);
            if !self.unit.is_empty() {
                input = input.unit(self.unit.clone());
            }
            if let Some(on_change) = self.on_change {
                input = input.on_change(move |v, window, cx| on_change(v, window, cx));
            }
            div().flex_none().child(input).into_any_element()
        } else {
            div()
                .flex_none()
                .min_w(px(64.0))
                .text_size(crate::text::TextSize::Xs.to_rems_for_design(&design))
                .font_features(crate::design::tabular_numerals())
                .font_weight(FontWeight::MEDIUM)
                .text_color(if self.disabled {
                    theme.unit
                } else {
                    theme.value
                })
                .whitespace_nowrap()
                .child(display_text)
                .into_any_element()
        };

        div()
            .id(self.id)
            .debug_selector(move || id_str.clone())
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .gap(px(design.spacing.scaled_control_gap()))
            .when(self.disabled, |el| el.opacity(0.6))
            .child(
                div()
                    .w(px(self.label_width))
                    .flex_none()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(crate::text::TextSize::Xs.to_rems_for_design(&design))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.label)
                    .child(self.label),
            )
            .child(div().flex_none().child(slider))
            .child(value_el)
    }
}

#[cfg(test)]
mod tests {
    use super::ParamSlider;

    #[test]
    fn param_slider_formats_value_without_negative_zero() {
        let slider = ParamSlider::new("gain", "Gain")
            .value(-0.01)
            .decimals(1)
            .unit("dB");
        assert_eq!(slider.effective_display(), "0.0 dB");
    }

    #[test]
    fn param_slider_prefers_custom_formatted_value() {
        let slider = ParamSlider::new("ratio", "Ratio")
            .value(4.0)
            .formatted_value("4:1");
        assert_eq!(slider.effective_display(), "4:1");
    }
}
