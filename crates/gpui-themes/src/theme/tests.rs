use super::accent_palette::AccentPalette;
use super::accessibility_palette::AccessibilityPalette;
use super::built_in_theme_preset::BuiltInThemePreset;
use super::community_theme_bundle::CommunityThemeBundle;
use super::community_theme_manifest::CommunityThemeManifest;
use super::editor_theme::EditorTheme;
use super::misc::COMMUNITY_THEME_SCHEMA_VERSION;
use super::misc::contrast_ratio;
use super::theme_gallery::ThemeGallery;
use super::theme_mode_preference::ThemeModePreference;
use super::theme_schedule::ThemeSchedule;
use super::theme_transition::ThemeTransition;
use super::time_of_day::TimeOfDay;
use super::tui_theme_preset::TuiThemePreset;
use super::types::AccentSource;
use super::types::ThemeAppearance;
pub use super::Color;

#[test]
fn from_json_validates_and_rejects_unknown_fields() {
    let mut theme = EditorTheme::dark();
    theme.band_colors.clear();
    let json = theme.to_json().unwrap();
    assert!(
        EditorTheme::from_json(&json).is_err(),
        "empty band_colors must fail validation on load"
    );

    let good = EditorTheme::dark().to_json().unwrap();
    let with_unknown = good.replacen('{', "{\"definitely_not_a_theme_field\": true,", 1);
    assert!(
        EditorTheme::from_json(&with_unknown).is_err(),
        "unknown fields must be denied"
    );
    EditorTheme::from_json(&good).expect("valid theme still loads");
}

#[test]
fn keyword_theme_names_generate_compilable_identifiers() {
    for keyword in ["match", "Self", "crate", "fn", "type"] {
        let mut theme = EditorTheme::dark();
        theme.name = keyword.into();
        let code = theme.to_rust_code();
        assert!(
            !code.contains(&format!("pub fn {}(", keyword.to_lowercase())),
            "keyword {keyword} leaked as a bare fn name: {}",
            &code[..code.len().min(120)]
        );
    }
}

#[test]
fn community_bundle_replaces_a_gallery_entry_with_the_same_id() {
    let theme = EditorTheme::dark();
    let mut manifest = CommunityThemeManifest::for_theme(&theme);
    manifest.id = "nord".into();
    manifest.display_name = "Community Nord".into();
    let bundle = CommunityThemeBundle::new(manifest, theme);

    let gallery = ThemeGallery::from_built_ins().with_community_bundle(&bundle);
    let entries = gallery
        .entries
        .iter()
        .filter(|entry| entry.id == "nord")
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].display_name, "Community Nord");
}
#[test]
fn rust_export_escapes_metadata_and_preserves_separator_precision() {
    let mut theme = EditorTheme::dark();
    theme.name = "123 \\\"generated\\\"\\nname".into();
    theme.font_family = "Font \\\"Family\\\"".into();
    theme.design_language = "custom\\nmode".into();
    theme.separator_size = 20.25;

    let code = theme.to_rust_code();
    let function_name = code
        .lines()
        .find_map(|line| line.trim().strip_prefix("pub fn "))
        .and_then(|line| line.split('(').next())
        .expect("generated Rust must contain a function declaration");
    assert!(
        function_name
            .chars()
            .enumerate()
            .all(|(index, character)| character == '_'
                || character.is_ascii_alphanumeric()
                    && (index > 0 || character.is_ascii_alphabetic()))
    );
    assert!(code.contains(&format!("name: {:?}.to_string()", theme.name)));
    assert!(code.contains(&format!("font_family: {:?}.to_string()", theme.font_family)));
    assert!(code.contains(&format!(
        "design_language: {:?}.to_string()",
        theme.design_language
    )));
    assert!(code.contains("separator_size: 20.25,"));

    theme.separator_size = f32::NAN;
    assert!(theme.to_rust_code().contains("separator_size: f32::NAN,"));
}

