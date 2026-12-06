//! Color picker component for theme editing
//!
//! Provides an interactive color picker with:
//! - RGB/HSL sliders (clickable bars)
//! - Color preview
//! - RGBA/HSL display

use crate::color::Color;
use crate::{
    Button, ButtonSize, ButtonVariant, HStack, NumberInput, NumberInputSize, StackSpacing, Text,
    TextSize, TextWeight, VStack,
};
use gpui::prelude::{
    Context, FluentBuilder as _, InteractiveElement, IntoElement, ParentElement, Render,
    StatefulInteractiveElement, Styled,
};
use gpui::{
    ClickEvent, ElementId, MouseButton, MouseDownEvent, MouseMoveEvent, Rgba, ScrollWheelEvent,
    SharedString, Window, div, px,
};

/// Color picker mode
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(clippy::upper_case_acronyms)]
pub enum ColorPickerMode {
    #[default]
    RGB,
    HSL,
}

#[derive(Clone, Copy)]
struct ColorSliderDrag {
    mode: ColorPickerMode,
    label: &'static str,
    start_x: f32,
    start_value: f32,
}

fn slider_value_from_drag(
    start_value: f32,
    start_x: f32,
    current_x: f32,
    bar_width: f32,
    max: f32,
) -> f32 {
    (start_value + (current_x - start_x) / bar_width * max).clamp(0.0, max)
}

/// Standalone color picker view for use in dialogs
pub struct ColorPickerView {
    color: Color,
    /// Retained float `(hue, saturation, lightness)` in `[0, 1]` so hitting
    /// `L = 0%`/`100%` or `S = 0%` preserves Hue and Saturation.
    hsl: (f32, f32, f32),
    original_color: Color,
    mode: ColorPickerMode,
    label: SharedString,
    active_drag: Option<ColorSliderDrag>,
}

impl ColorPickerView {
    pub fn new(label: impl Into<SharedString>, color: Color) -> Self {
        Self {
            color,
            hsl: color.to_hsl(),
            original_color: color,
            mode: ColorPickerMode::RGB,
            label: label.into(),
            active_drag: None,
        }
    }

    /// Get current color
    pub fn color(&self) -> Color {
        self.color
    }

    /// Set color
    pub fn set_color(&mut self, color: Color) {
        self.color = color;
        self.hsl = color.to_hsl();
        self.original_color = color;
    }

    fn sync_hsl_from_rgb(&mut self) {
        let (h, s, l) = self.color.to_hsl();
        // Preserve hue on achromatic colors and preserve saturation at black/white.
        let kept_h = if s <= 1e-5 { self.hsl.0 } else { h };
        let kept_s = if l <= 1e-5 || l >= 1.0 - 1e-5 {
            self.hsl.1
        } else {
            s
        };
        self.hsl = (kept_h, kept_s, l);
    }

    fn update_red(&mut self, value: u8, cx: &mut Context<Self>) {
        self.color.r = value;
        self.sync_hsl_from_rgb();
        cx.notify();
    }

    fn update_green(&mut self, value: u8, cx: &mut Context<Self>) {
        self.color.g = value;
        self.sync_hsl_from_rgb();
        cx.notify();
    }

    fn update_blue(&mut self, value: u8, cx: &mut Context<Self>) {
        self.color.b = value;
        self.sync_hsl_from_rgb();
        cx.notify();
    }

    fn update_alpha(&mut self, value: u8, cx: &mut Context<Self>) {
        self.color.a = value;
        cx.notify();
    }

    fn update_hue(&mut self, value: f32, cx: &mut Context<Self>) {
        self.hsl.0 = value.clamp(0.0, 1.0);
        let (h, s, l) = self.hsl;
        self.color = Color::from_hsl(h, s, l).with_alpha(f32::from(self.color.a) / 255.0);
        cx.notify();
    }

    fn update_saturation(&mut self, value: f32, cx: &mut Context<Self>) {
        self.hsl.1 = value.clamp(0.0, 1.0);
        let (h, s, l) = self.hsl;
        self.color = Color::from_hsl(h, s, l).with_alpha(f32::from(self.color.a) / 255.0);
        cx.notify();
    }

    fn update_lightness(&mut self, value: f32, cx: &mut Context<Self>) {
        self.hsl.2 = value.clamp(0.0, 1.0);
        let (h, s, l) = self.hsl;
        self.color = Color::from_hsl(h, s, l).with_alpha(f32::from(self.color.a) / 255.0);
        cx.notify();
    }

