use super::accent_palette::AccentPalette;
use super::accessibility_palette::AccessibilityPalette;
use super::built_in_theme_preset::BuiltInThemePreset;
use super::community_theme_bundle::CommunityThemeBundle;
use super::default::default_design_language;
use super::misc::{MAX_THEME_JSON_BYTES, contrast_ratio, relative_luminance, rust_identifier};
use super::types::AccentSource;
use super::types::EQCurveColors;
use super::types::GraphColors;
use super::types::MeterColors;
use super::types::PluginColors;
use super::types::SpectrumColors;
use super::types::ThemeAppearance;
pub use super::Color;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// Complete theme definition with all UI colors
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditorTheme {
    /// Theme name for display
    pub name: String,

    // Base colors
    pub background: Color,
    pub background_secondary: Color,
    pub background_tertiary: Color,
    pub surface: Color,
    pub surface_hover: Color,
    pub surface_selected: Color,

    // Text colors
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_disabled: Color,

    // Border colors
    pub border: Color,
    pub border_focused: Color,

    // Accent colors
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_muted: Color,

    // Text on accent
    pub text_on_accent: Color,
    pub text_on_accent_muted: Color,

    // Semantic colors
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub info: Color,

    // Level meter colors
    pub meter_normal: Color,
    pub meter_warning: Color,
    pub meter_clip: Color,

    // Button colors
    pub button_mute_active: Color,
    pub button_solo_active: Color,
    pub button_dim_active: Color,

    // Playback bar
    pub progress_bar_bg: Color,
    pub progress_bar_fill: Color,

    // Toast backgrounds
    pub toast_success_bg: Color,
    pub toast_error_bg: Color,
    pub toast_info_bg: Color,
    pub toast_warning_bg: Color,

    // Plugin colors
    pub plugin_colors: PluginColors,
    pub graph_colors: GraphColors,
    pub band_colors: Vec<Color>,
    pub eq_curve_colors: EQCurveColors,
    pub spectrum_colors: SpectrumColors,
    pub meter_colors: MeterColors,

    // Additional colors
    pub peak_indicator: Color,
    pub drag_over_highlight: Color,
    pub drag_over_border: Color,
    pub neutral_indicator: Color,
    pub warning_background: Color,
    pub knob_color: Color,
    pub optimization_color: Color,
    pub grid_color: Color,

    // Layout sizes
    pub separator_size: f32,

    // Font family
    pub font_family: String,

    /// Platform design language identifier (e.g., "neutral", "`apple_hig`", "material3", "fluent").
    /// Informational — the actual design system parameters live in `sotf-host::DesignSystem`.
    #[serde(default = "default_design_language")]
    pub design_language: String,
}

impl Default for EditorTheme {
    fn default() -> Self {
        Self::dark()
    }
}

impl EditorTheme {
    pub fn preset(preset: BuiltInThemePreset) -> Self {
        preset.to_theme()
    }

    pub fn accessibility_preset(accessibility: AccessibilityPalette) -> Self {
        match accessibility {
            AccessibilityPalette::Standard => Self::dark(),
            AccessibilityPalette::HighContrast => Self::high_contrast(),
            AccessibilityPalette::Protanopia => Self::protanopia(),
            AccessibilityPalette::Deuteranopia => Self::deuteranopia(),
            AccessibilityPalette::Tritanopia => Self::tritanopia(),
        }
    }

    /// Infer whether the theme is visually light or dark from the main background.
    ///
    /// Uses the WCAG relative-luminance contrast midpoint (`sqrt(1.05 * 0.05) - 0.05 ≈ 0.1791`)
    /// where black and white achieve equal contrast against the background.
    pub fn appearance(&self) -> ThemeAppearance {
        if relative_luminance(self.background) >= 0.1791 {
            ThemeAppearance::Light
        } else {
            ThemeAppearance::Dark
        }
    }

    /// Return a copy with the supplied accent palette applied to common accent slots.
    pub fn with_accent_palette(mut self, palette: AccentPalette) -> Self {
        self.accent = palette.accent;
        self.accent_hover = palette.accent_hover;
        self.accent_muted = palette.accent_muted;
        self.text_on_accent = palette.text_on_accent;
        self.text_on_accent_muted = palette.text_on_accent.with_alpha(0.8);
        self.border_focused = palette.accent;
        self.progress_bar_fill = palette.accent;
        self.drag_over_border = palette.accent;
        self.drag_over_highlight = palette.accent.with_alpha(0.25);
        self.neutral_indicator = palette.accent;
        self.optimization_color = palette.accent_hover;
        self
    }

    /// Return a copy with a harmonized accent generated from a system, wallpaper, or user seed.
    pub fn with_accent_seed(self, seed: Color, source: AccentSource) -> Self {
        let palette = AccentPalette::from_seed(seed, source, self.appearance());
        self.with_accent_palette(palette)
    }

    pub fn to_community_bundle(&self) -> CommunityThemeBundle {
        CommunityThemeBundle::from_theme(self.clone())
    }

    pub fn to_community_json(&self) -> Result<String, serde_json::Error> {
        self.to_community_bundle().to_json()
    }

