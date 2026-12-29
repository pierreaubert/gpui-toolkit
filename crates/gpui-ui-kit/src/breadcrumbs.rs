//! Breadcrumbs component
//!
//! Navigation breadcrumb trail.

use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole};
use crate::theme::{Theme, ThemeExt};
use gpui::prelude::{InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{App, Div, ElementId, FontWeight, MouseButton, SharedString, Window, div, px};
use gpui_design::DesignSystem;
use std::sync::Arc;

/// A single breadcrumb item
#[derive(Clone)]
pub struct BreadcrumbItem {
    id: SharedString,
    label: SharedString,
    icon: Option<SharedString>,
    href: Option<SharedString>,
}

impl BreadcrumbItem {
    /// Create a new breadcrumb item
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            href: None,
        }
    }

    /// Set icon
    pub fn icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Set href/path
    pub fn href(mut self, href: impl Into<SharedString>) -> Self {
        self.href = Some(href.into());
        self
    }

    /// Get the item ID
    pub fn id(&self) -> &SharedString {
        &self.id
    }
}

/// Breadcrumbs separator style
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BreadcrumbSeparator {
    /// Forward slash (default)
    #[default]
    Slash,
    /// Chevron arrow
    Chevron,
    /// Dot
    Dot,
}

impl BreadcrumbSeparator {
    fn char(&self) -> &'static str {
        match self {
            BreadcrumbSeparator::Slash => "/",
            BreadcrumbSeparator::Chevron => "›",
            BreadcrumbSeparator::Dot => "•",
        }
    }
}

/// A breadcrumbs navigation component
#[derive(gpui::IntoElement)]
pub struct Breadcrumbs {
    items: Vec<BreadcrumbItem>,
    separator: BreadcrumbSeparator,
    on_click: Option<Box<dyn Fn(&SharedString, &mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
    design: Option<Arc<DesignSystem>>,
}

impl Breadcrumbs {
    /// Create new breadcrumbs
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            separator: BreadcrumbSeparator::default(),
            on_click: None,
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

    /// Set items
    pub fn items(mut self, items: Vec<BreadcrumbItem>) -> Self {
        self.items = items;
        self
    }

    /// Set separator style
    pub fn separator(mut self, separator: BreadcrumbSeparator) -> Self {
        self.separator = separator;
        self
    }

    /// Set an explicit ARIA label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Navigation)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Set click handler
    pub fn on_click(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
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
        let mut container = div()
            .flex()
            .items_center()
            .gap(px(design.spacing.scaled_control_gap()))
            .text_size(crate::text::TextSize::Sm.to_rems_for_design(design));

        let last_idx = self.items.len().saturating_sub(1);
        let on_click_rc = self.on_click.map(std::rc::Rc::new);

        for (idx, item) in self.items.iter().enumerate() {
            let is_last = idx == last_idx;
            let item_id = item.id.clone();

            // Separator (except for first item)
            if idx > 0 {
                if self.separator == BreadcrumbSeparator::Chevron {
                    container = container.child(
                        crate::ThemedIcon::new(crate::IconName::ChevronRight)
                            .size(px(design.typography.sm_size()))
                            .color(theme.text_muted)
                            .glass(false)
                            .build_with_theme_and_design(theme, design, false),
                    );
                } else {
                    container = container.child(
                        div()
                            .text_color(theme.text_muted)
                            .child(self.separator.char()),
                    );
                }
            }

            // Breadcrumb item
            let crumb_debug_id = item_id.clone();
            let mut crumb = div()
                .id(SharedString::from(format!("breadcrumb-{item_id}")))
                .debug_selector(move || format!("breadcrumb-{crumb_debug_id}"))
                .flex()
                .items_center()
                .gap(px(design.spacing.grid_unit));

            if is_last {
                // Current page - not clickable
                crumb = crumb
                    .text_color(theme.text_primary)
                    .font_weight(FontWeight::MEDIUM);
            } else {
                // Previous pages - clickable
                let hover_color = theme.accent;
                crumb = crumb
                    .text_color(theme.text_muted)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(hover_color));

                // Click handler
                if let Some(ref handler_rc) = on_click_rc {
                    let handler = handler_rc.clone();
                    let id = item_id.clone();
                    crumb = crumb.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                        handler(&id, window, cx);
                    });
                }
            }

            // Icon
            if let Some(icon) = &item.icon {
                crumb = crumb.child(div().child(icon.clone()));
            }

            // Label
            crumb = crumb.child(item.label.clone());

            container = container.child(crumb);
        }

        container
    }
}

impl Default for Breadcrumbs {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for Breadcrumbs {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Register in accessibility tree
        cx.register_accessible(AccessibilityNode {
            element_id: ElementId::Name("breadcrumbs".into()),
            label: self.aria_label.clone().unwrap_or_default(),
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Navigation)),
        });

        let design = crate::design::resolve_design(self.design.clone(), cx);
        let theme = cx.theme();
        self.build_with_theme_and_design(&theme, &design)
    }
}
