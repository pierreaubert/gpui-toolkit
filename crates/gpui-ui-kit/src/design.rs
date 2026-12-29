//! Design-system helpers shared by UI-kit components.

use std::sync::{Arc, OnceLock};

use gpui::{App, FontFeatures, Pixels, Rems, px, rems};
use gpui_design::{DesignExt, DesignSystem};

/// Resolve an explicit design override or fall back to the app-global design.
pub fn resolve_design(explicit: Option<Arc<DesignSystem>>, cx: &mut App) -> Arc<DesignSystem> {
    explicit.unwrap_or_else(|| cx.design())
}

/// Neutral design fallback for direct `build()` calls outside a GPUI context.
pub fn neutral_design() -> Arc<DesignSystem> {
    static NEUTRAL_DESIGN: OnceLock<Arc<DesignSystem>> = OnceLock::new();
    Arc::clone(NEUTRAL_DESIGN.get_or_init(|| Arc::new(DesignSystem::neutral())))
}

/// Platform-default design fallback for helpers that are not tied to an app.
pub fn platform_design() -> Arc<DesignSystem> {
    static PLATFORM_DESIGN: OnceLock<Arc<DesignSystem>> = OnceLock::new();
    Arc::clone(PLATFORM_DESIGN.get_or_init(|| Arc::new(DesignSystem::platform_default())))
}

/// Standard interactive/container border width in pixels from the active design system.
#[inline]
pub fn border_width(design: &DesignSystem) -> Pixels {
    px(design.interaction.border_width)
}

/// Keyboard focus-ring border width in pixels from the active design system.
#[inline]
pub fn focus_ring_width(design: &DesignSystem) -> Pixels {
    px(design.interaction.focus_ring_width)
}

/// Convert logical pixels at a 16 px baseline to `Rems` so spacing scales with font zoom.
#[inline]
pub fn px_to_rems(value: f32) -> Rems {
    rems(value / 16.0)
}

/// Density-scaled horizontal control padding in `Rems`.
#[inline]
pub fn control_padding_x_rems(design: &DesignSystem) -> Rems {
    px_to_rems(design.spacing.scaled_control_padding_x())
}

/// Density-scaled vertical control padding in `Rems`.
#[inline]
pub fn control_padding_y_rems(design: &DesignSystem) -> Rems {
    px_to_rems(design.spacing.scaled_control_padding_y())
}

/// Density-scaled gap between sibling controls in `Rems`.
#[inline]
pub fn control_gap_rems(design: &DesignSystem) -> Rems {
    px_to_rems(design.spacing.scaled_control_gap())
}

/// Density-scaled gap between sections in `Rems`.
#[inline]
pub fn section_gap_rems(design: &DesignSystem) -> Rems {
    px_to_rems(design.spacing.scaled_section_gap())
}

/// Density-scaled card/dialog body padding in `Rems`.
#[inline]
pub fn card_padding_rems(design: &DesignSystem) -> Rems {
    px_to_rems(design.spacing.scaled_card_padding())
}

/// Shared vertical padding for card/dialog header and footer chrome in `Rems`.
///
/// Uses the larger of `scaled_control_padding_y()` and `2 * grid_unit` so chrome
/// bands feel balanced across compact and roomy presets without ad-hoc multipliers.
#[inline]
pub fn chrome_padding_y_rems(design: &DesignSystem) -> Rems {
    let min_band = design.spacing.grid_unit * 2.0;
    px_to_rems(design.spacing.scaled_control_padding_y().max(min_band))
}

/// Inner corner radius for a child tucked directly inside a bordered container.
#[inline]
pub fn nested_radius(outer_radius_px: f32, border_width_px: f32) -> Pixels {
    px((outer_radius_px - border_width_px).max(0.0))
}

/// Small element radius (tooltips, compact popups).
#[inline]
pub fn small_radius(design: &DesignSystem) -> Pixels {
    px(design.corners.sm)
}

/// Dedicated badge/tag radius from the active design system.
#[inline]
pub fn badge_radius(design: &DesignSystem) -> Pixels {
    px(design.corners.badge)
}

/// Hairline divider width from the active design system.
#[inline]
pub fn hairline_width(design: &DesignSystem) -> Pixels {
    px(design.interaction.hairline_width)
}

/// Leading accent-bar width for banners and blockquotes.
#[inline]
pub fn accent_bar_width(design: &DesignSystem) -> Pixels {
    px(design.interaction.accent_bar_width)
}

/// Shared OpenType tabular-numerals (`tnum`) feature set for stable numeric alignment.
#[inline]
pub fn tabular_numerals() -> FontFeatures {
    static TNUM: OnceLock<FontFeatures> = OnceLock::new();
    TNUM.get_or_init(|| FontFeatures(Arc::new(vec![("tnum".to_string(), 1)])))
        .clone()
}

/// Control element radius (buttons, inputs, selects, icon buttons).
#[inline]
pub fn control_radius(design: &DesignSystem) -> Pixels {
    px(design.corners.md)
}

/// Container element radius (cards, dialogs, popovers, accordions).
#[inline]
pub fn container_radius(design: &DesignSystem) -> Pixels {
    px(design.corners.lg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_reflect_design_tokens_and_density() {
        let neutral = DesignSystem::neutral();
        assert_eq!(border_width(&neutral), px(1.0));
        assert_eq!(focus_ring_width(&neutral), px(2.0));
        assert_eq!(control_padding_x_rems(&neutral), rems(12.0 / 16.0));
        assert_eq!(chrome_padding_y_rems(&neutral), rems(8.0 / 16.0));
        assert_eq!(small_radius(&neutral), px(4.0));
        assert_eq!(control_radius(&neutral), px(8.0));
        assert_eq!(container_radius(&neutral), px(12.0));
        assert_eq!(nested_radius(8.0, 1.0), px(7.0));
        assert_eq!(nested_radius(0.0, 1.0), px(0.0));

        let apple = DesignSystem::apple_hig();
        assert_eq!(border_width(&apple), px(0.5));
        assert_eq!(focus_ring_width(&apple), px(3.0));
        assert_eq!(container_radius(&apple), px(22.0));

        let fluent = DesignSystem::fluent();
        assert_eq!(control_padding_x_rems(&fluent), rems(9.0 / 16.0));
        assert_eq!(chrome_padding_y_rems(&fluent), rems(8.0 / 16.0));

        let carbon = DesignSystem::carbon();
        assert_eq!(small_radius(&carbon), px(0.0));
        assert_eq!(control_radius(&carbon), px(0.0));
        assert_eq!(container_radius(&carbon), px(0.0));
    }
}
