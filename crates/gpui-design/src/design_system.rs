use super::animation_rules::AnimationRules;
use super::audio_control_rules::AudioControlRules;
use super::control_heights::ControlHeights;
use super::corner_radii::CornerRadii;
use super::design_conformance_report::DesignConformanceReport;
use super::design_language::DesignLanguage;
use super::design_platform::DesignPlatform;
use super::design_token::{DesignToken, token, write_css_token, write_tailwind_token};
use super::elevation_rules::ElevationRules;
use super::finite::finite_non_negative;
use super::finite::finite_positive;
use super::icon_rules::{IconActiveStyle, IconLineCap, IconRules, IconSurfaceTreatment};
use super::interaction_rules::InteractionRules;
use super::layout_thresholds::LayoutThresholds;
use super::spacing_rules::SpacingRules;
use super::types::ConformanceFinding;
use super::types::CornerRadiusStyle;
use super::types::DensityTier;
use super::types::GroupSeparatorStyle;
use super::types::LabelPosition;
use super::types::MotionSpec;
use super::types::ToggleVariant;
use super::typography_rules::TypographyRules;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

/// Every public design rule currently represented in the Style Dictionary export.
/// Keep this exact count so an accidental omission becomes a CI-visible finding.
const STYLE_DICTIONARY_TOKEN_COUNT: usize = 78;

/// Complete design system — all shape, spacing, and interaction rules
/// needed to render platform-appropriate UIs.
///
/// Orthogonal to the Theme (which handles colors). Any Theme works with
/// any `DesignSystem`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignSystem {
    /// Which platform language this represents.
    pub language: DesignLanguage,
    /// Corner radius values and rendering style.
    pub corners: CornerRadii,
    /// Spacing grid and density.
    pub spacing: SpacingRules,
    /// Touch targets and interaction sizing.
    pub interaction: InteractionRules,
    /// Platform-adaptive vector icon rules.
    #[serde(default)]
    pub icons: IconRules,
    /// Single-line interactive control height tiers (`xs`/`sm`/`md`/`lg`/`xl`).
    #[serde(default)]
    pub control_heights: ControlHeights,
    /// Shadow and elevation model.
    pub elevation: ElevationRules,
    /// Animation timing.
    pub animation: AnimationRules,
    /// Typography.
    pub typography: TypographyRules,
    /// Layout solver thresholds.
    pub layout: LayoutThresholds,
    /// Audio-specific control geometry.
    pub audio_controls: AudioControlRules,
    /// Preferred toggle visual style.
    pub toggle_variant: ToggleVariant,
    /// Where labels appear relative to controls.
    pub label_position: LabelPosition,
    /// How control groups are visually separated.
    pub group_separator: GroupSeparatorStyle,
}

impl DesignSystem {
    /// Neutral preset — matches the current hardcoded values exactly.
    /// Zero visual change for existing users.
    pub fn neutral() -> Self {
        Self {
            language: DesignLanguage::Neutral,
            corners: CornerRadii {
                sm: 4.0,
                badge: 4.0,
                md: 8.0,
                lg: 12.0,
                xl: 16.0,
                style: CornerRadiusStyle::Circular,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 4.0,
                control_padding_x: 12.0,
                control_padding_y: 8.0,
                control_gap: 8.0,
                section_gap: 16.0,
                card_padding: 12.0,
                list_row_padding_x: 8.0,
                list_row_padding_y: 4.0,
                chrome_bar_padding_y: 4.0,
                density: DensityTier::Medium,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 32.0,
                border_width: 1.0,
                hairline_width: 1.0,
                accent_bar_width: 4.0,
                divider_hit_target: 4.0,
                focus_ring_width: 2.0,
                focus_ring_offset: 2.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::default(),
            control_heights: ControlHeights::default(),
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 4.0,
                level_2_blur: 16.0,
                shadow_opacity: 0.15,
                shadow_y_offset: 2.0,
            },
            animation: AnimationRules {
                duration_ms: 200,
                fast_ms: 100,
                slow_ms: 400,
                prefer_spring: false,
                spring_stiffness: 170.0,
                spring_damping: 26.0,
            },
            typography: TypographyRules {
                font_family: String::from("system-ui"),
                dynamic_sizing: false,
                base_size: 14.0,
                small_size: 11.0,
                large_size: 24.0,
                line_height: 1.45,
                fluid_min_size: 11.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 180.0,
                slider_height_compact: 120.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.5,
                knob_arc_segments: 48,
                knob_border_width: 2.0,
                slider_track_widths: [14.0, 18.0, 24.0],
            },
            toggle_variant: ToggleVariant::Capsule,
            label_position: LabelPosition::Below,
            group_separator: GroupSeparatorStyle::Divider,
        }
    }

