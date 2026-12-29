//! Text component
//!
//! Typography and text styling utilities.

use crate::theme::{Theme, ThemeExt};
use gpui::prelude::{IntoElement, ParentElement, RenderOnce, Styled};
use gpui::{App, Div, Rgba, SharedString, Window, div};
use gpui_design::DesignSystem;
use std::sync::Arc;

mod code;
mod heading;
mod link;
mod misc;
mod text_size;
mod text_weight;

pub use code::Code;
pub use heading::Heading;
pub use link::Link;
pub use misc::code_text_color;
pub use text_size::TextSize;
pub use text_weight::TextWeight;
/// A styled text component
#[derive(IntoElement)]
pub struct Text {
    content: SharedString,
    size: TextSize,
    weight: TextWeight,
    color: Option<Rgba>,
    muted: bool,
    truncate: bool,
    tabular: bool,
    theme: Option<Theme>,
    design: Option<Arc<DesignSystem>>,
}

impl Text {
    /// Create new text
    pub fn new(content: impl Into<SharedString>) -> Self {
        Self {
            content: content.into(),
            size: TextSize::default(),
            weight: TextWeight::default(),
            color: None,
            muted: false,
            truncate: false,
            tabular: false,
            theme: None,
            design: None,
        }
    }

    /// Eyebrow label — small, bold, sentence-case accent text used above
    /// cards and sections (e.g. "Recording name", "Save location").
    ///
    /// Produces `Xs + Bold`. Callers typically pair it with
    /// `.color(theme.accent)`. Having a single constructor prevents the
    /// eyebrow pattern from drifting into compressed-header territory (where
    /// similar `Xs + Bold` usage should instead be `section_header`).
    pub fn eyebrow(content: impl Into<SharedString>) -> Self {
        Self::new(content)
            .size(TextSize::Xs)
            .weight(TextWeight::Bold)
    }

    /// Section header inside a panel, card, or dialog — the standard
    /// prominence heading one level below a screen/dialog title.
    ///
    /// Produces `Lg + Semibold` so section headers stand apart from body text
    /// by both size and weight.
    pub fn section_header(content: impl Into<SharedString>) -> Self {
        Self::new(content)
            .size(TextSize::Lg)
            .weight(TextWeight::Semibold)
    }

    /// Numeric readout with OpenType tabular figures (`tnum`) so live values
    /// (`dB`, `Hz`, `ms`, timestamps) do not jitter horizontally.
    ///
    /// Produces `Sm + Medium + tabular`.
    pub fn numeric(content: impl Into<SharedString>) -> Self {
        Self::new(content)
            .size(TextSize::Sm)
            .weight(TextWeight::Medium)
            .tabular(true)
    }

    /// Body text — the default paragraph / description size.
    ///
    /// Produces `Md + Normal`. Equivalent to `Text::new(..)` today (since
    /// `Md` is the default size and `Normal` the default weight) but named
    /// explicitly so intent is legible in call sites.
    pub fn body(content: impl Into<SharedString>) -> Self {
        Self::new(content).size(TextSize::Md)
    }

    /// Inline form-field label or table-column header.
    ///
    /// Produces `Sm + Medium`. Smaller than body so labels read as secondary
    /// to the value they describe; medium weight keeps them distinguishable
    /// from surrounding body text.
    pub fn label(content: impl Into<SharedString>) -> Self {
        Self::new(content)
            .size(TextSize::Sm)
            .weight(TextWeight::Medium)
    }

    /// Caption / helper text — field hints, timestamps, unit suffixes, and
    /// other tertiary info.
    ///
    /// Produces `Xs + Normal + muted`. The muted color comes from
    /// `theme.text_muted`, so callers don't need to pass a theme.
    pub fn caption(content: impl Into<SharedString>) -> Self {
        Self::new(content).size(TextSize::Xs).muted(true)
    }