#[test]
fn time_of_day_deserialization_rejects_invalid_ranges() {
    serde_json::from_str::<TimeOfDay>(r#"{"hour": 24, "minute": 0}"#).unwrap_err();
    serde_json::from_str::<TimeOfDay>(r#"{"hour": 0, "minute": 60}"#).unwrap_err();
    assert_eq!(
        serde_json::from_str::<TimeOfDay>(r#"{"hour": 23, "minute": 59}"#).unwrap(),
        TimeOfDay::new(23, 59)
    );
}

#[test]
fn terminal_presets_convert_to_accessible_editor_themes() {
    for preset in TuiThemePreset::all() {
        preset
            .palette()
            .to_editor_theme()
            .validate_accessibility()
            .unwrap_or_else(|error| panic!("{}: {error}", preset.name()));
    }
}
#[cfg(feature = "ui")]
fn assert_rgba_eq(actual: gpui::Rgba, expected: gpui::Rgba) {
    assert!((actual.r - expected.r).abs() <= f32::EPSILON);
    assert!((actual.g - expected.g).abs() <= f32::EPSILON);
    assert!((actual.b - expected.b).abs() <= f32::EPSILON);
    assert!((actual.a - expected.a).abs() <= f32::EPSILON);
}

#[test]
fn test_theme_json_roundtrip() {
    let theme = EditorTheme::dark();
    let json = theme.to_json().unwrap();
    let loaded = EditorTheme::from_json(&json).unwrap();
    assert_eq!(loaded.name, theme.name);
    assert_eq!(loaded.background.r, theme.background.r);
}

#[test]
fn test_to_rust_code_includes_nested_structs() {
    let theme = EditorTheme::dark();
    let code = theme.to_rust_code();
    // Should contain nested struct initializations, not abbreviated comment.
    assert!(
        code.contains("PluginColors {"),
        "Rust code should include PluginColors initialization"
    );
    assert!(
        code.contains("GraphColors {"),
        "Rust code should include GraphColors initialization"
    );
    assert!(
        code.contains("EQCurveColors {"),
        "Rust code should include EQCurveColors initialization"
    );
    assert!(
        code.contains("SpectrumColors {"),
        "Rust code should include SpectrumColors initialization"
    );
    assert!(
        code.contains("MeterColors {"),
        "Rust code should include MeterColors initialization"
    );
    assert!(
        !code.contains("plugin_colors, graph_colors, etc."),
        "Rust code should not contain abbreviated placeholder"
    );
}

#[test]
fn test_to_rust_code_band_colors_are_indented() {
    let theme = EditorTheme::dark();
    let code = theme.to_rust_code();
    // Each band color should appear on its own indented line inside the vec![...].
    assert!(
        code.contains(",\n            Color::from_hex"),
        "Band colors should be formatted on separate indented lines"
    );
    assert!(
        code.contains("band_colors: vec!["),
        "Rust code should include band_colors vec initialization"
    );
}

#[cfg(feature = "ui")]
#[test]
fn test_to_accordion_theme_maps_accent_fields() {
    let theme = EditorTheme::dark();
    let accordion = theme.to_accordion_theme();

    assert_rgba_eq(accordion.header_active_bg, theme.accent_muted.to_rgba());
    assert_rgba_eq(accordion.accent_tint, theme.accent_muted.to_rgba());
    assert_rgba_eq(accordion.accent, theme.accent.to_rgba());
}

#[test]
fn test_validate_band_colors_non_empty() {
    let mut theme = EditorTheme::dark();
    theme.validate().unwrap();
    theme.band_colors.clear();
    assert!(theme.validate().is_err());
}

#[test]
fn test_theme_schedule_resolves_day_and_night() {
    let schedule = ThemeSchedule::new(TimeOfDay::new(7, 30), TimeOfDay::new(18, 0));

    assert_eq!(schedule.resolve_at_minutes(8 * 60), ThemeAppearance::Light);
    assert_eq!(schedule.resolve_at_minutes(20 * 60), ThemeAppearance::Dark);
    assert_eq!(
        ThemeModePreference::Scheduled { schedule }.resolve(ThemeAppearance::Light, 23 * 60),
        ThemeAppearance::Dark
    );
}

#[test]
fn test_theme_schedule_supports_wraparound_light_period() {
    let schedule = ThemeSchedule::new(TimeOfDay::new(18, 0), TimeOfDay::new(7, 0));

    assert_eq!(schedule.resolve_at_minutes(23 * 60), ThemeAppearance::Light);
    assert_eq!(schedule.resolve_at_minutes(12 * 60), ThemeAppearance::Dark);
}

#[test]
fn test_accent_palette_applies_readable_text() {
    let seed = Color::from_hex(0xf0e442);
    let palette = AccentPalette::from_seed(seed, AccentSource::System, ThemeAppearance::Dark);
    let theme = EditorTheme::dark().with_accent_palette(palette);

    assert_eq!(theme.accent, seed);
    assert_eq!(theme.border_focused, seed);
    assert!(contrast_ratio(theme.text_on_accent, theme.accent) >= 4.5);
}

#[test]
fn test_color_blind_presets_are_accessible() {
    for preset in [
        BuiltInThemePreset::Protanopia,
        BuiltInThemePreset::Deuteranopia,
        BuiltInThemePreset::Tritanopia,
    ] {
        let theme = preset.to_theme();
        assert!(preset.accessibility().is_color_blind_safe());
        assert!(
            theme.validate_accessibility().is_ok(),
            "{} should meet core contrast requirements",
            preset.name()
        );
    }
}

#[test]
fn test_community_theme_bundle_roundtrip() {
    let mut manifest = CommunityThemeManifest::for_theme(&EditorTheme::dracula());
    manifest.author = "SOTF".to_string();
    manifest.tags = vec!["community".to_string(), "dark".to_string()];
    manifest.accessibility = AccessibilityPalette::Standard;

    let bundle = CommunityThemeBundle::new(manifest, EditorTheme::dracula());
    let json = bundle.to_json().unwrap();
    let loaded = CommunityThemeBundle::from_json(&json).unwrap();

    assert_eq!(
        loaded.manifest.schema_version,
        COMMUNITY_THEME_SCHEMA_VERSION
    );
    assert_eq!(loaded.manifest.id, "dracula");
    assert_eq!(loaded.manifest.author, "SOTF");
    assert_eq!(loaded.theme.name, "Dracula");
    loaded.validate().unwrap();
}

#[test]
fn test_transition_respects_reduce_motion() {
    let transition = ThemeTransition::default();

    assert_eq!(transition.effective_duration_ms(false), 220);
    assert_eq!(transition.effective_duration_ms(true), 0);
    assert_eq!(ThemeTransition::disabled().effective_duration_ms(false), 0);
}

#[test]
fn test_builtin_preset_lookup_accepts_friendly_ids() {
    assert_eq!(
        BuiltInThemePreset::from_id("High Contrast"),
        Some(BuiltInThemePreset::HighContrast)
    );
    assert_eq!(BuiltInThemePreset::from_id("tokyo-night"), None);
}

#[test]
fn test_platform_presets_use_native_anchors() {
    assert_eq!(
        BuiltInThemePreset::from_id("macos_dark"),
        Some(BuiltInThemePreset::MacosDark)
    );
    assert_eq!(
        BuiltInThemePreset::from_id("macOS Light"),
        Some(BuiltInThemePreset::MacosLight)
    );
    assert_eq!(
        BuiltInThemePreset::from_id("fluent_dark"),
        Some(BuiltInThemePreset::FluentDark)
    );
    assert_eq!(
        BuiltInThemePreset::from_id("Fluent Light"),
        Some(BuiltInThemePreset::FluentLight)
    );

    let macos_dark = BuiltInThemePreset::MacosDark.to_theme();
    assert_eq!(macos_dark.name, "macOS Dark");
    assert_eq!(macos_dark.appearance(), ThemeAppearance::Dark);
    assert_eq!(macos_dark.background, Color::from_hex(0x1e1e1e));
    assert_eq!(macos_dark.accent, Color::from_hex(0x007aff));
    assert_eq!(macos_dark.design_language, "macos");
    // Native deviation: white on #007AFF is 4.02:1, exactly as macOS ships.
    let issues: Vec<_> = macos_dark
        .accessibility_issues()
        .iter()
        .map(|issue| issue.pair)
        .collect();
    assert_eq!(issues, ["text_on_accent/accent"]);

    let macos_light = BuiltInThemePreset::MacosLight.to_theme();
    assert_eq!(macos_light.name, "macOS Light");
    assert_eq!(macos_light.appearance(), ThemeAppearance::Light);
    assert_eq!(macos_light.background, Color::from_hex(0xffffff));
    assert_eq!(macos_light.accent, Color::from_hex(0x007aff));
    assert_eq!(macos_light.design_language, "macos");
    let issues: Vec<_> = macos_light
        .accessibility_issues()
        .iter()
        .map(|issue| issue.pair)
        .collect();
    assert_eq!(issues, ["text_on_accent/accent"]);

    let fluent_dark = BuiltInThemePreset::FluentDark.to_theme();
    assert_eq!(fluent_dark.name, "Fluent Dark");
    assert_eq!(fluent_dark.appearance(), ThemeAppearance::Dark);
    assert_eq!(fluent_dark.background, Color::from_hex(0x202020));
    assert_eq!(fluent_dark.accent, Color::from_hex(0x60cdff));
    assert_eq!(fluent_dark.design_language, "fluent");
    fluent_dark.validate_accessibility().unwrap();

    let fluent_light = BuiltInThemePreset::FluentLight.to_theme();
    assert_eq!(fluent_light.name, "Fluent Light");
    assert_eq!(fluent_light.appearance(), ThemeAppearance::Light);
    assert_eq!(fluent_light.background, Color::from_hex(0xf3f3f3));
    assert_eq!(fluent_light.accent, Color::from_hex(0x0067c0));
    assert_eq!(fluent_light.design_language, "fluent");
    fluent_light.validate_accessibility().unwrap();
}

#[test]
fn test_tui_presets_have_full_ansi_palettes() {
    for preset in TuiThemePreset::all() {
        let palette = preset.palette();
        assert_eq!(palette.ansi.len(), 16);
        assert_eq!(palette.name, preset.name());
        assert_eq!(palette.to_editor_theme().name, preset.name());
    }
}

#[test]
fn test_theme_gallery_contains_builtins_and_community() {
    let mut manifest = CommunityThemeManifest::for_theme(&EditorTheme::nord());
    manifest.tags = vec!["cool".to_string()];
    let bundle = CommunityThemeBundle::new(manifest, EditorTheme::nord());

    let gallery = ThemeGallery::from_built_ins().with_community_bundle(&bundle);

    assert!(
        gallery
            .entries
            .iter()
            .any(|entry| entry.id == "high_contrast"
                && entry.accessibility == AccessibilityPalette::HighContrast)
    );
    assert!(gallery.entries.iter().any(|entry| entry.id == "nord"));
}

#[test]
fn test_default_functions() {
    assert_eq!(
        super::default::default_community_theme_schema_version(),
        COMMUNITY_THEME_SCHEMA_VERSION
    );
    assert_eq!(super::default::default_design_language(), "neutral");
}

#[test]
fn test_accessibility_palette() {
    assert_eq!(AccessibilityPalette::all().len(), 5);
    assert_eq!(AccessibilityPalette::HighContrast.name(), "High Contrast");
    assert!(AccessibilityPalette::Protanopia.is_color_blind_safe());
    assert!(!AccessibilityPalette::Standard.is_color_blind_safe());
}

#[test]
fn test_time_of_day() {
    assert_eq!(TimeOfDay::new(7, 30).minutes_after_midnight(), 450);
    assert_eq!(TimeOfDay::checked_new(23, 59), Some(TimeOfDay::new(23, 59)));
    assert_eq!(TimeOfDay::checked_new(24, 0), None);
    assert_eq!(TimeOfDay::checked_new(0, 60), None);
}

#[test]
fn test_theme_schedule_boundaries() {
    let schedule = ThemeSchedule::new(TimeOfDay::new(7, 0), TimeOfDay::new(18, 0));
    assert_eq!(schedule.resolve_at_minutes(7 * 60), ThemeAppearance::Light);
    assert_eq!(
        schedule.resolve_at_minutes(18 * 60 - 1),
        ThemeAppearance::Light
    );
    assert_eq!(schedule.resolve_at_minutes(18 * 60), ThemeAppearance::Dark);
    assert_eq!(schedule.resolve_at_minutes(6 * 60), ThemeAppearance::Dark);

    let equal = ThemeSchedule::new(TimeOfDay::new(12, 0), TimeOfDay::new(12, 0));
    assert_eq!(equal.resolve_at_minutes(12 * 60), ThemeAppearance::Dark);

    let wrap = ThemeSchedule::new(TimeOfDay::new(18, 0), TimeOfDay::new(7, 0));
    assert_eq!(wrap.resolve_at_minutes(25 * 60), ThemeAppearance::Light);
    assert_eq!(wrap.resolve_at_minutes(12 * 60), ThemeAppearance::Dark);
}

#[test]
fn test_theme_mode_preference_resolve() {
    assert_eq!(
        ThemeModePreference::FollowSystem.resolve(ThemeAppearance::Light, 0),
        ThemeAppearance::Light
    );
    assert_eq!(
        ThemeModePreference::Dark.resolve(ThemeAppearance::Light, 0),
        ThemeAppearance::Dark
    );
    let scheduled = ThemeSchedule::new(TimeOfDay::new(7, 0), TimeOfDay::new(18, 0));
    assert_eq!(
        ThemeModePreference::Scheduled {
            schedule: scheduled
        }
        .resolve(ThemeAppearance::Light, 20 * 60),
        ThemeAppearance::Dark
    );
}

#[test]
fn test_community_theme_manifest_validation_errors() {
    let mut manifest = CommunityThemeManifest::for_theme(&EditorTheme::dark());
    manifest.schema_version = 999;
    assert!(manifest.validate().is_err());

    let mut manifest = CommunityThemeManifest::for_theme(&EditorTheme::dark());
    manifest.id = "   ".to_string();
    assert!(manifest.validate().is_err());

    let mut manifest = CommunityThemeManifest::for_theme(&EditorTheme::dark());
    manifest.display_name = String::new();
    assert!(manifest.validate().is_err());
}

#[test]
fn test_community_theme_bundle_accepts_implicit_v1_schema_version() {
    let bundle = CommunityThemeBundle::from_theme(EditorTheme::nord());
    let mut value = serde_json::to_value(&bundle).unwrap();
    value
        .get_mut("manifest")
        .and_then(serde_json::Value::as_object_mut)
        .unwrap()
        .remove("schema_version");

    let json = serde_json::to_string(&value).unwrap();
    let loaded = CommunityThemeBundle::from_json(&json).unwrap();

    assert_eq!(
        loaded.manifest.schema_version,
        COMMUNITY_THEME_SCHEMA_VERSION
    );
    loaded.validate().unwrap();
}

#[test]
fn test_community_theme_bundle_from_theme() {
    let theme = EditorTheme::nord();
    let bundle = CommunityThemeBundle::from_theme(theme.clone());
    assert_eq!(bundle.theme.name, theme.name);
    assert!(!bundle.manifest.id.is_empty());
    bundle.validate().unwrap();
}

#[test]
fn test_misc_helpers() {
    use super::misc::{
        normalize_theme_id, readable_text_color, shift_lightness, slugify_theme_name,
    };
    assert_eq!(normalize_theme_id("My Theme!"), "my_theme");
    assert_eq!(slugify_theme_name("My Theme!"), "my-theme");
    assert_eq!(slugify_theme_name("!!!"), "custom-theme");
    let black = Color::from_hex(0x000000);
    let white = Color::from_hex(0xffffff);
    assert!(contrast_ratio(white, black) > 20.0);
    assert_eq!(readable_text_color(black), white);
    assert_eq!(readable_text_color(white), black);
    let shifted = shift_lightness(white, -1.0);
    assert_eq!(shifted, Color::from_hsl(0.0, 0.0, 0.0));
}

#[test]
fn test_theme_transition() {
    let default = ThemeTransition::default();
    assert_eq!(default.effective_duration_ms(false), 220);
    assert_eq!(default.effective_duration_ms(true), 0);
    assert_eq!(ThemeTransition::disabled().effective_duration_ms(false), 0);
}

#[test]
fn test_editor_theme_appearance_and_accessibility() {
    let dark = EditorTheme::dark();
    assert_eq!(dark.appearance(), ThemeAppearance::Dark);
    let light = EditorTheme::light();
    assert_eq!(light.appearance(), ThemeAppearance::Light);

    let protanopia = EditorTheme::accessibility_preset(AccessibilityPalette::Protanopia);
    protanopia.validate_accessibility().unwrap();

    let preset = EditorTheme::preset(BuiltInThemePreset::Nord);
    assert_eq!(preset.name, "Nord");
}

#[cfg(feature = "ui")]
#[test]
fn test_editor_theme_conversions() {
    let theme = EditorTheme::dark();
    let _ = theme.to_button_theme();
    let icon_theme = theme.to_icon_button_theme();
    assert_eq!(icon_theme.text, theme.text_secondary.to_rgba());
    assert_eq!(icon_theme.border, theme.border.to_rgba());
    let _ = theme.to_slider_theme();
    let _ = theme.to_tabs_theme();
    let _ = theme.to_accordion_theme();
    let _ = theme.to_community_json().unwrap();
}

#[test]
fn test_editor_theme_validate_accessibility_fails_for_low_contrast() {
    let mut theme = EditorTheme::dark();
    theme.text_primary = theme.background;
    assert!(theme.validate_accessibility().is_err());
}

#[test]
fn test_editor_theme_with_accent_seed() {
    let theme =
        EditorTheme::light().with_accent_seed(Color::from_hex(0xf0e442), AccentSource::User);
    assert_eq!(theme.accent, Color::from_hex(0xf0e442));
}

#[cfg(feature = "ui")]
#[test]
fn test_color_field_registry_is_cached_and_unique() {
    use super::color_group::ColorGroup;
    use crate::editor::color_field::{ColorField, all_color_fields};

    let first = all_color_fields();
    let second = all_color_fields();
    assert!(std::ptr::eq(first, second));
    assert!(!first.is_empty());

    let probe = ColorField::new(
        ColorGroup::Base,
        "Probe",
        |t| t.background,
        |t, c| {
            t.background = c;
        },
    );
    assert_eq!(probe.name, "Probe");
    assert_eq!(
        (probe.getter)(&EditorTheme::dark()),
        EditorTheme::dark().background
    );

    let mut names = std::collections::HashSet::new();
    for field in first {
        assert!(
            names.insert((field.group, field.name)),
            "duplicate field {:?}",
            field.name
        );
    }
}

#[test]
fn test_schedule_resolve_wraps_out_of_range_minutes() {
    use super::theme_schedule::ThemeSchedule;
    let schedule = ThemeSchedule::new(TimeOfDay::new(7, 0), TimeOfDay::new(18, 0));
    assert_eq!(schedule.resolve_at_minutes(24 * 60), ThemeAppearance::Dark);
    assert_eq!(
        schedule.resolve_at_minutes(u16::MAX),
        schedule.resolve_at_minutes(u16::MAX % (24 * 60))
    );
}

#[test]
fn test_rust_export_formats_alpha_and_non_finite_separator() {
    let mut theme = EditorTheme::dark();
    theme.text_on_accent_muted = Color::new(1, 2, 3, 128);
    let code = theme.to_rust_code();
    assert!(code.contains("Color::new(1, 2, 3, 128)"));
    assert!(code.contains("Color::from_hex("));

    theme.separator_size = f32::INFINITY;
    assert!(
        theme
            .to_rust_code()
            .contains("separator_size: f32::INFINITY,")
    );
    theme.separator_size = f32::NEG_INFINITY;
    assert!(
        theme
            .to_rust_code()
            .contains("separator_size: f32::NEG_INFINITY,")
    );
}

#[test]
fn test_token_aliases_resolve_and_reject_unknown() {
    use super::token_export::token_aliases;
    let theme = EditorTheme::dark();
    assert!(!token_aliases().is_empty());
    for (alias, key) in token_aliases() {
        assert_eq!(
            theme.resolve_token_alias(alias),
            theme.named_color(key),
            "alias {alias} must match field {key}"
        );
    }
    assert_eq!(
        theme.resolve_token_alias("palette.primary.main"),
        Some(theme.accent)
    );
    assert_eq!(theme.resolve_token_alias("palette.nope.nope"), None);
    assert_eq!(theme.named_color("bogus"), None);
}

#[test]
fn test_css_variables_export_covers_core_and_aliases() {
    let theme = EditorTheme::dark();
    let css = theme.to_css_variables();
    assert!(css.starts_with(":root {"));
    assert!(css.ends_with("}\n"));
    assert!(css.contains(&format!(
        "--color-accent: {};",
        theme.accent.to_hex_string()
    )));
    assert!(css.contains(&format!(
        "--palette-primary-main: {};",
        theme.accent.to_hex_string()
    )));
    assert!(css.contains("--palette-text-primary:"));
}

#[test]
fn test_style_dictionary_tokens_round_trip() {
    let theme = EditorTheme::nord();
    let tokens = theme.style_dictionary_tokens();
    assert!(!tokens.is_empty());
    let names: Vec<&str> = tokens.iter().map(|t| t.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted);

    let accent = tokens
        .iter()
        .find(|t| t.name == "color.accent")
        .expect("accent token");
    assert_eq!(accent.path, vec!["color".to_string(), "accent".to_string()]);
    assert_eq!(accent.value, theme.accent.to_hex_string());
    assert_eq!(accent.token_type, "color");

    let json = theme.to_style_dictionary_json().unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    let presets = value.get("presets").and_then(|p| p.as_array()).unwrap();
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0]["preset_id"], "nord");
    let colors = presets[0].get("tokens").and_then(|c| c.as_array()).unwrap();
    assert_eq!(colors.len(), tokens.len());
    for entry in colors {
        let name = entry.get("name").and_then(|n| n.as_str()).unwrap();
        let token = tokens.iter().find(|t| t.name == name).unwrap();
        assert_eq!(
            entry.get("value").and_then(|v| v.as_str()).unwrap(),
            token.value
        );
        assert_eq!(
            entry.get("token_type").and_then(|v| v.as_str()).unwrap(),
            token.token_type
        );
    }
    let roundtrip_tokens: Vec<super::token_export::ThemeDesignToken> =
        serde_json::from_value(presets[0]["tokens"].clone()).unwrap();
    assert_eq!(roundtrip_tokens, tokens);
}

#[test]
fn test_contrast_auto_fix_repairs_broken_theme() {
    use super::contrast_fix::{WCAG_AA_MIN_RATIO, nearest_passing_color};
    use super::misc::contrast_ratio;

    let mut broken = EditorTheme::dark();
    broken.text_primary = broken.background;
    broken.text_on_accent = broken.accent;
    assert!(broken.validate_accessibility().is_err());

    let issues = broken.accessibility_issues();
    assert!(!issues.is_empty());
    for issue in &issues {
        assert!(issue.ratio < WCAG_AA_MIN_RATIO);
        let (fg, bg) = match issue.pair {
            "text_on_accent/accent" => (broken.text_on_accent, broken.accent),
            _ => (broken.text_primary, broken.background),
        };
        assert!(contrast_ratio(issue.suggested, bg) >= WCAG_AA_MIN_RATIO);
        assert_eq!(
            broken.suggested_contrast_fix(issue.pair),
            Some(issue.suggested)
        );
        let _ = fg;
    }
    assert_eq!(broken.suggested_contrast_fix("bogus/pair"), None);
    assert!(broken.accessibility_badge().contains("issue"));

    let fixed = broken.clone().auto_fix_contrast();
    fixed.validate_accessibility().unwrap();
    assert_eq!(fixed.accessibility_badge(), "WCAG AA: pass");
    assert!(fixed.accessibility_issues().is_empty());

    let ok = EditorTheme::dark();
    assert!(ok.accessibility_issues().is_empty());
    assert_eq!(
        nearest_passing_color(ok.text_primary, ok.background),
        Some(ok.text_primary)
    );

    // Regression: when `background` is lighter than `surface` (e.g. #2c2c2c vs #181818),
    // fixing `text_primary/surface` second must NOT clobber `text_primary/background`!
    let mut split_bg = EditorTheme::dark();
    split_bg.background = Color::from_hex(0x2e2e2e);
    split_bg.surface = Color::from_hex(0x141414);
    split_bg.text_primary = Color::from_hex(0x4a4a4a);
    assert!(split_bg.validate_accessibility().is_err());
    let jointly_fixed = split_bg.auto_fix_contrast();
    jointly_fixed.validate_accessibility().unwrap();

    // Regression: non-integral lightness near 0.333 must still reach L=1.0 / L=0.0 endpoints.
    let mid_fg = Color::from_hsl(0.37, 0.25, 0.333);
    let fixed_endpoint = nearest_passing_color(mid_fg, Color::from_hex(0x2b2b2b))
        .expect("endpoint L=1.0 reachable via binary search");
    assert!(contrast_ratio(fixed_endpoint, Color::from_hex(0x2b2b2b)) >= WCAG_AA_MIN_RATIO);
}

#[test]
fn test_alpha_composited_contrast_and_wcag_appearance_midpoint() {
    // Fully transparent white over black composites to black -> 1.0:1 contrast, not 21:1.
    let transparent_white = Color::new(255, 255, 255, 0);
    let black = Color::from_hex(0x000000);
    assert!((contrast_ratio(transparent_white, black) - 1.0).abs() < 1e-5);

    // Semi-transparent white over black has intermediate contrast strictly between 1:1 and 21:1.
    let half_white = Color::new(255, 255, 255, 128);
    let half_ratio = contrast_ratio(half_white, black);
    assert!(half_ratio > 3.0 && half_ratio < 10.0);

    // Mid-light paper background (#9a9a9a, L ~ 0.32 > 0.1791 WCAG midpoint, < 0.5)
    // classifies as Light so dark text is chosen over white text.
    let mut warm_mid = EditorTheme::light();
    warm_mid.background = Color::from_hex(0x9a9a9a);
    assert_eq!(warm_mid.appearance(), ThemeAppearance::Light);

    let mut deep_dark = EditorTheme::dark();
    deep_dark.background = Color::from_hex(0x3a3a3a);
    assert_eq!(deep_dark.appearance(), ThemeAppearance::Dark);
}

#[test]
fn test_os_appearance_wiring_point() {
    use super::theme_mode_preference::ThemeModePreference;
    assert_eq!(
        ThemeAppearance::from_system_dark_flag(true),
        ThemeAppearance::Dark
    );
    assert_eq!(
        ThemeAppearance::from_system_dark_flag(false),
        ThemeAppearance::Light
    );
    assert!(ThemeModePreference::FollowSystem.follows_system());
    assert!(!ThemeModePreference::Dark.follows_system());
    assert_eq!(
        ThemeModePreference::FollowSystem.resolve_live(true, 12 * 60),
        ThemeAppearance::Dark
    );
    assert_eq!(
        ThemeModePreference::FollowSystem.resolve_live(false, 0),
        ThemeAppearance::Light
    );
    assert_eq!(
        ThemeModePreference::Light.resolve_live(true, 0),
        ThemeAppearance::Light
    );
    let scheduled = ThemeModePreference::Scheduled {
        schedule: ThemeSchedule::new(TimeOfDay::new(7, 0), TimeOfDay::new(18, 0)),
    };
    assert_eq!(
        scheduled.resolve_live(true, 12 * 60),
        ThemeAppearance::Light
    );
}

#[test]
fn test_transition_animation_gate_and_preview_progress() {
    use super::types::ThemeTransitionEasing;
    let transition = ThemeTransition::default();
    assert!(transition.is_animated(false));
    assert!(!transition.is_animated(true));
    assert!(!ThemeTransition::disabled().is_animated(false));

    assert_eq!(transition.preview_progress(0, false), 0.0);
    assert_eq!(transition.preview_progress(u16::MAX, false), 1.0);
    assert_eq!(transition.preview_progress(110, true), 1.0);

    let linear = ThemeTransition {
        duration_ms: 100,
        easing: ThemeTransitionEasing::Linear,
        cross_fade: true,
    };
    assert!((linear.preview_progress(50, false) - 0.5).abs() < 1e-6);
}

#[test]
fn test_srgb_lut_matches_exact_formula_for_all_256_values() {
    use super::misc::relative_luminance;
    for v in 0..=255_u8 {
        let s = f32::from(v) / 255.0;
        let expected = if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        };
        let actual = relative_luminance(Color::new(v, v, v, 255));
        assert!(
            (actual - expected).abs() < 1e-6,
            "LUT mismatch at {v}: actual={actual} expected={expected}"
        );
    }
}