    /// Validate WCAG AA contrast for core text/accent pairings.
    pub fn validate_accessibility(&self) -> Result<(), String> {
        let text_background = contrast_ratio(self.text_primary, self.background);
        if text_background < 4.5 {
            return Err(format!(
                "text_primary/background contrast {text_background:.2}:1 is below WCAG AA"
            ));
        }

        let text_surface = contrast_ratio(self.text_primary, self.surface);
        if text_surface < 4.5 {
            return Err(format!(
                "text_primary/surface contrast {text_surface:.2}:1 is below WCAG AA"
            ));
        }

        let accent_text = contrast_ratio(self.text_on_accent, self.accent);
        if accent_text < 4.5 {
            return Err(format!(
                "text_on_accent/accent contrast {accent_text:.2}:1 is below WCAG AA"
            ));
        }

        Ok(())
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "theme semantic colors are supplied as independent tokens"
    )]
    pub(super) fn with_accessible_semantics(
        mut self,
        name: &str,
        accent: Color,
        success: Color,
        warning: Color,
        error: Color,
        info: Color,
        secondary: Color,
    ) -> Self {
        self.name = name.to_string();
        self = self.with_accent_seed(accent, AccentSource::Theme);
        self.success = success;
        self.warning = warning;
        self.error = error;
        self.info = info;
        self.meter_normal = success;
        self.meter_warning = warning;
        self.meter_clip = error;
        self.button_mute_active = error;
        self.button_solo_active = warning;
        self.button_dim_active = secondary;
        self.toast_success_bg = success.with_alpha(0.22);
        self.toast_error_bg = error.with_alpha(0.22);
        self.toast_info_bg = info.with_alpha(0.22);
        self.toast_warning_bg = warning.with_alpha(0.22);
        self.plugin_colors = PluginColors {
            eq: accent,
            gain: success,
            upmixer: secondary,
            compressor: error,
            limiter: warning,
            gate: secondary,
            loudness: info,
            binaural: Color::from_hex(0xcc79a7),
            convolution: accent,
            monitor: success,
            spectrum: secondary,
            mute_solo: info,
        };
        self.graph_colors = GraphColors {
            input: info,
            target: success,
            filter_response: warning,
            corrected: accent,
            error,
            deviation: secondary,
            grid: self.grid_color,
            secondary_line: self.text_secondary,
            directivity_er: Color::from_hex(0xcc79a7),
            directivity_sp: secondary,
        };
        self.band_colors = vec![
            error,
            warning,
            success,
            info,
            accent,
            secondary,
            Color::from_hex(0xcc79a7),
            Color::from_hex(0x999999),
        ];
        self.eq_curve_colors.curve_boost = success;
        self.eq_curve_colors.curve_cut = error;
        self.eq_curve_colors.fill_boost = success.with_alpha(0.28);
        self.eq_curve_colors.fill_cut = error.with_alpha(0.28);
        self.spectrum_colors.bass = success;
        self.spectrum_colors.mids = warning;
        self.spectrum_colors.treble = error;
        self.meter_colors.normal = success;
        self.meter_colors.warning = warning;
        self.meter_colors.clip = error;
        self
    }

    /// Create the default dark theme
    pub fn dark() -> Self {
        Self {
            name: "Dark".to_string(),

            // Base colors
            background: Color::from_hex(0x1e1e1e),
            background_secondary: Color::from_hex(0x252525),
            background_tertiary: Color::from_hex(0x2d2d2d),
            surface: Color::from_hex(0x2d2d2d),
            surface_hover: Color::from_hex(0x3e3e3e),
            surface_selected: Color::from_hex(0x264f78),

            // Text colors
            text_primary: Color::from_hex(0xcccccc),
            text_secondary: Color::from_hex(0x999999),
            text_muted: Color::from_hex(0x666666),
            text_disabled: Color::from_hex(0x444444),

            // Border colors
            border: Color::from_hex(0x3e3e3e),
            border_focused: Color::from_hex(0x007acc),

            // Accent colors
            accent: Color::from_hex(0x007acc),
            accent_hover: Color::from_hex(0x1c8cd9),
            accent_muted: Color::from_hex(0x264f78),

            // Text on accent
            text_on_accent: Color::from_hex(0xffffff),
            text_on_accent_muted: Color::new(255, 255, 255, 204),

            // Semantic colors
            success: Color::from_hex(0x4ec9b0),
            warning: Color::from_hex(0xdcdcaa),
            error: Color::from_hex(0xf48771),
            info: Color::from_hex(0x569cd6),

            // Level meter colors
            meter_normal: Color::from_hex(0x22c55e),
            meter_warning: Color::from_hex(0xf59e0b),
            meter_clip: Color::from_hex(0xdc2626),

            // Button colors
            button_mute_active: Color::from_hex(0xdc2626),
            button_solo_active: Color::from_hex(0xf59e0b),
            button_dim_active: Color::from_hex(0x6366f1),

            // Playback bar
            progress_bar_bg: Color::from_hex(0x3e3e3e),
            progress_bar_fill: Color::from_hex(0x007acc),

            // Toast backgrounds
            toast_success_bg: Color::from_hex(0x1e3a1e),
            toast_error_bg: Color::from_hex(0x3a1e1e),
            toast_info_bg: Color::from_hex(0x1e2a3a),
            toast_warning_bg: Color::from_hex(0x3a2e1e),

            // Plugin colors
            plugin_colors: PluginColors {
                eq: Color::from_hex(0x2563eb),
                gain: Color::from_hex(0x059669),
                upmixer: Color::from_hex(0x7c3aed),
                compressor: Color::from_hex(0xdc2626),
                limiter: Color::from_hex(0xea580c),
                gate: Color::from_hex(0xca8a04),
                loudness: Color::from_hex(0x0891b2),
                binaural: Color::from_hex(0xdb2777),
                convolution: Color::from_hex(0x4f46e5),
                monitor: Color::from_hex(0x14b8a6),
                spectrum: Color::from_hex(0x8b5cf6),
                mute_solo: Color::from_hex(0x6366f1),
            },
            graph_colors: GraphColors {
                input: Color::from_hex(0x6366f1),
                target: Color::from_hex(0x22c55e),
                filter_response: Color::from_hex(0xf59e0b),
                corrected: Color::from_hex(0x3b82f6),
                error: Color::from_hex(0xef4444),
                deviation: Color::from_hex(0x8b5cf6),
                grid: Color::new(255, 255, 255, 21),
                secondary_line: Color::from_hex(0xaaaaaa),
                directivity_er: Color::from_hex(0xf472b6),
                directivity_sp: Color::from_hex(0xc084fc),
            },
            band_colors: vec![
                Color::from_hex(0xef4444),
                Color::from_hex(0xf97316),
                Color::from_hex(0xeab308),
                Color::from_hex(0x22c55e),
                Color::from_hex(0x14b8a6),
                Color::from_hex(0x3b82f6),
                Color::from_hex(0x8b5cf6),
                Color::from_hex(0xec4899),
                Color::from_hex(0x6366f1),
                Color::from_hex(0x06b6d4),
                Color::from_hex(0x9ca3af),
            ],
            eq_curve_colors: EQCurveColors {
                background: Color::from_hex(0x1a1a1a),
                grid: Color::new(255, 255, 255, 32),
                curve_boost: Color::from_hex(0x22c55e),
                curve_cut: Color::from_hex(0xef4444),
                fill_boost: Color::new(34, 197, 94, 64),
                fill_cut: Color::new(239, 68, 68, 64),
                zero_line: Color::new(255, 255, 255, 64),
            },
            spectrum_colors: SpectrumColors {
                background: Color::from_hex(0x000000),
                bass: Color::from_hex(0x22c55e),
                mids: Color::from_hex(0xeab308),
                treble: Color::from_hex(0xef4444),
            },
            meter_colors: MeterColors {
                background: Color::from_hex(0x1e1e1e),
                normal: Color::from_hex(0x22c55e),
                warning: Color::from_hex(0xf59e0b),
                clip: Color::from_hex(0xdc2626),
                peak: Color::from_hex(0xffffff),
                text: Color::from_hex(0x999999),
            },

            // Additional colors
            peak_indicator: Color::from_hex(0xffffff),
            drag_over_highlight: Color::new(59, 130, 246, 64),
            drag_over_border: Color::from_hex(0x3b82f6),
            neutral_indicator: Color::from_hex(0x6366f1),
            warning_background: Color::new(245, 158, 11, 51),
            knob_color: Color::from_hex(0xffffff),
            optimization_color: Color::from_hex(0x8b5cf6),
            grid_color: Color::new(255, 255, 255, 21),

            // Layout sizes
            separator_size: 20.0,

            // Font family
            font_family: ".SystemUI".to_string(),
            design_language: "neutral".to_string(),
        }
    }

    /// Create a light theme
    pub fn light() -> Self {
        Self {
            name: "Light".to_string(),

            background: Color::from_hex(0xf5f5f5),
            background_secondary: Color::from_hex(0xececec),
            background_tertiary: Color::from_hex(0xe0e0e0),
            surface: Color::from_hex(0xffffff),
            surface_hover: Color::from_hex(0xf0f0f0),
            surface_selected: Color::from_hex(0xd0e8ff),

            text_primary: Color::from_hex(0x1e1e1e),
            text_secondary: Color::from_hex(0x555555),
            text_muted: Color::from_hex(0x888888),
            text_disabled: Color::from_hex(0xbbbbbb),

            border: Color::from_hex(0xd0d0d0),
            border_focused: Color::from_hex(0x0066cc),

            accent: Color::from_hex(0x0066cc),
            accent_hover: Color::from_hex(0x0078e6),
            accent_muted: Color::from_hex(0xb3d4f7),

            text_on_accent: Color::from_hex(0xffffff),
            text_on_accent_muted: Color::new(255, 255, 255, 204),

            success: Color::from_hex(0x16a34a),
            warning: Color::from_hex(0xca8a04),
            error: Color::from_hex(0xdc2626),
            info: Color::from_hex(0x2563eb),

            meter_normal: Color::from_hex(0x16a34a),
            meter_warning: Color::from_hex(0xca8a04),
            meter_clip: Color::from_hex(0xdc2626),

            button_mute_active: Color::from_hex(0xdc2626),
            button_solo_active: Color::from_hex(0xca8a04),
            button_dim_active: Color::from_hex(0x6366f1),

            progress_bar_bg: Color::from_hex(0xd0d0d0),
            progress_bar_fill: Color::from_hex(0x0066cc),

            toast_success_bg: Color::from_hex(0xd1fae5),
            toast_error_bg: Color::from_hex(0xfee2e2),
            toast_info_bg: Color::from_hex(0xdbeafe),
            toast_warning_bg: Color::from_hex(0xfef3c7),

            plugin_colors: PluginColors {
                eq: Color::from_hex(0x2563eb),
                gain: Color::from_hex(0x16a34a),
                upmixer: Color::from_hex(0x7c3aed),
                compressor: Color::from_hex(0xdc2626),
                limiter: Color::from_hex(0xea580c),
                gate: Color::from_hex(0xca8a04),
                loudness: Color::from_hex(0x0891b2),
                binaural: Color::from_hex(0xdb2777),
                convolution: Color::from_hex(0x4f46e5),
                monitor: Color::from_hex(0x14b8a6),
                spectrum: Color::from_hex(0x8b5cf6),
                mute_solo: Color::from_hex(0x6366f1),
            },
            graph_colors: GraphColors {
                input: Color::from_hex(0x6366f1),
                target: Color::from_hex(0x16a34a),
                filter_response: Color::from_hex(0xca8a04),
                corrected: Color::from_hex(0x2563eb),
                error: Color::from_hex(0xdc2626),
                deviation: Color::from_hex(0x7c3aed),
                grid: Color::new(0, 0, 0, 21),
                secondary_line: Color::from_hex(0x888888),
                directivity_er: Color::from_hex(0xec4899),
                directivity_sp: Color::from_hex(0xa855f7),
            },
            band_colors: vec![
                Color::from_hex(0xdc2626),
                Color::from_hex(0xea580c),
                Color::from_hex(0xca8a04),
                Color::from_hex(0x16a34a),
                Color::from_hex(0x0d9488),
                Color::from_hex(0x2563eb),
                Color::from_hex(0x7c3aed),
                Color::from_hex(0xdb2777),
                Color::from_hex(0x4f46e5),
                Color::from_hex(0x0891b2),
                Color::from_hex(0x6b7280),
            ],
            eq_curve_colors: EQCurveColors {
                background: Color::from_hex(0xfafafa),
                grid: Color::new(0, 0, 0, 25),
                curve_boost: Color::from_hex(0x16a34a),
                curve_cut: Color::from_hex(0xdc2626),
                fill_boost: Color::new(22, 163, 74, 64),
                fill_cut: Color::new(220, 38, 38, 64),
                zero_line: Color::new(0, 0, 0, 64),
            },
            spectrum_colors: SpectrumColors {
                background: Color::from_hex(0xfafafa),
                bass: Color::from_hex(0x16a34a),
                mids: Color::from_hex(0xca8a04),
                treble: Color::from_hex(0xdc2626),
            },
            meter_colors: MeterColors {
                background: Color::from_hex(0xf5f5f5),
                normal: Color::from_hex(0x16a34a),
                warning: Color::from_hex(0xca8a04),
                clip: Color::from_hex(0xdc2626),
                peak: Color::from_hex(0x1e1e1e),
                text: Color::from_hex(0x555555),
            },

            peak_indicator: Color::from_hex(0x1e1e1e),
            drag_over_highlight: Color::new(37, 99, 235, 64),
            drag_over_border: Color::from_hex(0x2563eb),
            neutral_indicator: Color::from_hex(0x6366f1),
            warning_background: Color::new(202, 138, 4, 51),
            knob_color: Color::from_hex(0x333333),
            optimization_color: Color::from_hex(0x7c3aed),
            grid_color: Color::new(0, 0, 0, 21),

            separator_size: 20.0,
            font_family: ".SystemUI".to_string(),
            design_language: "neutral".to_string(),
        }
    }

    /// Create a high contrast dark theme
    pub fn high_contrast() -> Self {
        Self {
            name: "High Contrast".to_string(),

            background: Color::from_hex(0x000000),
            background_secondary: Color::from_hex(0x0a0a0a),
            background_tertiary: Color::from_hex(0x141414),
            surface: Color::from_hex(0x1a1a1a),
            surface_hover: Color::from_hex(0x2a2a2a),
            surface_selected: Color::from_hex(0x3a3a3a),

            text_primary: Color::from_hex(0xffffff),
            text_secondary: Color::from_hex(0xdddddd),
            text_muted: Color::from_hex(0x999999),
            text_disabled: Color::from_hex(0x555555),

            border: Color::from_hex(0x555555),
            border_focused: Color::from_hex(0x00ffff),

            accent: Color::from_hex(0x00ffff),
            accent_hover: Color::from_hex(0x33ffff),
            accent_muted: Color::from_hex(0x006666),

            text_on_accent: Color::from_hex(0x000000),
            text_on_accent_muted: Color::new(0, 0, 0, 204),

            success: Color::from_hex(0x00ff00),
            warning: Color::from_hex(0xffff00),
            error: Color::from_hex(0xff0000),
            info: Color::from_hex(0x00aaff),

            meter_normal: Color::from_hex(0x00ff00),
            meter_warning: Color::from_hex(0xffff00),
            meter_clip: Color::from_hex(0xff0000),

            button_mute_active: Color::from_hex(0xff0000),
            button_solo_active: Color::from_hex(0xffff00),
            button_dim_active: Color::from_hex(0x0088ff),

            progress_bar_bg: Color::from_hex(0x333333),
            progress_bar_fill: Color::from_hex(0x00ffff),

            toast_success_bg: Color::from_hex(0x003300),
            toast_error_bg: Color::from_hex(0x330000),
            toast_info_bg: Color::from_hex(0x003333),
            toast_warning_bg: Color::from_hex(0x333300),

            plugin_colors: PluginColors {
                eq: Color::from_hex(0x0088ff),
                gain: Color::from_hex(0x00ff00),
                upmixer: Color::from_hex(0xaa00ff),
                compressor: Color::from_hex(0xff0000),
                limiter: Color::from_hex(0xff6600),
                gate: Color::from_hex(0xffaa00),
                loudness: Color::from_hex(0x00aaff),
                binaural: Color::from_hex(0xff00aa),
                convolution: Color::from_hex(0x6600ff),
                monitor: Color::from_hex(0x00ffaa),
                spectrum: Color::from_hex(0xaa00ff),
                mute_solo: Color::from_hex(0x8888ff),
            },
            graph_colors: GraphColors {
                input: Color::from_hex(0x8888ff),
                target: Color::from_hex(0x00ff00),
                filter_response: Color::from_hex(0xffaa00),
                corrected: Color::from_hex(0x0088ff),
                error: Color::from_hex(0xff0000),
                deviation: Color::from_hex(0xaa00ff),
                grid: Color::new(255, 255, 255, 40),
                secondary_line: Color::from_hex(0xcccccc),
                directivity_er: Color::from_hex(0xff66cc),
                directivity_sp: Color::from_hex(0xcc66ff),
            },
            band_colors: vec![
                Color::from_hex(0xff0000),
                Color::from_hex(0xff6600),
                Color::from_hex(0xffaa00),
                Color::from_hex(0x00ff00),
                Color::from_hex(0x00ffaa),
                Color::from_hex(0x0088ff),
                Color::from_hex(0xaa00ff),
                Color::from_hex(0xff00aa),
                Color::from_hex(0x8888ff),
                Color::from_hex(0x00aaff),
                Color::from_hex(0xcccccc),
            ],
            eq_curve_colors: EQCurveColors {
                background: Color::from_hex(0x000000),
                grid: Color::new(255, 255, 255, 60),
                curve_boost: Color::from_hex(0x00ff00),
                curve_cut: Color::from_hex(0xff0000),
                fill_boost: Color::new(0, 255, 0, 80),
                fill_cut: Color::new(255, 0, 0, 80),
                zero_line: Color::new(255, 255, 255, 100),
            },
            spectrum_colors: SpectrumColors {
                background: Color::from_hex(0x000000),
                bass: Color::from_hex(0x00ff00),
                mids: Color::from_hex(0xffaa00),
                treble: Color::from_hex(0xff0000),
            },
            meter_colors: MeterColors {
                background: Color::from_hex(0x000000),
                normal: Color::from_hex(0x00ff00),
                warning: Color::from_hex(0xffff00),
                clip: Color::from_hex(0xff0000),
                peak: Color::from_hex(0xffffff),
                text: Color::from_hex(0xdddddd),
            },

            peak_indicator: Color::from_hex(0xffffff),
            drag_over_highlight: Color::new(0, 255, 255, 80),
            drag_over_border: Color::from_hex(0x00ffff),
            neutral_indicator: Color::from_hex(0x8888ff),
            warning_background: Color::new(255, 255, 0, 60),
            knob_color: Color::from_hex(0xffffff),
            optimization_color: Color::from_hex(0xaa00ff),
            grid_color: Color::new(255, 255, 255, 40),

            separator_size: 20.0,
            font_family: ".SystemUI".to_string(),
            design_language: "neutral".to_string(),
        }
    }

    /// Create a dark palette tuned for protanopia-safe semantic separation.
    pub fn protanopia() -> Self {
        Self::dark().with_accessible_semantics(
            "Protanopia",
            Color::from_hex(0x0072b2),
            Color::from_hex(0x009e73),
            Color::from_hex(0xe69f00),
            Color::from_hex(0xcc79a7),
            Color::from_hex(0x56b4e9),
            Color::from_hex(0xf0e442),
        )
    }

    /// Create a dark palette tuned for deuteranopia-safe semantic separation.
    pub fn deuteranopia() -> Self {
        Self::dark().with_accessible_semantics(
            "Deuteranopia",
            Color::from_hex(0x0072b2),
            Color::from_hex(0x56b4e9),
            Color::from_hex(0xe69f00),
            Color::from_hex(0xd55e00),
            Color::from_hex(0xcc79a7),
            Color::from_hex(0xf0e442),
        )
    }

    /// Create a dark palette tuned for tritanopia-safe semantic separation.
    pub fn tritanopia() -> Self {
        Self::dark().with_accessible_semantics(
            "Tritanopia",
            Color::from_hex(0xcc79a7),
            Color::from_hex(0x009e73),
            Color::from_hex(0xd55e00),
            Color::from_hex(0xe64b35),
            Color::from_hex(0x999999),
            Color::from_hex(0x0072b2),
        )
    }

    /// Create a Nord theme
    pub fn nord() -> Self {
        Self {
            name: "Nord".to_string(),

            background: Color::from_hex(0x2e3440),
            background_secondary: Color::from_hex(0x3b4252),
            background_tertiary: Color::from_hex(0x434c5e),
            surface: Color::from_hex(0x3b4252),
            surface_hover: Color::from_hex(0x434c5e),
            surface_selected: Color::from_hex(0x4c566a),

            text_primary: Color::from_hex(0xeceff4),
            text_secondary: Color::from_hex(0xd8dee9),
            text_muted: Color::from_hex(0x81a1c1),
            text_disabled: Color::from_hex(0x4c566a),

            border: Color::from_hex(0x4c566a),
            border_focused: Color::from_hex(0x88c0d0),

            accent: Color::from_hex(0x88c0d0),
            accent_hover: Color::from_hex(0x8fbcbb),
            accent_muted: Color::from_hex(0x5e81ac),

            text_on_accent: Color::from_hex(0x2e3440),
            text_on_accent_muted: Color::new(46, 52, 64, 204),

            success: Color::from_hex(0xa3be8c),
            warning: Color::from_hex(0xebcb8b),
            error: Color::from_hex(0xbf616a),
            info: Color::from_hex(0x81a1c1),

            meter_normal: Color::from_hex(0xa3be8c),
            meter_warning: Color::from_hex(0xebcb8b),
            meter_clip: Color::from_hex(0xbf616a),

            button_mute_active: Color::from_hex(0xbf616a),
            button_solo_active: Color::from_hex(0xebcb8b),
            button_dim_active: Color::from_hex(0x5e81ac),

            progress_bar_bg: Color::from_hex(0x4c566a),
            progress_bar_fill: Color::from_hex(0x88c0d0),

            toast_success_bg: Color::from_hex(0x3e4f41),
            toast_error_bg: Color::from_hex(0x4a3638),
            toast_info_bg: Color::from_hex(0x38445a),
            toast_warning_bg: Color::from_hex(0x4c4639),

            plugin_colors: PluginColors {
                eq: Color::from_hex(0x5e81ac),
                gain: Color::from_hex(0xa3be8c),
                upmixer: Color::from_hex(0xb48ead),
                compressor: Color::from_hex(0xbf616a),
                limiter: Color::from_hex(0xd08770),
                gate: Color::from_hex(0xebcb8b),
                loudness: Color::from_hex(0x88c0d0),
                binaural: Color::from_hex(0xb48ead),
                convolution: Color::from_hex(0x81a1c1),
                monitor: Color::from_hex(0x8fbcbb),
                spectrum: Color::from_hex(0xb48ead),
                mute_solo: Color::from_hex(0x5e81ac),
            },
            graph_colors: GraphColors {
                input: Color::from_hex(0x5e81ac),
                target: Color::from_hex(0xa3be8c),
                filter_response: Color::from_hex(0xebcb8b),
                corrected: Color::from_hex(0x81a1c1),
                error: Color::from_hex(0xbf616a),
                deviation: Color::from_hex(0xb48ead),
                grid: Color::new(216, 222, 233, 30),
                secondary_line: Color::from_hex(0xd8dee9),
                directivity_er: Color::from_hex(0xb48ead),
                directivity_sp: Color::from_hex(0x81a1c1),
            },
            band_colors: vec![
                Color::from_hex(0xbf616a),
                Color::from_hex(0xd08770),
                Color::from_hex(0xebcb8b),
                Color::from_hex(0xa3be8c),
                Color::from_hex(0x8fbcbb),
                Color::from_hex(0x88c0d0),
                Color::from_hex(0x81a1c1),
                Color::from_hex(0x5e81ac),
                Color::from_hex(0xb48ead),
                Color::from_hex(0x88c0d0),
                Color::from_hex(0x4c566a),
            ],
            eq_curve_colors: EQCurveColors {
                background: Color::from_hex(0x2e3440),
                grid: Color::new(216, 222, 233, 40),
                curve_boost: Color::from_hex(0xa3be8c),
                curve_cut: Color::from_hex(0xbf616a),
                fill_boost: Color::new(163, 190, 140, 64),
                fill_cut: Color::new(191, 97, 106, 64),
                zero_line: Color::new(216, 222, 233, 80),
            },
            spectrum_colors: SpectrumColors {
                background: Color::from_hex(0x2e3440),
                bass: Color::from_hex(0xa3be8c),
                mids: Color::from_hex(0xebcb8b),
                treble: Color::from_hex(0xbf616a),
            },
            meter_colors: MeterColors {
                background: Color::from_hex(0x2e3440),
                normal: Color::from_hex(0xa3be8c),
                warning: Color::from_hex(0xebcb8b),
                clip: Color::from_hex(0xbf616a),
                peak: Color::from_hex(0xeceff4),
                text: Color::from_hex(0xd8dee9),
            },

            peak_indicator: Color::from_hex(0xeceff4),
            drag_over_highlight: Color::new(136, 192, 208, 64),
            drag_over_border: Color::from_hex(0x88c0d0),
            neutral_indicator: Color::from_hex(0x5e81ac),
            warning_background: Color::new(235, 203, 139, 51),
            knob_color: Color::from_hex(0xeceff4),
            optimization_color: Color::from_hex(0xb48ead),
            grid_color: Color::new(216, 222, 233, 30),

            separator_size: 20.0,
            font_family: ".SystemUI".to_string(),
            design_language: "neutral".to_string(),
        }
    }

    /// Create a Dracula theme
    pub fn dracula() -> Self {
        Self {
            name: "Dracula".to_string(),

            background: Color::from_hex(0x282a36),
            background_secondary: Color::from_hex(0x21222c),
            background_tertiary: Color::from_hex(0x191a21),
            surface: Color::from_hex(0x44475a),
            surface_hover: Color::from_hex(0x6272a4),
            surface_selected: Color::from_hex(0x60709f),

            text_primary: Color::from_hex(0xf8f8f2),
            text_secondary: Color::from_hex(0xbfbfbf),
            text_muted: Color::from_hex(0x6272a4),
            text_disabled: Color::from_hex(0x44475a),

            border: Color::from_hex(0x44475a),
            border_focused: Color::from_hex(0xbd93f9),

            accent: Color::from_hex(0xbd93f9),
            accent_hover: Color::from_hex(0xff79c6),
            accent_muted: Color::from_hex(0x6272a4),

            text_on_accent: Color::from_hex(0x282a36),
            text_on_accent_muted: Color::new(40, 42, 54, 204),

            success: Color::from_hex(0x50fa7b),
            warning: Color::from_hex(0xf1fa8c),
            error: Color::from_hex(0xff5555),
            info: Color::from_hex(0x8be9fd),

            meter_normal: Color::from_hex(0x50fa7b),
            meter_warning: Color::from_hex(0xf1fa8c),
            meter_clip: Color::from_hex(0xff5555),

            button_mute_active: Color::from_hex(0xff5555),
            button_solo_active: Color::from_hex(0xf1fa8c),
            button_dim_active: Color::from_hex(0xbd93f9),

            progress_bar_bg: Color::from_hex(0x44475a),
            progress_bar_fill: Color::from_hex(0xbd93f9),

            toast_success_bg: Color::from_hex(0x1e3a26),
            toast_error_bg: Color::from_hex(0x3a1e1e),
            toast_info_bg: Color::from_hex(0x1e2f3a),
            toast_warning_bg: Color::from_hex(0x3a3a1e),

            plugin_colors: PluginColors {
                eq: Color::from_hex(0x8be9fd),
                gain: Color::from_hex(0x50fa7b),
                upmixer: Color::from_hex(0xbd93f9),
                compressor: Color::from_hex(0xff5555),
                limiter: Color::from_hex(0xffb86c),
                gate: Color::from_hex(0xf1fa8c),
                loudness: Color::from_hex(0x8be9fd),
                binaural: Color::from_hex(0xff79c6),
                convolution: Color::from_hex(0xbd93f9),
                monitor: Color::from_hex(0x50fa7b),
                spectrum: Color::from_hex(0xbd93f9),
                mute_solo: Color::from_hex(0x6272a4),
            },
            graph_colors: GraphColors {
                input: Color::from_hex(0x6272a4),
                target: Color::from_hex(0x50fa7b),
                filter_response: Color::from_hex(0xf1fa8c),
                corrected: Color::from_hex(0x8be9fd),
                error: Color::from_hex(0xff5555),
                deviation: Color::from_hex(0xbd93f9),
                grid: Color::new(248, 248, 242, 25),
                secondary_line: Color::from_hex(0xbfbfbf),
                directivity_er: Color::from_hex(0xff79c6),
                directivity_sp: Color::from_hex(0xbd93f9),
            },
            band_colors: vec![
                Color::from_hex(0xff5555),
                Color::from_hex(0xffb86c),
                Color::from_hex(0xf1fa8c),
                Color::from_hex(0x50fa7b),
                Color::from_hex(0x8be9fd),
                Color::from_hex(0xbd93f9),
                Color::from_hex(0xff79c6),
                Color::from_hex(0x6272a4),
                Color::from_hex(0xbd93f9),
                Color::from_hex(0x8be9fd),
                Color::from_hex(0x44475a),
            ],
            eq_curve_colors: EQCurveColors {
                background: Color::from_hex(0x282a36),
                grid: Color::new(248, 248, 242, 35),
                curve_boost: Color::from_hex(0x50fa7b),
                curve_cut: Color::from_hex(0xff5555),
                fill_boost: Color::new(80, 250, 123, 64),
                fill_cut: Color::new(255, 85, 85, 64),
                zero_line: Color::new(248, 248, 242, 80),
            },
            spectrum_colors: SpectrumColors {
                background: Color::from_hex(0x282a36),
                bass: Color::from_hex(0x50fa7b),
                mids: Color::from_hex(0xf1fa8c),
                treble: Color::from_hex(0xff5555),
            },
            meter_colors: MeterColors {
                background: Color::from_hex(0x282a36),
                normal: Color::from_hex(0x50fa7b),
                warning: Color::from_hex(0xf1fa8c),
                clip: Color::from_hex(0xff5555),
                peak: Color::from_hex(0xf8f8f2),
                text: Color::from_hex(0xbfbfbf),
            },

            peak_indicator: Color::from_hex(0xf8f8f2),
            drag_over_highlight: Color::new(189, 147, 249, 64),
            drag_over_border: Color::from_hex(0xbd93f9),
            neutral_indicator: Color::from_hex(0x6272a4),
            warning_background: Color::new(241, 250, 140, 51),
            knob_color: Color::from_hex(0xf8f8f2),
            optimization_color: Color::from_hex(0xbd93f9),
            grid_color: Color::new(248, 248, 242, 25),

            separator_size: 20.0,
            font_family: ".SystemUI".to_string(),
            design_language: "neutral".to_string(),
        }
    }

    /// Native macOS dark theme from `AppKit` semantic colors.
    ///
    /// UI chrome mirrors `gpui_ui_kit::Theme::macos_dark`; audio and
    /// visualization palettes are inherited from [`Self::dark`].
    pub fn macos_dark() -> Self {
        let mut theme = Self::dark();
        theme.name = "macOS Dark".to_string();
        theme.background = Color::from_hex(0x1e1e1e);
        theme.background_secondary = Color::from_hex(0x252525);
        theme.background_tertiary = Color::from_hex(0x2c2c2c);
        theme.surface = Color::from_hex(0x282828);
        theme.surface_hover = Color::from_hex(0x333333);
        theme.surface_selected = Color::from_hex(0x0059d1);
        theme.text_primary = Color::from_hex_alpha(0xffffffd8);
        theme.text_secondary = Color::from_hex_alpha(0xffffff8c);
        theme.text_muted = Color::from_hex_alpha(0xffffff3f);
        theme.text_disabled = Color::from_hex_alpha(0xffffff3f);
        theme.border = Color::from_hex_alpha(0xffffff19);
        theme.border_focused = Color::from_hex_alpha(0x1aa9ff7f);
        theme.accent = Color::from_hex(0x007aff);
        theme.accent_hover = Color::from_hex(0x1a87ff);
        theme.accent_muted = Color::from_hex_alpha(0x007aff33);
        theme.text_on_accent = Color::from_hex(0xffffff);
        theme.success = Color::from_hex(0x30d158);
        theme.warning = Color::from_hex(0xff9230);
        theme.error = Color::from_hex(0xff4245);
        theme.info = Color::from_hex(0x0091ff);
        theme.progress_bar_bg = Color::from_hex(0x333333);
        theme.progress_bar_fill = Color::from_hex(0x007aff);
        theme.toast_success_bg = Color::from_hex_alpha(0x30d1582e);
        theme.toast_error_bg = Color::from_hex_alpha(0xff42452e);
        theme.toast_info_bg = Color::from_hex_alpha(0x0091ff2e);
        theme.toast_warning_bg = Color::from_hex_alpha(0xff92302e);
        theme.design_language = "macos".to_string();
        theme
    }

    /// Native macOS light theme from `AppKit` semantic colors.
    ///
    /// UI chrome mirrors `gpui_ui_kit::Theme::macos_light`; audio and
    /// visualization palettes are inherited from [`Self::light`].
    pub fn macos_light() -> Self {
        let mut theme = Self::light();
        theme.name = "macOS Light".to_string();
        theme.background = Color::from_hex(0xffffff);
        theme.background_secondary = Color::from_hex(0xf6f6f6);
        theme.background_tertiary = Color::from_hex(0xededed);
        theme.surface = Color::from_hex(0xffffff);
        theme.surface_hover = Color::from_hex(0xf5f5f5);
        theme.surface_selected = Color::from_hex(0x0064e1);
        theme.text_primary = Color::from_hex_alpha(0x000000d8);
        theme.text_secondary = Color::from_hex_alpha(0x0000007f);
        theme.text_muted = Color::from_hex_alpha(0x00000042);
        theme.text_disabled = Color::from_hex_alpha(0x0000003f);
        theme.border = Color::from_hex_alpha(0x00000019);
        theme.border_focused = Color::from_hex_alpha(0x0067f47f);
        theme.accent = Color::from_hex(0x007aff);
        theme.accent_hover = Color::from_hex(0x006ee6);
        theme.accent_muted = Color::from_hex_alpha(0x007aff22);
        theme.text_on_accent = Color::from_hex(0xffffff);
        theme.success = Color::from_hex(0x34c759);
        theme.warning = Color::from_hex(0xff8d28);
        theme.error = Color::from_hex(0xff383c);
        theme.info = Color::from_hex(0x0088ff);
        theme.progress_bar_bg = Color::from_hex(0xe6e6e6);
        theme.progress_bar_fill = Color::from_hex(0x007aff);
        theme.toast_success_bg = Color::from_hex_alpha(0x34c7591f);
        theme.toast_error_bg = Color::from_hex_alpha(0xff383c1f);
        theme.toast_info_bg = Color::from_hex_alpha(0x0088ff1f);
        theme.toast_warning_bg = Color::from_hex_alpha(0xff8d281f);
        theme.design_language = "macos".to_string();
        theme
    }

    /// Native Windows 11 dark theme from Fluent theme resources.
    ///
    /// UI chrome mirrors `gpui_ui_kit::Theme::fluent_dark`; audio and
    /// visualization palettes are inherited from [`Self::dark`].
    pub fn fluent_dark() -> Self {
        let mut theme = Self::dark();
        theme.name = "Fluent Dark".to_string();
        theme.background = Color::from_hex(0x202020);
        theme.background_secondary = Color::from_hex(0x282828);
        theme.background_tertiary = Color::from_hex(0x2d2d2d);
        theme.surface = Color::from_hex(0x2b2b2b);
        theme.surface_hover = Color::from_hex(0x323232);
        theme.surface_selected = Color::from_hex_alpha(0x60cdff66);
        theme.text_primary = Color::from_hex(0xffffff);
        theme.text_secondary = Color::from_hex(0xc5c5c5);
        theme.text_muted = Color::from_hex(0x8b8b8b);
        theme.text_disabled = Color::from_hex(0x707070);
        theme.border = Color::from_hex(0x2e2e2e);
        theme.border_focused = Color::from_hex(0x60cdff);
        theme.accent = Color::from_hex(0x60cdff);
        theme.accent_hover = Color::from_hex(0x7bd4ff);
        theme.accent_muted = Color::from_hex_alpha(0x60cdff33);
        theme.text_on_accent = Color::from_hex(0x000000);
        theme.text_on_accent_muted = Color::new(0, 0, 0, 204);
        theme.success = Color::from_hex(0x6ccb5f);
        theme.warning = Color::from_hex(0xfce100);
        theme.error = Color::from_hex(0xff99a4);
        theme.info = Color::from_hex(0x60cdff);
        theme.progress_bar_bg = Color::from_hex(0x3a3a3a);
        theme.progress_bar_fill = Color::from_hex(0x60cdff);
        theme.toast_success_bg = Color::from_hex_alpha(0x6ccb5f2e);
        theme.toast_error_bg = Color::from_hex_alpha(0xff99a42e);
        theme.toast_info_bg = Color::from_hex_alpha(0x60cdff2e);
        theme.toast_warning_bg = Color::from_hex_alpha(0xfce1002e);
        theme.font_family = "Segoe UI Variable".to_string();
        theme.design_language = "fluent".to_string();
        theme
    }

    /// Native Windows 11 light theme from Fluent theme resources.
    ///
    /// UI chrome mirrors `gpui_ui_kit::Theme::fluent_light`; audio and
    /// visualization palettes are inherited from [`Self::light`].
    pub fn fluent_light() -> Self {
        let mut theme = Self::light();
        theme.name = "Fluent Light".to_string();
        theme.background = Color::from_hex(0xf3f3f3);
        theme.background_secondary = Color::from_hex(0xeeeeee);
        theme.background_tertiary = Color::from_hex(0xe7e7e7);
        theme.surface = Color::from_hex(0xffffff);
        theme.surface_hover = Color::from_hex(0xf9f9f9);
        theme.surface_selected = Color::from_hex_alpha(0x0067c066);
        theme.text_primary = Color::from_hex(0x1b1b1b);
        theme.text_secondary = Color::from_hex(0x5d5d5d);
        theme.text_muted = Color::from_hex(0x8a8a8a);
        theme.text_disabled = Color::from_hex(0x9a9a9a);
        theme.border = Color::from_hex(0xe4e4e4);
        theme.border_focused = Color::from_hex(0x0067c0);
        theme.accent = Color::from_hex(0x0067c0);
        theme.accent_hover = Color::from_hex(0x1975c5);
        theme.accent_muted = Color::from_hex_alpha(0x0067c022);
        theme.text_on_accent = Color::from_hex(0xffffff);
        theme.success = Color::from_hex(0x0f7b0f);
        theme.warning = Color::from_hex(0x9d5d00);
        theme.error = Color::from_hex(0xc42b1c);
        theme.info = Color::from_hex(0x0067c0);
        theme.progress_bar_bg = Color::from_hex(0xe4e4e4);
        theme.progress_bar_fill = Color::from_hex(0x0067c0);
        theme.toast_success_bg = Color::from_hex_alpha(0x0f7b0f1f);
        theme.toast_error_bg = Color::from_hex_alpha(0xc42b1c1f);
        theme.toast_info_bg = Color::from_hex_alpha(0x0067c01f);
        theme.toast_warning_bg = Color::from_hex_alpha(0x9d5d001f);
        theme.font_family = "Segoe UI Variable".to_string();
        theme.design_language = "fluent".to_string();
        theme
    }

    /// Save theme to JSON string
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Load theme from JSON string
    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        if json.len() > MAX_THEME_JSON_BYTES {
            return Err(serde::de::Error::custom(format!(
                "theme JSON exceeds maximum allowed size of {MAX_THEME_JSON_BYTES} bytes ({} bytes)",
                json.len()
            )));
        }
        let theme: Self = serde_json::from_str(json)?;
        theme.validate().map_err(serde::de::Error::custom)?;
        Ok(theme)
    }

    /// Generate Rust code for this theme
    pub fn to_rust_code(&self) -> String {
        struct RustColor(Color);
        impl std::fmt::Display for RustColor {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                let c = self.0;
                if c.a == 255 {
                    write!(f, "Color::from_hex(0x{:02x}{:02x}{:02x})", c.r, c.g, c.b)
                } else {
                    write!(f, "Color::new({}, {}, {}, {})", c.r, c.g, c.b, c.a)
                }
            }
        }

        struct RustF32(f32);
        impl std::fmt::Display for RustF32 {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                if self.0.is_nan() {
                    f.write_str("f32::NAN")
                } else if self.0 == f32::INFINITY {
                    f.write_str("f32::INFINITY")
                } else if self.0 == f32::NEG_INFINITY {
                    f.write_str("f32::NEG_INFINITY")
                } else {
                    write!(f, "{:?}", self.0)
                }
            }
        }

        let mut code = String::with_capacity(4096 + self.band_colors.len() * 44);
        let _ = write!(
            &mut code,
            r"/// Generated theme.
pub fn {}() -> EditorTheme {{
    EditorTheme {{
        name: {:?}.to_string(),

        // Base colors
        background: {},
        background_secondary: {},
        background_tertiary: {},
        surface: {},
        surface_hover: {},
        surface_selected: {},

        // Text colors
        text_primary: {},
        text_secondary: {},
        text_muted: {},
        text_disabled: {},

        // Border colors
        border: {},
        border_focused: {},

        // Accent colors
        accent: {},
        accent_hover: {},
        accent_muted: {},

        // Text on accent
        text_on_accent: {},
        text_on_accent_muted: {},

        // Semantic colors
        success: {},
        warning: {},
        error: {},
        info: {},

        // Level meter colors
        meter_normal: {},
        meter_warning: {},
        meter_clip: {},

        // Button colors
        button_mute_active: {},
        button_solo_active: {},
        button_dim_active: {},

        // Playback bar
        progress_bar_bg: {},
        progress_bar_fill: {},

        // Toast backgrounds
        toast_success_bg: {},
        toast_error_bg: {},
        toast_info_bg: {},
        toast_warning_bg: {},

        // Additional colors
        peak_indicator: {},
        drag_over_highlight: {},
        drag_over_border: {},
        neutral_indicator: {},
        warning_background: {},
        knob_color: {},
        optimization_color: {},
        grid_color: {},

    separator_size: {},
    font_family: {:?}.to_string(),
    design_language: {:?}.to_string(),

        plugin_colors: PluginColors {{
            eq: {},
            gain: {},
            upmixer: {},
            compressor: {},
            limiter: {},
            gate: {},
            loudness: {},
            binaural: {},
            convolution: {},
            monitor: {},
            spectrum: {},
            mute_solo: {},
        }},
        graph_colors: GraphColors {{
            input: {},
            target: {},
            filter_response: {},
            corrected: {},
            error: {},
            deviation: {},
            grid: {},
            secondary_line: {},
            directivity_er: {},
            directivity_sp: {},
        }},
        band_colors: vec![
",
            rust_identifier(&self.name),
            self.name,
            RustColor(self.background),
            RustColor(self.background_secondary),
            RustColor(self.background_tertiary),
            RustColor(self.surface),
            RustColor(self.surface_hover),
            RustColor(self.surface_selected),
            RustColor(self.text_primary),
            RustColor(self.text_secondary),
            RustColor(self.text_muted),
            RustColor(self.text_disabled),
            RustColor(self.border),
            RustColor(self.border_focused),
            RustColor(self.accent),
            RustColor(self.accent_hover),
            RustColor(self.accent_muted),
            RustColor(self.text_on_accent),
            RustColor(self.text_on_accent_muted),
            RustColor(self.success),
            RustColor(self.warning),
            RustColor(self.error),
            RustColor(self.info),
            RustColor(self.meter_normal),
            RustColor(self.meter_warning),
            RustColor(self.meter_clip),
            RustColor(self.button_mute_active),
            RustColor(self.button_solo_active),
            RustColor(self.button_dim_active),
            RustColor(self.progress_bar_bg),
            RustColor(self.progress_bar_fill),
            RustColor(self.toast_success_bg),
            RustColor(self.toast_error_bg),
            RustColor(self.toast_info_bg),
            RustColor(self.toast_warning_bg),
            RustColor(self.peak_indicator),
            RustColor(self.drag_over_highlight),
            RustColor(self.drag_over_border),
            RustColor(self.neutral_indicator),
            RustColor(self.warning_background),
            RustColor(self.knob_color),
            RustColor(self.optimization_color),
            RustColor(self.grid_color),
            RustF32(self.separator_size),
            self.font_family,
            self.design_language,
            RustColor(self.plugin_colors.eq),
            RustColor(self.plugin_colors.gain),
            RustColor(self.plugin_colors.upmixer),
            RustColor(self.plugin_colors.compressor),
            RustColor(self.plugin_colors.limiter),
            RustColor(self.plugin_colors.gate),
            RustColor(self.plugin_colors.loudness),
            RustColor(self.plugin_colors.binaural),
            RustColor(self.plugin_colors.convolution),
            RustColor(self.plugin_colors.monitor),
            RustColor(self.plugin_colors.spectrum),
            RustColor(self.plugin_colors.mute_solo),
            RustColor(self.graph_colors.input),
            RustColor(self.graph_colors.target),
            RustColor(self.graph_colors.filter_response),
            RustColor(self.graph_colors.corrected),
            RustColor(self.graph_colors.error),
            RustColor(self.graph_colors.deviation),
            RustColor(self.graph_colors.grid),
            RustColor(self.graph_colors.secondary_line),
            RustColor(self.graph_colors.directivity_er),
            RustColor(self.graph_colors.directivity_sp),
        );

        for (i, &c) in self.band_colors.iter().enumerate() {
            if i > 0 {
                code.push('\n');
            }
            let _ = write!(&mut code, "            {},", RustColor(c));
        }

        let _ = write!(
            &mut code,
            r"
        ],
        eq_curve_colors: EQCurveColors {{
            background: {},
            grid: {},
            curve_boost: {},
            curve_cut: {},
            fill_boost: {},
            fill_cut: {},
            zero_line: {},
        }},
        spectrum_colors: SpectrumColors {{
            background: {},
            bass: {},
            mids: {},
            treble: {},
        }},
        meter_colors: MeterColors {{
            background: {},
            normal: {},
            warning: {},
            clip: {},
            peak: {},
            text: {},
        }},
    }}
}}
",
            RustColor(self.eq_curve_colors.background),
            RustColor(self.eq_curve_colors.grid),
            RustColor(self.eq_curve_colors.curve_boost),
            RustColor(self.eq_curve_colors.curve_cut),
            RustColor(self.eq_curve_colors.fill_boost),
            RustColor(self.eq_curve_colors.fill_cut),
            RustColor(self.eq_curve_colors.zero_line),
            RustColor(self.spectrum_colors.background),
            RustColor(self.spectrum_colors.bass),
            RustColor(self.spectrum_colors.mids),
            RustColor(self.spectrum_colors.treble),
            RustColor(self.meter_colors.background),
            RustColor(self.meter_colors.normal),
            RustColor(self.meter_colors.warning),
            RustColor(self.meter_colors.clip),
            RustColor(self.meter_colors.peak),
            RustColor(self.meter_colors.text),
        );

        code
    }

    /// Validate theme invariants.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("theme name must not be empty".to_string());
        }
        if !self.separator_size.is_finite() {
            return Err("separator_size must be finite".to_string());
        }
        if self.band_colors.is_empty() {
            return Err("band_colors must not be empty".to_string());
        }
        Ok(())
    }

    /// Create a GPUI-compatible button theme
    #[cfg(feature = "ui")]
    pub fn to_button_theme(&self) -> gpui_ui_kit::ButtonTheme {
        let mut error_hover = self.error.to_rgba();
        error_hover.a = 0.8;
        let mut warning_hover = self.warning.to_rgba();
        warning_hover.a = 0.85;

        gpui_ui_kit::ButtonTheme {
            accent: self.accent.to_rgba(),
            accent_hover: self.accent_hover.to_rgba(),
            focus_ring: self.text_on_accent.to_rgba(),
            surface: self.surface.to_rgba(),
            surface_hover: self.surface_hover.to_rgba(),
            text_primary: self.text_primary.to_rgba(),
            text_secondary: self.text_secondary.to_rgba(),
            text_on_accent: self.text_on_accent.to_rgba(),
            error: self.error.to_rgba(),
            error_hover,
            warning: self.warning.to_rgba(),
            warning_hover,
            border: self.border.to_rgba(),
            transparent: gpui::Rgba {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
        }
    }

    /// Create a GPUI-compatible icon button theme
    #[cfg(feature = "ui")]
    pub fn to_icon_button_theme(&self) -> gpui_ui_kit::IconButtonTheme {
        gpui_ui_kit::IconButtonTheme {
            ghost_bg: gpui::Rgba {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            },
            ghost_hover_bg: self.surface_hover.to_rgba(),
            selected_bg: self.surface_selected.to_rgba(),
            selected_hover_bg: self.surface_hover.to_rgba(),
            filled_bg: self.surface.to_rgba(),
            filled_hover_bg: self.surface_hover.to_rgba(),
            accent: self.accent.to_rgba(),
            accent_hover: self.accent_hover.to_rgba(),
            focus_ring: self.text_on_accent.to_rgba(),
            text: self.text_secondary.to_rgba(),
            text_on_accent: self.text_on_accent.to_rgba(),
            border: self.border.to_rgba(),
        }
    }

    /// Create a GPUI-compatible slider theme
    #[cfg(feature = "ui")]
    pub fn to_slider_theme(&self) -> gpui_ui_kit::SliderTheme {
        let mut disabled_label = self.text_disabled.to_rgba();
        disabled_label.a = 0.5;

        gpui_ui_kit::SliderTheme {
            track: self.surface_hover.to_rgba(),
            fill: self.accent.to_rgba(),
            thumb: self.text_primary.to_rgba(),
            thumb_hover: self.text_secondary.to_rgba(),
            thumb_active: self.accent.to_rgba(),
            label: self.text_primary.to_rgba(),
            value: self.text_secondary.to_rgba(),
            disabled_label,
            disabled_fill: self.text_disabled.to_rgba(),
        }
    }

    /// Create a GPUI-compatible accordion theme
    #[cfg(feature = "ui")]
    pub fn to_accordion_theme(&self) -> gpui_ui_kit::AccordionTheme {
        gpui_ui_kit::AccordionTheme {
            header_bg: self.surface.to_rgba(),
            header_hover_bg: self.surface_hover.to_rgba(),
            header_active_bg: self.accent_muted.to_rgba(),
            content_bg: self.background.to_rgba(),
            border: self.border.to_rgba(),
            accent_tint: self.accent_muted.to_rgba(),
            accent: self.accent.to_rgba(),
            title_color: self.text_primary.to_rgba(),
            indicator_color: self.text_muted.to_rgba(),
        }
    }

    /// Create a GPUI-compatible tabs theme
    #[cfg(feature = "ui")]
    pub fn to_tabs_theme(&self) -> gpui_ui_kit::TabsTheme {
        gpui_ui_kit::TabsTheme {
            container_bg: self.surface.to_rgba(),
            container_border: self.border.to_rgba(),
            selected_bg: self.surface_selected.to_rgba(),
            selected_hover_bg: self.surface_hover.to_rgba(),
            hover_bg: self.surface_hover.to_rgba(),
            accent: self.accent.to_rgba(),
            text_selected: self.text_primary.to_rgba(),
            text_unselected: self.text_secondary.to_rgba(),
            text_hover: self.text_primary.to_rgba(),
            badge_bg: self.surface_hover.to_rgba(),
            close_color: self.text_muted.to_rgba(),
            close_hover_color: self.text_primary.to_rgba(),
            icon_selected: None,
            icon_unselected: None,
        }
    }
}
