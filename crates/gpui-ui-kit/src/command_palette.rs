//! `CommandPalette` component
//!
//! A Cmd+K / Ctrl+K style fuzzy command search overlay.
//!
//! # Usage
//!
//! ```ignore
//! CommandPalette::new("cmd-palette", vec![
//!     CommandItem::new("open-file", "Open File").shortcut("Cmd+O"),
//!     CommandItem::new("save", "Save").shortcut("Cmd+S"),
//!     CommandItem::new("settings", "Open Settings").category("Preferences"),
//! ])
//! .placeholder("Type a command...")
//! .on_select(|id, window, cx| { /* handle selection */ })
//! ```
use crate::ComponentTheme;
use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState};
use crate::data_navigation::{DataNavigationAction, DataNavigationState};
use crate::theme::ThemeExt;
use gpui::prelude::{
    InteractiveElement, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement, Styled,
};
use gpui::{
    App, Div, ElementId, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Rgba, SharedString,
    Stateful, Window, div, px,
};
use rustc_hash::{FxHashMap, FxHasher};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::ops::Index;
use std::rc::Rc;
use std::sync::{Arc, Weak};

/// Theme colors for command palette
#[derive(Debug, Clone, ComponentTheme)]
pub struct CommandPaletteTheme {
    /// Overlay backdrop
    #[theme(default = 0x00000088, from = overlay_bg)]
    pub backdrop: Rgba,
    /// Palette background
    #[theme(default = 0x1e1e1eff, from = surface)]
    pub background: Rgba,
    /// Palette border
    #[theme(default = 0x3a3a3aff, from = border)]
    pub border: Rgba,
    /// Input text color
    #[theme(default = 0xeeeeeeff, from = text_primary)]
    pub input_text: Rgba,
    /// Input placeholder color
    #[theme(default = 0x666666ff, from = text_muted)]
    pub placeholder_text: Rgba,
    /// Item text color
    #[theme(default = 0xccccccff, from = text_secondary)]
    pub item_text: Rgba,
    /// Highlighted/selected item background
    #[theme(default = 0x2a2a4aff, from = accent)]
    pub selected_bg: Rgba,
    /// Selected item text
    #[theme(default = 0xffffffff, from = text_on_accent)]
    pub selected_text: Rgba,
    /// Item hover background
    #[theme(default = 0x2a2a2aff, from = surface_hover)]
    pub hover_bg: Rgba,
    /// Category/shortcut label color
    #[theme(default = 0x888888ff, from = text_muted)]
    pub meta_text: Rgba,
    /// Separator
    #[theme(default = 0x2a2a2aff, from = border)]
    pub separator: Rgba,
}

/// A command item
pub struct CommandItem {
    id: SharedString,
    label: SharedString,
    /// Lowercased label for case-insensitive filtering without re-allocating
    /// on every keystroke.
    label_lower: SharedString,
    shortcut: Option<SharedString>,
    category: Option<SharedString>,
    icon: Option<SharedString>,
    disabled: bool,
}

impl CommandItem {
    /// Create a new command item
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        let label: SharedString = label.into();
        let label_lower = label.to_lowercase().into();
        Self {
            id: id.into(),
            label,
            label_lower,
            shortcut: None,
            category: None,
            icon: None,
            disabled: false,
        }
    }

    /// Set the item label (also refreshes the cached lowercase form)
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        let label: SharedString = label.into();
        self.label_lower = label.to_lowercase().into();
        self.label = label;
        self
    }

    /// Set keyboard shortcut label
    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Set category
    pub fn category(mut self, category: impl Into<SharedString>) -> Self {
        self.category = Some(category.into());
        self
    }

    /// Set icon
    pub fn icon(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Set disabled
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn label_hash<H: Hasher>(&self, hasher: &mut H) {
        self.label_lower.hash(hasher);
    }
}

enum CommandItems {
    Owned(Vec<CommandItem>),
    Shared(Arc<[CommandItem]>),
}