    /// Apple HIG preset for macOS desktop.
    ///
    /// macOS values differ from iOS (see [`Self::apple_hig`]): 28pt control
    /// target instead of 44pt, 13pt body instead of 17pt, no Dynamic Type,
    /// and smaller measured `AppKit` corner radii. Apple publishes no spacing
    /// or radius scale, so grid and radii below are measured conventions.
    pub fn macos() -> Self {
        Self {
            language: DesignLanguage::Macos,
            corners: CornerRadii {
                sm: 6.0,
                badge: 4.0,
                md: 8.0,
                lg: 12.0,
                xl: 18.0,
                style: CornerRadiusStyle::Continuous,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 4.0,
                control_padding_x: 12.0,
                control_padding_y: 4.0,
                control_gap: 8.0,
                section_gap: 16.0,
                card_padding: 12.0,
                list_row_padding_x: 8.0,
                list_row_padding_y: 4.0,
                chrome_bar_padding_y: 4.0,
                density: DensityTier::Medium,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 28.0,
                border_width: 1.0,
                hairline_width: 0.5,
                accent_bar_width: 3.0,
                divider_hit_target: 4.0,
                focus_ring_width: 3.0,
                focus_ring_offset: 2.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                1.5,
                IconLineCap::Round,
                IconActiveStyle::Glass,
                IconSurfaceTreatment::Glass,
                0.14,
            ),
            control_heights: ControlHeights {
                xs: 24.0,
                sm: 26.0,
                md: 32.0,
                lg: 38.0,
                xl: 44.0,
            },
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 8.0,
                level_2_blur: 20.0,
                shadow_opacity: 0.18,
                shadow_y_offset: 3.0,
            },
            animation: AnimationRules {
                duration_ms: 200,
                fast_ms: 100,
                slow_ms: 350,
                prefer_spring: true,
                spring_stiffness: 200.0,
                spring_damping: 26.0,
            },
            typography: TypographyRules {
                font_family: String::from(".SystemUIFont"),
                dynamic_sizing: false,
                base_size: 13.0,
                small_size: 11.0,
                large_size: 24.0,
                line_height: 1.4,
                fluid_min_size: 11.0,
                fluid_max_size: 26.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 180.0,
                slider_height_compact: 120.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.5,
                knob_arc_segments: 48,
                knob_border_width: 2.0,
                slider_track_widths: [14.0, 18.0, 24.0],
            },
            toggle_variant: ToggleVariant::Capsule,
            label_position: LabelPosition::Below,
            group_separator: GroupSeparatorStyle::Divider,
        }
    }

    /// Apple Human Interface Guidelines preset for iOS and iPadOS.
    pub fn apple_hig() -> Self {
        Self {
            language: DesignLanguage::AppleHig,
            corners: CornerRadii {
                sm: 10.0,
                badge: 6.0,
                md: 16.0,
                lg: 22.0,
                xl: 30.0,
                style: CornerRadiusStyle::Continuous,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 4.0,
                control_padding_x: 16.0,
                control_padding_y: 12.0,
                control_gap: 8.0,
                section_gap: 20.0,
                card_padding: 16.0,
                list_row_padding_x: 16.0,
                list_row_padding_y: 8.0,
                chrome_bar_padding_y: 6.0,
                density: DensityTier::Medium,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 44.0,
                border_width: 0.5,
                hairline_width: 0.5,
                accent_bar_width: 3.0,
                divider_hit_target: 8.0,
                focus_ring_width: 3.0,
                focus_ring_offset: 3.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                1.75,
                IconLineCap::Round,
                IconActiveStyle::Filled,
                IconSurfaceTreatment::Glass,
                0.16,
            ),
            control_heights: ControlHeights {
                xs: 28.0,
                sm: 34.0,
                md: 44.0,
                lg: 50.0,
                xl: 56.0,
            },
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 14.0,
                level_2_blur: 32.0,
                shadow_opacity: 0.12,
                shadow_y_offset: 6.0,
            },
            animation: AnimationRules {
                duration_ms: 280,
                fast_ms: 120,
                slow_ms: 460,
                prefer_spring: true,
                spring_stiffness: 155.0,
                spring_damping: 20.0,
            },
            typography: TypographyRules {
                font_family: String::from(".SystemUIFont"),
                dynamic_sizing: true,
                base_size: 15.0,
                small_size: 12.0,
                large_size: 24.0,
                line_height: 1.45,
                fluid_min_size: 12.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 180.0,
                slider_height_compact: 120.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.5,
                knob_arc_segments: 48,
                knob_border_width: 1.5,
                slider_track_widths: [14.0, 18.0, 24.0],
            },
            toggle_variant: ToggleVariant::Capsule,
            label_position: LabelPosition::Below,
            group_separator: GroupSeparatorStyle::None,
        }
    }

    /// Material Design 3 preset.
    pub fn material3() -> Self {
        Self {
            language: DesignLanguage::Material3,
            corners: CornerRadii {
                sm: 8.0,
                badge: 6.0,
                md: 12.0,
                lg: 16.0,
                xl: 28.0,
                style: CornerRadiusStyle::Circular,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 4.0,
                control_padding_x: 16.0,
                control_padding_y: 12.0,
                control_gap: 8.0,
                section_gap: 16.0,
                card_padding: 16.0,
                list_row_padding_x: 16.0,
                list_row_padding_y: 8.0,
                chrome_bar_padding_y: 6.0,
                density: DensityTier::Medium,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 48.0,
                border_width: 1.0,
                hairline_width: 1.0,
                accent_bar_width: 4.0,
                divider_hit_target: 8.0,
                focus_ring_width: 2.0,
                focus_ring_offset: 2.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                1.75,
                IconLineCap::Round,
                IconActiveStyle::Filled,
                IconSurfaceTreatment::TonalPill,
                0.12,
            ),
            control_heights: ControlHeights {
                xs: 28.0,
                sm: 36.0,
                md: 44.0,
                lg: 48.0,
                xl: 56.0,
            },
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 12.0,
                level_2_blur: 24.0,
                shadow_opacity: 0.2,
                shadow_y_offset: 4.0,
            },
            animation: AnimationRules {
                duration_ms: 300,
                fast_ms: 150,
                slow_ms: 500,
                prefer_spring: false,
                spring_stiffness: 170.0,
                spring_damping: 26.0,
            },
            typography: TypographyRules {
                font_family: String::from("Roboto"),
                dynamic_sizing: false,
                base_size: 14.0,
                small_size: 12.0,
                large_size: 24.0,
                line_height: 1.5,
                fluid_min_size: 12.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 360.0,
                group_stack_threshold: 480.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 180.0,
                slider_height_compact: 120.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 3.0,
                knob_arc_segments: 48,
                knob_border_width: 2.0,
                slider_track_widths: [16.0, 20.0, 24.0],
            },
            toggle_variant: ToggleVariant::ThumbOnTrack,
            label_position: LabelPosition::Below,
            group_separator: GroupSeparatorStyle::Card,
        }
    }

    /// Windows Fluent Design preset.
    pub fn fluent() -> Self {
        Self {
            language: DesignLanguage::Fluent,
            corners: CornerRadii {
                sm: 4.0,
                badge: 4.0,
                md: 4.0,
                lg: 8.0,
                xl: 8.0,
                style: CornerRadiusStyle::Circular,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 4.0,
                control_padding_x: 12.0,
                control_padding_y: 8.0,
                control_gap: 8.0,
                section_gap: 16.0,
                card_padding: 12.0,
                list_row_padding_x: 8.0,
                list_row_padding_y: 4.0,
                chrome_bar_padding_y: 4.0,
                density: DensityTier::Compact,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 32.0,
                border_width: 1.0,
                hairline_width: 1.0,
                accent_bar_width: 3.0,
                divider_hit_target: 4.0,
                focus_ring_width: 2.0,
                focus_ring_offset: 1.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                1.5,
                IconLineCap::Round,
                IconActiveStyle::Outline,
                IconSurfaceTreatment::Flat,
                0.0,
            ),
            control_heights: ControlHeights {
                xs: 24.0,
                sm: 28.0,
                md: 32.0,
                lg: 40.0,
                xl: 48.0,
            },
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 4.0,
                level_2_blur: 16.0,
                shadow_opacity: 0.1,
                shadow_y_offset: 2.0,
            },
            animation: AnimationRules {
                duration_ms: 167,
                fast_ms: 83,
                slow_ms: 333,
                prefer_spring: false,
                spring_stiffness: 300.0,
                spring_damping: 30.0,
            },
            typography: TypographyRules {
                font_family: String::from("Segoe UI Variable"),
                dynamic_sizing: false,
                base_size: 14.0,
                small_size: 12.0,
                large_size: 24.0,
                line_height: 1.4,
                fluid_min_size: 12.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 160.0,
                slider_height_compact: 100.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.0,
                knob_arc_segments: 48,
                knob_border_width: 1.0,
                slider_track_widths: [12.0, 16.0, 20.0],
            },
            toggle_variant: ToggleVariant::Pill,
            label_position: LabelPosition::Right,
            group_separator: GroupSeparatorStyle::Border,
        }
    }

    /// GNOME Adwaita / GTK 4 / libadwaita preset.
    pub fn adwaita() -> Self {
        Self {
            language: DesignLanguage::Adwaita,
            corners: CornerRadii {
                sm: 8.0,
                badge: 6.0,
                md: 12.0,
                lg: 16.0,
                xl: 18.0,
                style: CornerRadiusStyle::Circular,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 6.0,
                control_padding_x: 12.0,
                control_padding_y: 6.0,
                control_gap: 6.0,
                section_gap: 18.0,
                card_padding: 18.0,
                list_row_padding_x: 12.0,
                list_row_padding_y: 6.0,
                chrome_bar_padding_y: 6.0,
                density: DensityTier::Medium,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 40.0,
                border_width: 1.0,
                hairline_width: 1.0,
                accent_bar_width: 4.0,
                divider_hit_target: 6.0,
                focus_ring_width: 2.0,
                focus_ring_offset: 2.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                2.0,
                IconLineCap::Round,
                IconActiveStyle::Outline,
                IconSurfaceTreatment::Flat,
                0.0,
            ),
            control_heights: ControlHeights {
                xs: 24.0,
                sm: 30.0,
                md: 36.0,
                lg: 42.0,
                xl: 48.0,
            },
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 6.0,
                level_2_blur: 18.0,
                shadow_opacity: 0.16,
                shadow_y_offset: 2.0,
            },
            animation: AnimationRules {
                duration_ms: 200,
                fast_ms: 100,
                slow_ms: 300,
                prefer_spring: false,
                spring_stiffness: 220.0,
                spring_damping: 28.0,
            },
            typography: TypographyRules {
                font_family: String::from("Adwaita Sans"),
                dynamic_sizing: false,
                base_size: 14.0,
                small_size: 12.0,
                large_size: 24.0,
                line_height: 1.45,
                fluid_min_size: 12.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 170.0,
                slider_height_compact: 110.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.5,
                knob_arc_segments: 48,
                knob_border_width: 1.0,
                slider_track_widths: [12.0, 16.0, 20.0],
            },
            toggle_variant: ToggleVariant::Capsule,
            label_position: LabelPosition::Below,
            group_separator: GroupSeparatorStyle::Divider,
        }
    }

    /// KDE Breeze / Kirigami preset.
    pub fn breeze() -> Self {
        Self {
            language: DesignLanguage::Breeze,
            corners: CornerRadii {
                sm: 4.0,
                badge: 4.0,
                md: 6.0,
                lg: 8.0,
                xl: 10.0,
                style: CornerRadiusStyle::Circular,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 4.0,
                control_padding_x: 12.0,
                control_padding_y: 8.0,
                control_gap: 8.0,
                section_gap: 12.0,
                card_padding: 12.0,
                list_row_padding_x: 8.0,
                list_row_padding_y: 4.0,
                chrome_bar_padding_y: 4.0,
                density: DensityTier::Compact,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 32.0,
                border_width: 1.0,
                hairline_width: 1.0,
                accent_bar_width: 3.0,
                divider_hit_target: 4.0,
                focus_ring_width: 2.0,
                focus_ring_offset: 1.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                1.5,
                IconLineCap::Round,
                IconActiveStyle::Outline,
                IconSurfaceTreatment::Flat,
                0.0,
            ),
            control_heights: ControlHeights::default(),
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 4.0,
                level_2_blur: 12.0,
                shadow_opacity: 0.16,
                shadow_y_offset: 2.0,
            },
            animation: AnimationRules {
                duration_ms: 150,
                fast_ms: 75,
                slow_ms: 250,
                prefer_spring: false,
                spring_stiffness: 260.0,
                spring_damping: 30.0,
            },
            typography: TypographyRules {
                font_family: String::from("Noto Sans"),
                dynamic_sizing: false,
                base_size: 14.0,
                small_size: 12.0,
                large_size: 24.0,
                line_height: 1.4,
                fluid_min_size: 12.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 160.0,
                slider_height_compact: 100.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.0,
                knob_arc_segments: 48,
                knob_border_width: 1.0,
                slider_track_widths: [12.0, 16.0, 20.0],
            },
            toggle_variant: ToggleVariant::Pill,
            label_position: LabelPosition::Right,
            group_separator: GroupSeparatorStyle::Border,
        }
    }

    /// IBM Carbon Design System preset.
    pub fn carbon() -> Self {
        Self {
            language: DesignLanguage::Carbon,
            corners: CornerRadii {
                sm: 0.0,
                badge: 0.0,
                md: 0.0,
                lg: 0.0,
                xl: 0.0,
                style: CornerRadiusStyle::Circular,
                flip_in_rtl: true,
            },
            spacing: SpacingRules {
                grid_unit: 2.0,
                control_padding_x: 16.0,
                control_padding_y: 8.0,
                control_gap: 8.0,
                section_gap: 16.0,
                card_padding: 16.0,
                list_row_padding_x: 8.0,
                list_row_padding_y: 4.0,
                chrome_bar_padding_y: 4.0,
                density: DensityTier::Compact,
                flip_in_rtl: true,
            },
            interaction: InteractionRules {
                min_touch_target: 32.0,
                border_width: 1.0,
                hairline_width: 1.0,
                accent_bar_width: 4.0,
                divider_hit_target: 4.0,
                focus_ring_width: 2.0,
                focus_ring_offset: 0.0,
                state_hover_opacity: 0.08,
                state_focus_opacity: 0.12,
                state_pressed_opacity: 0.12,
                state_dragged_opacity: 0.16,
            },
            icons: IconRules::new(
                1.5,
                IconLineCap::Square,
                IconActiveStyle::Outline,
                IconSurfaceTreatment::Flat,
                0.0,
            ),
            control_heights: ControlHeights {
                xs: 24.0,
                sm: 32.0,
                md: 40.0,
                lg: 48.0,
                xl: 56.0,
            },
            elevation: ElevationRules {
                level_0_blur: 0.0,
                level_1_blur: 0.0,
                level_2_blur: 4.0,
                shadow_opacity: 0.08,
                shadow_y_offset: 1.0,
            },
            animation: AnimationRules {
                duration_ms: 180,
                fast_ms: 90,
                slow_ms: 280,
                prefer_spring: false,
                spring_stiffness: 300.0,
                spring_damping: 30.0,
            },
            typography: TypographyRules {
                font_family: String::from("IBM Plex Sans"),
                dynamic_sizing: false,
                base_size: 14.0,
                small_size: 12.0,
                large_size: 24.0,
                line_height: 1.45,
                fluid_min_size: 12.0,
                fluid_max_size: 24.0,
            },
            layout: LayoutThresholds {
                vertical_threshold: 400.0,
                group_stack_threshold: 500.0,
                compact_slider_threshold: 700.0,
                hide_viz_threshold: 600.0,
                compact_knob_threshold: 400.0,
                large_knob_threshold: 800.0,
                slider_height_normal: 160.0,
                slider_height_compact: 100.0,
            },
            audio_controls: AudioControlRules {
                knob_arc_start_deg: 135.0,
                knob_arc_sweep_deg: 270.0,
                knob_arc_width: 2.0,
                knob_arc_segments: 48,
                knob_border_width: 1.0,
                slider_track_widths: [12.0, 16.0, 20.0],
            },
            toggle_variant: ToggleVariant::Pill,
            label_position: LabelPosition::Right,
            group_separator: GroupSeparatorStyle::Divider,
        }
    }

    pub fn for_language(language: DesignLanguage) -> Self {
        match language {
            DesignLanguage::Macos => Self::macos(),
            DesignLanguage::AppleHig => Self::apple_hig(),
            DesignLanguage::Material3 => Self::material3(),
            DesignLanguage::Fluent => Self::fluent(),
            DesignLanguage::Adwaita => Self::adwaita(),
            DesignLanguage::Breeze => Self::breeze(),
            DesignLanguage::Carbon => Self::carbon(),
            DesignLanguage::Neutral => Self::neutral(),
        }
    }

    pub fn from_language_id(id: &str) -> Option<Self> {
        DesignLanguage::from_id(id).map(Self::for_language)
    }

    pub fn for_platform(platform: DesignPlatform) -> Self {
        match platform {
            DesignPlatform::Macos => Self::macos(),
            DesignPlatform::Ios => Self::apple_hig(),
            DesignPlatform::Windows => Self::fluent(),
            DesignPlatform::Android => Self::material3(),
            DesignPlatform::Linux => Self::adwaita(),
            DesignPlatform::Other => Self::neutral(),
        }
    }

    /// Returns the platform-appropriate default design system.
    pub fn platform_default() -> Self {
        Self::for_platform(DesignPlatform::current())
    }

    /// Returns a process-wide cached [`Arc<DesignSystem>`] for `language`,
    /// avoiding repeated preset construction and `font_family` `String` clones.
    pub fn shared_for_language(language: DesignLanguage) -> Arc<Self> {
        static CACHE: [OnceLock<Arc<DesignSystem>>; 8] = [
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
            OnceLock::new(),
        ];
        let index = match language {
            DesignLanguage::Neutral => 0,
            DesignLanguage::Macos => 1,
            DesignLanguage::AppleHig => 2,
            DesignLanguage::Material3 => 3,
            DesignLanguage::Fluent => 4,
            DesignLanguage::Adwaita => 5,
            DesignLanguage::Breeze => 6,
            DesignLanguage::Carbon => 7,
        };
        Arc::clone(CACHE[index].get_or_init(|| Arc::new(Self::for_language(language))))
    }

    /// Returns a process-wide cached [`Arc<DesignSystem>`] for the current platform.
    pub fn shared_platform_default() -> Arc<Self> {
        let language = match DesignPlatform::current() {
            DesignPlatform::Macos => DesignLanguage::Macos,
            DesignPlatform::Ios => DesignLanguage::AppleHig,
            DesignPlatform::Windows => DesignLanguage::Fluent,
            DesignPlatform::Android => DesignLanguage::Material3,
            DesignPlatform::Linux => DesignLanguage::Adwaita,
            DesignPlatform::Other => DesignLanguage::Neutral,
        };
        Self::shared_for_language(language)
    }
}