#[test]
fn test_accessibility_badge_counts_directly_without_solver() {
    let ok = EditorTheme::dark();
    assert_eq!(ok.accessibility_issue_count(), 0);
    assert_eq!(ok.accessibility_badge_static(), "WCAG AA: pass");
    assert_eq!(ok.accessibility_badge(), "WCAG AA: pass");

    let mut one = ok.clone();
    one.text_on_accent = one.accent;
    assert_eq!(one.accessibility_issue_count(), 1);
    assert_eq!(one.accessibility_badge(), "WCAG AA: 1 issue(s)");

    let mut two = ok.clone();
    two.text_primary = two.background;
    two.surface = Color::from_hex(0xffffff);
    two.text_primary = Color::from_hex(0x000000);
    two.background = Color::from_hex(0x000000);
    two.text_on_accent = two.accent;
    assert_eq!(two.accessibility_issue_count(), 2);
    assert_eq!(two.accessibility_badge(), "WCAG AA: 2 issue(s)");

    let mut three = ok;
    three.text_primary = three.background;
    three.surface = three.background;
    three.text_on_accent = three.accent;
    assert_eq!(three.accessibility_issue_count(), 3);
    assert_eq!(three.accessibility_badge(), "WCAG AA: 3 issue(s)");
}

#[test]
fn test_style_dictionary_json_includes_alpha_hex_and_matches_tokens() {
    let mut theme = EditorTheme::dark();
    theme.accent = Color::new(0x12, 0x34, 0x56, 0x80);
    let json = theme.to_style_dictionary_json().unwrap();
    let doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    let presets = doc["presets"].as_array().unwrap();
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0]["preset_id"], "dark");
    let colors = presets[0]["tokens"].as_array().unwrap();
    let tokens = theme.style_dictionary_tokens();
    assert_eq!(colors.len(), tokens.len());
    let accent = colors
        .iter()
        .find(|entry| entry["name"] == "color.accent")
        .unwrap();
    assert_eq!(accent["value"], "#12345680");
    assert_eq!(accent["token_type"], "color");
}

