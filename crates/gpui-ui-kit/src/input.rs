//! Input component
//!
//! Text input field with optional label, placeholder, and validation.
//!
//! Features:
//! - Full keyboard text editing support (self-contained)
//! - Click to focus and start editing
//! - Enter to confirm, Escape to cancel
//! - Cursor navigation and text selection
//! - Mouse drag to select text, double-click to select all
//! - Clipboard support: Cmd+C (copy), Cmd+X (cut), Cmd+V (paste), Cmd+A (select all)
//! - Emacs-style keybindings (Ctrl+A/E/K/U/W/H/D/F/B)
//! - Disabled and readonly states
//!
//! # Simple Usage
//!
//! The Input component handles all focus and keyboard events internally.
//! Just provide callbacks for changes:
//!
//! ```ignore
//! Input::new("my-input")
//!     .value(current_value)
//!     .placeholder("Enter text...")
//!     .on_change(|new_value, _window, _cx| {
//!         println!("Value changed to: {}", new_value);
//!     })
//!     .on_text_change(|text, _window, _cx| {
//!         // Called on every keystroke (optional, for live updates)
//!         println!("Current text: {}", text);
//!     })
//! ```
//!
//! # Thread-Local State Pattern
//!
//! This component uses `thread_local!` storage to persist focus handles and
//! edit state across renders. This is necessary because GPUI's `RenderOnce`
//! components are recreated on each render, but we need state to persist:
//!
//! - **Focus handles**: Must be the same instance across renders or focus is lost
//! - **Edit state**: Cursor position, text, and selection must persist during editing
//!
//! ## Memory Considerations
//!
//! The thread-local `HashMap` entries grow as new element IDs are used and are
//! never automatically cleaned up. For most applications this is fine because:
//! - Element IDs are typically static or part of a bounded set
//! - The stored data is small (`FocusHandle`, `EditState`)
//!
//! If you have dynamic element IDs (e.g., from a virtualized list), consider:
//! 1. Using a stable ID scheme that reuses IDs
//! 2. Calling `cleanup_input_state(id)` when components are removed
//!
//! ## Cleanup Function
//!
//! To manually clean up state for a removed element:
//! ```rust,ignore
//! cleanup_input_state(&element_id);
//! ```

use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::theme::ThemeExt;
use gpui::prelude::{
    FluentBuilder, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled,
};
use gpui::{
    AnyElement, App, AppContext, Bounds, ClipboardItem, Context, DispatchPhase, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, FontWeight, GlobalElementId,
    InspectorElementId, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Render, Rgba, ShapedLine, SharedString, Subscription, UTF16Selection,
    WeakEntity, Window, WindowId, div, px,
};
use gpui_design::DesignSystem;
use rustc_hash::FxHashMap;
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    static FOCUS_HANDLES: RefCell<FxHashMap<ElementId, FocusHandle>> = RefCell::new(FxHashMap::default());
}
thread_local! {
    static EDIT_STATES: RefCell<FxHashMap<ElementId, Rc<RefCell<EditState>>>> = RefCell::new(FxHashMap::default());
}
thread_local! {
    static TEXT_ORIGINS: RefCell<FxHashMap<ElementId, f32>> = RefCell::new(FxHashMap::default());
}
thread_local! {
    static FOCUS_SUBS: RefCell<FxHashMap<ElementId, (WindowId, Subscription)>> = RefCell::new(FxHashMap::default());
}
thread_local! {
    // Cached render entities so repeated renders reuse the same GPUI entity.
    // Stored as weak references so the entities can be dropped when no longer
    // referenced by the element tree, avoiding leaked-handle panics in tests.
    static INPUT_ENTITIES: RefCell<FxHashMap<ElementId, WeakEntity<InputEntity>>> =
        RefCell::new(FxHashMap::default());
}

mod cleanup;
#[cfg(not(feature = "bench"))]
mod edit_state;
#[cfg(feature = "bench")]
pub mod edit_state;
mod input_size;
mod misc;
mod types;

pub use cleanup::{cleanup_input_state, cleanup_stale_input_states};
use edit_state::EditState;
pub use input_size::InputSize;
use misc::{MAX_THREAD_LOCAL_INPUT_STATES, keystroke_to_char, trim_input_storage_if_needed};
pub use misc::{clear_all_input_states, input_state_count, is_input_editing};
pub use types::{InputTheme, InputVariant};

/// The current native text selection, expressed in Unicode scalar indices.
///
/// Callers receive only positions, never the selected text. This makes the
/// callback safe to use with password inputs and protocol traces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputSelection {
    pub start: usize,
    pub end: usize,
    pub reversed: bool,
}

/// Schema-style validator for [`Input`]: maps a value to an error message.
///
/// `None` means the value is valid. Validators are synchronous; report async
/// validation progress with an explicit [`Input::error`] message instead.
pub type InputValidator = Rc<dyn Fn(&str) -> Option<SharedString> + 'static>;

/// A text input component with full keyboard editing support
///
/// The Input handles all focus and keyboard events internally.
/// Parent components only need to provide callbacks for value changes.
#[derive(gpui::IntoElement)]
pub struct Input {
    multiline: bool,
    id: ElementId,
    value: SharedString,
    placeholder: Option<SharedString>,
    label: Option<SharedString>,
    size: InputSize,
    horizontal_padding: Option<gpui::Rems>,
    variant: InputVariant,
    disabled: bool,
    readonly: bool,
    password: bool,
    select_all_on_ctrl: bool,
    error: Option<SharedString>,
    /// Schema-style validator: maps a value to an error message (`None` = valid).
    validator: Option<InputValidator>,
    icon_left: Option<SharedString>,
    icon_right: Option<SharedString>,
    bg_color: Option<Rgba>,
    text_color: Option<Rgba>,
    border_color: Option<Rgba>,
    placeholder_color: Option<Rgba>,
    design: Option<Arc<DesignSystem>>,
    /// Called when an edit commits a changed value (Enter or focus loss;
    /// multiline inputs only commit on Enter)
    on_change: Option<Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>>,
    /// Called only when Enter submits the current value
    on_submit: Option<Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>>,
    /// Called when editing starts (click on input)
    on_edit_start: Option<Rc<dyn Fn(&mut Window, &mut App) + 'static>>,
    /// Called when editing ends (Enter = Some(value), Escape = None)
    on_edit_end: Option<Rc<dyn Fn(Option<String>, &mut Window, &mut App) + 'static>>,
    /// Called on every text change during editing (for live updates)
    on_text_change: Option<Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>>,
    /// Called when the cursor or selected range changes. The callback exposes
    /// positions only, never the selected value.
    on_selection_change: Option<Rc<dyn Fn(InputSelection, &mut Window, &mut App) + 'static>>,
    /// Focus handle for this input
    focus_handle: Option<FocusHandle>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = f.debug_struct("Input");
        debug
            .field("id", &self.id)
            .field("placeholder", &self.placeholder)
            .field("label", &self.label)
            .field("size", &self.size)
            .field("variant", &self.variant)
            .field("disabled", &self.disabled)
            .field("readonly", &self.readonly)
            .field("password", &self.password);
        if self.password {
            debug
                .field("value", &"<redacted>")
                .field("value_char_count", &self.value.chars().count());
        } else {
            debug.field("value", &self.value);
        }
        debug.finish_non_exhaustive()
    }
}