impl DesignSystem {
    /// Export a current snapshot of platform/design tokens for Style Dictionary pipelines.
    ///
    /// Rule fields are public and may be edited after construction, so this
    /// intentionally rebuilds the small export instead of retaining a stale
    /// interior cache.
    pub fn style_dictionary_tokens(&self) -> Arc<[DesignToken]> {
        self.build_style_dictionary_tokens().into()
    }

    /// Export a current token snapshot.
    ///
    /// Kept as a deprecated migration helper for callers that used the old
    /// cached-borrow API. A borrow cannot stay correct after public fields
    /// mutate, so this returns an owned [`Arc`] snapshot.
    #[deprecated(note = "use style_dictionary_tokens; exports are current Arc snapshots")]
    pub fn style_dictionary_tokens_ref(&self) -> Arc<[DesignToken]> {
        self.style_dictionary_tokens()
    }

    fn visit_style_dictionary_tokens(
        &self,
        mut emit: impl FnMut(&'static str, &dyn std::fmt::Display, &'static str),
    ) {
        emit("design.language", &self.language.as_str(), "string");
        emit("radius.sm", &self.corners.sm, "dimension");
        emit("radius.badge", &self.corners.badge, "dimension");
        emit("radius.md", &self.corners.md, "dimension");
        emit("radius.lg", &self.corners.lg, "dimension");
        emit("radius.xl", &self.corners.xl, "dimension");
        let corner_style = match self.corners.style {
            CornerRadiusStyle::Continuous => "continuous",
            CornerRadiusStyle::Circular => "circular",
        };
        emit("radius.style", &corner_style, "string");
        emit("radius.flip_in_rtl", &self.corners.flip_in_rtl, "boolean");
        emit("spacing.grid_unit", &self.spacing.grid_unit, "dimension");
        emit(
            "spacing.control_padding_x",
            &self.spacing.control_padding_x,
            "dimension",
        );
        emit(
            "spacing.control_padding_y",
            &self.spacing.control_padding_y,
            "dimension",
        );
        emit(
            "spacing.control_gap",
            &self.spacing.control_gap,
            "dimension",
        );
        emit(
            "spacing.section_gap",
            &self.spacing.section_gap,
            "dimension",
        );
        emit(
            "spacing.card_padding",
            &self.spacing.card_padding,
            "dimension",
        );
        emit(
            "spacing.list_row_padding_x",
            &self.spacing.list_row_padding_x,
            "dimension",
        );
        emit(
            "spacing.list_row_padding_y",
            &self.spacing.list_row_padding_y,
            "dimension",
        );
        emit(
            "spacing.chrome_bar_padding_y",
            &self.spacing.chrome_bar_padding_y,
            "dimension",
        );
        emit("spacing.density", &self.spacing.density.as_str(), "string");
        emit("spacing.flip_in_rtl", &self.spacing.flip_in_rtl, "boolean");
        emit(
            "interaction.min_touch_target",
            &self.interaction.min_touch_target,
            "dimension",
        );
        emit(
            "interaction.border_width",
            &self.interaction.border_width,
            "dimension",
        );
        emit(
            "interaction.hairline_width",
            &self.interaction.hairline_width,
            "dimension",
        );
        emit(
            "interaction.accent_bar_width",
            &self.interaction.accent_bar_width,
            "dimension",
        );
        emit(
            "interaction.divider_hit_target",
            &self.interaction.divider_hit_target,
            "dimension",
        );
        emit(
            "interaction.focus_ring_width",
            &self.interaction.focus_ring_width,
            "dimension",
        );
        emit(
            "interaction.focus_ring_offset",
            &self.interaction.focus_ring_offset,
            "dimension",
        );
        emit(
            "interaction.state_hover_opacity",
            &self.interaction.state_hover_opacity,
            "number",
        );
        emit(
            "interaction.state_focus_opacity",
            &self.interaction.state_focus_opacity,
            "number",
        );
        emit(
            "interaction.state_pressed_opacity",
            &self.interaction.state_pressed_opacity,
            "number",
        );
        emit(
            "interaction.state_dragged_opacity",
            &self.interaction.state_dragged_opacity,
            "number",
        );
        emit("icon.stroke_width", &self.icons.stroke_width, "number");
        let icon_line_cap = self.icons.line_cap.as_str();
        emit("icon.line_cap", &icon_line_cap, "string");
        let icon_active_style = self.icons.active_style.as_str();
        emit("icon.active_style", &icon_active_style, "string");
        let icon_surface = self.icons.surface_treatment.as_str();
        emit("icon.surface_treatment", &icon_surface, "string");
        emit("icon.flip_in_rtl", &self.icons.flip_in_rtl, "boolean");
        emit("control.height.xs", &self.control_heights.xs, "dimension");
        emit("control.height.sm", &self.control_heights.sm, "dimension");
        emit("control.height.md", &self.control_heights.md, "dimension");
        emit("control.height.lg", &self.control_heights.lg, "dimension");
        emit("control.height.xl", &self.control_heights.xl, "dimension");
        emit(
            "elevation.level_0_blur",
            &self.elevation.level_0_blur,
            "dimension",
        );
        emit(
            "elevation.level_1_blur",
            &self.elevation.level_1_blur,
            "dimension",
        );
        emit(
            "elevation.level_2_blur",
            &self.elevation.level_2_blur,
            "dimension",
        );
        emit(
            "elevation.shadow_opacity",
            &self.elevation.shadow_opacity,
            "number",
        );
        emit(
            "elevation.shadow_y_offset",
            &self.elevation.shadow_y_offset,
            "dimension",
        );
        emit(
            "typography.font_family",
            &self.typography.font_family.as_str(),
            "font",
        );
        emit(
            "typography.base_size",
            &self.typography.base_size,
            "dimension",
        );
        emit(
            "typography.small_size",
            &self.typography.small_size,
            "dimension",
        );
        emit(
            "typography.large_size",
            &self.typography.large_size,
            "dimension",
        );
        emit(
            "typography.line_height",
            &self.typography.line_height,
            "number",
        );
        emit(
            "typography.dynamic_sizing",
            &self.typography.dynamic_sizing,
            "boolean",
        );
        emit(
            "typography.fluid_min_size",
            &self.typography.fluid_min_size,
            "dimension",
        );
        emit(
            "typography.fluid_max_size",
            &self.typography.fluid_max_size,
            "dimension",
        );
        emit(
            "motion.duration_ms",
            &self.animation.duration_ms,
            "duration",
        );
        emit("motion.fast_ms", &self.animation.fast_ms, "duration");
        emit("motion.slow_ms", &self.animation.slow_ms, "duration");
        emit(
            "motion.prefer_spring",
            &self.animation.prefer_spring,
            "boolean",
        );
        emit(
            "motion.spring_stiffness",
            &self.animation.spring_stiffness,
            "number",
        );
        emit(
            "motion.spring_damping",
            &self.animation.spring_damping,
            "number",
        );
        emit(
            "audio.knob_arc_start_deg",
            &self.audio_controls.knob_arc_start_deg,
            "number",
        );
        emit(
            "audio.knob_arc_sweep_deg",
            &self.audio_controls.knob_arc_sweep_deg,
            "number",
        );
        emit(
            "audio.knob_arc_width",
            &self.audio_controls.knob_arc_width,
            "dimension",
        );
        emit(
            "audio.knob_arc_segments",
            &self.audio_controls.knob_arc_segments,
            "number",
        );
        emit(
            "audio.knob_border_width",
            &self.audio_controls.knob_border_width,
            "dimension",
        );
        emit(
            "audio.slider_track_sm",
            &self.audio_controls.slider_track_widths[0],
            "dimension",
        );
        emit(
            "audio.slider_track_md",
            &self.audio_controls.slider_track_widths[1],
            "dimension",
        );
        emit(
            "audio.slider_track_lg",
            &self.audio_controls.slider_track_widths[2],
            "dimension",
        );
        emit(
            "layout.vertical_threshold",
            &self.layout.vertical_threshold,
            "dimension",
        );
        emit(
            "layout.group_stack_threshold",
            &self.layout.group_stack_threshold,
            "dimension",
        );
        emit(
            "layout.compact_slider_threshold",
            &self.layout.compact_slider_threshold,
            "dimension",
        );
        emit(
            "layout.hide_viz_threshold",
            &self.layout.hide_viz_threshold,
            "dimension",
        );
        emit(
            "layout.compact_knob_threshold",
            &self.layout.compact_knob_threshold,
            "dimension",
        );
        emit(
            "layout.large_knob_threshold",
            &self.layout.large_knob_threshold,
            "dimension",
        );
        emit(
            "layout.slider_height_normal",
            &self.layout.slider_height_normal,
            "dimension",
        );
        emit(
            "layout.slider_height_compact",
            &self.layout.slider_height_compact,
            "dimension",
        );
        let toggle_variant = match self.toggle_variant {
            ToggleVariant::Capsule => "capsule",
            ToggleVariant::ThumbOnTrack => "thumb_on_track",
            ToggleVariant::Segmented => "segmented",
            ToggleVariant::Pill => "pill",
        };
        emit("toggle.variant", &toggle_variant, "string");
        let label_position = match self.label_position {
            LabelPosition::Below => "below",
            LabelPosition::Right => "right",
        };
        emit("label.position", &label_position, "string");
        let group_separator = match self.group_separator {
            GroupSeparatorStyle::Divider => "divider",
            GroupSeparatorStyle::Card => "card",
            GroupSeparatorStyle::Border => "border",
            GroupSeparatorStyle::None => "none",
        };
        emit("group.separator", &group_separator, "string");
    }