    fn toggle_mode(&mut self, cx: &mut Context<Self>) {
        self.mode = match self.mode {
            ColorPickerMode::RGB => ColorPickerMode::HSL,
            ColorPickerMode::HSL => ColorPickerMode::RGB,
        };
        cx.notify();
    }

    fn reset_color(&mut self, cx: &mut Context<Self>) {
        self.color = self.original_color;
        self.hsl = self.original_color.to_hsl();
        cx.notify();
    }

    /// Render a slider with full mouse interaction support:
    /// - Drag left or right to adjust the value
    /// - Enter an exact value in the adjacent number input
    /// - Scroll wheel to adjust value (shift for fine control)
    /// - Double-click to reset to default
    fn render_slider(
        &self,
        label: &'static str,
        value: f32,
        max: f32,
        default_value: f32,
        fill_color: Option<Rgba>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mode = self.mode;
        let ratio = value / max;
        let bar_width = 200.0;
        let channel_id = ElementId::from((ElementId::View(cx.entity_id()), label));
        let track_id = ElementId::from((channel_id.clone(), "track"));
        let input_id = ElementId::from((channel_id, "input"));

        // Track colors
        let track_bg = Rgba {
            r: 0.2,
            g: 0.2,
            b: 0.2,
            a: 1.0,
        };
        let fill_bg = fill_color.unwrap_or(Rgba {
            r: 0.0,
            g: 0.48,
            b: 0.8,
            a: 1.0,
        });

        let entity = cx.entity().clone();

        HStack::new()
            .spacing(StackSpacing::Sm)
            .child(
                div()
                    .w(px(24.0))
                    .child(Text::new(label).size(TextSize::Sm).weight(TextWeight::Bold)),
            )
            .child(
                div()
                    .id(track_id)
                    .w(px(bar_width))
                    .h(px(20.0))
                    .bg(track_bg)
                    .rounded(px(4.0))
                    .relative()
                    .cursor_ew_resize()
                    // Fill indicator
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .h_full()
                            .w(px(bar_width * ratio))
                            .bg(fill_bg)
                            .rounded(px(4.0)),
                    )
                    // Thumb indicator
                    .child(
                        div()
                            .absolute()
                            .top(px(2.0))
                            .left(px((bar_width * ratio - 8.0).max(0.0).min(bar_width - 16.0)))
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .bg(Rgba {
                                r: 1.0,
                                g: 1.0,
                                b: 1.0,
                                a: 1.0,
                            })
                            .border_2()
                            .border_color(fill_bg)
                            .shadow_sm(),
                    )
                    // Record absolute pointer position and use movement deltas, so
                    // the picker works regardless of where it is embedded.
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            this.active_drag = Some(ColorSliderDrag {
                                mode,
                                label,
                                start_x: event.position.x.into(),
                                start_value: value,
                            });
                            cx.stop_propagation();
                        }),
                    )
                    // Mouse move while pressed - drag to change value
                    .on_mouse_move(
                        cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                            if event.pressed_button != Some(MouseButton::Left) {
                                return;
                            }
                            let Some(drag) = this
                                .active_drag
                                .filter(|drag| drag.mode == mode && drag.label == label)
                            else {
                                return;
                            };
                            let new_val = slider_value_from_drag(
                                drag.start_value,
                                drag.start_x,
                                event.position.x.into(),
                                bar_width,
                                max,
                            );
                            Self::apply_slider_value(this, mode, label, new_val, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.active_drag = None;
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, _cx| {
                            this.active_drag = None;
                        }),
                    )
                    // Double-click to reset
                    .on_click(cx.listener(move |this, event: &ClickEvent, _window, cx| {
                        if event.click_count() == 2 {
                            Self::apply_slider_value(this, mode, label, default_value, cx);
                        }
                    }))
                    // Scroll wheel - adjust value (shift for fine control)
                    .on_scroll_wheel(cx.listener(
                        move |this, event: &ScrollWheelEvent, _window, cx| {
                            // Get scroll delta
                            let delta_y: f32 = match event.delta {
                                gpui::ScrollDelta::Pixels(point) => point.y.into(),
                                gpui::ScrollDelta::Lines(point) => point.y * 20.0,
                            };

                            if delta_y.abs() < 0.0001 {
                                return;
                            }

                            // Scroll up (negative delta) = increase, scroll down = decrease
                            let direction = if delta_y < 0.0 { 1.0 } else { -1.0 };

                            // Step size: 5% normally, 0.5% with shift
                            let step_percent = if event.modifiers.shift { 0.005 } else { 0.05 };
                            let step = max * step_percent;

                            let new_val = (value + direction * step).clamp(0.0, max);
                            Self::apply_slider_value(this, mode, label, new_val, cx);
                        },
                    )),
            )
            .child(
                NumberInput::new(input_id)
                    .value(f64::from(value))
                    .min(0.0)
                    .max(f64::from(max))
                    .step(1.0)
                    .decimals(0)
                    .size(NumberInputSize::Sm)
                    .width(72.0)
                    .on_change(move |new_val, _window, cx| {
                        entity.update(cx, |this, cx| {
                            Self::apply_slider_value(this, mode, label, new_val as f32, cx);
                        });
                    }),
            )
            .build()
    }

    /// Apply a slider value to the appropriate color component
    fn apply_slider_value(
        this: &mut Self,
        mode: ColorPickerMode,
        label: &'static str,
        new_val: f32,
        cx: &mut Context<Self>,
    ) {
        match (mode, label) {
            (ColorPickerMode::RGB, "R") => {
                this.update_red(new_val.round().clamp(0.0, 255.0) as u8, cx);
            }
            (ColorPickerMode::RGB, "G") => {
                this.update_green(new_val.round().clamp(0.0, 255.0) as u8, cx);
            }
            (ColorPickerMode::RGB, "B") => {
                this.update_blue(new_val.round().clamp(0.0, 255.0) as u8, cx);
            }
            (ColorPickerMode::HSL, "H") => this.update_hue(new_val / 360.0, cx),
            (ColorPickerMode::HSL, "S") => this.update_saturation(new_val / 100.0, cx),
            (ColorPickerMode::HSL, "L") => this.update_lightness(new_val / 100.0, cx),
            (_, "A") => this.update_alpha(new_val.round().clamp(0.0, 255.0) as u8, cx),
            _ => {}
        }
    }
}