impl Input {
    /// Create a new input
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            multiline: false,
            id: id.into(),
            value: "".into(),
            placeholder: None,
            label: None,
            size: InputSize::default(),
            horizontal_padding: None,
            variant: InputVariant::default(),
            disabled: false,
            readonly: false,
            password: false,
            select_all_on_ctrl: false,
            error: None,
            validator: None,
            icon_left: None,
            icon_right: None,
            bg_color: None,
            text_color: None,
            border_color: None,
            placeholder_color: None,
            design: None,
            on_change: None,
            on_submit: None,
            on_edit_start: None,
            on_edit_end: None,
            on_text_change: None,
            on_selection_change: None,
            focus_handle: None,
            aria_label: None,
            aria_role: None,
        }
    }

    /// Enables wrapping multiline composition with Enter submit and Shift-Enter newline.
    ///
    /// In this mode `on_change` runs only on Enter, never on focus loss.
    pub fn multiline(mut self, enabled: bool) -> Self {
        self.multiline = enabled;
        self
    }

    /// Use Control+A to select all text.
    ///
    /// Disabled by default to preserve Emacs line navigation. Browser apps
    /// can enable this for Windows and Linux while keeping macOS bindings.
    pub fn select_all_on_ctrl(mut self, enabled: bool) -> Self {
        self.select_all_on_ctrl = enabled;
        self
    }

    /// Set the focus handle (optional - one is created internally if not provided)
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Set the input value
    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = value.into();
        self
    }

    /// Set placeholder text
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Set label text
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Set input size
    pub fn size(mut self, size: InputSize) -> Self {
        self.size = size;
        self
    }

    /// Override horizontal padding for compact embedded editors.
    pub fn horizontal_padding(mut self, padding: gpui::Rems) -> Self {
        self.horizontal_padding = Some(padding);
        self
    }

    /// Set input variant
    pub fn variant(mut self, variant: InputVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set disabled state
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set readonly state
    pub fn readonly(mut self, readonly: bool) -> Self {
        self.readonly = readonly;
        self
    }

    /// Mask the rendered value while preserving normal text editing and change
    /// callbacks. The native accessibility value is masked as well.
    pub fn password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    /// Set error message
    pub fn error(mut self, error: impl Into<SharedString>) -> Self {
        self.error = Some(error.into());
        self
    }

    /// Set a schema-style validator run against the value on every render.
    ///
    /// The validator maps the current value to an error message (`None` means
    /// valid). An explicit [`Self::error`] message takes precedence over the
    /// validator output. Async validation is out of scope: return a pending
    /// message synchronously while the async check runs elsewhere.
    ///
    /// # Example
    ///
    /// ```ignore
    /// Input::new("email")
    ///     .validator(|value| {
    ///         if value.contains('@') {
    ///             None
    ///         } else {
    ///             Some("Enter a valid email address".into())
    ///         }
    ///     })
    /// ```
    pub fn validator(mut self, validator: impl Fn(&str) -> Option<SharedString> + 'static) -> Self {
        self.validator = Some(Rc::new(validator));
        self
    }

    /// Run the validator against `value`, returning the error message if invalid.
    ///
    /// Returns `None` when no validator is set or the value passes. Use
    /// [`Self::effective_error`] to include an explicit [`Self::error`] message.
    pub fn validate(&self, value: &str) -> Option<SharedString> {
        self.validator
            .as_ref()
            .and_then(|validator| validator(value))
    }

    /// Explicit [`Self::error`] message if set, otherwise the validator output
    /// for the current value.
    pub fn effective_error(&self) -> Option<SharedString> {
        self.error
            .clone()
            .or_else(|| self.validate(self.value.as_ref()))
    }

    /// Set left icon
    pub fn icon_left(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon_left = Some(icon.into());
        self
    }

    /// Set right icon
    pub fn icon_right(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon_right = Some(icon.into());
        self
    }

    /// Set background color
    pub fn bg_color(mut self, color: impl Into<Rgba>) -> Self {
        self.bg_color = Some(color.into());
        self
    }

    /// Set text color
    pub fn text_color(mut self, color: impl Into<Rgba>) -> Self {
        self.text_color = Some(color.into());
        self
    }

    /// Set border color
    pub fn border_color(mut self, color: impl Into<Rgba>) -> Self {
        self.border_color = Some(color.into());
        self
    }

    /// Set placeholder color
    pub fn placeholder_color(mut self, color: impl Into<Rgba>) -> Self {
        self.placeholder_color = Some(color.into());
        self
    }

    /// Set change handler, called when an edit commits a changed value
    /// (Enter or focus loss; multiline inputs only commit on Enter).
    pub fn on_change(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Set submit handler, called only when Enter submits the current value.
    /// Unlike [`Input::on_change`], it also fires when the value is unchanged.
    pub fn on_submit(mut self, handler: impl Fn(&str, &mut Window, &mut App) + 'static) -> Self {
        self.on_submit = Some(Rc::new(handler));
        self
    }

    /// Set edit start handler (called when user clicks on input to edit)
    pub fn on_edit_start(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_edit_start = Some(Rc::new(handler));
        self
    }

    /// Set edit end handler (called when user confirms or cancels edit)
    /// The `Option<String>` is `Some(value)` if confirmed, `None` if cancelled
    pub fn on_edit_end(
        mut self,
        handler: impl Fn(Option<String>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_edit_end = Some(Rc::new(handler));
        self
    }

    /// Set text change handler (called on every keystroke during editing)
    pub fn on_text_change(
        mut self,
        handler: impl Fn(&str, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_text_change = Some(Rc::new(handler));
        self
    }

    /// Set a selection-change handler. Positions use Unicode scalar indices
    /// and are suitable for serializing into application events.
    pub fn on_selection_change(
        mut self,
        handler: impl Fn(InputSelection, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_selection_change = Some(Rc::new(handler));
        self
    }

    /// Override the design system used for control height and spacing tokens.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set an explicit ARIA label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Textbox)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }
}

impl InputEntity {
    fn display_text_color(
        showing_placeholder: bool,
        placeholder_color: gpui::Rgba,
        text_color: gpui::Rgba,
    ) -> gpui::Rgba {
        if showing_placeholder {
            placeholder_color
        } else {
            text_color
        }
    }

    fn cached_password_mask(
        cache: &RefCell<Option<(usize, SharedString)>>,
        source: &str,
    ) -> SharedString {
        let char_count = source.chars().count();
        if let Some((cached_char_count, mask)) = cache.borrow().as_ref()
            && *cached_char_count == char_count
        {
            return mask.clone();
        }
        let mask: SharedString = "•".repeat(char_count).into();
        // Deliberately retain only the public character count and mask. A
        // password must not be duplicated into a render/accessibility cache.
        *cache.borrow_mut() = Some((char_count, mask.clone()));
        mask
    }

    fn char_to_utf16(text: &str, char_idx: usize) -> usize {
        text.chars().take(char_idx).map(char::len_utf16).sum()
    }

    fn utf16_to_char(text: &str, utf16_idx: usize) -> usize {
        let mut utf16_pos = 0;
        for (char_idx, ch) in text.chars().enumerate() {
            let next = utf16_pos + ch.len_utf16();
            if utf16_idx < next {
                return char_idx;
            }
            utf16_pos = next;
        }
        text.chars().count()
    }

    /// Return the two UTF-8 byte boundaries in one character scan. Editing
    /// rendering needs several character-indexed pieces per frame; deriving
    /// both boundaries together avoids the old repeated O(n) `nth` walks.
    fn char_range_byte_offsets(text: &str, start: usize, end: usize) -> (usize, usize) {
        let mut start_byte = text.len();
        let mut end_byte = text.len();
        for (char_index, (byte_index, _)) in text.char_indices().enumerate() {
            if char_index == start {
                start_byte = byte_index;
            }
            if char_index == end {
                end_byte = byte_index;
                break;
            }
        }
        (start_byte, end_byte)
    }

    fn replace_char_range(state: &mut EditState, range: Range<usize>, text: &str) {
        state.begin_text_edit();
        let char_len = state.text.chars().count();
        let start = range.start.min(char_len);
        let end = range.end.min(char_len).max(start);
        let (start_byte, end_byte) = Self::char_range_byte_offsets(&state.text, start, end);

        state.text.replace_range(start_byte..end_byte, text);
        state.cursor = start + text.chars().count();
        state.clear_selection();
    }

    fn current_selected_char_range(state: &EditState) -> Range<usize> {
        if let Some((start, end)) = state.selection_range() {
            start..end
        } else {
            state.cursor..state.cursor
        }
    }

    fn ensure_editing_state(&mut self) {
        let mut state = self.edit_state.borrow_mut();
        if !state.editing {
            *state = EditState::new(self.props.value.as_ref());
            state.clear_selection();
        }
    }

    fn emit_text_change(&self, text: &str, window: &mut Window, cx: &mut App) {
        if let Some(ref handler) = self.props.on_text_change {
            handler(text, window, cx);
        }
    }

    fn selection_from_state(state: &EditState) -> InputSelection {
        let range = Self::current_selected_char_range(state);
        InputSelection {
            start: range.start,
            end: range.end,
            reversed: state
                .selection_anchor
                .is_some_and(|anchor| state.cursor < anchor),
        }
    }

    fn emit_selection_change(&self, selection: InputSelection, window: &mut Window, cx: &mut App) {
        if let Some(ref handler) = self.props.on_selection_change {
            handler(selection, window, cx);
        }
    }

    fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_edit(window, cx, false);
    }

    fn submit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.finish_edit(window, cx, true);
    }

    fn finish_edit(&mut self, window: &mut Window, cx: &mut Context<Self>, submit: bool) {
        let mut state = self.edit_state.borrow_mut();
        if !state.editing {
            return;
        }

        let changed = state.text != state.initial_text;
        let text = state.finish_edit();
        drop(state);

        if submit && let Some(ref handler) = self.props.on_submit {
            handler(&text, window, cx);
        }
        if !self.props.multiline
            && changed
            && let Some(ref handler) = self.props.on_change
        {
            handler(&text, window, cx);
        }
        if let Some(ref handler) = self.props.on_edit_end {
            handler(Some(text), window, cx);
        }
        window.refresh();
    }

    fn single_line_font_size(&self, window: &Window) -> Pixels {
        let rem = window.rem_size();
        match self.props.size {
            InputSize::Xs | InputSize::Sm => gpui::rems(0.75).to_pixels(rem),
            InputSize::Md => gpui::rems(0.875).to_pixels(rem),
            InputSize::Lg => gpui::rems(1.0).to_pixels(rem),
        }
    }

    fn text_origin_x(&self, fallback_bounds: Option<Bounds<Pixels>>, window: &Window) -> f32 {
        if let Some(origin) = self.last_text_origin_x.get() {
            return origin;
        }
        if let Some(origin) = TEXT_ORIGINS.with(|o| o.borrow().get(&self.props.id).copied()) {
            return origin;
        }
        if let Some(bounds) = fallback_bounds {
            let rem = window.rem_size();
            let h_pad = self
                .props
                .horizontal_padding
                .unwrap_or(gpui::rems(0.75))
                .to_pixels(rem);
            let border = if matches!(self.props.variant, InputVariant::Flushed) {
                0.0
            } else {
                1.0
            };
            let icon_offset = if self.props.icon_left.is_some() {
                f32::from(gpui::rems(1.5).to_pixels(rem))
            } else {
                0.0
            };
            return f32::from(bounds.origin.x) + border + f32::from(h_pad) + icon_offset;
        }
        0.0
    }

    fn shaped_single_line(&mut self, text: &str, window: &Window, cx: &App) -> ShapedLine {
        let display_str: SharedString = if self.props.password {
            Self::cached_password_mask(&self.display_password_mask, text)
        } else {
            SharedString::from(text.to_string())
        };
        let font_size = self.single_line_font_size(window);
        let size_bits = f32::from(font_size).to_bits();
        if let Some((cached_text, cached_bits, cached_line)) = &self.single_line_cache
            && *cached_bits == size_bits
            && cached_text.as_ref() == display_str.as_ref()
        {
            return cached_line.clone();
        }
        let mut style = window.text_style();
        style.font_family = cx.theme().font_family.clone();
        let run = style.to_run(display_str.len());
        let shaped = window
            .text_system()
            .shape_line(display_str.clone(), font_size, &[run], None);
        self.single_line_cache = Some((display_str, size_bits, shaped.clone()));
        shaped
    }

    fn single_line_char_for_local_x(
        &mut self,
        text: &str,
        local_x: Pixels,
        window: &Window,
        cx: &App,
    ) -> usize {
        if text.is_empty() {
            return 0;
        }
        let char_count = if text.is_ascii() {
            text.len()
        } else {
            text.chars().count()
        };
        let shaped = self.shaped_single_line(text, window, cx);
        if shaped.width() <= px(0.0) {
            return ((f32::from(local_x).max(0.0) / 8.0).round() as usize).min(char_count);
        }
        let clamped_x = local_x.max(px(0.0));
        let byte_in_shaped = shaped.closest_index_for_x(clamped_x);
        if self.props.password {
            // Each masked bullet "•" is 3 UTF-8 bytes and corresponds to 1 character.
            let bullet_len = "•".len();
            (byte_in_shaped / bullet_len).min(char_count)
        } else {
            let clamped_byte = byte_in_shaped.min(text.len());
            if text.is_ascii() {
                clamped_byte
            } else {
                text[..clamped_byte].chars().count()
            }
        }
    }

    fn single_line_x_for_char(
        &mut self,
        text: &str,
        char_idx: usize,
        window: &Window,
        cx: &App,
    ) -> Pixels {
        if text.is_empty() || char_idx == 0 {
            return px(0.0);
        }
        let shaped = self.shaped_single_line(text, window, cx);
        if shaped.width() <= px(0.0) {
            return px(char_idx as f32 * 8.0);
        }
        let byte_in_shaped = if self.props.password {
            char_idx.saturating_mul("•".len()).min(shaped.len())
        } else {
            Self::char_range_byte_offsets(text, char_idx, char_idx).0
        };
        shaped.x_for_index(byte_in_shaped)
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Focus the input
        window.focus(&self.focus_handle, cx);

        let mut state = self.edit_state.borrow_mut();

        // Ensure editing state is initialised
        if !state.editing {
            *state = EditState::new(self.props.value.as_ref());
        }

        // Double-click: select all text
        if event.click_count == 2 {
            state.select_all();
            let selection = Self::selection_from_state(&state);
            drop(state);
            self.emit_selection_change(selection, window, cx);
            window.refresh();
            return;
        }

        // Calculate cursor position from element-local click + shaped glyph metrics.
        let edit_text = state.text.clone();
        let text_len = if edit_text.is_ascii() {
            edit_text.len()
        } else {
            edit_text.chars().count()
        };
        let was_editing = state.editing;
        drop(state);

        let origin = self.text_origin_x(None, window);
        let local_x = px(f32::from(event.position.x) - origin);

        let char_pos = if self.props.multiline {
            self.multiline_layout.as_ref().map_or(text_len, |layout| {
                let byte = layout
                    .index_for_position(event.position)
                    .unwrap_or_else(|i| i)
                    .min(edit_text.len());
                edit_text[..byte].chars().count()
            })
        } else {
            self.single_line_char_for_local_x(&edit_text, local_x, window, cx)
        };

        let mut state = self.edit_state.borrow_mut();
        state.editing = true;
        state.start_selection(char_pos);
        let selection = Self::selection_from_state(&state);
        drop(state);

        if !was_editing && let Some(ref handler) = self.props.on_edit_start {
            handler(window, cx);
        }
        self.emit_selection_change(selection, window, cx);
        window.refresh();
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.edit_state.borrow();
        if state.is_dragging && state.editing {
            let edit_text = state.text.clone();
            let text_len = if edit_text.is_ascii() {
                edit_text.len()
            } else {
                edit_text.chars().count()
            };
            drop(state);

            let origin = self.text_origin_x(None, window);
            let local_x = px(f32::from(event.position.x) - origin);
            let char_pos = if self.props.multiline {
                self.multiline_layout.as_ref().map_or(text_len, |layout| {
                    let byte = layout
                        .index_for_position(event.position)
                        .unwrap_or_else(|i| i)
                        .min(edit_text.len());
                    edit_text[..byte].chars().count()
                })
            } else {
                self.single_line_char_for_local_x(&edit_text, local_x, window, cx)
            };

            let mut state = self.edit_state.borrow_mut();
            state.update_selection(char_pos);
            let selection = Self::selection_from_state(&state);
            drop(state);
            self.emit_selection_change(selection, window, cx);
            window.refresh();
        }
    }

    fn handle_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut state = self.edit_state.borrow_mut();
        if state.is_dragging {
            state.end_selection();
            let selection = Self::selection_from_state(&state);
            drop(state);
            self.emit_selection_change(selection, window, cx);
            window.refresh();
        }
    }

    /// Clipboard and undo shortcuts (platform or ctrl modifier).
    fn handle_clipboard_key(
        &mut self,
        key: &str,
        shift: bool,
        ctrl: bool,
        cmd: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut state = self.edit_state.borrow_mut();
        // Platform modifier handles clipboard shortcuts and select-all. Keep
        // ctrl+a available for the Emacs start-of-line binding below.
        if (cmd && matches!(key, "c" | "x" | "v" | "a" | "z" | "y"))
            || (ctrl && matches!(key, "c" | "x" | "v" | "z" | "y"))
            || (ctrl && key == "a" && self.props.select_all_on_ctrl)
        {
            cx.stop_propagation();
            match key {
                "c" => {
                    if self.props.password {
                        return true;
                    }
                    if let Some(selected) = state.get_selected_text() {
                        drop(state);
                        cx.write_to_clipboard(ClipboardItem::new_string(selected));
                    }
                    return true;
                }
                "x" => {
                    if self.props.password {
                        return true;
                    }
                    if let Some(selected) = state.get_selected_text() {
                        cx.write_to_clipboard(ClipboardItem::new_string(selected));
                        state.delete_selection();
                        if let Some(ref handler) = self.props.on_text_change {
                            handler(&state.text, window, cx);
                        }
                        drop(state);
                        window.refresh();
                    }
                    return true;
                }
                "v" => {
                    if let Some(clipboard) = cx.read_from_clipboard()
                        && let Some(paste_text) = clipboard.text()
                    {
                        state.insert_text(&paste_text);
                        if let Some(ref handler) = self.props.on_text_change {
                            handler(&state.text, window, cx);
                        }
                        drop(state);
                        window.refresh();
                    }
                    return true;
                }
                "a" => {
                    state.select_all();
                    let selection = Self::selection_from_state(&state);
                    drop(state);
                    self.emit_selection_change(selection, window, cx);
                    window.refresh();
                    return true;
                }
                "z" => {
                    let changed = if shift { state.redo() } else { state.undo() };
                    if changed {
                        let selection = Self::selection_from_state(&state);
                        self.emit_text_change(&state.text, window, cx);
                        drop(state);
                        self.emit_selection_change(selection, window, cx);
                        window.refresh();
                    }
                    return true;
                }
                "y" if ctrl => {
                    if state.redo() {
                        let selection = Self::selection_from_state(&state);
                        self.emit_text_change(&state.text, window, cx);
                        drop(state);
                        self.emit_selection_change(selection, window, cx);
                        window.refresh();
                    }
                    return true;
                }
                _ => return false,
            }
        }
        false
    }

    /// Cmd+left/right line jumps (macOS); shift extends the selection.
    fn handle_line_jump_key(
        &mut self,
        key: &str,
        shift: bool,
        cmd: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut state = self.edit_state.borrow_mut();
        // cmd+left/right — line start/end (macOS); cmd+shift extends selection
        if cmd && matches!(key, "left" | "right") {
            cx.stop_propagation();
            if shift {
                match key {
                    "left" => state.extend_to_start(),
                    "right" => state.extend_to_end(),
                    _ => {}
                }
            } else {
                match key {
                    "left" => state.move_to_start(),
                    "right" => state.move_to_end(),
                    _ => {}
                }
            }
            let selection = Self::selection_from_state(&state);
            drop(state);
            self.emit_selection_change(selection, window, cx);
            window.refresh();
            return true;
        }
        false
    }

    /// Alt+left/right word jumps; shift extends the selection.
    fn handle_word_jump_key(
        &mut self,
        key: &str,
        shift: bool,
        alt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut state = self.edit_state.borrow_mut();
        // alt+left/right — word jump; alt+shift extends selection
        if alt && matches!(key, "left" | "right") {
            cx.stop_propagation();
            if shift {
                match key {
                    "left" => state.extend_word_backward(),
                    "right" => state.extend_word_forward(),
                    _ => {}
                }
            } else {
                match key {
                    "left" => state.move_word_backward(),
                    "right" => state.move_word_forward(),
                    _ => {}
                }
            }
            let selection = Self::selection_from_state(&state);
            drop(state);
            self.emit_selection_change(selection, window, cx);
            window.refresh();
            return true;
        }
        false
    }

    /// Alt+backspace / alt+d word kill.
    fn handle_kill_word_key(
        &mut self,
        key: &str,
        alt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut state = self.edit_state.borrow_mut();
        // alt+backspace / alt+d — kill word
        if alt && matches!(key, "backspace" | "d") {
            cx.stop_propagation();

            match key {
                "backspace" => {
                    state.kill_word_backward();
                    if let Some(ref handler) = self.props.on_text_change {
                        handler(&state.text, window, cx);
                    }
                    drop(state);
                    window.refresh();
                    return true;
                }
                "d" => {
                    state.kill_word_forward();
                    if let Some(ref handler) = self.props.on_text_change {
                        handler(&state.text, window, cx);
                    }
                    drop(state);
                    window.refresh();
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    /// Emacs ctrl bindings.
    fn handle_emacs_key(
        &mut self,
        key: &str,
        shift: bool,
        ctrl: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut state = self.edit_state.borrow_mut();
        // Emacs ctrl bindings
        if ctrl
            && matches!(
                key,
                "a" | "e" | "k" | "u" | "w" | "h" | "d" | "f" | "b" | "left" | "right" | "y"
            )
        {
            cx.stop_propagation();

            match key {
                "a" => state.move_to_start(),
                "e" => state.move_to_end(),
                "k" => state.kill_to_end(),
                "u" => state.kill_to_start(),
                "w" => state.kill_word_backward(),
                "h" => state.do_backspace(),
                "d" => state.do_delete(),
                "f" => state.move_forward(),
                "b" => state.move_backward(),
                "left" => {
                    if shift {
                        state.extend_word_backward();
                    } else {
                        state.move_word_backward();
                    }
                }
                "right" => {
                    if shift {
                        state.extend_word_forward();
                    } else {
                        state.move_word_forward();
                    }
                }
                "y" => {
                    if let Some(clipboard) = cx.read_from_clipboard()
                        && let Some(paste_text) = clipboard.text()
                    {
                        state.insert_text(&paste_text);
                    }
                }
                _ => {}
            }
            if let Some(ref handler) = self.props.on_text_change {
                handler(&state.text, window, cx);
            }
            drop(state);
            window.refresh();
            return true;
        }
        false
    }

    /// Unmodified keys: commit, escape, editing, navigation, text entry.
    // Modifier flags mirror the key-event fields one-to-one; routing
    // them through a struct adds indirection at every call site.
    #[allow(clippy::fn_params_excessive_bools)]
    fn handle_plain_key(
        &mut self,
        key: &str,
        event: &KeyDownEvent,
        shift: bool,
        ctrl: bool,
        cmd: bool,
        alt: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut state = self.edit_state.borrow_mut();
        if ctrl || cmd || alt {
            return false;
        }

        if self.props.multiline && matches!(key, "up" | "down") {
            if let Some(layout) = &self.multiline_layout {
                let byte = Self::char_range_byte_offsets(&state.text, state.cursor, state.cursor).0;
                if let Some(mut point) = layout.position_for_index(byte) {
                    point.y += px(if key == "up" { -20.0 } else { 20.0 });
                    let target = layout
                        .index_for_position(point)
                        .unwrap_or_else(|i| i)
                        .min(state.text.len());
                    if shift {
                        let cursor = state.cursor;
                        state.selection_anchor.get_or_insert(cursor);
                    } else {
                        state.clear_selection();
                    }
                    state.cursor = state.text[..target].chars().count();
                }
            }
            drop(state);
            cx.stop_propagation();
            window.refresh();
            return true;
        }

        if !matches!(
            key,
            "enter" | "escape" | "backspace" | "delete" | "left" | "right" | "home" | "end"
        ) && keystroke_to_char(&event.keystroke).is_none()
        {
            return false;
        }
        cx.stop_propagation();

        match key {
            "enter" if self.props.multiline => {
                if shift {
                    state.insert_text("\n");
                    self.emit_text_change(&state.text, window, cx);
                } else {
                    let changed = state.text != state.initial_text;
                    if changed {
                        let submitted_text = state.text.clone();
                        state.initial_text = submitted_text;
                    }
                    let text = state.text.clone();
                    drop(state);
                    if let Some(handler) = &self.props.on_submit {
                        handler(&text, window, cx);
                    }
                    if changed && let Some(handler) = &self.props.on_change {
                        handler(&text, window, cx);
                    }
                }
                window.refresh();
            }
            "enter" => {
                drop(state);
                self.submit_edit(window, cx);
                window.blur(cx);
            }
            "escape" => {
                state.abandon_edit();
                drop(state);
                window.blur(cx);
                if let Some(ref handler) = self.props.on_edit_end {
                    handler(None, window, cx);
                }
            }
            "backspace" => {
                state.do_backspace();
                if let Some(ref handler) = self.props.on_text_change {
                    handler(&state.text, window, cx);
                }
                drop(state);
                window.refresh();
            }
            "delete" => {
                state.do_delete();
                if let Some(ref handler) = self.props.on_text_change {
                    handler(&state.text, window, cx);
                }
                drop(state);
                window.refresh();
            }
            "left" => {
                if shift {
                    state.extend_backward();
                } else {
                    state.move_backward();
                }
                let selection = Self::selection_from_state(&state);
                drop(state);
                self.emit_selection_change(selection, window, cx);
                window.refresh();
            }
            "right" => {
                if shift {
                    state.extend_forward();
                } else {
                    state.move_forward();
                }
                let selection = Self::selection_from_state(&state);
                drop(state);
                self.emit_selection_change(selection, window, cx);
                window.refresh();
            }
            "home" => {
                if shift {
                    state.extend_to_start();
                } else {
                    state.move_to_start();
                }
                let selection = Self::selection_from_state(&state);
                drop(state);
                self.emit_selection_change(selection, window, cx);
                window.refresh();
            }
            "end" => {
                if shift {
                    state.extend_to_end();
                } else {
                    state.move_to_end();
                }
                let selection = Self::selection_from_state(&state);
                drop(state);
                self.emit_selection_change(selection, window, cx);
                window.refresh();
            }
            _ => {
                if let Some(ch) = keystroke_to_char(&event.keystroke) {
                    state.insert_char(ch);
                    if let Some(ref handler) = self.props.on_text_change {
                        handler(&state.text, window, cx);
                    }
                    drop(state);
                    window.refresh();
                } else {
                    return false;
                }
            }
        }
        true
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus_handle.is_focused(window) && !self.edit_state.borrow().editing {
            return;
        }
        if event.keystroke.key.as_str() == "tab" && !self.props.multiline {
            // Move focus like `Button` does; focus-out commits the edit.
            if event.keystroke.modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
            return;
        }
        if event.keystroke.key.as_str() == "tab" {
            return;
        }
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control;
        let cmd = event.keystroke.modifiers.platform;
        let alt = event.keystroke.modifiers.alt;
        let shift = event.keystroke.modifiers.shift;

        let mut state = self.edit_state.borrow_mut();
        if !state.editing {
            state.text = self.props.value.to_string();
            let initial_text = state.text.clone();
            state.initial_text = initial_text;
            state.editing = true;
            state.cursor = state.text.chars().count();
            state.clear_selection();
        }
        // Release the borrow: each key group below re-borrows on entry so
        // `&mut self` handlers never alias a live edit borrow.
        drop(state);

        if self.handle_clipboard_key(key, shift, ctrl, cmd, window, cx) {
            return;
        }
        if self.handle_line_jump_key(key, shift, cmd, window, cx) {
            return;
        }
        if self.handle_word_jump_key(key, shift, alt, window, cx) {
            return;
        }
        if self.handle_kill_word_key(key, alt, window, cx) {
            return;
        }
        if self.handle_emacs_key(key, shift, ctrl, window, cx) {
            return;
        }
        self.handle_plain_key(key, event, shift, ctrl, cmd, alt, window, cx);
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            cx.notify();
        }
    }
}

impl EntityInputHandler for InputEntity {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let state = self.edit_state.borrow();
        let start = Self::utf16_to_char(&state.text, range.start);
        let end = Self::utf16_to_char(&state.text, range.end);
        let start_byte = state
            .text
            .char_indices()
            .nth(start)
            .map_or(state.text.len(), |(idx, _)| idx);
        let end_byte = state
            .text
            .char_indices()
            .nth(end)
            .map_or(state.text.len(), |(idx, _)| idx);
        *adjusted_range =
            Some(Self::char_to_utf16(&state.text, start)..Self::char_to_utf16(&state.text, end));
        Some(state.text[start_byte..end_byte].to_string())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.props.disabled || self.props.readonly {
            return None;
        }

        self.ensure_editing_state();
        let state = self.edit_state.borrow();
        let range = Self::current_selected_char_range(&state);
        Some(UTF16Selection {
            range: Self::char_to_utf16(&state.text, range.start)
                ..Self::char_to_utf16(&state.text, range.end),
            reversed: state
                .selection_anchor
                .is_some_and(|anchor| state.cursor < anchor),
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        let state = self.edit_state.borrow();
        let (start, end) = state.marked_range?;
        Some(Self::char_to_utf16(&state.text, start)..Self::char_to_utf16(&state.text, end))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.edit_state.borrow_mut().set_marked_range(None);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.props.disabled || self.props.readonly {
            return;
        }

        self.ensure_editing_state();
        let mut state = self.edit_state.borrow_mut();
        // A plain replace commits any composition in flight.
        state.set_marked_range(None);
        let range = range.map_or_else(
            || Self::current_selected_char_range(&state),
            |range| {
                Self::utf16_to_char(&state.text, range.start)
                    ..Self::utf16_to_char(&state.text, range.end)
            },
        );
        Self::replace_char_range(&mut state, range, text);
        let selection = Self::selection_from_state(&state);
        self.emit_text_change(&state.text, window, cx);
        drop(state);
        self.emit_selection_change(selection, window, cx);
        window.refresh();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.props.disabled || self.props.readonly {
            return;
        }

        self.replace_text_in_range(range, new_text, window, cx);
        // Retain the composition range: the text just inserted, ending
        // at the cursor replace_text_in_range left behind.
        let end = self.edit_state.borrow().cursor;
        let inserted = new_text.chars().count();
        let marked_start = end.saturating_sub(inserted);
        self.edit_state
            .borrow_mut()
            .set_marked_range(Some((marked_start, end)));
        if let Some(selected_range) = new_selected_range {
            // Platform IME `new_selected_range` is in UTF-16 code units relative
            // to the marked composition `new_text`, NOT buffer-absolute!
            let rel_start = Self::utf16_to_char(new_text, selected_range.start);
            let rel_end = Self::utf16_to_char(new_text, selected_range.end).max(rel_start);
            let mut state = self.edit_state.borrow_mut();
            let start = state.snap_to_grapheme(marked_start + rel_start);
            let end_sel = state.snap_to_grapheme(marked_start + rel_end).max(start);
            state.selection_anchor = Some(start);
            state.cursor = end_sel;
            let selection = Self::selection_from_state(&state);
            drop(state);
            self.emit_selection_change(selection, window, cx);
        }
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let text = self.edit_state.borrow().text.clone();
        let start = Self::utf16_to_char(&text, range_utf16.start);
        let end = Self::utf16_to_char(&text, range_utf16.end).max(start);
        if self.props.multiline
            && let Some(layout) = &self.multiline_layout
        {
            let (start, end) = Self::char_range_byte_offsets(&text, start, end);
            let origin = layout.position_for_index(start)?;
            let finish = layout.position_for_index(end).unwrap_or(origin);
            return Some(Bounds::new(
                origin,
                gpui::size((finish.x - origin.x).max(px(1.5)), px(20.0)),
            ));
        }
        let origin_x = px(self.text_origin_x(Some(element_bounds), window));
        let start_x = self.single_line_x_for_char(&text, start, window, cx);
        let end_x = self.single_line_x_for_char(&text, end, window, cx);
        Some(Bounds {
            origin: gpui::point(origin_x + start_x, element_bounds.origin.y),
            size: gpui::size(
                (end_x - start_x).max(px(1.5)),
                element_bounds.size.height,
            ),
        })
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let text = self.edit_state.borrow().text.clone();
        if self.props.multiline
            && let Some(layout) = &self.multiline_layout
        {
            let byte = layout
                .index_for_position(point)
                .unwrap_or_else(|i| i)
                .min(text.len());
            return Some(text[..byte].encode_utf16().count());
        }
        let origin_x = self.text_origin_x(None, window);
        let local_x = px((f32::from(point.x) - origin_x).max(0.0));
        let char_idx = self.single_line_char_for_local_x(&text, local_x, window, cx);
        Some(Self::char_to_utf16(&text, char_idx))
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        !self.props.disabled && !self.props.readonly
    }
}

struct InputElement {
    child: AnyElement,
    focus_handle: FocusHandle,
    entity: Entity<InputEntity>,
}

impl Element for InputElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        window.set_focus_handle(&self.focus_handle, cx);
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let is_editing = {
            let model = self.entity.read(cx);
            let rem = window.rem_size();
            let h_pad = model
                .props
                .horizontal_padding
                .unwrap_or(gpui::rems(0.75))
                .to_pixels(rem);
            let border = if matches!(model.props.variant, InputVariant::Flushed) {
                0.0
            } else {
                1.0
            };
            let icon_offset = if model.props.icon_left.is_some() {
                f32::from(gpui::rems(1.5).to_pixels(rem))
            } else {
                0.0
            };
            let origin_x = f32::from(bounds.origin.x) + border + f32::from(h_pad) + icon_offset;
            model.last_text_origin_x.set(Some(origin_x));
            let should_trim = TEXT_ORIGINS.with(|o| {
                let mut origins = o.borrow_mut();
                if let Some(slot) = origins.get_mut(&model.props.id) {
                    *slot = origin_x;
                    false
                } else {
                    origins.insert(model.props.id.clone(), origin_x);
                    origins.len() > MAX_THREAD_LOCAL_INPUT_STATES
                }
            });
            if should_trim {
                trim_input_storage_if_needed(&model.props.id);
            }
            model.edit_state.borrow().editing
        };

        if self.focus_handle.is_focused(window) || is_editing {
            let entity = self.entity.clone();
            let focus_handle = self.focus_handle.clone();
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Capture
                    && focus_handle.is_focused(window)
                    && !bounds.contains(&event.position)
                {
                    entity.update(cx, |model, cx| {
                        model.commit_edit(window, cx);
                    });
                }
            });
        }
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );
        self.child.paint(window, cx);
    }
}