    pub(super) fn style_dictionary_token_count(&self) -> usize {
        let mut count = 0usize;
        self.visit_style_dictionary_tokens(|_, _, _| count += 1);
        count
    }

    pub(super) fn build_style_dictionary_tokens(&self) -> Vec<DesignToken> {
        let mut out = Vec::with_capacity(STYLE_DICTIONARY_TOKEN_COUNT);
        self.visit_style_dictionary_tokens(|name, value, token_type| {
            out.push(token(name, value, token_type));
        });
        out
    }

    /// Emit `:root` CSS custom properties for web/Style-Dictionary consumers.
    ///
    /// Dimensions render as `px`, durations as `ms`; every other token keeps
    /// its raw export value.
    pub fn to_css_variables(&self) -> String {
        let mut out = String::with_capacity(STYLE_DICTIONARY_TOKEN_COUNT * 40 + 16);
        out.push_str(":root {\n");
        self.visit_style_dictionary_tokens(|name, value, token_type| {
            write_css_token(&mut out, name, value, token_type);
        });
        out.push_str("}\n");
        out
    }

    /// Emit a Tailwind-compatible theme object as JSON: token names to values.
    ///
    /// Numeric tokens (`number`/`dimension`/`duration`/`boolean`) stay raw so
    /// downstream configs can do arithmetic; strings stay quoted.
    pub fn to_tailwind_theme_json(&self) -> String {
        let mut out = String::with_capacity(STYLE_DICTIONARY_TOKEN_COUNT * 36 + 2);
        out.push('{');
        let mut first = true;
        self.visit_style_dictionary_tokens(|name, value, token_type| {
            if first {
                first = false;
            } else {
                out.push_str(", ");
            }
            write_tailwind_token(&mut out, name, value, token_type);
        });
        out.push('}');
        out
    }

