use super::animation_rules::AnimationRules;
use super::audio_control_rules::AudioControlRules;
use super::control_heights::ControlHeights;
use super::corner_radii::CornerRadii;
use super::design_conformance_matrix::DesignConformanceMatrix;
use super::design_documentation_report::{
    DESIGN_DOCUMENTATION_REPORT_SCHEMA_VERSION, DESIGN_DOCUMENTATION_REPORT_TYPE,
    DesignDocumentationReport,
};
use super::design_language::DesignLanguage;
use super::design_platform::DesignPlatform;
use super::design_release_presentation::{
    DESIGN_RELEASE_PRESENTATION_REPORT_TYPE, DESIGN_RELEASE_PRESENTATION_SCHEMA_VERSION,
    DesignReleaseAssetKind, DesignReleaseAssetStatus, DesignReleasePresentation,
};
use super::design_system::DesignSystem;
use super::design_system::all_design_presets;
use super::design_token_export::DesignTokenExport;
use super::elevation_rules::ElevationRules;
use super::layout_thresholds::LayoutThresholds;
use super::spacing_rules::SpacingRules;
use super::types::CornerRadiusStyle;
use super::types::DensityTier;
use super::types::GroupSeparatorStyle;
use super::typography_rules::TypographyRules;

#[test]
fn test_neutral_matches_current_solver_constants() {
    let ds = DesignSystem::neutral();
    // These must match the constants in layout_solver.rs exactly
    assert_eq!(ds.layout.vertical_threshold, 400.0);
    assert_eq!(ds.layout.group_stack_threshold, 500.0);
    assert_eq!(ds.layout.compact_slider_threshold, 700.0);
    assert_eq!(ds.layout.hide_viz_threshold, 600.0);
    assert_eq!(ds.layout.compact_knob_threshold, 400.0);
    assert_eq!(ds.layout.large_knob_threshold, 800.0);
    assert_eq!(ds.layout.slider_height_normal, 180.0);
    assert_eq!(ds.layout.slider_height_compact, 120.0);
}

#[test]
fn test_all_presets_construct() {
    let _ = DesignSystem::neutral();
    let _ = DesignSystem::macos();
    let _ = DesignSystem::apple_hig();
    let _ = DesignSystem::material3();
    let _ = DesignSystem::fluent();
    let _ = DesignSystem::adwaita();
    let _ = DesignSystem::breeze();
    let _ = DesignSystem::carbon();
}

#[test]
fn test_platform_default_returns_valid() {
    let ds = DesignSystem::platform_default();
    // Should be one of the known languages
    assert!(matches!(
        ds.language,
        DesignLanguage::Macos
            | DesignLanguage::AppleHig
            | DesignLanguage::Material3
            | DesignLanguage::Fluent
            | DesignLanguage::Adwaita
            | DesignLanguage::Breeze
            | DesignLanguage::Carbon
            | DesignLanguage::Neutral
    ));
}

#[test]
fn test_platform_mapping_covers_main_os_families() {
    assert_eq!(
        DesignSystem::for_platform(DesignPlatform::Macos).language,
        DesignLanguage::Macos
    );
    assert_eq!(
        DesignSystem::for_platform(DesignPlatform::Ios).language,
        DesignLanguage::AppleHig
    );
    assert_eq!(
        DesignSystem::for_platform(DesignPlatform::Windows).language,
        DesignLanguage::Fluent
    );
    assert_eq!(
        DesignSystem::for_platform(DesignPlatform::Android).language,
        DesignLanguage::Material3
    );
    assert_eq!(
        DesignSystem::for_platform(DesignPlatform::Linux).language,
        DesignLanguage::Adwaita
    );
    assert_eq!(
        DesignSystem::for_platform(DesignPlatform::Other).language,
        DesignLanguage::Neutral
    );
}

#[test]
fn test_design_language_ids_select_presets() {
    for language in [
        DesignLanguage::Macos,
        DesignLanguage::AppleHig,
        DesignLanguage::Material3,
        DesignLanguage::Fluent,
        DesignLanguage::Adwaita,
        DesignLanguage::Breeze,
        DesignLanguage::Carbon,
        DesignLanguage::Neutral,
    ] {
        assert_eq!(DesignLanguage::from_id(language.as_str()), Some(language));
        assert_eq!(
            DesignSystem::from_language_id(language.as_str())
                .unwrap()
                .language,
            language
        );
        assert!(!language.label().is_empty());
    }

    assert_eq!(DesignLanguage::from_id("system"), None);
    assert_eq!(DesignSystem::from_language_id("system"), None);
    assert_eq!(
        DesignLanguage::from_id("gtk"),
        Some(DesignLanguage::Adwaita)
    );
    assert_eq!(
        DesignLanguage::from_id("gnome"),
        Some(DesignLanguage::Adwaita)
    );
    assert_eq!(DesignLanguage::from_id("kde"), Some(DesignLanguage::Breeze));
}