impl IntoElement for InputElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Render for InputEntity {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let props = &self.props;

        // Build the effective label from references to avoid cloning through
        // the whole fallback chain on every render.
        let effective_label: Option<&SharedString> = props
            .aria_label
            .as_ref()
            .or(props.label.as_ref())
            .or(props.placeholder.as_ref());
        let native_label = effective_label.cloned().unwrap_or_default();
        let native_props = AriaProps::with_role(props.aria_role.unwrap_or(AriaRole::Textbox))
            .maybe_state(props.disabled, AriaState::Disabled)
            .value_text(if props.password {
                Self::cached_password_mask(&self.aria_password_mask, props.value.as_ref())
            } else {
                props.value.clone()
            });
        cx.register_accessible(AccessibilityNode {
            element_id: props.id.clone(),
            label: effective_label.cloned().unwrap_or_default(),
            props: AriaProps::with_role(props.aria_role.unwrap_or(AriaRole::Textbox))
                .maybe_state(props.disabled, AriaState::Disabled),
        });

        let global_theme = cx.theme();
        let theme = InputTheme::from(global_theme.as_ref());

        let design = crate::design::resolve_design(props.design.clone(), cx);
        let min_height = crate::ComponentSize::from(props.size).control_height_rems(&design);
        let py = match props.size {
            InputSize::Xs => gpui::rems(design.spacing.control_padding_y * 0.25 / 16.0),
            InputSize::Sm => gpui::rems(design.spacing.control_padding_y * 0.35 / 16.0),
            InputSize::Md => gpui::rems(design.spacing.control_padding_y * 0.5 / 16.0),
            InputSize::Lg => gpui::rems(design.spacing.control_padding_y * 0.75 / 16.0),
        };

