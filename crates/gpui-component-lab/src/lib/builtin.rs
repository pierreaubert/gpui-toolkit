use super::consts::BUILTIN_RENDERER_STORY_IDS;
use super::consts::ui_kit_showcase_story_id;
use super::register::register_audio_kit_stories;
use super::register::register_px_stories;
use super::register::register_ui_kit_stories;
use super::story_registry::StoryRegistry;
use super::story_renderer::StoryRenderer;
use super::story_renderer_kind::StoryRendererKind;
use super::story_renderer_registry::StoryRendererRegistry;
use anyhow::Result;
use std::sync::{Arc, OnceLock};

static BUILTIN_STORY_REGISTRY: OnceLock<Arc<StoryRegistry>> = OnceLock::new();

fn build_builtin_story_registry() -> Result<StoryRegistry> {
    let mut registry = StoryRegistry::new();
    register_ui_kit_stories(&mut registry)?;
    register_px_stories(&mut registry)?;
    register_audio_kit_stories(&mut registry)?;
    Ok(registry)
}

fn builtin_story_registry_slot() -> &'static Arc<StoryRegistry> {
    BUILTIN_STORY_REGISTRY.get_or_init(|| {
        Arc::new(
            build_builtin_story_registry()
                .expect("built-in component story registry must register cleanly"),
        )
    })
}

pub(super) fn builtin_renderer_kind(story_id: &str) -> StoryRendererKind {
    if story_id.starts_with("px.") {
        StoryRendererKind::Chart
    } else if story_id.starts_with("audio-kit.") {
        StoryRendererKind::Audio
    } else if ui_kit_showcase_story_id(story_id) {
        StoryRendererKind::Showcase
    } else {
        StoryRendererKind::Component
    }
}

pub fn builtin_story_renderer(story_id: &str) -> Option<StoryRenderer> {
    StoryRenderer::for_builtin(story_id)
}

pub fn builtin_story_renderers() -> Result<StoryRendererRegistry> {
    let mut registry = StoryRendererRegistry::new();
    for story_id in BUILTIN_RENDERER_STORY_IDS {
        if let Some(renderer) = builtin_story_renderer(story_id) {
            registry.register(renderer)?;
        }
    }
    Ok(registry)
}

pub fn builtin_story_has_renderer(story_id: &str) -> bool {
    builtin_story_renderer(story_id).is_some()
}

/// Return a zero-clone reference to the lazily cached default lab registry.
pub fn shared_builtin_story_registry() -> &'static StoryRegistry {
    builtin_story_registry_slot().as_ref()
}

/// Return a shared [`Arc`] handle to the lazily cached default lab registry
/// without cloning its stories or presets.
pub fn shared_builtin_story_registry_arc() -> Arc<StoryRegistry> {
    Arc::clone(builtin_story_registry_slot())
}

/// Build the default lab registry.
///
/// Prefer [`shared_builtin_story_registry`] or
/// [`shared_builtin_story_registry_arc`] when an owned mutable copy is not
/// required.
pub fn builtin_story_registry() -> Result<StoryRegistry> {
    Ok(shared_builtin_story_registry().clone())
}