#[test]
fn test_presets_use_origin_typography() {
    for (preset_id, system) in all_design_presets() {
        let expected = match system.language {
            DesignLanguage::Macos => ".SystemUIFont",
            DesignLanguage::AppleHig => ".SystemUIFont",
            DesignLanguage::Material3 => "Roboto",
            DesignLanguage::Neutral => "system-ui",
            DesignLanguage::Fluent => "Segoe UI Variable",
            DesignLanguage::Adwaita => "Adwaita Sans",
            DesignLanguage::Breeze => "Noto Sans",
            DesignLanguage::Carbon => "IBM Plex Sans",
        };
        assert_eq!(system.typography.font_family, expected, "{preset_id}");
    }
}

#[test]
fn test_presets_differ() {
    let neutral = DesignSystem::neutral();
    let macos = DesignSystem::macos();
    let apple = DesignSystem::apple_hig();
    let material = DesignSystem::material3();
    let fluent = DesignSystem::fluent();
    let adwaita = DesignSystem::adwaita();
    let breeze = DesignSystem::breeze();
    let carbon = DesignSystem::carbon();

    // Each preset should have a different language
    assert_ne!(neutral.language, macos.language);
    assert_ne!(macos.language, apple.language);
    assert_ne!(apple.language, material.language);
    assert_ne!(material.language, fluent.language);
    assert_ne!(fluent.language, adwaita.language);
    assert_ne!(adwaita.language, breeze.language);
    assert_ne!(breeze.language, carbon.language);

    // Key differentiators
    assert_ne!(neutral.toggle_variant, material.toggle_variant);
    assert_ne!(apple.corners.style, material.corners.style);
    assert_ne!(neutral.label_position, fluent.label_position);
    assert_ne!(neutral.group_separator, material.group_separator);
    assert_ne!(adwaita.corners.md, breeze.corners.md);
    assert_eq!(carbon.corners.md, 0.0);
}

#[test]
fn test_apple_uses_larger_touch_targets() {
    let apple = DesignSystem::apple_hig();
    let neutral = DesignSystem::neutral();
    assert!(apple.interaction.min_touch_target > neutral.interaction.min_touch_target);
    assert_eq!(apple.group_separator, GroupSeparatorStyle::None);
    assert!(apple.corners.md > neutral.corners.md);
}

#[test]
fn test_macos_uses_desktop_hig_values() {
    let macos = DesignSystem::macos();
    let apple = DesignSystem::apple_hig();

    // HIG macOS control target is 28pt, not the 44pt iOS target.
    assert_eq!(macos.interaction.min_touch_target, 28.0);
    assert!(macos.interaction.min_touch_target < apple.interaction.min_touch_target);
    // HIG macOS body is 13pt with no Dynamic Type support.
    assert_eq!(macos.typography.base_size, 13.0);
    assert_eq!(macos.typography.small_size, 11.0);
    assert!(!macos.typography.dynamic_sizing);
    // Measured AppKit control radii are smaller than the iOS preset.
    assert_eq!(macos.corners.md, 8.0);
    assert!(macos.corners.md < apple.corners.md);
    assert_eq!(macos.group_separator, GroupSeparatorStyle::Divider);
}

#[test]
fn test_material_uses_cards() {
    let material = DesignSystem::material3();
    assert_eq!(material.group_separator, GroupSeparatorStyle::Card);
}

#[test]
fn test_fluent_is_compact() {
    let fluent = DesignSystem::fluent();
    let neutral = DesignSystem::neutral();
    assert!(fluent.spacing.section_gap <= neutral.spacing.section_gap);
    assert!(fluent.layout.slider_height_normal < neutral.layout.slider_height_normal);
    assert_eq!(fluent.corners.md, 4.0);
    assert_eq!(fluent.corners.lg, 8.0);
    assert_eq!(fluent.typography.font_family, "Segoe UI Variable");
}

#[test]
fn test_linux_presets_follow_adwaita_and_breeze_conventions() {
    let adwaita = DesignSystem::adwaita();
    let breeze = DesignSystem::breeze();

    assert_eq!(adwaita.typography.font_family, "Adwaita Sans");
    assert_eq!(breeze.typography.font_family, "Noto Sans");
    assert!(adwaita.corners.md > breeze.corners.md);
    assert!(adwaita.interaction.min_touch_target > breeze.interaction.min_touch_target);
    assert_eq!(adwaita.group_separator, GroupSeparatorStyle::Divider);
    assert_eq!(breeze.group_separator, GroupSeparatorStyle::Border);
}

