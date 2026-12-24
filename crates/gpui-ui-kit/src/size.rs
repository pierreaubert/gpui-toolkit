//! Shared size definitions for UI components.
//!
//! This module provides a standardized size enum that components can use
//! for consistent sizing across the UI kit.
//!
//! # Usage
//!
//! Components can either use `ComponentSize` directly or define their own
//! size enum and implement `From<ComponentSize>` for gradual migration.
//!
//! ```rust,ignore
//! use gpui_ui_kit::ComponentSize;
//!
//! // Direct usage
//! let button = Button::new("Click me").size(ComponentSize::Md);
//!
//! // With component-specific enum (for backwards compatibility)
//! let slider = Slider::new().size(SliderSize::from(ComponentSize::Lg));
//! ```

/// Standard component sizes used across the UI kit.
///
/// The naming convention is:
/// - `Xs` - Extra small (for compact/dense UIs)
/// - `Sm` - Small
/// - `Md` - Medium (default for most components)
/// - `Lg` - Large
/// - `Xl` - Extra large (for prominent elements)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ComponentSize {
    /// Extra small - for compact/dense UIs
    Xs,
    /// Small - slightly reduced size
    Sm,
    /// Medium - default size for most components
    #[default]
    Md,
    /// Large - increased size for emphasis
    Lg,
    /// Extra large - for prominent/hero elements
    Xl,
}

impl ComponentSize {
    /// Returns a multiplier relative to the medium size.
    ///
    /// Useful for computing derived sizes (padding, margins, etc.)
    /// - Xs: 0.5
    /// - Sm: 0.75
    /// - Md: 1.0
    /// - Lg: 1.5
    /// - Xl: 2.0
    pub fn multiplier(&self) -> f32 {
        match self {
            ComponentSize::Xs => 0.5,
            ComponentSize::Sm => 0.75,
            ComponentSize::Md => 1.0,
            ComponentSize::Lg => 1.5,
            ComponentSize::Xl => 2.0,
        }
    }

    /// Returns the size as a pixel value given a base size.
    ///
    /// # Example
    /// ```rust,ignore
    /// let size = ComponentSize::Lg;
    /// let height = size.to_px(24.0); // Returns 36.0 (24 * 1.5)
    /// ```
    pub fn to_px(&self, base: f32) -> f32 {
        base * self.multiplier()
    }

    /// Single-line interactive control height in rems derived directly from
    /// the active `DesignSystem::control_heights` parameters (at a `16 px` rem
    /// baseline).
    ///
    /// Shared across `Button`, `IconButton`, `Select`, `Input`, `NumberInput`,
    /// and `ButtonSet` so sibling controls of the same size tier align, match
    /// exported `control.height.*` tokens, preserve the WCAG 2.5.8 `24 px`
    /// floor across all presets (including compact presets), and scale
    /// uniformly with font zoom.
    pub fn control_height_rems(self, design: &gpui_design::DesignSystem) -> gpui::Rems {
        let base_px = match self {
            ComponentSize::Xs => design.control_heights.xs,
            ComponentSize::Sm => design.control_heights.sm,
            ComponentSize::Md => design.control_heights.md,
            ComponentSize::Lg => design.control_heights.lg,
            ComponentSize::Xl => design.control_heights.xl,
        };
        gpui::rems(base_px / 16.0)
    }
}

/// Trait for components that support sizing.
///
/// Implement this trait to enable consistent size handling across components.
pub trait Sized {
    /// Set the component size.
    fn size(self, size: ComponentSize) -> Self;
}

#[cfg(test)]
mod tests {
    use super::ComponentSize;
    use crate::button::ButtonSize;
    use crate::button_set::ButtonSetSize;
    use crate::input::InputSize;
    use crate::number_input::NumberInputSize;
    use crate::select::SelectSize;
    use gpui_design::DesignSystem;

    #[test]
    fn control_height_rems_matches_preset_control_heights_without_density_shrinking() {
        let neutral = DesignSystem::neutral();
        assert_eq!(
            ComponentSize::Xs.control_height_rems(&neutral),
            gpui::rems(24.0 / 16.0)
        );
        assert_eq!(
            ComponentSize::Sm.control_height_rems(&neutral),
            gpui::rems(28.0 / 16.0)
        );
        assert_eq!(
            ComponentSize::Md.control_height_rems(&neutral),
            gpui::rems(34.0 / 16.0)
        );
        assert_eq!(
            ComponentSize::Lg.control_height_rems(&neutral),
            gpui::rems(40.0 / 16.0)
        );
        assert_eq!(
            ComponentSize::Xl.control_height_rems(&neutral),
            gpui::rems(48.0 / 16.0)
        );

        // Compact presets (Fluent, Breeze, Carbon) must honor their exact
        // control_heights tokens and preserve the WCAG 2.5.8 24px floor.
        let fluent = DesignSystem::fluent();
        assert_eq!(
            ComponentSize::Xs.control_height_rems(&fluent),
            gpui::rems(24.0 / 16.0)
        );
        assert_eq!(
            ComponentSize::Md.control_height_rems(&fluent),
            gpui::rems(32.0 / 16.0)
        );

        let carbon = DesignSystem::carbon();
        assert_eq!(
            ComponentSize::Xs.control_height_rems(&carbon),
            gpui::rems(24.0 / 16.0)
        );
        assert_eq!(
            ComponentSize::Md.control_height_rems(&carbon),
            gpui::rems(40.0 / 16.0)
        );

        let presets = [
            ("neutral", DesignSystem::neutral()),
            ("macos", DesignSystem::macos()),
            ("apple_hig", DesignSystem::apple_hig()),
            ("material3", DesignSystem::material3()),
            ("fluent", DesignSystem::fluent()),
            ("adwaita", DesignSystem::adwaita()),
            ("breeze", DesignSystem::breeze()),
            ("carbon", DesignSystem::carbon()),
        ];

        for (id, preset) in presets {
            let xs = ComponentSize::Xs.control_height_rems(&preset);
            assert!(
                xs.0 >= 24.0 / 16.0,
                "{id} xs control height ({} rem) must stay >= 1.5 rem (24px)",
                xs.0
            );
            assert_eq!(
                ComponentSize::Md.control_height_rems(&preset),
                gpui::rems(preset.control_heights.md / 16.0),
                "{id} md control height must match control_heights.md"
            );
        }
    }

    #[test]
    fn size_enums_convert_to_component_size() {
        assert_eq!(ComponentSize::from(ButtonSize::Xs), ComponentSize::Xs);
        assert_eq!(ComponentSize::from(ButtonSize::Lg), ComponentSize::Lg);
        assert_eq!(ComponentSize::from(SelectSize::Sm), ComponentSize::Sm);
        assert_eq!(ComponentSize::from(SelectSize::Md), ComponentSize::Md);
        assert_eq!(ComponentSize::from(InputSize::Xs), ComponentSize::Xs);
        assert_eq!(ComponentSize::from(InputSize::Lg), ComponentSize::Lg);
        assert_eq!(ComponentSize::from(NumberInputSize::Sm), ComponentSize::Sm);
        assert_eq!(ComponentSize::from(NumberInputSize::Md), ComponentSize::Md);
        assert_eq!(ComponentSize::from(ButtonSetSize::Xs), ComponentSize::Xs);
        assert_eq!(ComponentSize::from(ButtonSetSize::Lg), ComponentSize::Lg);
    }
}
