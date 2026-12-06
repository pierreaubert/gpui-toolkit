//! Autocomplete item model and provider callback (`CompletionItem`, `CompletionProvider`).

use super::rope::TextRope;
use gpui::SharedString;
use std::sync::Arc;

/// One suggestion entry displayed in the editor's completion popup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    /// Primary label rendered in the popup list.
    pub label: SharedString,
    /// Optional right-aligned type signature or documentation summary.
    pub detail: Option<SharedString>,
    /// Text inserted in place of the current identifier prefix on accept.
    pub insert_text: SharedString,
}

impl CompletionItem {
    /// Construct a [`CompletionItem`] whose `insert_text` equals `label`.
    pub fn simple(label: impl Into<SharedString>) -> Self {
        let label = label.into();
        Self {
            insert_text: label.clone(),
            label,
            detail: None,
        }
    }

    /// Construct a [`CompletionItem`] with explicit `label`, `detail`, and `insert_text`.
    pub fn new(
        label: impl Into<SharedString>,
        detail: Option<SharedString>,
        insert_text: impl Into<SharedString>,
    ) -> Self {
        Self {
            label: label.into(),
            detail,
            insert_text: insert_text.into(),
        }
    }
}

/// Synchronous completion callback invoked with `(rope, cursor_byte_offset)`.
pub type CompletionProvider =
    Arc<dyn Fn(&TextRope, usize) -> Vec<CompletionItem> + Send + Sync>;

/// Active completion popup state owned by [`super::TextEditorState`].
#[derive(Debug, Clone, Default)]
pub struct CompletionPopupState {
    /// Whether the completion menu is currently open.
    pub is_open: bool,
    /// Candidate items returned by the provider.
    pub items: Vec<CompletionItem>,
    /// Currently highlighted item index (`0..items.len()`).
    pub selected_index: usize,
    /// Start byte of the identifier prefix being completed.
    pub trigger_offset: usize,
}

impl CompletionPopupState {
    /// Close and clear candidate items.
    pub fn close(&mut self) {
        self.is_open = false;
        self.items.clear();
        self.selected_index = 0;
    }

    /// Move selection up by 1 item (wrapping).
    pub fn select_prev(&mut self) {
        if !self.items.is_empty() {
            self.selected_index = (self.selected_index + self.items.len() - 1) % self.items.len();
        }
    }

    /// Move selection down by 1 item (wrapping).
    pub fn select_next(&mut self) {
        if !self.items.is_empty() {
            self.selected_index = (self.selected_index + 1) % self.items.len();
        }
    }

    /// Currently highlighted [`CompletionItem`], if open and non-empty.
    pub fn active_item(&self) -> Option<&CompletionItem> {
        self.is_open
            .then(|| self.items.get(self.selected_index))
            .flatten()
    }
}
