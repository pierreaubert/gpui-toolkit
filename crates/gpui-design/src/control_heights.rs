use serde::{Deserialize, Serialize};

/// Configurable single-line interactive control height tiers in logical pixels
/// at 1x zoom (divided by `16.0` for `Rems` so controls scale with font zoom).
///
/// Consumed by `Button`, `IconButton`, `Select`, `Input`, `NumberInput`, and
/// `ButtonSet` in `gpui-ui-kit` so sibling controls of the same size tier
/// share one vertical height and adapt together per `DesignSystem` preset.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ControlHeights {
    /// Extra small control height in px (default: 24.0, WCAG 2.5.8 floor).
    pub xs: f32,
    /// Small control height in px (default: 28.0).
    pub sm: f32,
    /// Medium control height in px (default: 34.0).
    pub md: f32,
    /// Large control height in px (default: 40.0).
    pub lg: f32,
    /// Extra large / touch-hero control height in px (default: 48.0).
    pub xl: f32,
}

impl Default for ControlHeights {
    fn default() -> Self {
        Self {
            xs: 24.0,
            sm: 28.0,
            md: 34.0,
            lg: 40.0,
            xl: 48.0,
        }
    }
}

impl ControlHeights {
    /// Construct validated control heights (`0 < xs <= sm <= md <= lg <= xl`).
    pub fn new(xs: f32, sm: f32, md: f32, lg: f32, xl: f32) -> Self {
        for (name, val) in [("xs", xs), ("sm", sm), ("md", md), ("lg", lg), ("xl", xl)] {
            assert!(
                val.is_finite() && val > 0.0,
                "control_heights.{name} must be finite and > 0"
            );
        }
        assert!(
            xs <= sm && sm <= md && md <= lg && lg <= xl,
            "control_heights must be ordered xs <= sm <= md <= lg <= xl"
        );
        Self { xs, sm, md, lg, xl }
    }
}
