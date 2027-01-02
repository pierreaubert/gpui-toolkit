//! Slider component for selecting numeric values within a range
//!
//! Features:
//! - Drag support: click and drag the thumb or anywhere on the track
//! - Scroll wheel: scroll up/down to adjust value (shift for fine control)
//! - Double-click to reset to default
//! - Keyboard navigation (when focused):
//!   - Arrow Up/Right: increase value (5%)
//!   - Arrow Down/Left: decrease value (5%)
//!   - Page Up: increase value (10%)
//!   - Page Down: decrease value (10%)
//!   - Home: set to minimum
//!   - End: set to maximum
//! - Value snapping with step parameter

use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::interaction::{
    DragState, InteractionConfig, handle_drag, handle_keyboard, handle_scroll,
};
use crate::scale::Scale;
use crate::theme::ThemeExt;
use crate::validation::{Validate, ValidationError};
use gpui::{
    App, ElementId, FocusHandle, InteractiveElement, IntoElement, MouseButton, MouseMoveEvent,
    RenderOnce, Rgba, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use gpui::prelude::ParentElement;
use gpui_design::DesignSystem;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Debug)]
struct SliderInteractionState {
    focus: FocusHandle,
    value: f32,
    track_origin_x: Option<f32>,
    drag: Option<DragState>,
}

mod slider_size;
mod types;

pub use slider_size::SliderSize;
pub use types::SliderTheme;
/// A slider component for selecting numeric values
///
/// Supports:
/// - Mouse drag on track or thumb
/// - Scroll wheel adjustment (shift for fine-grained control)
/// - Double-click to reset to default
/// - Keyboard arrow keys (when focused)
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    value: f32,
    min: f32,
    max: f32,
    step: Option<f32>,
    scale: Scale,
    size: SliderSize,
    disabled: bool,
    show_value: bool,
    bipolar: bool,
    scroll_requires_alt: bool,
    label: Option<SharedString>,
    width: f32,
    on_change: Option<Rc<dyn Fn(f32, &mut Window, &mut App) + 'static>>,
    on_drag_start: Option<Rc<dyn Fn(f32, f32, &mut Window, &mut App) + 'static>>,
    on_drag_end: Option<Rc<dyn Fn(f32, &mut Window, &mut App) + 'static>>,
    on_reset: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    track_color: Option<Rgba>,
    fill_color: Option<Rgba>,
    thumb_color: Option<Rgba>,
    theme: Option<SliderTheme>,
    design: Option<Arc<DesignSystem>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
}