    /// RTL-mirrored copy of this system.
    ///
    /// Current presets use symmetric spacing/corners (and set `flip_in_rtl`),
    /// so the mirror is value-stable. This is the single audit point for RTL
    /// consumers when asymmetric tokens land.
    pub fn mirrored_for_rtl(&self) -> Self {
        self.clone()
    }

    /// Produce a lightweight conformance report for CI and docs.
    pub fn conformance_report(&self, reduced_motion_required: bool) -> DesignConformanceReport {
        let mut findings = Vec::new();

        finite_positive(
            &mut findings,
            "spacing.grid_unit",
            self.spacing.grid_unit,
            "spacing grid_unit must be finite and positive",
        );
        finite_non_negative(
            &mut findings,
            "spacing.control_padding_x",
            self.spacing.control_padding_x,
            "control horizontal padding must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.control_padding_y",
            self.spacing.control_padding_y,
            "control vertical padding must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.control_gap",
            self.spacing.control_gap,
            "control gap must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.section_gap",
            self.spacing.section_gap,
            "section gap must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.card_padding",
            self.spacing.card_padding,
            "card padding must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.list_row_padding_x",
            self.spacing.list_row_padding_x,
            "list row horizontal padding must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.list_row_padding_y",
            self.spacing.list_row_padding_y,
            "list row vertical padding must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "spacing.chrome_bar_padding_y",
            self.spacing.chrome_bar_padding_y,
            "chrome bar vertical padding must be finite and non-negative",
        );

        for (id, value) in [
            ("radius.sm", self.corners.sm),
            ("radius.badge", self.corners.badge),
            ("radius.md", self.corners.md),
            ("radius.lg", self.corners.lg),
            ("radius.xl", self.corners.xl),
        ] {
            finite_non_negative(
                &mut findings,
                id,
                value,
                "corner radii must be finite and non-negative",
            );
        }

        finite_positive(
            &mut findings,
            "interaction.min_touch_target",
            self.interaction.min_touch_target,
            "minimum touch target must be finite and positive",
        );
        let ch = self.control_heights;
        if !(ch.xs.is_finite()
            && ch.sm.is_finite()
            && ch.md.is_finite()
            && ch.lg.is_finite()
            && ch.xl.is_finite()
            && ch.xs > 0.0
            && ch.xs <= ch.sm
            && ch.sm <= ch.md
            && ch.md <= ch.lg
            && ch.lg <= ch.xl)
        {
            findings.push(ConformanceFinding {
                id: "control.heights.order",
                message: Cow::Borrowed(
                    "control heights must be finite, positive, and ordered xs <= sm <= md <= lg <= xl",
                ),
            });
        }
        finite_non_negative(
            &mut findings,
            "interaction.border_width",
            self.interaction.border_width,
            "border width must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "interaction.hairline_width",
            self.interaction.hairline_width,
            "hairline width must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "interaction.accent_bar_width",
            self.interaction.accent_bar_width,
            "accent bar width must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "interaction.divider_hit_target",
            self.interaction.divider_hit_target,
            "divider hit target must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "interaction.focus_ring_width",
            self.interaction.focus_ring_width,
            "focus ring width must be finite and non-negative",
        );
        finite_non_negative(
            &mut findings,
            "interaction.focus_ring_offset",
            self.interaction.focus_ring_offset,
            "focus ring offset must be finite and non-negative",
        );
        finite_positive(
            &mut findings,
            "icon.stroke_width",
            self.icons.stroke_width,
            "icon stroke width must be finite and positive",
        );
        if !self.icons.glass_opacity.is_finite() || !(0.0..=1.0).contains(&self.icons.glass_opacity)
        {
            findings.push(ConformanceFinding {
                id: "icon.glass_opacity",
                message: Cow::Borrowed("icon glass opacity must be finite and in [0, 1]"),
            });
        }

        if self.language == DesignLanguage::AppleHig && self.interaction.min_touch_target < 44.0 {
            findings.push(ConformanceFinding {
                id: "apple.touch_target",
                message: Cow::Borrowed("Apple HIG touch targets should be at least 44px"),
            });
        }
        if self.language == DesignLanguage::Material3 && self.interaction.min_touch_target < 48.0 {
            findings.push(ConformanceFinding {
                id: "material.touch_target",
                message: Cow::Borrowed("Material 3 touch targets should be at least 48px"),
            });
        }

        for (id, value) in [
            ("elevation.level_0_blur", self.elevation.level_0_blur),
            ("elevation.level_1_blur", self.elevation.level_1_blur),
            ("elevation.level_2_blur", self.elevation.level_2_blur),
        ] {
            finite_non_negative(
                &mut findings,
                id,
                value,
                "elevation blur radius must be finite and non-negative",
            );
        }
        if !self.elevation.shadow_y_offset.is_finite() {
            findings.push(ConformanceFinding {
                id: "elevation.shadow_y_offset",
                message: Cow::Borrowed("shadow Y offset must be finite"),
            });
        }
        if !(0.0..=1.0).contains(&self.elevation.shadow_opacity) {
            findings.push(ConformanceFinding {
                id: "elevation.shadow_opacity",
                message: Cow::Borrowed("shadow opacity must be finite and in [0, 1]"),
            });
        }

        if !(self.typography.small_size.is_finite()
            && self.typography.base_size.is_finite()
            && self.typography.large_size.is_finite()
            && self.typography.small_size > 0.0
            && self.typography.base_size > 0.0
            && self.typography.large_size > 0.0
            && self.typography.small_size <= self.typography.base_size
            && self.typography.base_size <= self.typography.large_size)
        {
            findings.push(ConformanceFinding {
                id: "typography.scale",
                message: Cow::Borrowed(
                    "typography sizes must be finite, positive, and ordered small <= base <= large",
                ),
            });
        }
        finite_positive(
            &mut findings,
            "typography.line_height",
            self.typography.line_height,
            "line height ratio must be finite and positive",
        );
        if !(self.typography.fluid_min_size.is_finite()
            && self.typography.fluid_max_size.is_finite()
            && self.typography.fluid_min_size > 0.0
            && self.typography.fluid_max_size > 0.0
            && self.typography.fluid_min_size <= self.typography.base_size
            && self.typography.base_size <= self.typography.fluid_max_size)
        {
            findings.push(ConformanceFinding {
                id: "typography.fluid_scale",
                message: Cow::Borrowed(
                    "fluid type sizes must be finite, positive, and ordered min <= base <= max",
                ),
            });
        }
        for (id, value) in [
            (
                "interaction.state_hover_opacity",
                self.interaction.state_hover_opacity,
            ),
            (
                "interaction.state_focus_opacity",
                self.interaction.state_focus_opacity,
            ),
            (
                "interaction.state_pressed_opacity",
                self.interaction.state_pressed_opacity,
            ),
            (
                "interaction.state_dragged_opacity",
                self.interaction.state_dragged_opacity,
            ),
        ] {
            if !value.is_finite() || !(0.0..=1.0).contains(&value) {
                findings.push(ConformanceFinding {
                    id,
                    message: Cow::Borrowed("state-layer opacity must be finite and in [0, 1]"),
                });
            }
        }

        if !(self.animation.fast_ms <= self.animation.duration_ms
            && self.animation.duration_ms <= self.animation.slow_ms)
        {
            findings.push(ConformanceFinding {
                id: "motion.duration_order",
                message: Cow::Borrowed("motion durations must be ordered fast <= default <= slow"),
            });
        }
        finite_positive(
            &mut findings,
            "motion.spring_stiffness",
            self.animation.spring_stiffness,
            "spring stiffness must be finite and positive",
        );
        finite_positive(
            &mut findings,
            "motion.spring_damping",
            self.animation.spring_damping,
            "spring damping must be finite and positive",
        );
        if reduced_motion_required {
            let reduced = self.motion_spec(true);
            if reduced.duration_ms != 0
                || reduced.fast_ms != 0
                || reduced.slow_ms != 0
                || reduced.prefer_spring
                || !reduced.reduced_motion
            {
                findings.push(ConformanceFinding {
                    id: "motion.reduced_motion_unsupported",
                    message: Cow::Borrowed(
                        "reduced motion must zero durations and disable spring animations",
                    ),
                });
            }
        }

        for (id, value, message) in [
            (
                "layout.vertical_threshold",
                self.layout.vertical_threshold,
                "vertical threshold must be finite and positive",
            ),
            (
                "layout.group_stack_threshold",
                self.layout.group_stack_threshold,
                "group stack threshold must be finite and positive",
            ),
            (
                "layout.compact_slider_threshold",
                self.layout.compact_slider_threshold,
                "compact slider threshold must be finite and positive",
            ),
            (
                "layout.hide_viz_threshold",
                self.layout.hide_viz_threshold,
                "hide viz threshold must be finite and positive",
            ),
            (
                "layout.compact_knob_threshold",
                self.layout.compact_knob_threshold,
                "compact knob threshold must be finite and positive",
            ),
            (
                "layout.large_knob_threshold",
                self.layout.large_knob_threshold,
                "large knob threshold must be finite and positive",
            ),
        ] {
            finite_positive(&mut findings, id, value, message);
        }
        finite_positive(
            &mut findings,
            "layout.slider_height_compact",
            self.layout.slider_height_compact,
            "compact slider height must be finite and positive",
        );
        finite_positive(
            &mut findings,
            "layout.slider_height_normal",
            self.layout.slider_height_normal,
            "normal slider height must be finite and positive",
        );
        if self.layout.slider_height_compact > self.layout.slider_height_normal {
            findings.push(ConformanceFinding {
                id: "layout.slider_height_order",
                message: Cow::Borrowed(
                    "compact slider height should not exceed normal slider height",
                ),
            });
        }

        if !self.audio_controls.knob_arc_start_deg.is_finite() {
            findings.push(ConformanceFinding {
                id: "audio.knob_arc_start_deg",
                message: Cow::Borrowed("knob arc start angle must be finite"),
            });
        }
        if !(self.audio_controls.knob_arc_sweep_deg.is_finite()
            && self.audio_controls.knob_arc_sweep_deg > 0.0
            && self.audio_controls.knob_arc_sweep_deg <= 360.0)
        {
            findings.push(ConformanceFinding {
                id: "audio.knob_arc_sweep",
                message: Cow::Borrowed("knob arc sweep must be finite and in (0, 360]"),
            });
        }
        finite_positive(
            &mut findings,
            "audio.knob_arc_width",
            self.audio_controls.knob_arc_width,
            "knob arc width must be finite and positive",
        );
        if self.audio_controls.knob_arc_segments < 12 {
            findings.push(ConformanceFinding {
                id: "audio.knob_arc_segments",
                message: Cow::Borrowed("knob arc should use at least 12 segments"),
            });
        }
        finite_non_negative(
            &mut findings,
            "audio.knob_border_width",
            self.audio_controls.knob_border_width,
            "knob border width must be finite and non-negative",
        );
        for (index, width) in self.audio_controls.slider_track_widths.iter().enumerate() {
            if !width.is_finite() || *width <= 0.0 {
                findings.push(ConformanceFinding {
                    id: "audio.slider_track_width",
                    message: Cow::Owned(format!(
                        "slider track width at index {index} must be finite and positive"
                    )),
                });
            }
        }

        let token_count = self.style_dictionary_token_count();
        if token_count != STYLE_DICTIONARY_TOKEN_COUNT {
            findings.push(ConformanceFinding {
                id: "tokens.coverage",
                message: Cow::Owned(format!(
                    "style dictionary export must contain {STYLE_DICTIONARY_TOKEN_COUNT} tokens, found {token_count}"
                )),
            });
        }

        DesignConformanceReport { findings }
    }