impl CommandItems {
    #[inline]
    fn as_slice(&self) -> &[CommandItem] {
        match self {
            Self::Owned(v) => v.as_slice(),
            Self::Shared(arc) => arc.as_ref(),
        }
    }
}

impl Index<usize> for CommandItems {
    type Output = CommandItem;

    #[inline]
    fn index(&self, index: usize) -> &Self::Output {
        &self.as_slice()[index]
    }
}

fn items_filter_hash(items: &[CommandItem]) -> u64 {
    let mut hasher = FxHasher::default();
    items.len().hash(&mut hasher);
    for item in items {
        item.label_hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum ItemsCacheIdentity {
    /// Caller-provided revision token (+ length) for O(1) cache lookup.
    Revision { revision: u64, len: usize },
    /// Immutable `Arc<[CommandItem]>` identity (data pointer + length), validated
    /// against a stored `Weak` guard to eliminate ABA reuse hazards.
    Shared { ptr: usize, len: usize },
    /// Content hash over lowercased labels for owned `Vec<CommandItem>` without revision.
    ContentHash { hash: u64, len: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FilteredIndicesKey {
    id: ElementId,
    query: SharedString,
    items: ItemsCacheIdentity,
    max_visible: usize,
}

struct CachedFilteredEntry {
    indices: Rc<[usize]>,
    shared_guard: Option<Weak<[CommandItem]>>,
}

const MAX_FILTERED_INDICES_CACHE_ENTRIES: usize = 64;

#[derive(Default)]
struct FilteredIndicesCache {
    entries: FxHashMap<FilteredIndicesKey, CachedFilteredEntry>,
    order: VecDeque<FilteredIndicesKey>,
    #[cfg(test)]
    misses: usize,
    #[cfg(test)]
    content_hashes: usize,
}

thread_local! {
    static FILTERED_INDICES_CACHE: RefCell<FilteredIndicesCache> =
        RefCell::new(FilteredIndicesCache::default());
}

/// A command palette component
#[derive(gpui::IntoElement)]
pub struct CommandPalette {
    id: ElementId,
    items: CommandItems,
    items_revision: Option<u64>,
    placeholder: SharedString,
    query: SharedString,
    selected_index: usize,
    focus_handle: Option<FocusHandle>,
    max_visible: usize,
    on_highlight_change: Option<Box<dyn Fn(usize, &mut Window, &mut App) + 'static>>,
    on_select: Option<Box<dyn Fn(SharedString, &mut Window, &mut App) + 'static>>,
    on_dismiss: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
}

impl CommandPalette {
    /// Create a new command palette
    pub fn new(id: impl Into<ElementId>, items: Vec<CommandItem>) -> Self {
        Self::with_items(id, CommandItems::Owned(items))
    }

    /// Create a new command palette backed by a shared immutable item slice.
    ///
    /// Sharing an `Arc<[CommandItem]>` across frames enables O(1) filter-cache
    /// lookups with zero item cloning and zero per-frame hashing.
    pub fn from_shared(id: impl Into<ElementId>, items: Arc<[CommandItem]>) -> Self {
        Self::with_items(id, CommandItems::Shared(items))
    }

    fn with_items(id: impl Into<ElementId>, items: CommandItems) -> Self {
        Self {
            id: id.into(),
            items,
            items_revision: None,
            placeholder: "Type a command...".into(),
            query: "".into(),
            selected_index: 0,
            focus_handle: None,
            max_visible: 10,
            on_highlight_change: None,
            on_select: None,
            on_dismiss: None,
            aria_label: None,
            aria_role: None,
        }
    }

    /// Supply a monotonic revision token for the item list so filter caching
    /// runs in O(1) without hashing all items on every render.
    pub fn items_revision(mut self, revision: u64) -> Self {
        self.items_revision = Some(revision);
        self
    }

    /// Set placeholder text
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Set the current query text
    pub fn query(mut self, query: impl Into<SharedString>) -> Self {
        self.query = query.into();
        self
    }

    /// Set selected index
    pub fn selected_index(mut self, index: usize) -> Self {
        self.selected_index = index;
        self
    }

    /// Set the focus handle used for keyboard navigation.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Set max visible items
    pub fn max_visible(mut self, max: usize) -> Self {
        self.max_visible = max;
        self
    }

    /// Called when keyboard navigation highlights a different command.
    pub fn on_highlight_change(
        mut self,
        handler: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_highlight_change = Some(Box::new(handler));
        self
    }

    /// Called when a command is selected
    pub fn on_select(
        mut self,
        handler: impl Fn(SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Box::new(handler));
        self
    }

    /// Called when the palette is dismissed
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }

    /// Set an explicit accessible label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (`Dialog`)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Return the indices of items visible for the current query, using a
    /// bounded thread-local cache with O(1) identity checks for shared slices,
    /// caller-supplied revisions, and empty queries.
    fn filtered_indices(&self) -> Rc<[usize]> {
        let items = self.items.as_slice();
        if self.query.is_empty() {
            let count = items.len().min(self.max_visible);
            return (0..count).collect::<Vec<usize>>().into();
        }

        let query_lower: SharedString =
            if self.query.bytes().all(|b| !b.is_ascii_uppercase()) && self.query.is_ascii() {
                self.query.clone()
            } else {
                self.query.to_lowercase().into()
            };

        let (identity, shared_arc) = if let Some(revision) = self.items_revision {
            (
                ItemsCacheIdentity::Revision {
                    revision,
                    len: items.len(),
                },
                None,
            )
        } else if let CommandItems::Shared(arc) = &self.items {
            (
                ItemsCacheIdentity::Shared {
                    ptr: Arc::as_ptr(arc).cast::<CommandItem>().addr(),
                    len: arc.len(),
                },
                Some(arc),
            )
        } else {
            #[cfg(test)]
            FILTERED_INDICES_CACHE.with(|cache| {
                cache.borrow_mut().content_hashes += 1;
            });
            (
                ItemsCacheIdentity::ContentHash {
                    hash: items_filter_hash(items),
                    len: items.len(),
                },
                None,
            )
        };

        let key = FilteredIndicesKey {
            id: self.id.clone(),
            query: query_lower.clone(),
            items: identity,
            max_visible: self.max_visible,
        };

        FILTERED_INDICES_CACHE.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(entry) = cache.entries.get(&key) {
                let valid = match (&entry.shared_guard, shared_arc) {
                    (Some(weak), Some(arc)) => {
                        weak.upgrade().is_some_and(|alive| Arc::ptr_eq(&alive, arc))
                    }
                    (None, None) => true,
                    _ => false,
                };
                if valid {
                    return Rc::clone(&entry.indices);
                }
            }

            #[cfg(test)]
            let () = { cache.misses += 1 };

            let mut indices = Vec::with_capacity(self.max_visible.min(items.len()));
            for (i, item) in items.iter().enumerate() {
                if !item.label_lower.contains(query_lower.as_ref()) {
                    continue;
                }
                indices.push(i);
                if indices.len() >= self.max_visible {
                    break;
                }
            }

            let result: Rc<[usize]> = indices.into();
            let entry = CachedFilteredEntry {
                indices: Rc::clone(&result),
                shared_guard: shared_arc.map(Arc::downgrade),
            };
            if !cache.entries.contains_key(&key) {
                while cache.entries.len() >= MAX_FILTERED_INDICES_CACHE_ENTRIES {
                    let Some(evict) = cache.order.pop_front() else {
                        break;
                    };
                    cache.entries.remove(&evict);
                }
                cache.order.push_back(key.clone());
            }
            cache.entries.insert(key, entry);
            result
        })
    }

    /// Build with theme
    pub fn build_with_theme(self, theme: &CommandPaletteTheme, cx: &mut App) -> Stateful<Div> {
        let palette_id = self.id.clone();
        let filtered = self.filtered_indices();
        let items = self.items.as_slice();
        let focus_handle = self
            .focus_handle
            .clone()
            .unwrap_or_else(|| cx.focus_handle());
        let hover_bg = theme.hover_bg;
        let hover_handler = move |style: gpui::StyleRefinement| style.bg(hover_bg);
        let dismiss_id = (palette_id.clone(), "backdrop");
        let on_highlight_change = self.on_highlight_change.map(std::rc::Rc::new);
        let on_select = self.on_select.map(std::rc::Rc::new);
        let on_dismiss = self.on_dismiss.map(std::rc::Rc::new);

        // Backdrop
        let mut overlay = div()
            .id(palette_id.clone())
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(80.0))
            .bg(theme.backdrop)
            .track_focus(&focus_handle)
            .focusable()
            .on_mouse_down(MouseButton::Left, |_event, _window, _cx| {});

        if on_highlight_change.is_some() || on_select.is_some() || on_dismiss.is_some() {
            let focus_handle_for_key = focus_handle.clone();
            let selected_index = self.selected_index;
            // Only capture metadata for the <= max_visible filtered items rather
            // than cloning all N item ids and disabled flags on every render.
            let visible_items: Rc<[(usize, SharedString, bool)]> = filtered
                .iter()
                .map(|&idx| {
                    let item = &items[idx];
                    (idx, item.id.clone(), item.disabled)
                })
                .collect();
            let on_highlight_change_for_key = on_highlight_change.clone();
            let on_select_for_key = on_select.clone();
            let on_dismiss_for_key = on_dismiss.clone();

            overlay = overlay.on_key_down(
                move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                    if !focus_handle_for_key.is_focused(window) {
                        return;
                    }

                    let Some(action) = DataNavigationAction::from_key(event.keystroke.key.as_str())
                    else {
                        return;
                    };

                    match action {
                        DataNavigationAction::Previous
                        | DataNavigationAction::Next
                        | DataNavigationAction::First
                        | DataNavigationAction::Last => {
                            let enabled_visible: Vec<usize> = visible_items
                                .iter()
                                .filter(|(_, _, disabled)| !*disabled)
                                .map(|(idx, _, _)| *idx)
                                .collect();
                            let selected_enabled_pos = enabled_visible
                                .iter()
                                .position(|&idx| idx == selected_index);
                            let next_index = if let Some(pos) = selected_enabled_pos {
                                DataNavigationState::new(enabled_visible.len())
                                    .selected_index(Some(pos))
                                    .move_selection(action)
                                    .and_then(|next_pos| enabled_visible.get(next_pos).copied())
                            } else {
                                // Current selection is disabled or outside filtered results:
                                // jump to the nearest enabled item in the movement direction.
                                match action {
                                    DataNavigationAction::First => enabled_visible.first().copied(),
                                    DataNavigationAction::Last => enabled_visible.last().copied(),
                                    DataNavigationAction::Next => {
                                        let cur_vis = visible_items
                                            .iter()
                                            .position(|(idx, _, _)| *idx == selected_index);
                                        cur_vis
                                            .and_then(|v| {
                                                visible_items[v + 1..]
                                                    .iter()
                                                    .find(|(_, _, disabled)| !*disabled)
                                                    .map(|(idx, _, _)| *idx)
                                            })
                                            .or_else(|| enabled_visible.first().copied())
                                    }
                                    DataNavigationAction::Previous => {
                                        let cur_vis = visible_items
                                            .iter()
                                            .position(|(idx, _, _)| *idx == selected_index);
                                        cur_vis
                                            .and_then(|v| {
                                                visible_items[..v]
                                                    .iter()
                                                    .rev()
                                                    .find(|(_, _, disabled)| !*disabled)
                                                    .map(|(idx, _, _)| *idx)
                                            })
                                            .or_else(|| enabled_visible.last().copied())
                                    }
                                    _ => None,
                                }
                            };
                            if let Some(next_index) = next_index
                                && next_index != selected_index
                            {
                                cx.stop_propagation();
                                if let Some(ref handler) = on_highlight_change_for_key {
                                    handler(next_index, window, cx);
                                }
                            }
                        }
                        DataNavigationAction::Activate => {
                            // U5 (bugs-20251215.md): `selected_index` is
                            // parent-owned and can go stale when the query
                            // changes — the selected item may no longer be in
                            // the filtered list (rendering highlights nothing
                            // for it). Activating a filtered-out row would fire
                            // `on_select` for an invisible item, so require the
                            // selection to survive the current filter.
                            // Deliberately a no-op rather than falling back to
                            // the first visible item: the user never highlighted
                            // it, and arrow-key navigation is the sanctioned way
                            // to move the selection into view.
                            if let Some((_, id, disabled)) = visible_items
                                .iter()
                                .find(|(idx, _, _)| *idx == selected_index)
                                && !*disabled
                                && let Some(ref handler) = on_select_for_key
                            {
                                cx.stop_propagation();
                                handler(id.clone(), window, cx);
                            }
                        }
                        DataNavigationAction::Dismiss => {
                            if let Some(ref handler) = on_dismiss_for_key {
                                cx.stop_propagation();
                                handler(window, cx);
                            }
                        }
                        _ => {}
                    }
                },
            );
        }

        // Dismiss on backdrop click
        if let Some(handler) = on_dismiss {
            overlay = overlay.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                handler(window, cx);
            });
        }

        // Palette container
        let mut palette = div()
            .id(dismiss_id)
            .w(px(500.0))
            .max_h(px(400.0))
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .rounded(px(12.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            });

        // Search input area
        let input_area = div()
            .w_full()
            .flex()
            .items_center()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(theme.separator)
            .child(if self.query.is_empty() {
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.placeholder_text)
                    .child(self.placeholder.clone())
            } else {
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.input_text)
                    .child(self.query.clone())
            });

        palette = palette.child(input_area);

        // Results list
        let mut results = div()
            .id((palette_id.clone(), "results"))
            .flex_1()
            .flex()
            .flex_col()
            .overflow_y_scroll();

        let mut current_category: Option<SharedString> = None;

        for &i in filtered.iter() {
            let item = &items[i];

            // Category header
            if let Some(cat) = &item.category
                && current_category.as_ref() != Some(cat)
            {
                current_category = Some(cat.clone());
                results = results.child(
                    div()
                        .px_4()
                        .py_1()
                        .text_xs()
                        .font_weight(FontWeight::BOLD)
                        .text_color(theme.meta_text)
                        .child(cat.clone()),
                );
            }

            let is_selected = i == self.selected_index;

            let mut row = div()
                .id(ElementId::from((palette_id.clone(), item.id.clone())))
                .w_full()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .cursor_pointer();

            if is_selected {
                row = row.bg(theme.selected_bg).text_color(theme.selected_text);
            } else if item.disabled {
                row = row.text_color(theme.meta_text).opacity(0.5);
            } else {
                row = row.text_color(theme.item_text).hover(hover_handler);
            }

            if !item.disabled {
                let item_id = item.id.clone();
                let on_select = on_select.clone();
                row = row.on_mouse_up(MouseButton::Left, move |_event, window, cx| {
                    cx.stop_propagation();
                    if let Some(handler) = &on_select {
                        handler(item_id.clone(), window, cx);
                    }
                });
            }

            // Icon
            if let Some(icon) = &item.icon {
                row = row.child(div().w(px(16.0)).child(icon.clone()));
            }

            // Label
            row = row.child(div().flex_1().text_sm().child(item.label.clone()));

            // Shortcut
            if let Some(shortcut) = &item.shortcut {
                row = row.child(
                    div()
                        .text_xs()
                        .text_color(theme.meta_text)
                        .px_2()
                        .py(px(1.0))
                        .bg(theme.separator)
                        .rounded(px(3.0))
                        .child(shortcut.clone()),
                );
            }

            results = results.child(row);
        }

        palette = palette.child(results);

        overlay = overlay.child(palette);

        overlay
    }
}

