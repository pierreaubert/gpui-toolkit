use super::types::DensityTier;
use serde::{Deserialize, Serialize};

fn default_list_row_padding_x() -> f32 {
    8.0
}

fn default_list_row_padding_y() -> f32 {
    4.0
}

fn default_chrome_bar_padding_y() -> f32 {
    4.0
}

/// Spacing and density rules.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpacingRules {
    /// Base grid unit in px. All spacing should be multiples of this.
    pub grid_unit: f32,
    /// Inline (horizontal) padding for controls: px.
    pub control_padding_x: f32,
    /// Block (vertical) padding for controls: px.
    pub control_padding_y: f32,
    /// Gap between controls in a group: px.
    pub control_gap: f32,
    /// Gap between groups/sections: px.
    pub section_gap: f32,
    /// Padding inside a card/panel: px.
    pub card_padding: f32,
    /// Inline (horizontal) padding for dense list/table/tree rows: px.
    #[serde(default = "default_list_row_padding_x")]
    pub list_row_padding_x: f32,
    /// Block (vertical) padding for dense list/table/tree rows: px.
    #[serde(default = "default_list_row_padding_y")]
    pub list_row_padding_y: f32,
    /// Total extra vertical breathing room for single-row chrome bars (mode line, status bar, minibuffer): px.
    #[serde(default = "default_chrome_bar_padding_y")]
    pub chrome_bar_padding_y: f32,
    /// Density tier (M3 compact/medium/expanded parity).
    pub density: DensityTier,
    /// Whether horizontal spacing flips in RTL layouts.
    pub flip_in_rtl: bool,
}

impl SpacingRules {
    pub fn new(
        grid_unit: f32,
        control_padding_x: f32,
        control_padding_y: f32,
        control_gap: f32,
        section_gap: f32,
        card_padding: f32,
    ) -> Self {
        assert!(
            grid_unit.is_finite() && grid_unit > 0.0,
            "grid_unit must be finite and > 0"
        );
        assert!(control_padding_x >= 0.0, "control_padding_x must be >= 0");
        assert!(control_padding_y >= 0.0, "control_padding_y must be >= 0");
        assert!(control_gap >= 0.0, "control_gap must be >= 0");
        assert!(section_gap >= 0.0, "section_gap must be >= 0");
        assert!(card_padding >= 0.0, "card_padding must be >= 0");
        Self {
            grid_unit,
            control_padding_x,
            control_padding_y,
            control_gap,
            section_gap,
            card_padding,
            list_row_padding_x: default_list_row_padding_x(),
            list_row_padding_y: default_list_row_padding_y(),
            chrome_bar_padding_y: default_chrome_bar_padding_y(),
            density: DensityTier::Medium,
            flip_in_rtl: true,
        }
    }

    /// Multiplier applied to control padding/gaps at the current density tier.
    pub fn density_scale(&self) -> f32 {
        self.density.scale()
    }

    /// Horizontal control padding scaled by the active density tier.
    pub fn scaled_control_padding_x(&self) -> f32 {
        self.control_padding_x * self.density_scale()
    }

    /// Vertical control padding scaled by the active density tier.
    pub fn scaled_control_padding_y(&self) -> f32 {
        self.control_padding_y * self.density_scale()
    }

    /// Gap between sibling controls scaled by the active density tier.
    pub fn scaled_control_gap(&self) -> f32 {
        self.control_gap * self.density_scale()
    }

    /// Gap between sections scaled by the active density tier.
    pub fn scaled_section_gap(&self) -> f32 {
        self.section_gap * self.density_scale()
    }

    /// Padding inside cards/panels scaled by the active density tier.
    pub fn scaled_card_padding(&self) -> f32 {
        self.card_padding * self.density_scale()
    }

    /// Horizontal row padding for lists, tables, and trees scaled by the active density tier.
    pub fn scaled_list_row_padding_x(&self) -> f32 {
        self.list_row_padding_x * self.density_scale()
    }

    /// Vertical row padding for lists, tables, and trees scaled by the active density tier.
    pub fn scaled_list_row_padding_y(&self) -> f32 {
        self.list_row_padding_y * self.density_scale()
    }

    /// Total height (in logical px) for single-row chrome bars given a line height.
    pub fn chrome_row_height(&self, line_height_px: f32) -> f32 {
        line_height_px + self.chrome_bar_padding_y.round().max(0.0)
    }
}
