//! Multi-line virtualized [`TextEditor`] and [`CodeEditor`] components.
//!
//! Architecture overview:
//! - [`rope`]: Pure-Rust `Arc`-shared B-tree [`TextRope`] with $O(\log N)$ byte/point/UTF-16/char conversions.
//! - [`selection`]: Multi-cursor & rectangular column [`SelectionSet`] with grapheme, subword, and bidi navigation.
//! - [`history`]: Coalesced delta-based [`History`] (`400 ms` typing coalescing).
//! - [`wrap`] & [`fold`]: Fenwick-tree [`WrapMap`] and brace/indentation [`FoldMap`].
//! - [`diagnostics`], [`completion`], & [`find`]: Inline squiggles, completion popup, and regex Find/Replace.
//! - [`state`]: Retained [`TextEditorState`] (`Entity<TextEditorState>`) + [`gpui::EntityInputHandler`].
//! - [`element`]: Virtualized 3-phase [`TextEditorSurface`], [`TextEditor`], and [`CodeEditor`].

pub mod completion;
pub mod diagnostics;
pub mod element;
pub mod find;
pub mod fold;
pub mod history;
pub mod rope;
pub mod selection;
pub mod state;
pub mod wrap;

pub use completion::{CompletionItem, CompletionPopupState, CompletionProvider};
pub use diagnostics::{DiagnosticSeverity, EditorDiagnostic};
pub use element::{CodeEditor, TextEditor, TextEditorSurface};
pub use find::FindReplaceState;
pub use fold::FoldMap;
pub use history::{
    DEFAULT_MAX_HISTORY_DEPTH, EditDelta, EditKind, History, TYPING_COALESCE_WINDOW, Transaction,
};
pub use rope::{MAX_LEAF_BYTES, MIN_LEAF_BYTES, RopeChunks, TextPoint, TextRope, TextSummary};
pub use selection::{
    EditorSelection, SelectionSet, line_bidi_levels, line_end_offset, next_grapheme_boundary,
    next_subword_boundary, next_word_boundary, prev_grapheme_boundary, prev_subword_boundary,
    prev_word_boundary, select_line_at, select_word_at, smart_home_offset,
    snap_to_grapheme_boundary, visual_move_left, visual_move_right,
};
pub use state::{EditorMode, MoveGranularity, TabPolicy, TextEditorEvent, TextEditorState};
pub use wrap::{CellTextMeasure, WrapMap, WrapMode, compute_line_wrap_offsets};

use crate::ComponentTheme;
use gpui::{Rgba, SharedString};

/// Theme tokens for [`TextEditor`] and [`CodeEditor`].
#[derive(Debug, Clone, ComponentTheme)]
pub struct TextEditorTheme {
    /// Editor surface background.
    #[theme(default = 0x1e1e1eff, from = background)]
    pub background: Rgba,
    /// Gutter background.
    #[theme(default = 0x181818ff, from = surface)]
    pub gutter_background: Rgba,
    /// Border color around the editor frame.
    #[theme(default = 0x3c3c3cff, from = border)]
    pub border: Rgba,
    /// Focused border / ring color.
    #[theme(default = 0x007accff, from = focus_ring)]
    pub border_focus: Rgba,
    /// Default text color.
    #[theme(default = 0xd4d4d4ff, from = text_primary)]
    pub text: Rgba,
    /// Placeholder text color when buffer is empty.
    #[theme(default = 0x6b7280ff, from = text_muted)]
    pub placeholder: Rgba,
    /// Gutter line number color.
    #[theme(default = 0x858585ff, from = text_muted)]
    pub line_number: Rgba,
    /// Active line number color in gutter.
    #[theme(default = 0xc6c6c6ff, from = text_primary)]
    pub active_line_number: Rgba,
    /// Subtle active-line row highlight.
    #[theme(default = 0x2a2d2e66, from = surface_hover)]
    pub active_line_bg: Rgba,
    /// Primary and multi-cursor selection highlight background.
    #[theme(default = 0x264f78aa, from = accent_muted)]
    pub selection_bg: Rgba,
    /// Primary/secondary caret color.
    #[theme(default = 0xaeafadff, from = accent)]
    pub caret: Rgba,
    /// Find-match highlight background.
    #[theme(default = 0x515c6a88, from = badge_warning_bg)]
    pub search_match_bg: Rgba,
    /// Error diagnostic squiggle and gutter dot color.
    #[theme(default = 0xf14c4cff, from = error)]
    pub diagnostic_error: Rgba,
    /// Warning diagnostic squiggle and gutter dot color.
    #[theme(default = 0xcca700ff, from = warning)]
    pub diagnostic_warning: Rgba,
    /// Info/hint diagnostic squiggle and gutter dot color.
    #[theme(default = 0x3794ffff, from = info)]
    pub diagnostic_info: Rgba,
    /// Monospace font family for code mode.
    #[theme(
        default_expr = "crate::theme::default_mono_font_family()",
        from_expr = "theme.font_family_mono.clone()"
    )]
    pub font_family_mono: SharedString,
    /// Proportional font family for prose mode.
    #[theme(
        default_expr = "gpui::SharedString::from(\".SystemUIFont\")",
        from_expr = "theme.font_family.clone()"
    )]
    pub font_family_prose: SharedString,
}

#[cfg(test)]
mod tests;