#[test]
fn test_style_dictionary_json_interoperates_with_design_tools() {
    use gpui_design_tools::{
        DesignTokenFormat, diff_design_tokens, import_design_tokens, validate_design_tokens,
    };

    for &preset in BuiltInThemePreset::all() {
        let json = EditorTheme::preset(preset)
            .to_style_dictionary_json()
            .unwrap();
        let imported =
            import_design_tokens(&json, DesignTokenFormat::StyleDictionaryJson).unwrap();
        assert_eq!(imported.preset_count, 1);
        assert_eq!(imported.token_count, 20);
        assert_eq!(imported.raw["presets"][0]["preset_id"], preset.id());

        let report =
            validate_design_tokens(&json, DesignTokenFormat::StyleDictionaryJson, false).unwrap();
        assert!(
            report.passed,
            "validation failed for {}: {:?}",
            preset.id(),
            report.findings
        );
        assert_eq!(report.preset_count, 1);
        assert_eq!(report.token_count, 20);
    }

    let base = EditorTheme::dark();
    let old_json = base.to_style_dictionary_json().unwrap();
    let unchanged =
        diff_design_tokens(&old_json, &old_json, DesignTokenFormat::StyleDictionaryJson).unwrap();
    assert!(unchanged.is_empty());

    let mut modified = base;
    modified.accent = Color::from_hex(0xff5500);
    let new_json = modified.to_style_dictionary_json().unwrap();
    let diff =
        diff_design_tokens(&old_json, &new_json, DesignTokenFormat::StyleDictionaryJson).unwrap();
    assert!(diff.is_breaking());
    assert!(diff.added.is_empty());
    assert!(diff.removed.is_empty());
    assert_eq!(diff.changed.len(), 1);
    assert_eq!(diff.changed[0].id, "dark/color.accent");
    assert_eq!(diff.changed[0].new_value, "#ff5500");

    // Blank, punctuation-only, and non-ASCII names still emit a valid non-empty preset_id.
    for (raw_name, expected_id) in [
        ("", "custom-theme"),
        ("   ", "custom-theme"),
        ("!!!", "custom-theme"),
        ("🎨", "custom-theme"),
        ("My Custom Theme", "my-custom-theme"),
    ] {
        let mut custom = EditorTheme::dark();
        custom.name = raw_name.to_string();
        let json = custom.to_style_dictionary_json().unwrap();
        let imported =
            import_design_tokens(&json, DesignTokenFormat::StyleDictionaryJson).unwrap();
        assert_eq!(imported.preset_count, 1);
        assert_eq!(imported.token_count, 20);
        assert_eq!(imported.raw["presets"][0]["preset_id"], expected_id);

        let report =
            validate_design_tokens(&json, DesignTokenFormat::StyleDictionaryJson, false).unwrap();
        assert!(report.passed);
    }
}

