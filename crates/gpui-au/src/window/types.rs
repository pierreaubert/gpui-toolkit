use gpui::{AtlasKey, AtlasTile};
use objc::runtime::Object;
use std::collections::HashMap;

/// Thread-local storage for the `NSView` pointer + dimensions,
/// set by `gpui_au_create` before calling `app.run()` so that
/// `AuWindow::new()` can read it during `open_window()`.
pub struct PendingViewInfo {
    pub ns_view: *mut Object,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
}

pub(super) struct FallbackAtlasEntry {
    pub(super) key: AtlasKey,
    pub(super) tile: AtlasTile,
    pub(super) prev: u32,
    pub(super) next: u32,
}

pub(super) struct FallbackAtlasState {
    pub(super) next_id: u32,
    pub(super) index: HashMap<AtlasKey, u32>,
    pub(super) entries: Vec<Option<FallbackAtlasEntry>>,
    pub(super) free: Vec<u32>,
    pub(super) head: u32,
    pub(super) tail: u32,
}

impl FallbackAtlasState {
    pub(super) const NONE: u32 = u32::MAX;
    pub(super) const MAX_TILES: usize = 4096;

    pub(super) fn new() -> Self {
        Self {
            next_id: 1,
            index: HashMap::new(),
            entries: Vec::new(),
            free: Vec::new(),
            head: Self::NONE,
            tail: Self::NONE,
        }
    }
}
