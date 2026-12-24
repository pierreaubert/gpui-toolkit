//! `SettingsForm` component
//!
//! A structured form layout for settings screens with labeled rows,
//! section headers, and consistent spacing.
//!
//! # Usage
//!
//! ```ignore
//! SettingsForm::new("audio-settings")
//!     .section("Playback")
//!     .row(SettingsRow::new("Volume")
//!         .description("Master output volume")
//!         .control(slider_element))
//!     .row(SettingsRow::new("Mute")
//!         .control(toggle_element))
//! ```

use crate::ComponentTheme;
use crate::text::TextSize;
use crate::theme::ThemeExt;
use gpui::prelude::{InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{
    AnyElement, App, Div, ElementId, FontWeight, Pixels, Rems, Rgba, SharedString, Stateful,
    Window, div, px, rems,
};
use gpui_design::DesignSystem;
use std::sync::Arc;

/// Default maximum width for a settings form so rows stay scannable on wide
/// desktop monitors instead of stretching labels and controls across a wide
/// empty gap.
const DEFAULT_SETTINGS_FORM_MAX_WIDTH: Rems = Rems(48.0);

/// Theme colors for settings form styling
#[derive(Debug, Clone, ComponentTheme)]
pub struct SettingsFormTheme {
    /// Section header background
    #[theme(default = 0x1a1a1aff, from = surface)]
    pub section_bg: Rgba,
    /// Section header text color
    #[theme(default = 0xccccccff, from = text_secondary)]
    pub section_text: Rgba,
    /// Row label text color
    #[theme(default = 0xccccccff, from = text_secondary)]
    pub label_text: Rgba,
    /// Row description text color
    #[theme(default = 0x777777ff, from = text_muted)]
    pub description_text: Rgba,
    /// Row separator color
    #[theme(default = 0x2a2a2aff, from = border)]
    pub separator: Rgba,
}

/// A single row in a settings form
pub struct SettingsRow {
    label: SharedString,
    description: Option<SharedString>,
    control: Option<AnyElement>,
    label_width: Pixels,
}

impl SettingsRow {
    /// Create a new settings row
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            description: None,
            control: None,
            label_width: px(200.0),
        }
    }

    /// Set a description shown below the label
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Set the control element (toggle, slider, input, etc.)
    pub fn control(mut self, element: impl IntoElement) -> Self {
        self.control = Some(element.into_any_element());
        self
    }

    /// Set label column width
    pub fn label_width(mut self, width: Pixels) -> Self {
        self.label_width = width;
        self
    }
}

/// An entry in the settings form (either a section header or a row)
enum SettingsEntry {
    Section(SharedString),
    Row(SettingsRow),
}

/// A settings form layout component
#[derive(gpui::IntoElement)]
pub struct SettingsForm {
    id: ElementId,
    entries: Vec<SettingsEntry>,
    label_width: Pixels,
    max_width: Option<Rems>,
    design: Option<Arc<DesignSystem>>,
}

impl SettingsForm {
    /// Create a new settings form
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            entries: Vec::new(),
            label_width: px(200.0),
            max_width: Some(DEFAULT_SETTINGS_FORM_MAX_WIDTH),
            design: None,
        }
    }

    /// Add a section header
    pub fn section(mut self, title: impl Into<SharedString>) -> Self {
        self.entries.push(SettingsEntry::Section(title.into()));
        self
    }

    /// Add a settings row
    pub fn row(mut self, row: SettingsRow) -> Self {
        self.entries.push(SettingsEntry::Row(row));
        self
    }

    /// Set default label width for all rows
    pub fn label_width(mut self, width: Pixels) -> Self {
        self.label_width = width;
        self
    }

    /// Set or clear the maximum width cap (defaults to `48 rem` / `768 px`).
    pub fn max_width(mut self, max_width: Option<Rems>) -> Self {
        self.max_width = max_width;
        self
    }

    /// Set the design system (falls back to the app-global design when unset)
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Build the form with theme (uses neutral design fallback)
    pub fn build_with_theme(self, theme: &SettingsFormTheme) -> Stateful<Div> {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        self.build_with_theme_and_design(theme, &design)
    }

    /// Build the form with explicit theme and design system
    pub fn build_with_theme_and_design(
        self,
        theme: &SettingsFormTheme,
        design: &DesignSystem,
    ) -> Stateful<Div> {
        let pad_x = rems(design.spacing.scaled_card_padding() / 16.0);
        let row_py = rems((design.spacing.scaled_control_padding_y() * 1.15).max(6.0) / 16.0);
        let section_py = rems((design.spacing.scaled_control_padding_y() * 0.85).max(5.0) / 16.0);
        let section_spacer = rems(design.spacing.scaled_control_gap() / 16.0);
        let label_gap = rems((design.spacing.grid_unit * 0.5) / 16.0);
        let row_gap = rems(design.spacing.scaled_section_gap() / 16.0);
        let xs_text = TextSize::Xs.to_rems_for_design(design);
        let sm_text = TextSize::Sm.to_rems_for_design(design);

        let mut container = div().id(self.id).flex().flex_col().w_full();
        if let Some(max_w) = self.max_width {
            container = container.max_w(max_w);
        }

        for (i, entry) in self.entries.into_iter().enumerate() {
            match entry {
                SettingsEntry::Section(title) => {
                    if i > 0 {
                        container = container.child(div().h(section_spacer));
                    }
                    container = container.child(
                        div()
                            .w_full()
                            .px(pad_x)
                            .py(section_py)
                            .bg(theme.section_bg)
                            .text_size(xs_text)
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.section_text)
                            .child(title),
                    );
                }
                SettingsEntry::Row(row) => {
                    let label_w = if row.label_width == px(200.0) {
                        self.label_width
                    } else {
                        row.label_width
                    };

                    let mut label_col = div()
                        .w(label_w)
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .gap(label_gap)
                        .child(
                            div()
                                .text_size(sm_text)
                                .text_color(theme.label_text)
                                .child(row.label),
                        );

                    if let Some(desc) = row.description {
                        label_col = label_col.child(
                            div()
                                .text_size(xs_text)
                                .text_color(theme.description_text)
                                .child(desc),
                        );
                    }

                    let mut row_el = div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(row_gap)
                        .px(pad_x)
                        .py(row_py)
                        .border_b_1()
                        .border_color(theme.separator)
                        .child(label_col);

                    if let Some(control) = row.control {
                        row_el = row_el.child(div().flex_1().flex().justify_end().child(control));
                    }

                    container = container.child(row_el);
                }
            }
        }

        container
    }
}

impl RenderOnce for SettingsForm {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = crate::design::resolve_design(self.design.clone(), cx);
        let global_theme = cx.theme();
        let theme = SettingsFormTheme::from(global_theme);
        self.build_with_theme_and_design(&theme, &design)
    }
}
