use super::builtin::builtin_story_renderer;
use super::motion_preset::MotionPreset;
use super::rendered_preview_conformance::RenderedPreviewConformance;
use super::story_metadata_item::StoryMetadataItem;
use super::theme_preset::ThemePreset;
use super::viewport_preset::ViewportPreset;
use std::sync::OnceLock;

pub(super) fn default_true() -> bool {
    true
}

pub(super) fn default_preview_min_width() -> f32 {
    RenderedPreviewConformance::default().min_width
}

pub(super) fn default_preview_min_height() -> f32 {
    RenderedPreviewConformance::default().min_height
}

pub(super) fn default_story_metadata(story_id: &str, crate_name: &str) -> Vec<StoryMetadataItem> {
    let renderer = builtin_story_renderer(story_id)
        .map_or_else(|| "Metadata-only".into(), |renderer| renderer.label);
    vec![
        StoryMetadataItem::new("crate", "Crate", crate_name),
        StoryMetadataItem::new("story", "Story", story_id),
        StoryMetadataItem::new("renderer", "Renderer", renderer),
    ]
}

pub fn default_viewports() -> Vec<ViewportPreset> {
    static VIEWPORTS: OnceLock<Vec<ViewportPreset>> = OnceLock::new();
    VIEWPORTS
        .get_or_init(|| {
            vec![
                ViewportPreset::new("mobile", "Mobile", 390.0, 844.0),
                ViewportPreset::new("tablet", "Tablet", 834.0, 1112.0),
                ViewportPreset::new("desktop", "Desktop", 1280.0, 800.0),
                ViewportPreset::new("wide", "Wide", 1728.0, 1117.0),
            ]
        })
        .clone()
}

pub fn default_theme_presets() -> Vec<ThemePreset> {
    static THEMES: OnceLock<Vec<ThemePreset>> = OnceLock::new();
    THEMES
        .get_or_init(|| {
            vec![
                ThemePreset::new("neutral", "Neutral", "neutral", false),
                ThemePreset::new("macos", "macOS", "macos", false),
                ThemePreset::new("apple-hig", "Apple HIG", "apple_hig", false),
                ThemePreset::new("material3", "Material 3", "material3", false),
                ThemePreset::new("fluent", "Fluent", "fluent", false),
                ThemePreset::new("adwaita", "Adwaita", "adwaita", false),
                ThemePreset::new("breeze", "Breeze", "breeze", false),
                ThemePreset::new("carbon", "Carbon", "carbon", false),
                ThemePreset::new("reduced-motion", "Reduced Motion", "neutral", true),
            ]
        })
        .clone()
}

pub fn default_motion_presets() -> Vec<MotionPreset> {
    static MOTIONS: OnceLock<Vec<MotionPreset>> = OnceLock::new();
    MOTIONS
        .get_or_init(|| {
            vec![
                MotionPreset::new("system", "System", false),
                MotionPreset::new("reduced", "Reduced", true),
            ]
        })
        .clone()
}