        let effective_error = props.effective_error();
        let has_error = effective_error.is_some();
        let disabled = props.disabled;
        let readonly = props.readonly;

        // Determine editing state from focus
        let is_focused = self.focus_handle.is_focused(window);
        let editing = is_focused && !disabled && !readonly;

        // Get display state from edit_state
        let state = self.edit_state.borrow();
        let selection_anchor = if editing {
            state.selection_anchor
        } else {
            None
        };
        let cursor_pos = state.cursor;
        let edit_text: Option<SharedString> =
            (editing && state.editing).then(|| state.text.clone().into());
        drop(state);

        let border_color = if has_error {
            theme.error
        } else if editing {
            theme.border_focus
        } else {
            props.border_color.unwrap_or(theme.border)
        };

        let mut container = div().flex().flex_col().gap_1();

        // Label
        if let Some(label) = &props.label {
            container = container.child(
                div()
                    .font_family(global_theme.font_family.clone())
                    .text_sm()
                    .text_color(theme.label)
                    .font_weight(FontWeight::MEDIUM)
                    .child(label.clone()),
            );
        }

        let field_id = ElementId::from((props.id.clone(), "field"));
        let input_debug_id = props.id.to_string();

        // Input wrapper
        let mut input_wrapper = div()
            .id(props.id.clone())
            .debug_selector(move || input_debug_id)
            .font_family(global_theme.font_family.clone())
            .track_focus_element(&self.focus_handle)
            .flex()
            .items_center()
            .gap_2()
            .min_h(min_height)
            .px(props.horizontal_padding.unwrap_or(gpui::rems(0.75)))
            .py(py)
            .rounded_md()
            .border_1()
            .border_color(border_color)
            .focusable();

