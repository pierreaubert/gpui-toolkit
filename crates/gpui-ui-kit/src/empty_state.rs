//! `EmptyState` component
//!
//! A placeholder displayed when a list or container has no content.
//!
//! # Usage
//!
//! ```ignore
//! EmptyState::new("No albums found")
//!     .description("Try adjusting your search filters")
//!     .icon("📂")
//! ```

use crate::theme::{Theme, ThemeExt};
use gpui::prelude::{IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{AnyElement, App, Div, FontWeight, SharedString, Window, div, px};
use gpui_design::DesignSystem;
use std::sync::Arc;

/// An empty state placeholder component
#[derive(IntoElement)]
pub struct EmptyState {
    title: SharedString,
    description: Option<SharedString>,
    icon: Option<SharedString>,
    icon_element: Option<AnyElement>,
    action: Option<AnyElement>,
    design: Option<Arc<DesignSystem>>,
}

impl EmptyState {
    /// Create a new empty state
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            description: None,
            icon: None,
            icon_element: None,
            action: None,
            design: None,
        }
    }

    /// Set the design system (falls back to the app-global design when unset)
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set a description
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set an icon (text/emoji)
    pub fn icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Set a vector icon element (for example an SVG `Icon`).
    pub fn icon_element(mut self, element: impl IntoElement) -> Self {
        self.icon_element = Some(element.into_any_element());
        self
    }

    /// Set an action element (e.g., a button)
    pub fn action(mut self, element: impl IntoElement) -> Self {
        self.action = Some(element.into_any_element());
        self
    }

    /// Build into element with theme (uses neutral design fallback)
    pub fn build_with_theme(self, theme: &Theme) -> Div {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        self.build_with_theme_and_design(theme, &design)
    }

    /// Build into element with explicit theme and design system
    pub fn build_with_theme_and_design(self, theme: &Theme, design: &DesignSystem) -> Div {
        let gap = px(design.spacing.scaled_control_gap());
        let section_gap = px(design.spacing.scaled_section_gap());
        let mut container = div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .py(px(design.spacing.scaled_section_gap() * 2.0))
            .gap(gap);

        // Icon
        if let Some(icon_el) = self.icon_element {
            container = container.child(div().mb(gap).child(icon_el));
        } else if let Some(icon) = self.icon {
            container = container.child(
                div()
                    .text_3xl()
                    .text_color(theme.text_muted)
                    .mb(gap)
                    .child(icon),
            );
        }

        // Title
        container = container.child(
            div()
                .text_size(crate::text::TextSize::Sm.to_rems_for_design(design))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_secondary)
                .child(self.title),
        );

        // Description
        if let Some(desc) = self.description {
            container = container.child(
                div()
                    .text_size(crate::text::TextSize::Xs.to_rems_for_design(design))
                    .text_color(theme.text_muted)
                    .child(desc),
            );
        }

        // Action
        if let Some(action) = self.action {
            container = container.child(div().mt(section_gap).child(action));
        }

        container
    }
}

impl RenderOnce for EmptyState {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = crate::design::resolve_design(self.design.clone(), cx);
        let theme = cx.theme();
        self.build_with_theme_and_design(&theme, &design)
    }
}
