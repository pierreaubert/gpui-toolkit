use super::component_story::ComponentStory;
use super::types::StoryPropValue;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Read as _;
use std::path::Path;

/// Maximum size in bytes accepted when loading a `*.story.json` document (4 MiB).
pub const MAX_STORY_JSON_BYTES: u64 = 4 * 1024 * 1024;

/// Persisted designer/story state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoryDocument {
    pub story: ComponentStory,
    #[serde(default)]
    pub layout: Value,
}

impl StoryDocument {
    pub fn new(story: ComponentStory) -> Self {
        Self {
            story,
            layout: Value::Object(Default::default()),
        }
    }

    pub fn set_prop_value(&mut self, name: &str, value: StoryPropValue) -> Result<()> {
        let Some(prop) = self.story.props.iter_mut().find(|prop| prop.name == name) else {
            bail!("story '{}' has no prop '{name}'", self.story.id);
        };
        prop.value = value;
        Ok(())
    }

    pub fn save_story_json(&self, path: &Path) -> Result<()> {
        let json = serde_json::to_string_pretty(self).context("serialize story document")?;
        std::fs::write(path, json).with_context(|| format!("write {}", path.display()))
    }

    pub fn load_story_json(path: &Path) -> Result<Self> {
        let file =
            std::fs::File::open(path).with_context(|| format!("read {}", path.display()))?;
        if let Ok(meta) = file.metadata()
            && meta.len() > MAX_STORY_JSON_BYTES
        {
            bail!(
                "story document {} exceeds maximum size of {MAX_STORY_JSON_BYTES} bytes ({} bytes)",
                path.display(),
                meta.len()
            );
        }
        let mut bytes = Vec::new();
        file.take(MAX_STORY_JSON_BYTES + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("read {}", path.display()))?;
        if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_STORY_JSON_BYTES {
            bail!(
                "story document {} exceeds maximum size of {MAX_STORY_JSON_BYTES} bytes",
                path.display()
            );
        }
        let input = String::from_utf8(bytes)
            .with_context(|| format!("read {} as UTF-8", path.display()))?;
        serde_json::from_str(&input).with_context(|| format!("parse {}", path.display()))
    }
}

/// Load all story documents from a directory.
pub fn load_story_documents(dir: &Path) -> Result<Vec<StoryDocument>> {
    let mut docs = Vec::new();
    if !dir.exists() {
        return Ok(docs);
    }
    for entry in std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_some_and(|ext| ext == "json")
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(".story.json"))
        {
            docs.push(StoryDocument::load_story_json(&path)?);
        }
    }
    Ok(docs)
}

#[cfg(test)]
mod tests {
    use super::{MAX_STORY_JSON_BYTES, StoryDocument};
    use crate::ComponentStory;

    #[test]
    fn load_story_json_rejects_oversized_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("huge.story.json");
        let oversized = vec![b' '; usize::try_from(MAX_STORY_JSON_BYTES).unwrap() + 1];
        std::fs::write(&path, oversized).unwrap();

        let err = StoryDocument::load_story_json(&path).unwrap_err();
        assert!(
            err.to_string().contains("exceeds maximum size"),
            "unexpected error: {err:#}"
        );
    }

    #[test]
    fn load_story_json_round_trips_valid_document() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("button.story.json");
        let doc = StoryDocument::new(ComponentStory::new(
            "ui-kit.button",
            "gpui-ui-kit",
            "Button",
            "Primary button",
        ));
        doc.save_story_json(&path).unwrap();
        let loaded = StoryDocument::load_story_json(&path).unwrap();
        assert_eq!(loaded, doc);
    }
}