    /// Selectable option label — Xs with weight that flips between Semibold
    /// (when selected) and Normal (when not). Used for radio-button-style
    /// choice rows in dense lists where the size hierarchy is already
    /// established by the surrounding layout (e.g. a column of options each
    /// paired with an Xs description).
    ///
    /// Produces `Xs + (Semibold | Normal)`. Caller chains `.color(...)` to
    /// pick a theme-appropriate color (typically `theme.label_color`).
    /// Captures the selection-state pattern that the typography drift guard
    /// otherwise leaves as the explicit
    /// `weight(if is_selected { Semibold } else { Normal })` form.
    pub fn selectable(content: impl Into<SharedString>, is_selected: bool) -> Self {
        Self::new(content)
            .size(TextSize::Xs)
            .weight(if is_selected {
                TextWeight::Semibold
            } else {
                TextWeight::Normal
            })
    }

    /// Set theme
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Set design system override (falls back to the app-global design)
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set size
    pub fn size(mut self, size: TextSize) -> Self {
        self.size = size;
        self
    }

    /// Set weight
    pub fn weight(mut self, weight: TextWeight) -> Self {
        self.weight = weight;
        self
    }

    /// Set custom color
    pub fn color(mut self, color: Rgba) -> Self {
        self.color = Some(color);
        self
    }

    /// Make text muted (secondary color)
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    /// Truncate with ellipsis
    pub fn truncate(mut self, truncate: bool) -> Self {
        self.truncate = truncate;
        self
    }

    /// Enable OpenType tabular numerals (`tnum`) for stable numeric columns.
    pub fn tabular(mut self, tabular: bool) -> Self {
        self.tabular = tabular;
        self
    }

    /// Whether tabular numerals (`tnum`) are enabled.
    pub fn is_tabular(&self) -> bool {
        self.tabular
    }

    /// Read-only view of the current size / weight / muted flag.
    ///
    /// Intended primarily for tests that pin the state produced by the
    /// semantic constructors (`eyebrow`, `section_header`, `body`, `label`,
    /// `caption`). Existence of a value-returning accessor avoids collision
    /// with the `size(...)` / `weight(...)` / `muted(...)` builder setters.
    pub fn preset_style(&self) -> (TextSize, TextWeight, bool) {
        (self.size, self.weight, self.muted)
    }

    /// Build into element with theme and design system from App context
    pub fn build_with_cx(self, cx: &App) -> Div {
        let mut this = self;
        let global_theme = cx.theme();
        let design = this
            .design
            .take()
            .unwrap_or_else(|| gpui_design::DesignExt::design(cx));
        match this.theme.take() {
            Some(ref theme) => this.build_with_theme_and_design(theme, &design),
            None => this.build_with_theme_and_design(global_theme.as_ref(), &design),
        }
    }

    /// Build into element with explicit theme (uses legacy Tailwind rem scale)
    pub fn build_with_theme(self, theme: &Theme) -> Div {
        let design = self.design.clone();
        if let Some(design) = design {
            self.build_with_theme_and_design(theme, &design)
        } else {
            let size = self.size.to_rems();
            self.build_with_theme_and_size(theme, size)
        }
    }

    /// Build into element with explicit theme and design system
    pub fn build_with_theme_and_design(self, theme: &Theme, design: &DesignSystem) -> Div {
        let size = self.size.to_rems_for_design(design);
        self.build_with_theme_and_size(theme, size)
    }

    fn build_with_theme_and_size(self, theme: &Theme, size: gpui::Rems) -> Div {
        let text_color = if let Some(color) = self.color {
            color
        } else if self.muted {
            theme.text_muted
        } else {
            theme.text_secondary
        };

        let mut text = div()
            .font_family(theme.font_family.clone())
            .text_color(text_color)
            .font_weight(self.weight.to_font_weight())
            .text_size(size);

        if self.truncate {
            text = text.overflow_hidden().whitespace_nowrap();
        }
        if self.tabular {
            text = text.font_features(crate::design::tabular_numerals());
        }

        text.child(self.content)
    }

    /// Build into element (uses default dark theme colors for backwards compatibility)
    pub fn build(self) -> Div {
        let mut this = self;
        let theme = this.theme.take().unwrap_or_else(Theme::dark);
        this.build_with_theme(&theme)
    }
}

impl RenderOnce for Text {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut this = self;
        let global_theme = cx.theme();
        let design = crate::design::resolve_design(this.design.take(), cx);
        match this.theme.take() {
            Some(ref theme) => this.build_with_theme_and_design(theme, &design),
            None => this.build_with_theme_and_design(global_theme.as_ref(), &design),
        }
    }
}
