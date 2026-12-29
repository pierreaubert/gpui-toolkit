use serde::{Deserialize, Serialize};

fn default_stroke_width() -> f32 {
    2.0
}

fn default_glass_opacity() -> f32 {
    0.0
}

fn default_flip_in_rtl() -> bool {
    true
}

/// Stroke endpoint and corner join style for vector icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum IconLineCap {
    /// Rounded stroke caps and joins (Lucide, SF Symbols, Material, Adwaita).
    #[default]
    Round,
    /// Square/sharp stroke caps and miter joins (Carbon).
    Square,
}

impl IconLineCap {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Round => "round",
            Self::Square => "square",
        }
    }
}

/// Treatment applied to icons representing an active or selected item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum IconActiveStyle {
    /// Keep outline strokes and shift tint color.
    #[default]
    Outline,
    /// Swap to a filled glyph variant when available.
    Filled,
    /// Wrap the icon in a tinted translucent pill (Material 3).
    TonalPill,
    /// Wrap the icon in a subtle translucent glass plate (macOS).
    Glass,
}

impl IconActiveStyle {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Outline => "outline",
            Self::Filled => "filled",
            Self::TonalPill => "tonal_pill",
            Self::Glass => "glass",
        }
    }
}

/// Background surface treatment behind standalone or toolbar icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum IconSurfaceTreatment {
    /// Direct glyph with no backing plate.
    #[default]
    Flat,
    /// Soft tinted tonal backing on active states.
    TonalPill,
    /// Translucent vibrancy/glass backing with hairline rim (macOS / iOS).
    Glass,
}

impl IconSurfaceTreatment {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::TonalPill => "tonal_pill",
            Self::Glass => "glass",
        }
    }
}

/// Platform-adaptive vector icon rules.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct IconRules {
    /// Default SVG stroke width in 24x24 viewBox units.
    #[serde(default = "default_stroke_width")]
    pub stroke_width: f32,
    /// Stroke cap and join geometry.
    #[serde(default)]
    pub line_cap: IconLineCap,
    /// Treatment used for active/selected icons.
    #[serde(default)]
    pub active_style: IconActiveStyle,
    /// Default surface treatment behind standalone/toolbar icons.
    #[serde(default)]
    pub surface_treatment: IconSurfaceTreatment,
    /// Whether directional icons mirror horizontally in RTL layouts.
    #[serde(default = "default_flip_in_rtl")]
    pub flip_in_rtl: bool,
    /// Translucent backing opacity in `[0.0, 1.0]` for glass/tonal surfaces.
    #[serde(default = "default_glass_opacity")]
    pub glass_opacity: f32,
}

impl Default for IconRules {
    fn default() -> Self {
        Self {
            stroke_width: default_stroke_width(),
            line_cap: IconLineCap::Round,
            active_style: IconActiveStyle::Outline,
            surface_treatment: IconSurfaceTreatment::Flat,
            flip_in_rtl: true,
            glass_opacity: default_glass_opacity(),
        }
    }
}

impl IconRules {
    /// Construct validated icon rules.
    pub fn new(
        stroke_width: f32,
        line_cap: IconLineCap,
        active_style: IconActiveStyle,
        surface_treatment: IconSurfaceTreatment,
        glass_opacity: f32,
    ) -> Self {
        assert!(
            stroke_width.is_finite() && stroke_width > 0.0,
            "icon.stroke_width must be finite and > 0"
        );
        assert!(
            glass_opacity.is_finite() && (0.0..=1.0).contains(&glass_opacity),
            "icon.glass_opacity must be finite and in [0, 1]"
        );
        Self {
            stroke_width,
            line_cap,
            active_style,
            surface_treatment,
            flip_in_rtl: true,
            glass_opacity,
        }
    }
}
