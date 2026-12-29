#[cfg(feature = "gpui")]
use super::design_ext::DesignExt;
#[cfg(feature = "gpui")]
use super::design_language::DesignLanguage;
#[cfg(feature = "gpui")]
use super::design_system::DesignSystem;

#[cfg(feature = "gpui")]
pub struct DesignSystemState {
    pub system: std::sync::Arc<DesignSystem>,
}

#[cfg(feature = "gpui")]
impl gpui::Global for DesignSystemState {}

#[cfg(feature = "gpui")]
impl DesignSystemState {
    pub fn new() -> Self {
        Self {
            system: DesignSystem::shared_platform_default(),
        }
    }

    pub fn with_language(language: DesignLanguage) -> Self {
        Self {
            system: DesignSystem::shared_for_language(language),
        }
    }

    pub fn with_system(system: DesignSystem) -> Self {
        Self {
            system: std::sync::Arc::new(system),
        }
    }
}

#[cfg(feature = "gpui")]
impl Default for DesignSystemState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "gpui")]
impl DesignExt for gpui::App {
    fn design(&self) -> std::sync::Arc<DesignSystem> {
        self.try_global::<DesignSystemState>()
            .map_or_else(DesignSystem::shared_platform_default, |s| {
                std::sync::Arc::clone(&s.system)
            })
    }
}