#[test]
fn test_carbon_is_square_and_flat() {
    let carbon = DesignSystem::carbon();
    assert_eq!(carbon.corners.sm, 0.0);
    assert_eq!(carbon.corners.md, 0.0);
    assert_eq!(carbon.spacing.grid_unit, 2.0);
    assert_eq!(carbon.elevation.level_1_blur, 0.0);
    assert!(!carbon.animation.prefer_spring);
}

#[test]
fn test_serializable() {
    let ds = DesignSystem::neutral();
    let json = serde_json::to_string(&ds).unwrap();
    assert!(json.contains("\"language\":\"Neutral\""));
    assert!(json.contains("\"vertical_threshold\":400.0"));
}

#[test]
fn test_design_language_as_str() {
    assert_eq!(DesignLanguage::Macos.as_str(), "macos");
    assert_eq!(DesignLanguage::AppleHig.as_str(), "apple_hig");
    assert_eq!(DesignLanguage::Material3.as_str(), "material3");
    assert_eq!(DesignLanguage::Fluent.as_str(), "fluent");
    assert_eq!(DesignLanguage::Adwaita.as_str(), "adwaita");
    assert_eq!(DesignLanguage::Breeze.as_str(), "breeze");
    assert_eq!(DesignLanguage::Carbon.as_str(), "carbon");
    assert_eq!(DesignLanguage::Neutral.as_str(), "neutral");
}

#[test]
fn style_dictionary_tokens_include_platform_and_motion() {
    let ds = DesignSystem::apple_hig();
    let tokens = ds.style_dictionary_tokens();

    assert!(tokens.iter().any(|token| token.name() == "design.language"));
    assert!(
        tokens
            .iter()
            .any(|token| token.name() == "motion.duration_ms")
    );
    assert!(
        tokens
            .iter()
            .any(|token| token.name() == "interaction.min_touch_target")
    );
}

#[test]
fn style_dictionary_tokens_are_current_snapshots() {
    let mut ds = DesignSystem::neutral();
    let initial = ds.style_dictionary_tokens();

    ds.spacing.grid_unit = 8.0;
    let current = ds.style_dictionary_tokens();

    assert_eq!(initial.len(), current.len());
    assert_eq!(
        initial
            .iter()
            .find(|token| token.name() == "spacing.grid_unit")
            .map(|token| token.value.as_str()),
        Some("4")
    );
    assert_eq!(
        current
            .iter()
            .find(|token| token.name() == "spacing.grid_unit")
            .map(|token| token.value.as_str()),
        Some("8")
    );
}

#[test]
fn cloned_design_system_exports_equal_tokens() {
    let design = DesignSystem::neutral();
    assert_eq!(
        design.style_dictionary_tokens(),
        design.clone().style_dictionary_tokens()
    );
}

#[test]
fn token_export_does_not_affect_design_system_equality() {
    let before_export = DesignSystem::neutral();
    let after_export = DesignSystem::neutral();
    after_export.style_dictionary_tokens();

    assert_eq!(before_export, after_export);
}

#[test]
fn design_system_round_trips_through_serde() {
    let original = DesignSystem::material3();
    let json = serde_json::to_string(&original).unwrap();
    let restored: DesignSystem = serde_json::from_str(&json).unwrap();

    assert_eq!(restored, original);
    assert_eq!(restored.typography.font_family, "Roboto");
}

#[test]
fn design_token_name_is_precomputed() {
    let ds = DesignSystem::neutral();
    let tokens = ds.style_dictionary_tokens();
    let token = tokens
        .iter()
        .find(|t| t.path == vec!["spacing", "grid_unit"])
        .unwrap();

    assert_eq!(token.name(), "spacing.grid_unit");
    assert_eq!(token.name(), token.path.join("."));
}

#[test]
fn conformance_and_motion_reports_are_stable() {
    let ds = DesignSystem::apple_hig();

    assert!(ds.conformance_report(false).passed());
    assert_eq!(ds.motion_spec(true).duration_ms, 0);
    assert_eq!(ds.motion_spec(false).duration_ms, ds.animation.duration_ms);
}

#[test]
fn conformance_matrix_covers_all_presets_and_motion_modes() {
    let matrix = DesignConformanceMatrix::all_presets();

    assert_eq!(matrix.cases.len(), all_design_presets().len() * 2);
    assert!(matrix.passed(), "{}", matrix.to_markdown_table());
    assert!(
        matrix
            .cases
            .iter()
            .any(|case| case.preset_id == "apple_hig" && case.reduced_motion)
    );
    assert!(
        matrix
            .to_markdown_table()
            .contains("| apple_hig | reduced |")
    );
}