impl Slider {
    /// Create a new slider with the given ID
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            value: 0.0,
            min: 0.0,
            max: 100.0,
            step: None,
            scale: Scale::Linear,
            size: SliderSize::default(),
            disabled: false,
            show_value: false,
            bipolar: false,
            scroll_requires_alt: false,
            label: None,
            width: 200.0,
            on_change: None,
            on_drag_start: None,
            on_drag_end: None,
            on_reset: None,
            track_color: None,
            fill_color: None,
            thumb_color: None,
            theme: None,
            design: None,
            aria_label: None,
            aria_role: None,
        }
    }

    /// Set an explicit ARIA label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Slider)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Draw the active fill from zero toward the current value when `min < 0 < max`.
    pub fn bipolar(mut self, bipolar: bool) -> Self {
        self.bipolar = bipolar;
        self
    }

    /// Require Alt/Option for wheel edits, allowing ordinary scrolling through the control.
    ///
    /// Defaults to false. Drag and keyboard interaction are unaffected.
    ///
    /// # Examples
    /// ```
    /// use gpui_ui_kit::Slider;
    /// let slider = Slider::new("scrollable-parameter").scroll_requires_alt(true);
    /// ```
    pub fn scroll_requires_alt(mut self, required: bool) -> Self {
        self.scroll_requires_alt = required;
        self
    }

    /// Set the current value
    pub fn value(mut self, value: f32) -> Self {
        self.value = value;
        self
    }

    /// Set the minimum value
    ///
    /// # Panics
    /// Panics if min > max after this call
    pub fn min(mut self, min: f32) -> Self {
        self.min = min;
        self
    }

    /// Set the maximum value
    ///
    /// # Panics
    /// Panics if min > max after this call
    pub fn max(mut self, max: f32) -> Self {
        self.max = max;
        self
    }

    /// Set both min and max values at once
    ///
    /// # Panics
    /// Panics if min > max
    pub fn range(mut self, min: f32, max: f32) -> Self {
        assert!(
            min <= max,
            "Slider range invalid: min ({min}) > max ({max})"
        );
        self.min = min;
        self.max = max;
        self
    }

    /// Set the step size for snapping
    pub fn step(mut self, step: f32) -> Self {
        self.step = Some(step);
        self
    }

    /// Use logarithmic positions while keeping values in their original units.
    ///
    /// Nonpositive ranges fall back to linear positions. This affects pointer,
    /// scroll, and keyboard interaction; callbacks and accessibility retain
    /// the configured value and range.
    pub fn logarithmic(mut self, logarithmic: bool) -> Self {
        self.scale = if logarithmic {
            Scale::Logarithmic
        } else {
            Scale::Linear
        };
        self
    }

    fn effective_scale(&self) -> Scale {
        if self.min > 0.0 {
            self.scale
        } else {
            Scale::Linear
        }
    }

    /// Set the slider size
    pub fn size(mut self, size: SliderSize) -> Self {
        self.size = size;
        self
    }

    /// Set disabled state
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Show the current value as text
    pub fn show_value(mut self, show: bool) -> Self {
        self.show_value = show;
        self
    }

    /// Set a label for the slider
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Set the width of the slider in pixels
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Set the change handler
    ///
    /// The handler receives the new value by value.
    pub fn on_change(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Set the change handler with a reference argument
    ///
    /// This variant is useful when using `cx.listener()` which passes a reference.
    pub fn on_change_ref(
        mut self,
        handler: impl Fn(&f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(move |value, window, app| {
            handler(&value, window, app);
        }));
        self
    }

    /// Set drag start handler (called on mouse down with x position and current value)
    ///
    /// Use this to track dragging state in your app. When dragging, you should
    /// calculate the new value based on mouse position and call the `on_change` handler.
    pub fn on_drag_start(
        mut self,
        handler: impl Fn(f32, f32, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_drag_start = Some(Rc::new(handler));
        self
    }

    /// Called when pointer dragging commits the slider value on mouse release.
    pub fn on_drag_end(mut self, handler: impl Fn(f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_drag_end = Some(Rc::new(handler));
        self
    }

    /// Set reset handler (called on double-click)
    pub fn on_reset(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_reset = Some(Rc::new(handler));
        self
    }

    /// Helper to snap a value to the step size
    /// Note: Currently unused, kept for potential future use
    #[allow(dead_code)]
    fn snap_value(&self, value: f32) -> f32 {
        if let Some(step) = self.step.filter(|step| step.is_finite() && *step > 0.0) {
            let steps = ((value - self.min) / step).round();
            (self.min + steps * step).clamp(self.min, self.max)
        } else {
            value.clamp(self.min, self.max)
        }
    }

    fn clamped_value(&self) -> f32 {
        self.value.clamp(self.min, self.max)
    }

    fn interaction_config(&self) -> InteractionConfig {
        InteractionConfig::horizontal(
            f64::from(self.min),
            f64::from(self.max),
            self.effective_scale(),
            self.width,
        )
    }

    fn clone_for_calculation(&self) -> Self {
        Self {
            id: self.id.clone(),
            value: self.value,
            min: self.min,
            max: self.max,
            step: self.step,
            scale: self.scale,
            size: self.size,
            disabled: self.disabled,
            show_value: self.show_value,
            bipolar: self.bipolar,
            scroll_requires_alt: self.scroll_requires_alt,
            label: self.label.clone(),
            width: self.width,
            on_change: None,
            on_drag_start: None,
            on_drag_end: None,
            on_reset: None,
            track_color: self.track_color,
            fill_color: self.fill_color,
            thumb_color: self.thumb_color,
            theme: self.theme.clone(),
            design: self.design.clone(),
            aria_label: self.aria_label.clone(),
            aria_role: self.aria_role,
        }
    }

    /// Set the track color
    pub fn track_color(mut self, color: impl Into<Rgba>) -> Self {
        self.track_color = Some(color.into());
        self
    }

    /// Set the fill color
    pub fn fill_color(mut self, color: impl Into<Rgba>) -> Self {
        self.fill_color = Some(color.into());
        self
    }

    /// Set the thumb color
    pub fn thumb_color(mut self, color: impl Into<Rgba>) -> Self {
        self.thumb_color = Some(color.into());
        self
    }

    /// Set the slider theme (applies all colors at once)
    pub fn theme(mut self, theme: SliderTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Override the design system used for track and thumb sizing.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }
}

impl RenderOnce for Slider {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.value = self.clamped_value();

        let native_label = self
            .aria_label
            .clone()
            .or_else(|| self.label.clone())
            .unwrap_or_default();
        let native_props = AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Slider))
            .maybe_state(self.disabled, AriaState::Disabled)
            .value_range(
                f64::from(self.value),
                f64::from(self.min),
                f64::from(self.max),
            );
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: native_label.clone(),
            props: native_props.clone(),
        });

        let design = crate::design::resolve_design(self.design.clone(), cx);
        let track_height = self.size.track_height_with_design(&design);
        let thumb_size = self.size.thumb_size_with_design(&design);
        let width = self.width;

        let global_theme = cx.theme();
        let global_slider_theme = SliderTheme::from(global_theme.as_ref());
        let theme = self.theme.as_ref().unwrap_or(&global_slider_theme);
        let track_color = self.track_color.unwrap_or(theme.track);
        let fill_color = self.fill_color.unwrap_or(theme.fill);
        let thumb_color = self.thumb_color.unwrap_or(theme.thumb);
        let thumb_hover = theme.thumb_hover;
        let label_color = theme.label;
        let value_color = theme.value;
        let disabled_label = theme.disabled_label;
        let disabled_fill = theme.disabled_fill;

        let progress = self.effective_scale().value_to_normalized(
            f64::from(self.value),
            f64::from(self.min),
            f64::from(self.max),
        ) as f32;

        let is_bipolar = self.bipolar && self.min < 0.0 && self.max > 0.0;
        let zero_progress = if is_bipolar {
            self.effective_scale().value_to_normalized(
                0.0,
                f64::from(self.min),
                f64::from(self.max),
            ) as f32
        } else {
            0.0
        };
        let (fill_left, fill_width) = bipolar_fill_span(width, progress, zero_progress, is_bipolar);
        let max_thumb_left = (width - thumb_size).max(0.0);
        let thumb_left = ((width * progress) - (thumb_size / 2.0)).clamp(0.0, max_thumb_left);
        let thumb_id = ElementId::from((self.id.clone(), "thumb"));

        // Keep focus and measured track origin across value-driven panel redraws.
        let initial_value = self.value;
        let interaction_state = window.use_keyed_state(
            ElementId::from((self.id.clone(), "slider-focus")),
            cx,
            move |_, cx| SliderInteractionState {
                focus: cx.focus_handle(),
                value: initial_value,
                track_origin_x: None,
                drag: None,
            },
        );
        // Consecutive gestures can arrive before the application's next render.
        // A render always rebases their local intent on the authoritative value.
        interaction_state.update(cx, |state, _| state.value = self.value);
        let focus_handle = interaction_state.read(cx).focus.clone();
        let mut container = div().flex().flex_col().gap_1();

        if self.label.is_some() || self.show_value {
            let mut label_row = div().flex().justify_between().w(px(width)).text_sm();

            if let Some(label) = &self.label {
                label_row = label_row.child(
                    div()
                        .text_color(if self.disabled {
                            disabled_label
                        } else {
                            label_color
                        })
                        .child(label.clone()),
                );
            }

            if self.show_value {
                let value_label = format!("{:.1}", self.value);
                label_row = label_row.child(div().text_color(value_color).child(value_label));
            }

            container = container.child(label_row);
        }

        let debug_id = self.id.clone();
        let mut track = div()
            .id(self.id.clone())
            .debug_selector(move || debug_id.to_string())
            .key_context("SliderControl")
            .track_focus(&focus_handle)
            .focusable()
            .w(px(width))
            .h(px(thumb_size))
            .flex()
            .items_center()
            .relative()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .w_full()
                    .h(px(track_height))
                    .rounded(px(track_height / 2.0))
                    .bg(track_color),
            )
            .child(
                div()
                    .absolute()
                    .left(px(fill_left))
                    .w(px(fill_width))
                    .h(px(track_height))
                    .rounded(px(track_height / 2.0))
                    .bg(if self.disabled {
                        disabled_fill
                    } else {
                        fill_color
                    }),
            )
            .children(is_bipolar.then(|| {
                div()
                    .absolute()
                    .left(px((width * zero_progress - 0.5).clamp(0.0, width)))
                    .w(px(1.0))
                    .h(px((track_height + 4.0).min(thumb_size)))
                    .bg(label_color)
            }))
            .child({
                let mut thumb = div()
                    .id(thumb_id)
                    .absolute()
                    .left(px(thumb_left))
                    .w(px(thumb_size))
                    .h(px(thumb_size))
                    .rounded_full()
                    .bg(thumb_color)
                    .border_2()
                    .border_color(if self.disabled {
                        disabled_fill
                    } else {
                        fill_color
                    })
                    .shadow_sm();
                if !self.disabled {
                    thumb = thumb.hover(|s| s.bg(thumb_hover));
                }
                thumb
            });

        if self.disabled {
            track = track.cursor_not_allowed();
        } else {
            track = track.cursor_ew_resize();
        }

        if !self.disabled {
            let state_down = interaction_state.clone();
            let state_drag = interaction_state.clone();
            let state_drag_end = interaction_state.clone();
            let state_scroll = interaction_state.clone();
            let state_key = interaction_state.clone();
            let config_drag = self.interaction_config();
            let config_drag_end = self.interaction_config();
            let config_scroll = self.interaction_config();
            let scroll_requires_alt = self.scroll_requires_alt;
            let config_key = self.interaction_config();
            let on_change_down = self.on_change.clone();
            let on_change_drag = self.on_change.clone();
            let on_change_scroll = self.on_change.clone();
            let on_change_key = self.on_change.clone();
            let on_drag_start = self.on_drag_start.clone();
            let on_drag_end = self.on_drag_end.clone();
            let on_drag_end_down = on_drag_end.clone();
            let on_reset = self.on_reset.clone();
            let snap_slider = Slider {
                on_change: None,
                on_drag_start: None,
                on_drag_end: None,
                on_reset: None,
                ..self.clone_for_calculation()
            };
            let snap_down = snap_slider.clone_for_calculation();
            let snap_drag = snap_slider.clone_for_calculation();
            let snap_drag_end = snap_slider.clone_for_calculation();
            let snap_scroll = snap_slider.clone_for_calculation();
            let snap_key = snap_slider.clone_for_calculation();
            let focus_down = focus_handle.clone();
            let focus_hover = focus_handle.clone();
            let state_for_bounds = interaction_state.clone();

            track = track
                .child(
                    gpui::canvas(
                        move |bounds, _, cx| {
                            let ox: f32 = bounds.origin.x.into();
                            state_for_bounds.update(cx, |s, _| s.track_origin_x = Some(ox));
                        },
                        |_, (), _, _| {},
                    )
                    .absolute()
                    .inset_0(),
                )
                .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                    cx.stop_propagation();
                    focus_down.focus(window, cx);
                    let click_x: f32 = event.position.x.into();
                    let (mut value_at_press, track_ox) = {
                        let s = state_down.read(cx);
                        (s.value, s.track_origin_x)
                    };

                    // Jump immediately when clicking the track outside the current thumb.
                    if let Some(origin_x) = track_ox
                        && width > 0.0
                    {
                        let local_x = click_x - origin_x;
                        let cur_norm = snap_down.effective_scale().value_to_normalized(
                            f64::from(value_at_press),
                            f64::from(snap_down.min),
                            f64::from(snap_down.max),
                        ) as f32;
                        let cur_thumb =
                            ((width * cur_norm) - (thumb_size / 2.0)).clamp(0.0, max_thumb_left);
                        let on_thumb = local_x >= cur_thumb && local_x <= cur_thumb + thumb_size;
                        if !on_thumb && (0.0..=width).contains(&local_x) {
                            let norm = f64::from((local_x / width).clamp(0.0, 1.0));
                            let raw = snap_down.effective_scale().normalized_to_value(
                                norm,
                                f64::from(snap_down.min),
                                f64::from(snap_down.max),
                            ) as f32;
                            let jumped = snap_down.snap_value(raw);
                            if (jumped - value_at_press).abs() > f32::EPSILON {
                                value_at_press = jumped;
                                state_down.update(cx, |s, _| s.value = jumped);
                                if let Some(ref handler) = on_change_down {
                                    handler(jumped, window, cx);
                                }
                            }
                        }
                    }

                    if let Some(ref handler) = on_drag_start {
                        handler(click_x, value_at_press, window, cx);
                    }

                    if on_change_down.is_some() || on_drag_end_down.is_some() {
                        state_down.update(cx, |s, _| {
                            s.drag = Some(DragState {
                                start_pos: click_x,
                                start_value: f64::from(value_at_press),
                            });
                        });
                    }
                })
                .on_mouse_move(move |event: &MouseMoveEvent, window: &mut Window, cx| {
                    if event.pressed_button == Some(MouseButton::Left)
                        && !focus_hover.is_focused(window)
                    {
                        focus_hover.focus(window, cx);
                    }

                    if event.pressed_button != Some(MouseButton::Left) {
                        return;
                    }

                    let Some(state) = state_drag.read(cx).drag else {
                        return;
                    };
                    let current_x: f32 = event.position.x.into();
                    if let Some(value) = handle_drag(current_x, &state, &config_drag)
                        && let Some(ref handler) = on_change_drag
                    {
                        cx.stop_propagation();
                        let value = snap_drag.snap_value(value as f32);
                        state_drag.update(cx, |state, _| state.value = value);
                        handler(value, window, cx);
                    }
                })
                .on_mouse_up(MouseButton::Left, move |event, window, cx| {
                    let drag_state = state_drag_end.update(cx, |state, _| state.drag.take());
                    if let Some(state) = drag_state
                        && let Some(ref handler) = on_drag_end
                    {
                        let release_x: f32 = event.position.x.into();
                        let value = handle_drag(release_x, &state, &config_drag_end)
                            .unwrap_or(state.start_value)
                            as f32;
                        let value = snap_drag_end.snap_value(value);
                        state_drag_end.update(cx, |state, _| state.value = value);
                        handler(value, window, cx);
                    }
                    cx.stop_propagation();
                })
                .on_scroll_wheel(move |event, window, cx| {
                    if scroll_requires_alt && !event.modifiers.alt {
                        return;
                    }
                    if let Some(value) = handle_scroll(
                        &event.delta,
                        &event.modifiers,
                        f64::from(state_scroll.read(cx).value),
                        &config_scroll,
                    ) && let Some(ref handler) = on_change_scroll
                    {
                        cx.stop_propagation();
                        let value = snap_scroll.snap_value(value as f32);
                        state_scroll.update(cx, |state, _| state.value = value);
                        handler(value, window, cx);
                    }
                })
                .on_key_down(move |event, window, cx| {
                    if let Some(value) = handle_keyboard(
                        event.keystroke.key.as_str(),
                        &event.keystroke.modifiers,
                        f64::from(state_key.read(cx).value),
                        &config_key,
                    ) && let Some(ref handler) = on_change_key
                    {
                        cx.stop_propagation();
                        let value = snap_key.snap_value(value as f32);
                        state_key.update(cx, |state, _| state.value = value);
                        handler(value, window, cx);
                    }
                });

            if let Some(reset_handler) = on_reset {
                track = track.on_click(move |event, window, cx| {
                    if event.click_count() == 2 {
                        reset_handler(window, cx);
                    }
                });
            }

            let a11y_config = self.interaction_config();
            let a11y_increment_handler = self.on_change.clone();
            let a11y_decrement_handler = self.on_change.clone();
            let a11y_increment_snap = self.clone_for_calculation();
            let a11y_decrement_snap = self.clone_for_calculation();
            let a11y_increment_state = interaction_state.clone();
            let a11y_decrement_state = interaction_state.clone();
            let a11y_increment_config = a11y_config.clone();
            track = track.on_a11y_action(
                gpui::AccessibleAction::Increment,
                move |_data, window, cx| {
                    if let Some(value) = handle_keyboard(
                        "right",
                        &gpui::Modifiers::default(),
                        f64::from(a11y_increment_state.read(cx).value),
                        &a11y_increment_config,
                    ) && let Some(ref handler) = a11y_increment_handler
                    {
                        let value = a11y_increment_snap.snap_value(value as f32);
                        a11y_increment_state.update(cx, |state, _| state.value = value);
                        handler(value, window, cx);
                    }
                },
            );
            track = track.on_a11y_action(
                gpui::AccessibleAction::Decrement,
                move |_data, window, cx| {
                    if let Some(value) = handle_keyboard(
                        "left",
                        &gpui::Modifiers::default(),
                        f64::from(a11y_decrement_state.read(cx).value),
                        &a11y_config,
                    ) && let Some(ref handler) = a11y_decrement_handler
                    {
                        let value = a11y_decrement_snap.snap_value(value as f32);
                        a11y_decrement_state.update(cx, |state, _| state.value = value);
                        handler(value, window, cx);
                    }
                },
            );
        }

        container.child(apply_native_accessibility(
            track,
            native_label,
            &native_props,
        ))
    }
}

