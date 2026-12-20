use super::design_system::all_design_presets_ref;
use super::types::DesignTokenPresetExport;
use serde::Serialize;

/// Stable token export for all built-in presets.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct DesignTokenExport {
    pub presets: Vec<DesignTokenPresetExport>,
}

impl DesignTokenExport {
    pub fn for_all_presets() -> Self {
        Self {
            presets: all_design_presets_ref()
                .iter()
                .map(|(preset_id, system)| DesignTokenPresetExport {
                    preset_id,
                    tokens: system.build_style_dictionary_tokens(),
                })
                .collect(),
        }
    }
}