#[test]
fn documentation_report_is_stable_and_ci_consumable() {
    let report = DesignDocumentationReport::for_all_presets();

    assert_eq!(
        report.schema_version,
        DESIGN_DOCUMENTATION_REPORT_SCHEMA_VERSION
    );
    assert_eq!(report.report_type, DESIGN_DOCUMENTATION_REPORT_TYPE);
    assert_eq!(report.presets.len(), all_design_presets().len());
    assert!(report.passed(), "{}", report.markdown);
    assert!(report.markdown.contains("# GPUI Design Preset Report"));
    assert!(report.markdown.contains("| apple_hig | Apple HIG |"));
    assert!(report.markdown.contains("## Conformance"));
    assert!(report.markdown.contains("| apple_hig | reduced |"));

    let json = serde_json::to_string(&report).unwrap();
    assert!(json.contains("\"schema_version\":1"));
    assert!(json.contains("\"report_type\":\"gpui-design-documentation\""));
    assert!(json.contains("\"markdown\""));
}

#[test]
fn release_presentation_lists_report_and_screenshot_assets() {
    let presentation = DesignReleasePresentation::for_all_presets();

    assert_eq!(
        presentation.schema_version,
        DESIGN_RELEASE_PRESENTATION_SCHEMA_VERSION
    );
    assert_eq!(
        presentation.report_type,
        DESIGN_RELEASE_PRESENTATION_REPORT_TYPE
    );
    assert_eq!(
        presentation.documentation_report_type,
        DESIGN_DOCUMENTATION_REPORT_TYPE
    );
    assert!(presentation.documentation_report.passed());
    assert_eq!(
        presentation.blocking_assets().len(),
        all_design_presets().len()
    );
    assert_eq!(presentation.generated_assets().len(), 3);
    assert!(
        presentation
            .assets
            .iter()
            .any(|asset| asset.id == "design-documentation-json"
                && asset.status == DesignReleaseAssetStatus::Generated)
    );
    assert!(
        presentation
            .assets
            .iter()
            .any(|asset| asset.id == "apple_hig-screenshot"
                && asset.kind == DesignReleaseAssetKind::PresetScreenshot
                && asset.status == DesignReleaseAssetStatus::CaptureRequired)
    );
    assert!(
        presentation
            .release_notes_markdown
            .contains("# gpui-design Release Presentation")
    );
    assert!(
        presentation
            .release_notes_markdown
            .contains("release/gpui-design/screenshots/apple_hig.png")
    );

    let json = serde_json::to_string(&presentation).unwrap();
    assert!(json.contains("\"report_type\":\"gpui-design-release-presentation\""));
    assert!(json.contains("\"documentation_report_type\":\"gpui-design-documentation\""));
}

#[test]
fn conformance_report_catches_mutated_public_fields() {
    let mut ds = DesignSystem::neutral();
    ds.spacing.grid_unit = 0.0;
    ds.elevation.shadow_opacity = 1.5;
    ds.typography.large_size = ds.typography.base_size - 1.0;
    ds.animation.fast_ms = ds.animation.slow_ms + 1;

    let report = ds.conformance_report(false);
    let ids: Vec<_> = report.findings.iter().map(|finding| finding.id).collect();

    assert!(ids.contains(&"spacing.grid_unit"));
    assert!(ids.contains(&"elevation.shadow_opacity"));
    assert!(ids.contains(&"typography.scale"));
    assert!(ids.contains(&"motion.duration_order"));
}

#[test]
fn style_dictionary_export_is_serializable_and_complete() {
    let export = DesignTokenExport::for_all_presets();
    let json = serde_json::to_string(&export).unwrap();

    assert!(json.contains("\"apple_hig\""));
    assert!(json.contains("\"interaction.min_touch_target\""));
    assert!(json.contains("\"audio.knob_arc_sweep_deg\""));
    assert!(json.contains("\"layout.compact_slider_threshold\""));
    assert!(json.contains("\"radius.style\""));
    assert!(json.contains("\"motion.spring_damping\""));
    assert!(json.contains("\"control.height.md\""));
    assert!(
        export
            .presets
            .iter()
            .all(|preset| preset.tokens.len() == 74)
    );
}

#[test]
fn test_corner_radii_new_validates() {
    let c = CornerRadii::new(4.0, 8.0, 12.0, 16.0, CornerRadiusStyle::Circular);
    assert_eq!(c.sm, 4.0);
}

#[test]
#[should_panic(expected = "sm must be >= 0")]
fn test_corner_radii_new_rejects_negative() {
    CornerRadii::new(-1.0, 8.0, 12.0, 16.0, CornerRadiusStyle::Circular);
}

#[test]
fn test_spacing_rules_new_validates() {
    let s = SpacingRules::new(4.0, 12.0, 8.0, 8.0, 16.0, 12.0);
    assert_eq!(s.grid_unit, 4.0);
}