impl Validate for Slider {
    /// Validate the slider range config.
    ///
    /// Reports `min` when the range is inverted, `value` when it falls
    /// outside `[min, max]`, and `step` when a non-positive step is set.
    fn validate(&self) -> Result<(), Vec<ValidationError>> {
        let mut errors = Vec::new();

        if self.min > self.max {
            errors.push(ValidationError::new(
                "min",
                format!("min ({}) must be <= max ({})", self.min, self.max),
            ));
        }
        if self.min <= self.max && !(self.min..=self.max).contains(&self.value) {
            errors.push(ValidationError::new(
                "value",
                format!(
                    "value ({}) must be within [min, max] ([{}, {}])",
                    self.value, self.min, self.max
                ),
            ));
        }
        if let Some(step) = self.step
            && step <= 0.0
        {
            errors.push(ValidationError::new(
                "step",
                format!("step ({step}) must be positive"),
            ));
        }

        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
}

fn bipolar_fill_span(width: f32, progress: f32, zero_progress: f32, bipolar: bool) -> (f32, f32) {
    if bipolar {
        let start = (width * progress.min(zero_progress)).clamp(0.0, width);
        let end = (width * progress.max(zero_progress)).clamp(0.0, width);
        (start, (end - start).max(0.0))
    } else {
        (0.0, (width * progress).clamp(0.0, width))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_before_range_uses_the_configured_range() {
        let slider = Slider::new("frequency").value(1000.0).range(20.0, 20_000.0);

        assert_eq!(slider.clamped_value(), 1000.0);
    }

    #[test]
    fn value_is_clamped_after_all_builder_options_are_applied() {
        let slider = Slider::new("frequency").value(10.0).range(20.0, 20_000.0);

        assert_eq!(slider.clamped_value(), 20.0);
    }

    #[test]
    fn valid_slider_config_passes_schema_validation() {
        let slider = Slider::new("volume").range(0.0, 100.0).value(75.0);

        slider.validate().unwrap();
        slider.validate_first().unwrap();
        assert!(slider.is_valid());
    }

    #[test]
    fn invalid_slider_config_collects_every_field_failure() {
        // Note: `range()` rejects inverted bounds at build time, so the
        // inverted case is built through the individual setters.
        let slider = Slider::new("broken")
            .min(100.0)
            .max(0.0)
            .value(50.0)
            .step(0.0);

        let errors = slider.validate().expect_err("slider config is invalid");
        assert_eq!(errors.len(), 2);
        assert!(errors.iter().any(|error| error.field.as_ref() == "min"));
        assert!(errors.iter().any(|error| error.field.as_ref() == "step"));
        assert!(!slider.is_valid());

        let first = slider
            .validate_first()
            .expect_err("first failure is an error");
        assert_eq!(first.field.as_ref(), "min");
    }

    #[test]
    fn out_of_range_value_fails_schema_validation() {
        let slider = Slider::new("volume").range(0.0, 100.0).value(150.0);

        let errors = slider.validate().expect_err("value is out of range");
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].field.as_ref(), "value");
    }

    #[test]
    fn bipolar_fill_originates_at_zero() {
        let (left_neg, width_neg) = super::bipolar_fill_span(200.0, 0.25, 0.5, true);
        assert!((left_neg - 50.0).abs() < 1e-4);
        assert!((width_neg - 50.0).abs() < 1e-4);

        let (left_pos, width_pos) = super::bipolar_fill_span(200.0, 0.8, 0.5, true);
        assert!((left_pos - 100.0).abs() < 1e-4);
        assert!((width_pos - 60.0).abs() < 1e-4);

        let (left_uni, width_uni) = super::bipolar_fill_span(200.0, 0.25, 0.0, false);
        assert_eq!(left_uni, 0.0);
        assert!((width_uni - 50.0).abs() < 1e-4);
    }
}
