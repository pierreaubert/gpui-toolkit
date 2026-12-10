use super::community_theme_manifest::CommunityThemeManifest;
use super::editor_theme::EditorTheme;
use serde::{Deserialize, Serialize};

/// Shareable JSON theme bundle used by theme galleries and local imports.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommunityThemeBundle {
    pub manifest: CommunityThemeManifest,
    pub theme: EditorTheme,
}

impl CommunityThemeBundle {
    pub fn new(manifest: CommunityThemeManifest, theme: EditorTheme) -> Self {
        Self { manifest, theme }
    }

    pub fn from_theme(theme: EditorTheme) -> Self {
        Self {
            manifest: CommunityThemeManifest::for_theme(&theme),
            theme,
        }
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(json: &str) -> Result<Self, serde_json::Error> {
        let bundle: Self = serde_json::from_str(json)?;
        bundle.validate().map_err(serde::de::Error::custom)?;
        Ok(bundle)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.manifest.validate()?;
        self.theme.validate()
    }
}