#[test]
#[should_panic(expected = "grid_unit must be finite and > 0")]
fn test_spacing_rules_new_rejects_negative() {
    SpacingRules::new(-1.0, 12.0, 8.0, 8.0, 16.0, 12.0);
}

#[test]
#[should_panic(expected = "grid_unit must be finite and > 0")]
fn test_spacing_rules_new_rejects_zero() {
    SpacingRules::new(0.0, 12.0, 8.0, 8.0, 16.0, 12.0);
}

#[test]
fn test_elevation_rules_new_validates_opacity() {
    let e = ElevationRules::new(0.0, 4.0, 16.0, 0.15, 2.0);
    assert_eq!(e.shadow_opacity, 0.15);
}

#[test]
#[should_panic(expected = "shadow_opacity must be in [0, 1]")]
fn test_elevation_rules_new_rejects_invalid_opacity() {
    ElevationRules::new(0.0, 4.0, 16.0, 1.5, 2.0);
}

#[test]
fn test_animation_rules_new_validates() {
    let a = AnimationRules::new(200, 100, 400, false, 170.0, 26.0);
    assert_eq!(a.duration_ms, 200);
}

#[test]
#[should_panic(expected = "duration_ms must be > 0")]
fn test_animation_rules_new_rejects_zero_duration() {
    AnimationRules::new(0, 100, 400, false, 170.0, 26.0);
}

#[test]
#[should_panic(expected = "durations must satisfy fast_ms <= duration_ms <= slow_ms")]
fn test_animation_rules_new_rejects_invalid_duration_order() {
    AnimationRules::new(100, 200, 400, false, 170.0, 26.0);
}

#[test]
fn test_typography_rules_new_validates() {
    let t = TypographyRules::new(".SystemUIFont", false, 14.0, 11.0, 18.0);
    assert_eq!(t.base_size, 14.0);
}

#[test]
#[should_panic(expected = "base_size must be > 0")]
fn test_typography_rules_new_rejects_zero_size() {
    TypographyRules::new(".SystemUIFont", false, 0.0, 11.0, 18.0);
}

#[test]
fn test_layout_thresholds_new_validates() {
    let l = LayoutThresholds::new(400.0, 500.0, 700.0, 600.0, 400.0, 800.0, 180.0, 120.0);
    assert_eq!(l.vertical_threshold, 400.0);
}

#[test]
#[should_panic(expected = "vertical_threshold must be > 0")]
fn test_layout_thresholds_new_rejects_zero() {
    LayoutThresholds::new(0.0, 500.0, 700.0, 600.0, 400.0, 800.0, 180.0, 120.0);
}

#[test]
fn test_audio_control_rules_new_validates() {
    let a = AudioControlRules::new(135.0, 270.0, 2.5, 48, 2.0, [14.0, 18.0, 24.0]);
    assert_eq!(a.knob_arc_segments, 48);
}

#[test]
#[should_panic(expected = "knob_arc_segments must be at least 12")]
fn test_audio_control_rules_new_rejects_zero_segments() {
    AudioControlRules::new(135.0, 270.0, 2.5, 0, 2.0, [14.0, 18.0, 24.0]);
}

#[test]
#[should_panic(expected = "knob_arc_sweep_deg must be finite and in (0, 360]")]
fn test_audio_control_rules_new_rejects_invalid_sweep() {
    AudioControlRules::new(135.0, 0.0, 2.5, 48, 2.0, [14.0, 18.0, 24.0]);
}

#[test]
fn density_tiers_round_trip_and_scale() {
    assert_eq!(DensityTier::Compact.as_str(), "compact");
    assert_eq!(DensityTier::Medium.as_str(), "medium");
    assert_eq!(DensityTier::Expanded.as_str(), "expanded");
    assert_eq!(DensityTier::from_id("compact"), Some(DensityTier::Compact));
    assert_eq!(DensityTier::from_id("regular"), Some(DensityTier::Medium));
    assert_eq!(
        DensityTier::from_id("comfortable"),
        Some(DensityTier::Expanded)
    );
    assert_eq!(DensityTier::from_id("bogus"), None);
    assert_eq!(DensityTier::Compact.scale(), 0.75);
    assert_eq!(DensityTier::Medium.scale(), 1.0);
    assert_eq!(DensityTier::Expanded.scale(), 1.2);

    assert_eq!(DesignSystem::fluent().spacing.density, DensityTier::Compact);
    assert_eq!(DesignSystem::breeze().spacing.density, DensityTier::Compact);
    assert_eq!(DesignSystem::carbon().spacing.density, DensityTier::Compact);
    assert_eq!(
        DesignSystem::material3().spacing.density,
        DensityTier::Medium
    );
    assert_eq!(DesignSystem::fluent().spacing.density_scale(), 0.75);
    assert_eq!(DesignSystem::neutral().spacing.density_scale(), 1.0);
    assert_eq!(DesignSystem::fluent().spacing.scaled_card_padding(), 9.0);
    assert_eq!(DesignSystem::macos().spacing.grid_unit, 4.0);
    assert_eq!(DesignSystem::apple_hig().spacing.grid_unit, 4.0);
}