impl RenderOnce for CommandPalette {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.focus_handle.is_none() {
            let handle = window
                .use_keyed_state((self.id.clone(), "palette-focus"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone();
            self.focus_handle = Some(handle);
        }
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: self
                .aria_label
                .clone()
                .unwrap_or_else(|| self.placeholder.clone()),
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Dialog))
                .state(AriaState::Modal),
        });
        let global_theme = cx.theme();
        let theme = CommandPaletteTheme::from(global_theme);
        self.build_with_theme(&theme, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{CommandItem, CommandPalette};
    use gpui::{
        Context, FocusHandle, IntoElement, ParentElement, Render, Styled, TestAppContext,
        VisualTestContext, Window, div, px,
    };
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Host that renders a palette from raw (id, label) pairs — `CommandItem`
    /// is not `Clone`, so the builder is reconstructed each frame. The focus
    /// handle is host-owned so tests can focus it explicitly; the
    /// `Window::focus_next` route did not reliably land on the palette.
    struct PaletteHost {
        ids: Vec<(&'static str, &'static str)>,
        query: &'static str,
        selected_index: usize,
        focus: FocusHandle,
        selected: Rc<RefCell<Vec<String>>>,
    }

    impl Render for PaletteHost {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let items: Vec<CommandItem> = self
                .ids
                .iter()
                .map(|(id, label)| CommandItem::new(*id, *label))
                .collect();
            let selected = self.selected.clone();
            div().size(px(500.0)).child(
                CommandPalette::new("u5-palette", items)
                    .query(self.query)
                    .selected_index(self.selected_index)
                    .focus_handle(self.focus.clone())
                    .on_select(move |id, _window, _cx| {
                        selected.borrow_mut().push(id.to_string());
                    }),
            )
        }
    }

    /// Render the palette with query "beta" (filters the three items down to
    /// index 1), the given `selected_index`, focus its handle, press Enter,
    /// and return the ids `on_select` fired with. The explicit focus assert
    /// keeps the negative test from passing vacuously when dispatch is
    /// broken — the positive-path test pairs with it for the same reason.
    fn palette_enter_selection(
        cx: &mut TestAppContext,
        selected_index: usize,
    ) -> Rc<RefCell<Vec<String>>> {
        let selected: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
        let selected_for_window = selected.clone();
        let focus = cx.update(|cx| cx.focus_handle());
        let focus_for_window = focus.clone();
        let window = cx.add_window(move |_, _| PaletteHost {
            ids: vec![("alpha", "Alpha"), ("beta", "Beta"), ("gamma", "Gamma")],
            query: "beta",
            selected_index,
            focus: focus_for_window,
            selected: selected_for_window,
        });
        let mut vcx = VisualTestContext::from_window(window.into(), cx);
        vcx.run_until_parked();

        vcx.update(|window, app| window.focus(&focus, app));
        vcx.run_until_parked();
        assert!(
            vcx.update(|window, _| focus.is_focused(window)),
            "palette focus handle must accept focus in the test harness"
        );

        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();

        selected
    }

    /// U5 (bugs-20251215.md): `selected_index` is parent-owned and can go
    /// stale when the query changes. Item 0 ("alpha") is filtered out by the
    /// query "beta" — rendering highlights nothing for it (the `i ==
    /// selected_index` comparison only runs over filtered indices) — yet
    /// Enter still fired `on_select` for the invisible row.
    #[gpui::test]
    fn enter_does_not_activate_an_item_filtered_out(cx: &mut TestAppContext) {
        let selected = palette_enter_selection(cx, 0);
        assert!(
            selected.borrow().is_empty(),
            "Enter must not activate a filtered-out item, got {:?}",
            selected.borrow()
        );
    }

    /// Positive-path characterization: when the selection survives the
    /// filter (item 1 "beta" matches the query "beta"), Enter must fire
    /// `on_select`. Pairs with the negative test so a broken focus/dispatch
    /// harness cannot make the negative test pass vacuously.
    #[gpui::test]
    fn enter_activates_the_selected_item_when_it_survives_the_filter(cx: &mut TestAppContext) {
        let selected = palette_enter_selection(cx, 1);
        assert_eq!(
            selected.borrow().as_slice(),
            ["beta"],
            "Enter must activate the highlighted item"
        );
    }

    #[test]
    fn command_item_caches_lowercase_label() {
        let item = CommandItem::new("open", "Open File");
        assert_eq!(item.label_lower.as_ref(), "open file");

        let renamed = CommandItem::new("save", "Save").label("Save As...");
        assert_eq!(renamed.label_lower.as_ref(), "save as...");
    }

    #[test]
    fn command_palette_builder_records_keyboard_navigation_handlers() {
        let palette = CommandPalette::new(
            "commands",
            vec![
                CommandItem::new("open", "Open File"),
                CommandItem::new("save", "Save").disabled(true),
            ],
        )
        .selected_index(1)
        .on_highlight_change(|_, _, _| {})
        .on_select(|_, _, _| {})
        .on_dismiss(|_, _| {});

        assert_eq!(palette.selected_index, 1);
        assert!(palette.on_highlight_change.is_some());
        assert!(palette.on_select.is_some());
        assert!(palette.on_dismiss.is_some());
        assert!(palette.items[1].disabled);
    }

    #[test]
    fn shared_items_and_revision_cache_skip_item_hashing() {
        use super::FILTERED_INDICES_CACHE;
        use std::sync::Arc;

        let shared: Arc<[CommandItem]> = Arc::from(vec![
            CommandItem::new("open", "Open File"),
            CommandItem::new("save", "Save File"),
            CommandItem::new("close", "Close Tab"),
        ]);

        let (hashes_before, misses_before) =
            FILTERED_INDICES_CACHE.with(|c| (c.borrow().content_hashes, c.borrow().misses));
        let p1 =
            CommandPalette::from_shared("shared-cache-test", Arc::clone(&shared)).query("file");
        let idx1 = p1.filtered_indices();
        let p2 =
            CommandPalette::from_shared("shared-cache-test", Arc::clone(&shared)).query("file");
        let idx2 = p2.filtered_indices();
        let (hashes_after, misses_after) =
            FILTERED_INDICES_CACHE.with(|c| (c.borrow().content_hashes, c.borrow().misses));

        assert_eq!(idx1.as_ref(), &[0, 1]);
        assert_eq!(idx2.as_ref(), &[0, 1]);
        assert!(Rc::ptr_eq(&idx1, &idx2));
        assert_eq!(hashes_after, hashes_before, "Arc slice must not hash items");
        assert_eq!(
            misses_after,
            misses_before + 1,
            "second call must hit cache"
        );

        let rev_hashes_before = FILTERED_INDICES_CACHE.with(|c| c.borrow().content_hashes);
        let r1 = CommandPalette::new(
            "rev-cache-test",
            vec![
                CommandItem::new("a", "Alpha"),
                CommandItem::new("b", "Beta"),
            ],
        )
        .items_revision(7)
        .query("beta");
        let r_idx1 = r1.filtered_indices();
        let r2 = CommandPalette::new(
            "rev-cache-test",
            vec![
                CommandItem::new("a", "Alpha"),
                CommandItem::new("b", "Beta"),
            ],
        )
        .items_revision(7)
        .query("beta");
        let r_idx2 = r2.filtered_indices();
        let rev_hashes_after = FILTERED_INDICES_CACHE.with(|c| c.borrow().content_hashes);

        assert_eq!(r_idx1.as_ref(), &[1]);
        assert!(Rc::ptr_eq(&r_idx1, &r_idx2));
        assert_eq!(
            rev_hashes_after, rev_hashes_before,
            "items_revision must skip content hashing"
        );
    }
}
