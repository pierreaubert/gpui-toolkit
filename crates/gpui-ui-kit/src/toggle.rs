//! Toggle/Switch component
//!
//! A toggle switch for boolean values with optional selection highlighting
//! for plugin parameter editing.
//!
//! Features:
//! - Click to toggle state
//! - Space key to toggle when selected
//! - Optional label
//! - Four visual styles: Sliding (iOS capsule), Material `ThumbOnTrack`,
//!   Segmented ([OFF|ON]), and Fluent Pill

use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::theme::ThemeExt;
use gpui::prelude::{
    InteractiveElement, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement, Styled,
};
use gpui::{
    App, Div, ElementId, FontWeight, MouseButton, Rgba, SharedString, Stateful, Window, div, px,
};
use gpui_design::DesignSystem;
use std::sync::Arc;

mod toggle_size;
mod types;

pub use toggle_size::ToggleSize;
pub use types::{ToggleStyle, ToggleTheme};
/// A toggle switch component with optional selection highlighting
#[derive(gpui::IntoElement)]
pub struct Toggle {
    id: ElementId,
    checked: bool,
    label: Option<SharedString>,
    size: ToggleSize,
    style: ToggleStyle,
    disabled: bool,
    selected: bool,
    theme: Option<ToggleTheme>,
    on_change: Option<Box<dyn Fn(bool, &mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
    design: Option<Arc<DesignSystem>>,
}

impl Toggle {
    /// Create a new toggle
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            checked: false,
            label: None,
            size: ToggleSize::default(),
            style: ToggleStyle::default(),
            disabled: false,
            selected: false,
            theme: None,
            on_change: None,
            aria_label: None,
            aria_role: None,
            design: None,
        }
    }

    /// Set the design system (falls back to the app-global design when unset)
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set checked state
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// Set label
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Set size
    pub fn size(mut self, size: ToggleSize) -> Self {
        self.size = size;
        self
    }

    /// Set visual style
    pub fn style(mut self, style: ToggleStyle) -> Self {
        self.style = style;
        self
    }

    /// Set disabled state
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set selected state (for plugin parameter editing)
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Set theme colors
    pub fn theme(mut self, theme: ToggleTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Set change handler
    pub fn on_change(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Set an explicit ARIA label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Switch)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Build into element with theme (uses neutral design fallback)
    pub fn build_with_theme(self, global_theme: &ToggleTheme) -> Stateful<Div> {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        self.build_with_theme_and_design(global_theme, &design)
    }

    /// Build into element with explicit theme and design system
    pub fn build_with_theme_and_design(
        self,
        global_theme: &ToggleTheme,
        design: &DesignSystem,
    ) -> Stateful<Div> {
        let effective_label = self
            .aria_label
            .clone()
            .or_else(|| self.label.clone())
            .unwrap_or_default();
        let native_props = AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Switch))
            .state(AriaState::Checked(self.checked))
            .maybe_state(self.disabled, AriaState::Disabled);
        let mut this = self;
        let style = this.style;

        let element = match this.theme.take() {
            Some(ref theme) => match style {
                ToggleStyle::Sliding => this.build_track(theme, design, ToggleStyle::Sliding),
                ToggleStyle::ThumbOnTrack => {
                    this.build_track(theme, design, ToggleStyle::ThumbOnTrack)
                }
                ToggleStyle::Segmented => this.build_segmented(theme, design),
                ToggleStyle::Pill => this.build_track(theme, design, ToggleStyle::Pill),
            },
            None => match style {
                ToggleStyle::Sliding => this.build_track(global_theme, design, ToggleStyle::Sliding),
                ToggleStyle::ThumbOnTrack => {
                    this.build_track(global_theme, design, ToggleStyle::ThumbOnTrack)
                }
                ToggleStyle::Segmented => this.build_segmented(global_theme, design),
                ToggleStyle::Pill => this.build_track(global_theme, design, ToggleStyle::Pill),
            },
        };

        apply_native_accessibility(element, effective_label, &native_props)
    }

    fn build_track(
        self,
        theme: &ToggleTheme,
        design: &DesignSystem,
        style: ToggleStyle,
    ) -> Stateful<Div> {
        let track_width = self.size.track_width();
        let track_height = self.size.track_height();
        let knob_size = self.size.knob_size();
        let knob_offset = self.size.knob_offset();
        let checked = self.checked;
        let selected = self.selected;
        let border_w = crate::design::border_width(design);
        let transparent = Rgba {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };

        let track_bg = if checked {
            theme.checked_bg
        } else {
            theme.unchecked_bg
        };

        let knob_left = if checked {
            track_width - knob_size - knob_offset
        } else {
            knob_offset
        };

        let debug_id = self.id.clone();
        // Reserve selection padding and border so toggling selection never shifts layout.
        let mut container = div()
            .id(self.id)
            .debug_selector(move || debug_id.to_string())
            .flex()
            .items_center()
            .gap(px(design.spacing.scaled_control_gap()))
            .px(px(design.spacing.scaled_control_gap()))
            .py(px(design.spacing.grid_unit))
            .rounded(crate::design::control_radius(design))
            .border(border_w)
            .cursor_pointer();

        // Apply selection styling without shifting box geometry.
        container = if selected {
            container
                .bg(theme.accent_muted)
                .border_color(theme.accent)
        } else {
            container.border_color(transparent)
        };

        if self.disabled {
            container = container.opacity(0.5).cursor_not_allowed();
        }

        // Track - with border for visibility on dark backgrounds
        let mut track = if style == ToggleStyle::ThumbOnTrack {
            div()
                .relative()
                .w(track_width)
                .h(track_height)
                .rounded(crate::design::control_radius(design))
        } else {
            div()
                .relative()
                .w(track_width)
                .h(track_height)
                .rounded_full()
        }
        .bg(track_bg)
        .border(border_w)
        .border_color(theme.track_border);

        // Material and Fluent styles use a contrast thumb when checked;
        // the capsule keeps the traditional iOS neutral thumb.
        let knob_color =
            if checked && matches!(style, ToggleStyle::ThumbOnTrack | ToggleStyle::Pill) {
                theme.knob_on_checked
            } else {
                theme.knob
            };

        // Knob moves along the track.
        let knob = div()
            .absolute()
            .top(knob_offset)
            .left(knob_left)
            .w(knob_size)
            .h(knob_size)
            .rounded_full()
            .bg(knob_color)
            .shadow_md()
            .border(border_w)
            .border_color(theme.track_border);

        track = track.child(knob);

        container = container.child(track);

        // Keep label position stable across selected/unselected states so selection
        // never flips spatial mapping or jumps the track horizontally.
        if let Some(label) = &self.label {
            let label_el = match self.size {
                ToggleSize::Sm => {
                    div().text_size(crate::text::TextSize::Xs.to_rems_for_design(design))
                }
                ToggleSize::Md => {
                    div().text_size(crate::text::TextSize::Sm.to_rems_for_design(design))
                }
                ToggleSize::Lg => {
                    div().text_size(crate::text::TextSize::Md.to_rems_for_design(design))
                }
            };
            container = container.child(
                label_el
                    .text_color(if selected {
                        theme.text_primary
                    } else {
                        theme.label
                    })
                    .font_weight(if selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .child(label.clone()),
            );
        }

        // Click and keyboard handlers
        if !self.disabled
            && let Some(handler) = self.on_change
        {
            let handler_rc = std::rc::Rc::new(handler);
            let new_checked = !checked;

            let a11y_handler = handler_rc.clone();
            container = container.on_a11y_action(
                gpui::AccessibleAction::Click,
                move |_data, window, cx| {
                    a11y_handler(new_checked, window, cx);
                },
            );

            // Click handler
            let handler_click = handler_rc.clone();
            container = container.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                handler_click(new_checked, window, cx);
            });

            // Keyboard handler (Space key when selected)
            if selected {
                let handler_key = handler_rc.clone();
                container = container.on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "space" {
                        handler_key(new_checked, window, cx);
                    }
                });
            }
        }

        container
    }

    fn build_segmented(self, theme: &ToggleTheme, design: &DesignSystem) -> Stateful<Div> {
        let checked = self.checked;
        let selected = self.selected;
        let border_w = crate::design::border_width(design);
        let transparent = Rgba {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };

        let debug_id = self.id.clone();
        // Reserve selection border so selecting never shifts the switch horizontally.
        let mut container = div()
            .id(self.id)
            .debug_selector(move || debug_id.to_string())
            .flex()
            .items_center()
            .px(px(design.spacing.scaled_control_padding_x()))
            .py(px(design.spacing.grid_unit))
            .rounded(crate::design::control_radius(design))
            .border(border_w)
            .cursor_pointer();

        container = if selected {
            container
                .bg(theme.accent_muted)
                .border_color(theme.accent)
        } else {
            container.border_color(transparent)
        };

        if self.disabled {
            container = container.opacity(0.5).cursor_not_allowed();
        }

        // Segmented switch: [OFF | ON]
        let switch = div()
            .flex()
            .rounded(crate::design::control_radius(design))
            .border(border_w)
            .border_color(theme.border)
            .overflow_hidden()
            // OFF button: neutral fill when selected so "OFF" never looks accent-active.
            .child(
                div()
                    .px(px(design.spacing.scaled_control_gap()))
                    .py(px(design.spacing.grid_unit))
                    .text_size(crate::text::TextSize::Xs.to_rems_for_design(design))
                    .font_weight(FontWeight::BOLD)
                    .text_center()
                    .min_w(px(36.0))
                    .bg(if checked {
                        theme.background
                    } else {
                        theme.surface_hover
                    })
                    .text_color(if checked {
                        theme.text_muted
                    } else {
                        theme.text_primary
                    })
                    .child("OFF"),
            )
            // Separator
            .child(div().w(border_w).h_full().bg(theme.border))
            // ON button
            .child(
                div()
                    .px(px(design.spacing.scaled_control_gap()))
                    .py(px(design.spacing.grid_unit))
                    .text_size(crate::text::TextSize::Xs.to_rems_for_design(design))
                    .font_weight(FontWeight::BOLD)
                    .text_center()
                    .min_w(px(36.0))
                    .bg(if checked {
                        theme.accent
                    } else {
                        theme.background
                    })
                    .text_color(if checked {
                        theme.text_on_accent
                    } else {
                        theme.text_muted
                    })
                    .child("ON"),
            );

        if let Some(label) = self.label.filter(|label| !label.is_empty()) {
            let label_color = if selected {
                theme.text_primary
            } else {
                theme.label
            };
            let label_weight = if selected {
                FontWeight::MEDIUM
            } else {
                FontWeight::NORMAL
            };
            container = container
                .gap(px(design.spacing.scaled_control_gap()))
                .child(
                    div()
                        .text_size(crate::text::TextSize::Sm.to_rems_for_design(design))
                        .text_color(label_color)
                        .font_weight(label_weight)
                        .child(label),
                )
                .child(switch);
        } else {
            container = container.child(switch);
        }

        // Click and keyboard handlers
        if !self.disabled
            && let Some(handler) = self.on_change
        {
            let handler_rc = std::rc::Rc::new(handler);
            let new_checked = !checked;

            let a11y_handler = handler_rc.clone();
            container = container.on_a11y_action(
                gpui::AccessibleAction::Click,
                move |_data, window, cx| {
                    a11y_handler(new_checked, window, cx);
                },
            );

            // Click handler
            let handler_click = handler_rc.clone();
            container = container.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                handler_click(new_checked, window, cx);
            });

            // Keyboard handler (Space key when selected)
            if selected {
                let handler_key = handler_rc.clone();
                container = container.on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "space" {
                        handler_key(new_checked, window, cx);
                    }
                });
            }
        }

        container
    }
}

impl RenderOnce for Toggle {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Register in accessibility tree
        let effective_label = self
            .aria_label
            .clone()
            .or_else(|| self.label.clone())
            .unwrap_or_default();
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: effective_label,
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Switch))
                .state(AriaState::Checked(self.checked))
                .maybe_state(self.disabled, AriaState::Disabled),
        });

        let design = crate::design::resolve_design(self.design.clone(), cx);
        let global_theme = cx.theme();
        let toggle_theme = ToggleTheme::from(global_theme);
        self.build_with_theme_and_design(&toggle_theme, &design)
    }
}