#[test]
fn rust_identifier_escapes_rust_2024_gen_keyword() {
    use super::misc::rust_identifier;

    assert_eq!(rust_identifier("gen"), "gen_theme");
    assert_eq!(rust_identifier("Self"), "self_theme");

    let mut theme = EditorTheme::dark();
    theme.name = "gen".into();
    let code = theme.to_rust_code();
    assert!(code.contains("pub fn gen_theme() -> EditorTheme"));
}

#[test]
fn accessibility_issues_never_drops_translucent_failing_pairs() {
    use super::contrast_fix::{WCAG_AA_MIN_RATIO, nearest_passing_color};

    let mut theme = EditorTheme::dark();
    let translucent = Color::new(255, 255, 255, 16);
    assert_eq!(nearest_passing_color(translucent, theme.background), None);

    theme.text_primary = translucent;
    theme.text_on_accent = translucent;
    assert!(theme.validate_accessibility().is_err());

    let issues = theme.accessibility_issues();
    assert_eq!(issues.len(), theme.accessibility_issue_count());
    assert_eq!(issues.len(), 3);
    for issue in &issues {
        let bg = match issue.pair {
            "text_primary/background" => theme.background,
            "text_primary/surface" => theme.surface,
            "text_on_accent/accent" => theme.accent,
            other => panic!("unexpected pair {other}"),
        };
        assert!(contrast_ratio(issue.suggested, bg) >= WCAG_AA_MIN_RATIO);
    }

    let fixed = theme.auto_fix_contrast();
    fixed.validate_accessibility().unwrap();
    assert!(fixed.accessibility_issues().is_empty());
}

