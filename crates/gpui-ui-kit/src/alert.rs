//! Alert component
//!
//! Contextual feedback messages.

use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole};
use crate::theme::{Theme, ThemeExt};
use gpui::prelude::{InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{
    App, Div, ElementId, FontWeight, MouseButton, Rgba, SharedString, Stateful, Window, div, px,
};
use gpui_design::DesignSystem;
use std::sync::Arc;

/// Alert variant
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlertVariant {
    /// Informational (default)
    #[default]
    Info,
    /// Success message
    Success,
    /// Warning message
    Warning,
    /// Error message
    Error,
}

impl AlertVariant {
    pub fn colors(&self, theme: &Theme) -> (Rgba, Rgba, Rgba) {
        // Returns (background, border, icon_color)
        match self {
            AlertVariant::Info => (theme.alert_info_bg, theme.info, theme.info),
            AlertVariant::Success => (theme.alert_success_bg, theme.success, theme.success),
            AlertVariant::Warning => (theme.alert_warning_bg, theme.warning, theme.warning),
            AlertVariant::Error => (theme.alert_error_bg, theme.error, theme.error),
        }
    }

    fn icon(&self) -> crate::IconName {
        match self {
            AlertVariant::Info => crate::IconName::Info,
            AlertVariant::Success => crate::IconName::Check,
            AlertVariant::Warning => crate::IconName::Warning,
            AlertVariant::Error => crate::IconName::Error,
        }
    }
}

/// An alert component
#[derive(gpui::IntoElement)]
pub struct Alert {
    id: ElementId,
    title: Option<SharedString>,
    message: SharedString,
    variant: AlertVariant,
    closeable: bool,
    icon: Option<SharedString>,
    on_close: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
    design: Option<Arc<DesignSystem>>,
}

impl Alert {
    /// Create a new alert
    pub fn new(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: None,
            message: message.into(),
            variant: AlertVariant::default(),
            closeable: false,
            icon: None,
            on_close: None,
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

    /// Set title
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set variant
    pub fn variant(mut self, variant: AlertVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Make closeable
    pub fn closeable(mut self, closeable: bool) -> Self {
        self.closeable = closeable;
        self
    }

    /// Set custom icon
    pub fn icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Set close handler
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }

    /// Set an explicit ARIA label (overrides the alert's title/message)
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Alert)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Build into element with theme (uses the neutral design for geometry)
    pub fn build_with_theme(self, theme: &Theme) -> Stateful<Div> {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        self.build_with_theme_and_design(theme, &design)
    }

    /// Build into element with explicit theme and design
    pub fn build_with_theme_and_design(
        self,
        theme: &Theme,
        design: &DesignSystem,
    ) -> Stateful<Div> {
        let (bg, border, icon_color) = self.variant.colors(theme);
        let default_icon = self.variant.icon();
        // Clone ID for use in close button (self.id is moved to alert container)
        let close_btn_id = self.id.clone();
        let alert_debug_id = self.id.clone();

        let mut alert = div()
            .id(self.id)
            .debug_selector(move || alert_debug_id.to_string())
            .font_family(theme.font_family.clone())
            .flex()
            .items_start()
            .gap(px(design.spacing.scaled_control_gap() * 1.5))
            .p(px(design.spacing.scaled_section_gap()))
            .bg(bg)
            .border(crate::design::border_width(design))
            .border_color(border)
            .rounded(crate::design::control_radius(design));

        // Icon
        let icon_el: gpui::AnyElement = if let Some(icon) = self.icon {
            div()
                .text_size(crate::text::TextSize::Lg.to_rems_for_design(design))
                .text_color(icon_color)
                .child(icon)
                .into_any_element()
        } else {
            crate::ThemedIcon::new(default_icon)
                .size(px(design.typography.lg_size()))
                .color(icon_color)
                .duotone(true)
                .glass(false)
                .build_with_theme_and_design(theme, design, false)
                .into_any_element()
        };
        alert = alert.child(icon_el);

        // Content
        let mut content = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(design.spacing.grid_unit));

        if let Some(title) = self.title {
            content = content.child(
                div()
                    .text_size(crate::text::TextSize::Md.to_rems_for_design(design))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            );
        }

        content = content.child(
            div()
                .text_size(crate::text::TextSize::Md.to_rems_for_design(design))
                .text_color(theme.text_secondary)
                .child(self.message),
        );

        alert = alert.child(content);

        // Close button
        if self.closeable {
            let text_muted = theme.text_muted;
            let text_primary = theme.text_primary;
            let hover_bg = theme.surface_hover;
            let close_el_id = ElementId::from((close_btn_id, "close"));
            let close_debug_id = close_el_id.clone();
            let mut close_btn = div()
                .id(close_el_id)
                .debug_selector(move || close_debug_id.to_string())
                .p(px(design.spacing.grid_unit))
                .rounded(crate::design::small_radius(design))
                .text_color(text_muted)
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg).text_color(text_primary));

            if let Some(handler) = self.on_close {
                let handler_rc = std::rc::Rc::new(handler);
                close_btn = close_btn.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                    handler_rc(window, cx);
                });
            }

            alert = alert.child(
                close_btn.child(
                    crate::ThemedIcon::new(crate::IconName::Close)
                        .size(px(design.typography.md_size()))
                        .inherit_color()
                        .glass(false)
                        .build_with_theme_and_design(theme, design, false),
                ),
            );
        }

        alert
    }
}

impl RenderOnce for Alert {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Register in accessibility tree
        let effective_label = self
            .aria_label
            .clone()
            .or_else(|| self.title.clone())
            .or_else(|| Some(self.message.clone()))
            .unwrap_or_default();
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: effective_label,
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Alert)),
        });

        let design = crate::design::resolve_design(self.design.clone(), cx);
        let theme = cx.theme();
        self.build_with_theme_and_design(&theme, &design)
    }
}

/// A simple inline alert (no close button)
#[derive(IntoElement)]
pub struct InlineAlert {
    message: SharedString,
    variant: AlertVariant,
    design: Option<Arc<DesignSystem>>,
}

impl InlineAlert {
    /// Create a new inline alert
    pub fn new(message: impl Into<SharedString>) -> Self {
        Self {
            message: message.into(),
            variant: AlertVariant::default(),
            design: None,
        }
    }

    /// Set variant
    pub fn variant(mut self, variant: AlertVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set the design system (falls back to the app-global design when unset)
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Build into element with theme (uses the neutral design for geometry)
    pub fn build_with_theme(self, theme: &Theme) -> Div {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        self.build_with_theme_and_design(theme, &design)
    }

    /// Build into element with explicit theme and design
    pub fn build_with_theme_and_design(self, theme: &Theme, design: &DesignSystem) -> Div {
        let (_, _border, icon_color) = self.variant.colors(theme);
        let icon = self.variant.icon();

        div()
            .font_family(theme.font_family.clone())
            .flex()
            .items_center()
            .gap(px(design.spacing.scaled_control_gap()))
            .text_size(crate::text::TextSize::Md.to_rems_for_design(design))
            .text_color(icon_color)
            .child(
                crate::ThemedIcon::new(icon)
                    .size(px(design.typography.md_size()))
                    .color(icon_color)
                    .duotone(true)
                    .glass(false)
                    .build_with_theme_and_design(theme, design, false),
            )
            .child(self.message)
    }
}

impl RenderOnce for InlineAlert {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = crate::design::resolve_design(self.design.clone(), cx);
        let theme = cx.theme();
        self.build_with_theme_and_design(&theme, &design)
    }
}
