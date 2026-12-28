//! GPUI Themes - Theme editor and management for GPUI applications
//!
//! This crate provides:
//! - Serializable theme types with JSON and Rust code export
//! - A color picker component for editing colors (re-exported from gpui-ui-kit)
//! - A component showcase for previewing theme changes
//! - A theme editor application

#![forbid(unsafe_code)]

#[cfg(feature = "ui")]
mod editor;
#[cfg(feature = "ui")]
mod showcase;
mod theme;

// Re-export ColorPickerView from gpui-ui-kit
#[cfg(feature = "ui")]
pub use gpui_ui_kit::{ColorPickerMode, ColorPickerView};

#[cfg(feature = "ui")]
pub use editor::{EditorTab, ExportFormat, ThemeEditor};
#[cfg(feature = "ui")]
pub use showcase::ComponentShowcase;
pub use theme::{
    AccentPalette, AccentSource, AccessibilityPalette, BuiltInThemePreset,
    COMMUNITY_THEME_SCHEMA_VERSION, Color, ColorGroup, CommunityThemeBundle,
    CommunityThemeManifest, ContrastIssue, EQCurveColors, EditorTheme, GraphColors,
    MAX_THEME_JSON_BYTES, MeterColors, PluginColors, SpectrumColors, ThemeAppearance,
    ThemeDesignToken, ThemeGallery, ThemeGalleryEntry, ThemeModePreference, ThemeSchedule,
    ThemeTransition, ThemeTransitionEasing, TimeOfDay, TuiAnsiPalette, TuiThemePreset,
    WCAG_AA_MIN_RATIO, nearest_passing_color, token_aliases,
};