#[test]
fn typography_step_sizes_are_monotonic_across_all_presets() {
    for (preset_id, system) in all_design_presets() {
        let t = &system.typography;
        assert!(t.xs_size() <= t.sm_size(), "{preset_id}: xs <= sm");
        assert!(t.sm_size() <= t.md_size(), "{preset_id}: sm <= md");
        assert!(t.md_size() <= t.lg_size(), "{preset_id}: md <= lg");
        assert!(t.lg_size() <= t.xl_size(), "{preset_id}: lg <= xl");
        assert!(t.xl_size() <= t.xxl_size(), "{preset_id}: xl <= xxl");
    }
    let mac = DesignSystem::macos().typography;
    assert_eq!(mac.xs_size(), 11.0);
    assert_eq!(mac.sm_size(), 12.0);
    assert_eq!(mac.md_size(), 13.0);
    assert_eq!(mac.xxl_size(), 24.0);

    for (preset_id, system) in all_design_presets() {
        let s = &system.spacing;
        for (name, val) in [
            ("control_padding_x", s.control_padding_x),
            ("control_padding_y", s.control_padding_y),
            ("control_gap", s.control_gap),
            ("section_gap", s.section_gap),
            ("card_padding", s.card_padding),
        ] {
            let ratio = val / s.grid_unit;
            assert!(
                (ratio - ratio.round()).abs() < 1e-4,
                "{preset_id}.{name} ({val}) must be a multiple of grid_unit ({})",
                s.grid_unit
            );
        }
        let t = &system.typography;
        for (name, val) in [
            ("xs", t.xs_size()),
            ("sm", t.sm_size()),
            ("md", t.md_size()),
            ("lg", t.lg_size()),
            ("xl", t.xl_size()),
            ("xxl", t.xxl_size()),
        ] {
            assert_eq!(
                val,
                val.round(),
                "{preset_id}.typography.{name} ({val}) must be a whole pixel"
            );
        }
    }
}

#[test]
fn fluid_type_tokens_and_clamp() {
    let ds = DesignSystem::neutral();
    assert_eq!(ds.typography.fluid_min_size, ds.typography.small_size);
    assert_eq!(ds.typography.fluid_max_size, ds.typography.large_size);
    assert_eq!(
        ds.typography.fluid_clamp_css(),
        "clamp(11px, 14px + 1vw, 24px)"
    );
    for (_, system) in all_design_presets() {
        assert!(system.typography.fluid_min_size <= system.typography.base_size);
        assert!(system.typography.base_size <= system.typography.fluid_max_size);
        assert!(system.conformance_report(false).passed());
    }
    let names: Vec<String> = ds
        .style_dictionary_tokens()
        .iter()
        .map(|token| token.name().to_owned())
        .collect();
    assert!(names.contains(&"typography.fluid_min_size".to_owned()));
    assert!(names.contains(&"typography.fluid_max_size".to_owned()));
    assert!(names.contains(&"spacing.density".to_owned()));
}

#[test]
fn state_layer_opacities_match_m3_and_export() {
    let material = DesignSystem::material3();
    assert_eq!(material.interaction.state_hover_opacity, 0.08);
    assert_eq!(material.interaction.state_focus_opacity, 0.12);
    assert_eq!(material.interaction.state_pressed_opacity, 0.12);
    assert_eq!(material.interaction.state_dragged_opacity, 0.16);
    let names: Vec<String> = material
        .style_dictionary_tokens()
        .iter()
        .map(|token| token.name().to_owned())
        .collect();
    for name in [
        "interaction.state_hover_opacity",
        "interaction.state_focus_opacity",
        "interaction.state_pressed_opacity",
        "interaction.state_dragged_opacity",
    ] {
        assert!(names.contains(&name.to_owned()), "{name}");
    }
}

#[test]
fn rtl_flip_flags_exported_and_mirror_stable() {
    for (preset_id, system) in all_design_presets() {
        assert!(system.spacing.flip_in_rtl, "{preset_id}");
        assert!(system.corners.flip_in_rtl, "{preset_id}");
        assert_eq!(system.mirrored_for_rtl(), system, "{preset_id}");
    }
    let names: Vec<String> = DesignSystem::neutral()
        .style_dictionary_tokens()
        .iter()
        .map(|token| token.name().to_owned())
        .collect();
    assert!(names.contains(&"spacing.flip_in_rtl".to_owned()));
    assert!(names.contains(&"radius.flip_in_rtl".to_owned()));
}

