use serde::{Deserialize, Serialize};

fn default_line_height() -> f32 {
    1.45
}

/// Typography rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypographyRules {
    /// Preferred font family name.
    pub font_family: String,
    /// Whether to use dynamic type sizes (Apple) or fixed scale.
    pub dynamic_sizing: bool,
    /// Base font size in px.
    pub base_size: f32,
    /// Small text size in px (labels, captions).
    pub small_size: f32,
    /// Large text size in px (headers, titles).
    pub large_size: f32,
    /// Unitless body line-height ratio (e.g. 1.45).
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    /// Fluid-type lower bound in px (`clamp()` min).
    pub fluid_min_size: f32,
    /// Fluid-type upper bound in px (`clamp()` max).
    pub fluid_max_size: f32,
}

impl TypographyRules {
    pub fn new(
        font_family: impl Into<String>,
        dynamic_sizing: bool,
        base_size: f32,
        small_size: f32,
        large_size: f32,
    ) -> Self {
        assert!(base_size > 0.0, "base_size must be > 0");
        assert!(small_size > 0.0, "small_size must be > 0");
        assert!(large_size > 0.0, "large_size must be > 0");
        Self {
            font_family: font_family.into(),
            dynamic_sizing,
            base_size,
            small_size,
            large_size,
            line_height: default_line_height(),
            fluid_min_size: small_size.min(base_size),
            fluid_max_size: large_size.max(base_size),
        }
    }

    /// CSS `clamp()` expression for fluid type between the fluid bounds.
    pub fn fluid_clamp_css(&self) -> String {
        format!(
            "clamp({}px, {}px + 1vw, {}px)",
            self.fluid_min_size, self.base_size, self.fluid_max_size
        )
    }

    /// Extra-small / caption font size in whole px (`small_size`).
    pub fn xs_size(&self) -> f32 {
        self.small_size.round()
    }

    /// Small / inline label font size in whole px on a modular step below `base_size`.
    pub fn sm_size(&self) -> f32 {
        let base = self.base_size.round();
        let stepped = if base <= 13.0 {
            base - 1.0
        } else {
            (base * 0.875).round()
        };
        stepped.max(self.xs_size())
    }

    /// Default body font size in whole px (`base_size`).
    pub fn md_size(&self) -> f32 {
        self.base_size.round()
    }

    /// Section / screen title font size in whole px (`~1.15x base_size`, at least `+2 px`).
    pub fn lg_size(&self) -> f32 {
        let md = self.md_size();
        (md * 1.15).round().max(md + 2.0)
    }

    /// Secondary display heading font size in whole px (`~1.4x base_size`, at least `+4 px` over `lg`).
    pub fn xl_size(&self) -> f32 {
        let lg = self.lg_size();
        (self.md_size() * 1.4).round().max(lg + 2.0)
    }

    /// Primary display heading font size in whole px (`large_size`, at least `+2 px` over `xl`).
    pub fn xxl_size(&self) -> f32 {
        self.large_size.round().max(self.xl_size() + 2.0)
    }
}