        // Apply variant styling
        match props.variant {
            InputVariant::Default => {
                input_wrapper = input_wrapper.bg(props.bg_color.unwrap_or(theme.background));
            }
            InputVariant::Filled => {
                input_wrapper = input_wrapper
                    .bg(props.bg_color.unwrap_or(theme.filled_bg))
                    .border_color(theme.transparent);
            }
            InputVariant::Flushed => {
                input_wrapper = input_wrapper
                    .bg(theme.transparent)
                    .border_0()
                    .border_b_1()
                    .border_color(border_color)
                    .rounded_none();
            }
        }

        let border_hover = theme.border_hover;
        if disabled {
            input_wrapper = input_wrapper.opacity(0.5).cursor_not_allowed();
        } else if !readonly {
            input_wrapper = input_wrapper
                .cursor_text()
                .when(self.hovered, |s| s.border_color(border_hover));
        }

        let placeholder_color = props.placeholder_color.unwrap_or(theme.placeholder);
        let text_color = props.text_color.unwrap_or(theme.text);
        let selection_bg = theme.selection_bg;
        let cursor_color = theme.cursor;

        // Add event handlers
        if !disabled && !readonly {
            input_wrapper = input_wrapper
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.handle_mouse_down(event, window, cx);
                    }),
                )
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.handle_mouse_move(event, window, cx);
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseUpEvent, window, cx| {
                        this.handle_mouse_up(event, window, cx);
                    }),
                )
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    this.handle_key_down(event, window, cx);
                }))
                .on_hover(
                    cx.listener(|this: &mut InputEntity, hovered: &bool, _window, cx| {
                        this.set_hovered(*hovered, cx);
                    }),
                );
        }

        // Left icon
        if let Some(icon) = &props.icon_left {
            input_wrapper =
                input_wrapper.child(div().text_color(placeholder_color).child(icon.clone()));
        }

        // Determine display text. Keep it as a `SharedString` when it comes from
        // props so we don't allocate a new `String` on every render.
        let editing_text = edit_text.is_some();
        let clear_display_text: SharedString = if let Some(text) = edit_text {
            text
        } else if props.value.is_empty() {
            props.placeholder.clone().unwrap_or_default()
        } else {
            props.value.clone()
        };
        let display_text: SharedString =
            if props.password && (editing_text || !props.value.is_empty()) {
                Self::cached_password_mask(&self.display_password_mask, clear_display_text.as_ref())
            } else {
                clear_display_text
            };

        // Build the text element with partial selection support
        let mut text_el = div().id(field_id).flex_1().flex().items_center();

        text_el = match props.size {
            InputSize::Xs => text_el.text_xs(),
            InputSize::Sm => text_el.text_xs(),
            InputSize::Md => text_el.text_sm(),
            InputSize::Lg => text_el.text_base(),
        };

        if props.multiline {
            let text = if display_text.is_empty() {
                " ".into()
            } else {
                display_text.clone()
            };
            let len = text.chars().count();
            let cursor = cursor_pos.min(len);
            let anchor = selection_anchor.unwrap_or(cursor).min(len);
            let (start, end) =
                Self::char_range_byte_offsets(&text, cursor.min(anchor), cursor.max(anchor));
            let styled =
                gpui::StyledText::new(text).with_highlights((editing && start != end).then_some((
                    start..end,
                    gpui::HighlightStyle {
                        background_color: Some(selection_bg.into()),
                        ..Default::default()
                    },
                )));
            let layout = styled.layout().clone();
            self.multiline_layout = Some(layout.clone());
            let cursor_byte = Self::char_range_byte_offsets(&display_text, cursor, cursor).0;
            text_el = text_el
                .relative()
                .min_w_0()
                .w_full()
                .flex_col()
                .items_start()
                .line_height(px(20.0))
                .min_h(px(40.0))
                .text_color(Self::display_text_color(
                    props.value.is_empty() && !editing_text,
                    placeholder_color,
                    text_color,
                ))
                .child(styled)
                .child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |_, (), window, _| {
                            if editing
                                && start == end
                                && let Some(position) = layout.position_for_index(cursor_byte)
                            {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds::new(position, gpui::size(px(1.5), px(20.0))),
                                    cursor_color,
                                ));
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                );
            input_wrapper = input_wrapper.items_start();
        } else if editing {
            let len = display_text.chars().count();
            let cursor_pos = cursor_pos.min(len);
            let selection_anchor = selection_anchor.map(|a| a.min(len));

            let (sel_start, sel_end) = if let Some(anchor) = selection_anchor {
                (cursor_pos.min(anchor), cursor_pos.max(anchor))
            } else {
                (cursor_pos, cursor_pos)
            };

            // Focused but not yet edited and empty: the displayed string is the
            // placeholder, so keep the placeholder colour.
            text_el = text_el
                .text_color(Self::display_text_color(
                    !editing_text && props.value.is_empty(),
                    placeholder_color,
                    text_color,
                ))
                .whitespace_nowrap();

            if sel_start == sel_end {
                let text = display_text.as_ref();
                let (cursor_byte, _) = Self::char_range_byte_offsets(text, cursor_pos, len);
                let before: SharedString = text[..cursor_byte].into();
                let after: SharedString = text[cursor_byte..].into();
                let cursor_debug_id = format!("{}-cursor", props.id);
                let cursor_height = match props.size {
                    InputSize::Xs => px(14.0),
                    InputSize::Sm => px(14.0),
                    InputSize::Md => px(20.0),
                    InputSize::Lg => px(24.0),
                };

                if !before.is_empty() {
                    text_el = text_el.child(before);
                }
                text_el = text_el.child(
                    div()
                        .debug_selector(move || cursor_debug_id)
                        .flex_none()
                        .w(px(1.5))
                        .h(cursor_height)
                        .bg(cursor_color),
                );
                if !after.is_empty() {
                    text_el = text_el.child(after);
                }
            } else {
                let text = display_text.as_ref();
                let (sel_start_byte, sel_end_byte) =
                    Self::char_range_byte_offsets(text, sel_start, sel_end);
                let before: SharedString = text[..sel_start_byte].into();
                let selected: SharedString = text[sel_start_byte..sel_end_byte].into();
                let after: SharedString = text[sel_end_byte..].into();

                if !before.is_empty() {
                    text_el = text_el.child(before);
                }
                text_el = text_el.child(div().bg(selection_bg).child(selected));
                if !after.is_empty() {
                    text_el = text_el.child(after);
                }
            }
        } else if props.value.is_empty() {
            text_el = text_el.text_color(placeholder_color).child(display_text);
        } else {
            text_el = text_el.text_color(text_color).child(display_text);
        }

        input_wrapper = input_wrapper.child(text_el);

        // Right icon
        if let Some(icon) = &props.icon_right {
            input_wrapper =
                input_wrapper.child(div().text_color(placeholder_color).child(icon.clone()));
        }

        container = container.child(apply_native_accessibility(
            input_wrapper,
            native_label,
            &native_props,
        ));

        // Error message: explicit error first, then validator output.
        if let Some(error) = effective_error {
            container = container.child(div().text_xs().text_color(theme.error).child(error));
        }

        container
    }
}