#[test]
fn css_variables_emitter_round_trips() {
    let ds = DesignSystem::neutral();
    let css = ds.to_css_variables();
    assert!(css.starts_with(":root {\n"));
    assert!(css.ends_with("}\n"));
    assert!(css.contains("--spacing-grid-unit: 4px;"));
    assert!(css.contains("--motion-duration-ms: 200ms;"));
    assert!(css.contains("--design-language: neutral;"));
    let mut count = 0;
    for line in css.lines() {
        if line.contains("--") {
            assert!(line.trim_end().ends_with(';'), "{line}");
            count += 1;
        }
    }
    assert_eq!(count, ds.style_dictionary_tokens().len());
}

#[test]
fn tailwind_theme_json_round_trips() {
    let ds = DesignSystem::material3();
    let json = ds.to_tailwind_theme_json();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let object = value.as_object().unwrap();
    assert_eq!(object.len(), ds.style_dictionary_tokens().len());
    assert_eq!(
        object["design.language"],
        serde_json::Value::String("material3".to_owned())
    );
    assert_eq!(
        object["interaction.state_hover_opacity"],
        serde_json::json!(0.08)
    );
}

#[test]
fn token_export_json_round_trips_all_presets() {
    let export = DesignTokenExport::for_all_presets();
    let json = serde_json::to_string(&export).unwrap();
    assert!(json.contains("\"spacing.density\""));
    assert!(json.contains("\"interaction.state_hover_opacity\""));
    assert!(json.contains("\"typography.fluid_min_size\""));
    assert!(json.contains("\"control.height.sm\""));
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let presets = value["presets"].as_array().unwrap();
    assert_eq!(presets.len(), all_design_presets().len());
    for preset in presets {
        assert_eq!(preset["tokens"].as_array().unwrap().len(), 74);
    }
}

#[test]
fn icon_rules_vary_per_platform_and_validate() {
    use crate::{IconActiveStyle, IconLineCap, IconSurfaceTreatment};
    let mac = DesignSystem::macos();
    assert_eq!(mac.icons.surface_treatment, IconSurfaceTreatment::Glass);
    assert_eq!(mac.icons.active_style, IconActiveStyle::Glass);
    assert_eq!(mac.icons.stroke_width, 1.5);
    assert_eq!(DesignSystem::carbon().icons.line_cap, IconLineCap::Square);
    assert_eq!(
        DesignSystem::material3().icons.active_style,
        IconActiveStyle::Filled
    );
    assert_eq!(
        DesignSystem::material3().icons.surface_treatment,
        IconSurfaceTreatment::TonalPill
    );
    let mut bad = DesignSystem::neutral();
    bad.icons.stroke_width = 0.0;
    bad.icons.glass_opacity = 1.5;
    let ids: Vec<_> = bad
        .conformance_report(false)
        .findings
        .iter()
        .map(|f| f.id)
        .collect();
    assert!(ids.contains(&"icon.stroke_width"));
    assert!(ids.contains(&"icon.glass_opacity"));
}

#[test]
fn conformance_matrix_is_breaking_gate() {
    DesignConformanceMatrix::all_presets().assert_all_pass();
    for (_, system) in all_design_presets() {
        system.conformance_report(false).assert_passed("standard");
        system.conformance_report(true).assert_passed("reduced");
    }
}

#[test]
fn conformance_catches_fluid_and_state_layer_drift() {
    let mut ds = DesignSystem::neutral();
    ds.typography.fluid_max_size = ds.typography.base_size - 1.0;
    ds.interaction.state_hover_opacity = 1.5;
    let report = ds.conformance_report(false);
    assert!(!report.passed());
    let ids: Vec<_> = report.findings.iter().map(|finding| finding.id).collect();
    assert!(ids.contains(&"typography.fluid_scale"));
    assert!(ids.contains(&"interaction.state_hover_opacity"));
}