    pub fn motion_spec(&self, reduced_motion: bool) -> MotionSpec {
        if reduced_motion {
            MotionSpec {
                duration_ms: 0,
                fast_ms: 0,
                slow_ms: 0,
                prefer_spring: false,
                reduced_motion: true,
            }
        } else {
            MotionSpec {
                duration_ms: self.animation.duration_ms,
                fast_ms: self.animation.fast_ms,
                slow_ms: self.animation.slow_ms,
                prefer_spring: self.animation.prefer_spring,
                reduced_motion: false,
            }
        }
    }
}

pub(super) fn all_design_presets_ref() -> &'static [(&'static str, DesignSystem); 8] {
    static PRESETS: OnceLock<[(&'static str, DesignSystem); 8]> = OnceLock::new();
    PRESETS.get_or_init(|| {
        [
            ("neutral", DesignSystem::neutral()),
            ("macos", DesignSystem::macos()),
            ("apple_hig", DesignSystem::apple_hig()),
            ("material3", DesignSystem::material3()),
            ("fluent", DesignSystem::fluent()),
            ("adwaita", DesignSystem::adwaita()),
            ("breeze", DesignSystem::breeze()),
            ("carbon", DesignSystem::carbon()),
        ]
    })
}

#[cfg(test)]
pub(super) fn all_design_presets() -> Vec<(&'static str, DesignSystem)> {
    all_design_presets_ref().to_vec()
}

#[cfg(test)]
mod conformance_tests {
    use super::DesignSystem;

    #[test]
    fn conformance_validates_all_spacing_elevation_interaction_audio_and_layout_fields() {
        let mut ds = DesignSystem::neutral();
        ds.spacing.card_padding = -1.0;
        ds.elevation.level_0_blur = -0.5;
        ds.elevation.level_1_blur = f32::NAN;
        ds.elevation.level_2_blur = f32::INFINITY;
        ds.elevation.shadow_y_offset = f32::NAN;
        ds.interaction.border_width = -1.0;
        ds.interaction.focus_ring_offset = f32::NEG_INFINITY;
        ds.audio_controls.knob_arc_start_deg = f32::NAN;
        ds.audio_controls.knob_arc_width = 0.0;
        ds.audio_controls.knob_border_width = -0.1;
        ds.layout.vertical_threshold = 0.0;
        ds.layout.group_stack_threshold = -10.0;
        ds.layout.compact_slider_threshold = f32::NAN;
        ds.layout.hide_viz_threshold = 0.0;
        ds.layout.compact_knob_threshold = f32::INFINITY;
        ds.layout.large_knob_threshold = -1.0;

        let report = ds.conformance_report(true);
        assert!(!report.passed());
        let ids: Vec<_> = report.findings.iter().map(|finding| finding.id).collect();
        for expected in [
            "spacing.card_padding",
            "elevation.level_0_blur",
            "elevation.level_1_blur",
            "elevation.level_2_blur",
            "elevation.shadow_y_offset",
            "interaction.border_width",
            "interaction.focus_ring_offset",
            "audio.knob_arc_start_deg",
            "audio.knob_arc_width",
            "audio.knob_border_width",
            "layout.vertical_threshold",
            "layout.group_stack_threshold",
            "layout.compact_slider_threshold",
            "layout.hide_viz_threshold",
            "layout.compact_knob_threshold",
            "layout.large_knob_threshold",
        ] {
            assert!(ids.contains(&expected), "missing finding id: {expected}");
        }
        assert!(!ids.contains(&"motion.reduced_motion_unsupported"));
    }

    #[test]
    fn conformance_passes_all_presets_with_reduced_motion_required() {
        for (preset_id, ds) in super::all_design_presets() {
            let report = ds.conformance_report(true);
            assert!(
                report.passed(),
                "{preset_id} failed reduced-motion conformance: {:?}",
                report.findings
            );
        }
    }
}
