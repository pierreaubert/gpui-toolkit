use super::community_theme_manifest::CommunityThemeManifest;
use super::editor_theme::EditorTheme;
use super::misc::MAX_THEME_JSON_BYTES;
use serde::{Deserialize, Serialize};

/// Shareable JSON theme bundle used by theme galleries and local imports.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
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
        if json.len() > MAX_THEME_JSON_BYTES {
            return Err(serde::de::Error::custom(format!(
                "community theme bundle JSON exceeds maximum allowed size of {MAX_THEME_JSON_BYTES} bytes ({} bytes)",
                json.len()
            )));
        }
        let bundle: Self = serde_json::from_str(json)?;
        bundle.validate().map_err(serde::de::Error::custom)?;
        Ok(bundle)
    }

    pub fn validate(&self) -> Result<(), String> {
        self.manifest.validate()?;
        self.theme.validate()
    }
}