#[test]
fn streaming_css_and_tailwind_exports_match_tokens_and_escape_strings() {
    let mut ds = DesignSystem::material3();
    ds.typography.font_family = r#"Custom "Mono" \ Sans"#.to_string();

    let json = ds.to_tailwind_theme_json();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let object = value.as_object().unwrap();
    let tokens = ds.style_dictionary_tokens();
    assert_eq!(object.len(), tokens.len());
    assert_eq!(
        object["typography.font_family"].as_str(),
        Some(r#"Custom "Mono" \ Sans"#)
    );

    let css = ds.to_css_variables();
    for token in tokens.iter() {
        let var_name = token.name().replace(['.', '_'], "-");
        let suffix = match token.token_type {
            "dimension" => "px",
            "duration" => "ms",
            _ => "",
        };
        let expected = format!("  --{var_name}: {}{suffix};\n", token.value);
        assert!(css.contains(&expected), "missing CSS line: {expected}");
    }
}

#[test]
fn shared_presets_reuse_arc_without_reallocation() {
    let a = DesignSystem::shared_for_language(DesignLanguage::Macos);
    let b = DesignSystem::shared_for_language(DesignLanguage::Macos);
    assert!(std::sync::Arc::ptr_eq(&a, &b));

    let p1 = DesignSystem::shared_platform_default();
    let p2 = DesignSystem::shared_platform_default();
    assert!(std::sync::Arc::ptr_eq(&p1, &p2));
}

#[test]
fn test_control_heights_new_validates() {
    let ch = ControlHeights::new(24.0, 28.0, 34.0, 40.0, 48.0);
    assert_eq!(ch, ControlHeights::default());

    let equal = ControlHeights::new(24.0, 24.0, 24.0, 24.0, 24.0);
    assert_eq!(equal.xs, 24.0);
    assert_eq!(equal.xl, 24.0);
}

#[test]
#[should_panic(expected = "control_heights.xs must be finite and > 0")]
fn test_control_heights_new_rejects_zero() {
    ControlHeights::new(0.0, 28.0, 34.0, 40.0, 48.0);
}

#[test]
#[should_panic(expected = "control_heights.md must be finite and > 0")]
fn test_control_heights_new_rejects_nan() {
    ControlHeights::new(24.0, 28.0, f32::NAN, 40.0, 48.0);
}

#[test]
#[should_panic(expected = "control_heights must be ordered xs <= sm <= md <= lg <= xl")]
fn test_control_heights_new_rejects_out_of_order() {
    ControlHeights::new(24.0, 36.0, 34.0, 40.0, 48.0);
}

#[test]
fn conformance_catches_invalid_control_heights() {
    let mut ds = DesignSystem::neutral();
    ds.control_heights.sm = 40.0;
    ds.control_heights.md = 30.0;
    let report = ds.conformance_report(false);
    assert!(!report.passed());
    let ids: Vec<_> = report.findings.iter().map(|finding| finding.id).collect();
    assert!(ids.contains(&"control.heights.order"));

    let mut non_positive = DesignSystem::neutral();
    non_positive.control_heights.xs = 0.0;
    let report = non_positive.conformance_report(false);
    assert!(
        report
            .findings
            .iter()
            .any(|finding| finding.id == "control.heights.order")
    );
}

#[test]
fn design_system_serde_defaults_missing_control_heights() {
    let mut value = serde_json::to_value(DesignSystem::neutral()).unwrap();
    value.as_object_mut().unwrap().remove("control_heights");
    let decoded: DesignSystem = serde_json::from_value(value).unwrap();
    assert_eq!(decoded.control_heights, ControlHeights::default());
}

#[test]
fn all_presets_meet_wcag_24px_control_height_floor() {
    for (id, system) in all_design_presets() {
        assert!(
            system.control_heights.xs >= 24.0,
            "{id} control_heights.xs ({}) must be >= 24px",
            system.control_heights.xs
        );
    }
}

#[test]
fn tailwind_json_escapes_control_characters() {
    let mut ds = DesignSystem::neutral();
    let raw = "Font\nLine2\r\t\x08\x0c\x00\x1fEnd";
    ds.typography.font_family = raw.to_string();

    let json = ds.to_tailwind_theme_json();
    assert!(json.contains("\\n"));
    assert!(json.contains("\\r"));
    assert!(json.contains("\\t"));
    assert!(json.contains("\\b"));
    assert!(json.contains("\\f"));
    assert!(json.contains("\\u0000"));
    assert!(json.contains("\\u001f"));

    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed["typography.font_family"].as_str(), Some(raw));
}

#[test]
fn conformance_validates_slider_heights_and_deduplicates_typography_scale() {
    let mut ds = DesignSystem::apple_hig();
    ds.layout.slider_height_compact = f32::NAN;
    ds.layout.slider_height_normal = 0.0;
    ds.typography.large_size = ds.typography.base_size - 1.0;

    let report = ds.conformance_report(false);
    assert!(!report.passed());
    let ids: Vec<_> = report.findings.iter().map(|finding| finding.id).collect();
    assert!(ids.contains(&"layout.slider_height_compact"));
    assert!(ids.contains(&"layout.slider_height_normal"));
    assert_eq!(
        ids.iter().filter(|&&id| id == "typography.scale").count(),
        1,
        "typography.scale should only be reported once when dynamic_sizing is enabled"
    );
}