/// Internal entity that renders an [`Input`] with stable identity across frames.
pub struct InputEntity {
    multiline_layout: Option<gpui::TextLayout>,
    single_line_cache: Option<(SharedString, u32, ShapedLine)>,
    last_text_origin_x: Cell<Option<f32>>,
    props: Input,
    focus_handle: FocusHandle,
    edit_state: Rc<RefCell<EditState>>,
    hovered: bool,
    aria_password_mask: RefCell<Option<(usize, SharedString)>>,
    display_password_mask: RefCell<Option<(usize, SharedString)>>,
}

impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id.clone();
        let mut inserted = false;
        let focus_handle = self.focus_handle.clone().unwrap_or_else(|| {
            FOCUS_HANDLES.with(|handles| {
                let mut handles = handles.borrow_mut();
                handles
                    .entry(id.clone())
                    .or_insert_with(|| {
                        inserted = true;
                        cx.focus_handle().tab_stop(true)
                    })
                    .clone()
            })
        });
        let edit_state = EDIT_STATES.with(|states| {
            let mut states = states.borrow_mut();
            states
                .entry(id.clone())
                .or_insert_with(|| {
                    inserted = true;
                    Rc::new(RefCell::new(EditState::default()))
                })
                .clone()
        });

        let entity: Entity<InputEntity> = INPUT_ENTITIES.with(|map| {
            let mut map = map.borrow_mut();
            if let Some(weak) = map.get(&id)
                && let Some(entity) = weak.upgrade()
            {
                return entity;
            }
            let entity = cx.new(|_cx| InputEntity {
                multiline_layout: None,
                single_line_cache: None,
                last_text_origin_x: Cell::new(None),
                props: Input::new(id.clone()),
                focus_handle: focus_handle.clone(),
                edit_state: edit_state.clone(),
                hovered: false,
                aria_password_mask: RefCell::new(None),
                display_password_mask: RefCell::new(None),
            });
            map.insert(id.clone(), entity.downgrade());
            inserted = true;
            entity
        });

        let window_id = window.window_handle().window_id();
        FOCUS_SUBS.with(|subs| {
            let mut subs = subs.borrow_mut();
            let needs_sub = subs
                .get(&id)
                .is_none_or(|(stored_wid, _)| *stored_wid != window_id);
            if needs_sub {
                let entity_weak = entity.downgrade();
                let sub = window.on_focus_out(&focus_handle, cx, move |_event, window, cx| {
                    if let Some(entity) = entity_weak.upgrade() {
                        entity.update(cx, |model, cx| {
                            model.commit_edit(window, cx);
                        });
                    }
                });
                subs.insert(id.clone(), (window_id, sub));
                inserted = true;
            }
        });

        if inserted {
            trim_input_storage_if_needed(&id);
        }

        entity.update(cx, |model, _cx| {
            edit_state
                .borrow_mut()
                .sync_external_value(&model.props.value, &self.value);
            model.props = self;
            // Keep the persistent focus handle/edit state in sync with any
            // explicit ones provided on the builder.
            model.focus_handle = focus_handle.clone();
            model.edit_state = edit_state;
        });
        InputElement {
            child: entity.clone().into_any_element(),
            focus_handle,
            entity,
        }
    }
}

#[cfg(test)]
mod tests;