impl Render for ColorPickerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(drag) = self.active_drag {
            let entity = cx.entity().clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, _window, cx| {
                if phase != gpui::DispatchPhase::Bubble {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    entity.update(cx, |this, _| this.active_drag = None);
                    return;
                }
                let max = match (drag.mode, drag.label) {
                    (ColorPickerMode::HSL, "H") => 360.0,
                    (ColorPickerMode::HSL, "S" | "L") => 100.0,
                    _ => 255.0,
                };
                let new_val = slider_value_from_drag(
                    drag.start_value,
                    drag.start_x,
                    event.position.x.into(),
                    200.0,
                    max,
                );
                entity.update(cx, |this, cx| {
                    Self::apply_slider_value(this, drag.mode, drag.label, new_val, cx);
                });
            });
            let entity_up = cx.entity().clone();
            window.on_mouse_event(move |_event: &gpui::MouseUpEvent, phase, _window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    entity_up.update(cx, |this, _| this.active_drag = None);
                }
            });
        }

        let color = self.color;
        let original = self.original_color;
        let hex_string = color.to_hex_string();
        let mode = self.mode;
        let (h, s, l) = self.hsl;
        let (orig_h, orig_s, orig_l) = original.to_hsl();

        div()
            .flex()
            .flex_col()
            .gap_4()
            .p_4()
            .min_w(px(400.0))
            // Header
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(
                        Text::new(self.label.clone())
                            .size(TextSize::Lg)
                            .weight(TextWeight::Bold),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new(
                            "mode-toggle",
                            if mode == ColorPickerMode::RGB {
                                "Switch to HSL"
                            } else {
                                "Switch to RGB"
                            },
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .build()
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _window, cx| {
                                this.toggle_mode(cx);
                            },
                        )),
                    )
                    .build(),
            )
            // Color comparison
            .child(
                HStack::new()
                    .spacing(StackSpacing::Lg)
                    .child(
                        VStack::new()
                            .spacing(StackSpacing::Xs)
                            .child(Text::new("Original").size(TextSize::Xs))
                            .child(
                                div()
                                    .w(px(80.0))
                                    .h(px(60.0))
                                    .rounded_lg()
                                    .bg(original.to_rgba())
                                    .border_1()
                                    .border_color(Rgba {
                                        r: 0.4,
                                        g: 0.4,
                                        b: 0.4,
                                        a: 1.0,
                                    }),
                            )
                            .build(),
                    )
                    .child(
                        VStack::new()
                            .spacing(StackSpacing::Xs)
                            .child(Text::new("New").size(TextSize::Xs))
                            .child(
                                div()
                                    .w(px(80.0))
                                    .h(px(60.0))
                                    .rounded_lg()
                                    .bg(color.to_rgba())
                                    .border_1()
                                    .border_color(Rgba {
                                        r: 0.4,
                                        g: 0.4,
                                        b: 0.4,
                                        a: 1.0,
                                    }),
                            )
                            .build(),
                    )
                    .child(
                        VStack::new()
                            .spacing(StackSpacing::Xs)
                            .child(
                                Text::new(SharedString::from(format!("Hex: {hex_string}")))
                                    .size(TextSize::Sm)
                                    .weight(TextWeight::Bold),
                            )
                            .child(
                                Text::new(SharedString::from(format!(
                                    "RGBA: {}, {}, {}, {}",
                                    color.r, color.g, color.b, color.a
                                )))
                                .size(TextSize::Sm),
                            )
                            .child(
                                Text::new(SharedString::from(format!(
                                    "HSL: {:.0}°, {:.0}%, {:.0}%",
                                    h * 360.0,
                                    s * 100.0,
                                    l * 100.0
                                )))
                                .size(TextSize::Sm),
                            )
                            .build(),
                    )
                    .build(),
            )
            // Sliders
            .child(
                VStack::new()
                    .spacing(StackSpacing::Sm)
                    .when(mode == ColorPickerMode::RGB, |el| {
                        el.child(self.render_slider(
                            "R",
                            f32::from(color.r),
                            255.0,
                            f32::from(original.r),
                            Some(Rgba {
                                r: 1.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            }),
                            cx,
                        ))
                        .child(self.render_slider(
                            "G",
                            f32::from(color.g),
                            255.0,
                            f32::from(original.g),
                            Some(Rgba {
                                r: 0.0,
                                g: 1.0,
                                b: 0.0,
                                a: 1.0,
                            }),
                            cx,
                        ))
                        .child(self.render_slider(
                            "B",
                            f32::from(color.b),
                            255.0,
                            f32::from(original.b),
                            Some(Rgba {
                                r: 0.0,
                                g: 0.0,
                                b: 1.0,
                                a: 1.0,
                            }),
                            cx,
                        ))
                    })
                    .when(mode == ColorPickerMode::HSL, |el| {
                        el.child(self.render_slider(
                            "H",
                            h * 360.0,
                            360.0,
                            orig_h * 360.0,
                            Some(Rgba {
                                r: 1.0,
                                g: 0.0,
                                b: 0.5,
                                a: 1.0,
                            }),
                            cx,
                        ))
                        .child(self.render_slider(
                            "S",
                            s * 100.0,
                            100.0,
                            orig_s * 100.0,
                            Some(Rgba {
                                r: 0.0,
                                g: 0.7,
                                b: 1.0,
                                a: 1.0,
                            }),
                            cx,
                        ))
                        .child(self.render_slider(
                            "L",
                            l * 100.0,
                            100.0,
                            orig_l * 100.0,
                            Some(Rgba {
                                r: 0.5,
                                g: 0.5,
                                b: 0.5,
                                a: 1.0,
                            }),
                            cx,
                        ))
                    })
                    .child(self.render_slider(
                        "A",
                        f32::from(color.a),
                        255.0,
                        f32::from(original.a),
                        Some(Rgba {
                            r: 0.8,
                            g: 0.8,
                            b: 0.8,
                            a: 1.0,
                        }),
                        cx,
                    ))
                    .build(),
            )
            // Reset button
            .child(
                HStack::new()
                    .spacing(StackSpacing::Md)
                    .child(
                        Button::new("reset-color", "Reset to Original")
                            .variant(ButtonVariant::Ghost)
                            .size(ButtonSize::Sm)
                            .build()
                            .on_click(cx.listener(|this, _: &ClickEvent, _window, cx| {
                                this.reset_color(cx);
                            })),
                    )
                    .build(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::slider_value_from_drag;

    #[test]
    fn slider_drag_uses_pointer_delta_and_clamps_to_channel_range() {
        assert_eq!(
            slider_value_from_drag(100.0, 500.0, 600.0, 200.0, 255.0),
            227.5
        );
        assert_eq!(
            slider_value_from_drag(100.0, 500.0, 200.0, 200.0, 255.0),
            0.0
        );
        assert_eq!(
            slider_value_from_drag(100.0, 500.0, 900.0, 200.0, 255.0),
            255.0
        );
    }
}