#[test]
fn tui_ansi_palette_uses_wcag_luminance_midpoint() {
    let mut palette = TuiThemePreset::SolarizedDark.palette();
    // Mid-light background (#9a9a9a, L ~ 0.32 >= 0.1791, < 0.5) should select
    // the light EditorTheme base to match EditorTheme::appearance().
    palette.background = Color::from_hex(0x9a9a9a);
    let converted = palette.to_editor_theme();
    assert_eq!(converted.appearance(), ThemeAppearance::Light);
    assert_eq!(converted.border, EditorTheme::light().border);
}

#[test]
fn from_json_rejects_oversized_inputs_and_unknown_nested_fields() {
    use super::misc::MAX_THEME_JSON_BYTES;

    let oversized = " ".repeat(MAX_THEME_JSON_BYTES + 1);
    assert!(EditorTheme::from_json(&oversized).is_err());
    assert!(CommunityThemeBundle::from_json(&oversized).is_err());

    let base = serde_json::to_value(EditorTheme::dark()).unwrap();
    for nested_field in [
        "plugin_colors",
        "graph_colors",
        "eq_curve_colors",
        "spectrum_colors",
        "meter_colors",
    ] {
        let mut mutated = base.clone();
        mutated[nested_field]
            .as_object_mut()
            .unwrap()
            .insert("unknown_nested".into(), serde_json::json!(true));
        let json = serde_json::to_string(&mutated).unwrap();
        assert!(
            EditorTheme::from_json(&json).is_err(),
            "nested struct {nested_field} must deny unknown fields"
        );
    }

    let bundle_base = serde_json::to_value(CommunityThemeBundle::from_theme(EditorTheme::dark()))
        .unwrap();
    let mut bad_bundle = bundle_base.clone();
    bad_bundle
        .as_object_mut()
        .unwrap()
        .insert("extra_top".into(), serde_json::json!(1));
    assert!(CommunityThemeBundle::from_json(&serde_json::to_string(&bad_bundle).unwrap()).is_err());

    let mut bad_manifest = bundle_base;
    bad_manifest["manifest"]
        .as_object_mut()
        .unwrap()
        .insert("extra_manifest".into(), serde_json::json!(1));
    assert!(
        CommunityThemeBundle::from_json(&serde_json::to_string(&bad_manifest).unwrap()).is_err()
    );

    serde_json::from_str::<TimeOfDay>(r#"{"hour": 12, "minute": 30, "extra": 1}"#).unwrap_err();
}

#[test]
fn validate_rejects_blank_name_and_non_finite_separator_size() {
    let mut blank_name = EditorTheme::dark();
    blank_name.name = "   ".into();
    assert!(blank_name.validate().is_err());

    let mut nan_sep = EditorTheme::dark();
    nan_sep.separator_size = f32::NAN;
    assert!(nan_sep.validate().is_err());

    let mut inf_sep = EditorTheme::dark();
    inf_sep.separator_size = f32::INFINITY;
    assert!(inf_sep.validate().is_err());

    let mut neg_inf_sep = EditorTheme::dark();
    neg_inf_sep.separator_size = f32::NEG_INFINITY;
    assert!(neg_inf_sep.validate().is_err());
}
