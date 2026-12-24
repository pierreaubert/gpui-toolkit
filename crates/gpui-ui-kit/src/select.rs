//! Select/Dropdown component
//!
//! A dropdown select component for choosing from options with theming support.
//!
//! Features:
//! - Keyboard navigation:
//!   - Arrow Up/Down: navigate options
//!   - Enter: select highlighted option
//!   - Escape: close dropdown
//!   - Space: toggle dropdown open/closed
//! - Mouse support: click to toggle, hover to highlight
//!
//! Note: Uses `deferred()` to ensure dropdown renders on top of other content.

use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::theme::ThemeExt;
use gpui::prelude::{
    FluentBuilder, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled,
};
use gpui::{
    App, Div, ElementId, FocusHandle, FontWeight, MouseButton, ScrollHandle, SharedString,
    Subscription, Window, WindowId, deferred, div, px, rems,
};
use gpui_design::DesignSystem;
use std::sync::Arc;
use rustc_hash::FxHashMap;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::Hash;
use std::rc::Rc;

type SelectToggleHandler = Rc<Box<dyn Fn(bool, &mut Window, &mut App) + 'static>>;
type SelectFocusSubEntry = (WindowId, Rc<RefCell<Option<SelectToggleHandler>>>, Subscription);

const MAX_SELECT_FOCUS_ENTRIES: usize = 1024;

/// Bounded `FxHashMap` with FIFO eviction so reaching capacity evicts only the
/// oldest entry instead of triggering a cache-cliff full `.clear()`.
struct BoundedSelectCache<K, V> {
    map: FxHashMap<K, V>,
    order: VecDeque<K>,
    capacity: usize,
}

impl<K: Eq + Hash + Clone, V> BoundedSelectCache<K, V> {
    fn new(capacity: usize) -> Self {
        Self {
            map: FxHashMap::default(),
            order: VecDeque::new(),
            capacity,
        }
    }

    fn get(&self, key: &K) -> Option<&V> {
        self.map.get(key)
    }

    fn evict_one_if_full(&mut self) {
        while self.map.len() >= self.capacity {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if self.map.remove(&oldest).is_some() {
                break;
            }
        }
    }

    fn get_or_insert_with(&mut self, key: K, f: impl FnOnce() -> V) -> &V {
        if !self.map.contains_key(&key) {
            self.evict_one_if_full();
            self.order.push_back(key.clone());
            self.map.insert(key.clone(), f());
        }
        self.map.get(&key).expect("entry just ensured")
    }

    fn insert(&mut self, key: K, value: V) -> Option<V> {
        if let Some(existing) = self.map.get_mut(&key) {
            return Some(std::mem::replace(existing, value));
        }
        self.evict_one_if_full();
        self.order.push_back(key.clone());
        self.map.insert(key, value)
    }
}

thread_local! {
    static SELECT_FOCUS_HANDLES: RefCell<BoundedSelectCache<ElementId, FocusHandle>> =
        RefCell::new(BoundedSelectCache::new(MAX_SELECT_FOCUS_ENTRIES));
    static SELECT_FOCUS_SUBS: RefCell<BoundedSelectCache<ElementId, SelectFocusSubEntry>> =
        RefCell::new(BoundedSelectCache::new(MAX_SELECT_FOCUS_ENTRIES));
    static SELECT_SCROLL_HANDLES: RefCell<BoundedSelectCache<ElementId, ScrollHandle>> =
        RefCell::new(BoundedSelectCache::new(MAX_SELECT_FOCUS_ENTRIES));
    static SELECT_OPEN_STATES: RefCell<BoundedSelectCache<ElementId, bool>> =
        RefCell::new(BoundedSelectCache::new(MAX_SELECT_FOCUS_ENTRIES));
    /// Last measured dropdown placement per select id:
    /// (open upward, height cap px), refreshed by the trigger canvas
    /// every frame so the menu flips before it would clip.
    static SELECT_PLACEMENTS: RefCell<BoundedSelectCache<ElementId, (bool, f32)>> =
        RefCell::new(BoundedSelectCache::new(MAX_SELECT_FOCUS_ENTRIES));
}

/// Decide dropdown direction and height cap from the trigger's
/// position in the window. Opens downward unless the space below is
/// short and above is larger; the cap keeps the menu inside the
/// window with a small margin on the chosen side.
pub fn dropdown_placement(
    viewport_height: f32,
    trigger_top: f32,
    trigger_bottom: f32,
    max_height: f32,
) -> (bool, f32) {
    const MARGIN: f32 = 8.0;
    let below = (viewport_height - trigger_bottom - MARGIN).max(0.0);
    let above = (trigger_top - MARGIN).max(0.0);
    if below >= max_height {
        (false, max_height)
    } else if above > below {
        (true, max_height.min(above))
    } else {
        (false, max_height.min(below))
    }
}

mod select_option;
mod select_size;
#[cfg(test)]
mod tests;
mod types;

pub use select_option::SelectOption;
pub use select_size::SelectSize;
pub use types::SelectTheme;
/// A select dropdown component with theming support
#[derive(gpui::IntoElement)]
pub struct Select {
    id: ElementId,
    focus_handle: Option<FocusHandle>,
    options: Vec<SelectOption>,
    option_ids: Vec<ElementId>,
    selected: Option<SharedString>,
    selected_label: Option<SharedString>,
    placeholder: Option<SharedString>,
    label: Option<SharedString>,
    size: SelectSize,
    disabled: bool,
    is_open: bool,
    highlighted_index: Option<usize>,
    dropdown_max_height: f32,
    width: Option<f32>,
    theme: Option<SelectTheme>,
    design: Option<Arc<DesignSystem>>,
    on_change: Option<Box<dyn Fn(&SharedString, &mut Window, &mut App) + 'static>>,
    on_toggle: Option<Box<dyn Fn(bool, &mut Window, &mut App) + 'static>>,
    on_highlight: Option<Box<dyn Fn(Option<usize>, &mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
}

impl Select {
    /// Create a new select
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            focus_handle: None,
            options: Vec::new(),
            option_ids: Vec::new(),
            selected: None,
            selected_label: None,
            placeholder: None,
            label: None,
            size: SelectSize::default(),
            disabled: false,
            is_open: false,
            highlighted_index: None,
            dropdown_max_height: 200.0,
            width: None,
            theme: None,
            design: None,
            on_change: None,
            on_toggle: None,
            on_highlight: None,
            aria_label: None,
            aria_role: None,
        }
    }

    /// Refresh the cached selected label from the current value and options.
    fn refresh_selected_label(&mut self) {
        // Fall back to the value itself so lazily built option lists
        // still expose the current value (display and a11y name).
        self.selected_label = self.selected.as_ref().map(|val| {
            self.options
                .iter()
                .find(|o| &o.value == val)
                .map_or_else(|| val.clone(), |o| o.label.clone())
        });
    }

    /// Refresh the stable element IDs for each option.
    fn refresh_option_ids(&mut self) {
        let base: SharedString = match &self.id {
            ElementId::Name(name) => name.clone(),
            other => other.to_string().into(),
        };
        self.option_ids = (0..self.options.len())
            .map(|idx| ElementId::named_usize(base.clone(), idx))
            .collect();
    }

    /// Supply the trigger's focus handle for programmatic focus and focus groups.
    /// If omitted, the select retains its own handle by element ID.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Set the trigger width in pixels, overriding its default minimum.
    ///
    /// Use this for constrained table or controller cells. Nonfinite widths are
    /// ignored; negative widths are clamped to zero. The popup retains its own
    /// content sizing and is at least as wide as the trigger.
    ///
    /// # Examples
    /// ```
    /// use gpui_ui_kit::Select;
    /// let select = Select::new("compact-choice").width(96.0);
    /// ```
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.is_finite().then_some(width.max(0.0));
        self
    }

    /// Set options
    pub fn options(mut self, options: Vec<SelectOption>) -> Self {
        self.options = options;
        self.refresh_selected_label();
        self.refresh_option_ids();
        self
    }

    /// Set selected value
    pub fn selected(mut self, value: impl Into<SharedString>) -> Self {
        self.selected = Some(value.into());
        self.refresh_selected_label();
        self
    }

    /// Set placeholder
    pub fn placeholder(mut self, placeholder: impl Into<SharedString>) -> Self {
        self.placeholder = Some(placeholder.into());
        self
    }

    /// Set label
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Set size
    pub fn size(mut self, size: SelectSize) -> Self {
        self.size = size;
        self
    }

    /// Set disabled state
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set open state (for controlled component)
    pub fn is_open(mut self, is_open: bool) -> Self {
        self.is_open = is_open;
        self
    }

    /// Set highlighted index (for keyboard navigation)
    pub fn highlighted_index(mut self, index: Option<usize>) -> Self {
        self.highlighted_index = index;
        self
    }

    /// Maximum height of the open options list before it scrolls.
    pub fn dropdown_max_height(mut self, height: f32) -> Self {
        self.dropdown_max_height = height.max(1.0);
        self
    }

    /// Set theme
    pub fn theme(mut self, theme: SelectTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Override the design system used for control height and spacing tokens.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set change handler
    pub fn on_change(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Set toggle handler (called when trigger is clicked)
    pub fn on_toggle(mut self, handler: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Box::new(handler));
        self
    }

    /// Set highlight handler (called when highlighted option changes during keyboard navigation)
    pub fn on_highlight(
        mut self,
        handler: impl Fn(Option<usize>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_highlight = Some(Box::new(handler));
        self
    }

    /// Set an explicit ARIA label
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Combobox)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Build into element
    fn build(self, theme: &SelectTheme, window: &mut Window, cx: &mut App) -> Div {
        let native_label = {
            let base = self
                .aria_label
                .clone()
                .or_else(|| self.label.clone())
                .or_else(|| self.placeholder.clone())
                .unwrap_or_default();
            // Native comboboxes expose their value in the accessible name.
            match &self.selected_label {
                Some(selected) if !base.is_empty() => {
                    SharedString::from(format!("{base}: {selected}"))
                }
                _ => base,
            }
        };
        let native_props = AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Combobox))
            .state(AriaState::Expanded(self.is_open))
            .maybe_state(self.disabled, AriaState::Disabled);
        let design = crate::design::resolve_design(self.design.clone(), cx);
        let min_height = crate::ComponentSize::from(self.size).control_height_rems(&design);
        let py = match self.size {
            SelectSize::Xs => rems(design.spacing.control_padding_y * 0.25 / 16.0),
            SelectSize::Sm => rems(design.spacing.control_padding_y * 0.35 / 16.0),
            SelectSize::Md => rems(design.spacing.control_padding_y * 0.5 / 16.0),
            SelectSize::Lg => rems(design.spacing.control_padding_y * 0.75 / 16.0),
        };

        let mut container = div().relative().flex().flex_col().gap_1();

        // Cached selected label is maintained by options()/selected().

        // Select trigger
        let border_color = if self.is_open {
            theme.trigger_border_focused
        } else {
            theme.trigger_border
        };

        // Clone ID for use in dropdown (self.id is moved to trigger)
        let dropdown_id = self.id.clone();

        // Get or create a stable FocusHandle for this select element.
        // Without this, window.focus() cannot be called and keyboard events
        // never reach the trigger after a mouse click.
        let focus_handle = self.focus_handle.unwrap_or_else(|| {
            SELECT_FOCUS_HANDLES.with(|handles| {
                handles
                    .borrow_mut()
                    .get_or_insert_with(self.id.clone(), || cx.focus_handle())
                    .clone()
            })
        });
        let scroll_handle = SELECT_SCROLL_HANDLES.with(|handles| {
            handles
                .borrow_mut()
                .get_or_insert_with(dropdown_id.clone(), ScrollHandle::default)
                .clone()
        });

        // Borrow the global theme's font family in a scoped block so the
        // mutable `cx` usage in `on_focus_out` does not conflict.
        let font_family = {
            let global_theme = cx.theme();
            global_theme.font_family.clone()
        };

        // Label
        if let Some(label) = self.label {
            container = container.child(
                div()
                    .font_family(font_family.clone())
                    .text_sm()
                    .text_color(theme.label_color)
                    .font_weight(FontWeight::MEDIUM)
                    .child(label),
            );
        }

        let mut trigger = div()
            .id(self.id)
            .font_family(font_family.clone())
            .track_focus_element(&focus_handle)
            .flex()
            .items_center()
            .justify_between()
            .min_h(min_height)
            .px_3()
            .when(self.width.is_some(), gpui::Styled::px_1)
            .py(py)
            .min_w(px(self.width.unwrap_or(120.0)))
            .when_some(self.width, |trigger, width| trigger.w(px(width)))
            .bg(theme.trigger_bg)
            .border_1()
            .border_color(border_color)
            .rounded_md()
            .cursor_pointer()
            .focusable();

        // Apply text size
        trigger = match self.size {
            SelectSize::Xs => trigger.text_xs(),
            SelectSize::Sm => trigger.text_xs(),
            SelectSize::Md => trigger.text_sm(),
            SelectSize::Lg => trigger.text_base(),
        };

        // Convert handlers to Rc upfront so we can use them in closures
        let on_toggle_rc = self.on_toggle.map(std::rc::Rc::new);
        let on_change_rc = self.on_change.map(std::rc::Rc::new);
        let on_highlight_rc = self.on_highlight.map(std::rc::Rc::new);

        // Reuse the focus-out subscription across renders on the same window,
        // updating only the shared callback cell so no Subscription churn occurs.
        if let Some(ref toggle_handler) = on_toggle_rc {
            let window_id = window.window_handle().window_id();
            SELECT_FOCUS_SUBS.with(|subs| {
                let mut subs = subs.borrow_mut();
                if let Some((stored_wid, slot, _)) = subs.get(&dropdown_id)
                    && *stored_wid == window_id
                {
                    *slot.borrow_mut() = Some(toggle_handler.clone());
                    return;
                }
                let slot: Rc<RefCell<Option<SelectToggleHandler>>> =
                    Rc::new(RefCell::new(Some(toggle_handler.clone())));
                let slot_for_blur = Rc::clone(&slot);
                let sub = window.on_focus_out(&focus_handle, cx, move |_event, window, cx| {
                    let cb = slot_for_blur.borrow().clone();
                    if let Some(handler) = cb {
                        handler(false, window, cx);
                    }
                });
                subs.insert(dropdown_id.clone(), (window_id, slot, sub));
            });
        } else {
            SELECT_FOCUS_SUBS.with(|subs| {
                if let Some((_, slot, _)) = subs.borrow().get(&dropdown_id) {
                    *slot.borrow_mut() = None;
                }
            });
        }

        let currently_open = self.is_open;
        let disabled_flags: Vec<bool> = self.options.iter().map(|o| o.disabled).collect();
        let initial_highlight = self
            .options
            .iter()
            .position(|option| !option.disabled && Some(&option.value) == self.selected.as_ref())
            .or_else(|| self.options.iter().position(|option| !option.disabled));
        let current_highlight = self.highlighted_index;
        let just_opened = SELECT_OPEN_STATES.with(|states| {
            let was_open = states
                .borrow_mut()
                .insert(dropdown_id.clone(), self.is_open)
                .unwrap_or(false);
            self.is_open && !was_open
        });
        if just_opened && let Some(index) = current_highlight.or(initial_highlight) {
            scroll_handle.scroll_to_item(index);
        }
        let highlighted_option = current_highlight
            .and_then(|idx| self.options.get(idx).map(|o| (o.value.clone(), o.disabled)));

        if self.disabled {
            trigger = trigger.opacity(0.5).cursor_not_allowed();
        } else {
            let hover_border = theme.trigger_border_hover;
            trigger = trigger.hover(move |s| s.border_color(hover_border));

            // Mouse click handler - use on_mouse_down for more reliable response.
            // B1 fix: call window.focus() so the trigger receives keyboard events.
            let focus_handle_for_click = focus_handle.clone();
            let toggle_for_click = on_toggle_rc.clone();
            trigger = trigger.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&focus_handle_for_click, cx);
                if let Some(ref handler) = toggle_for_click {
                    (handler)(!currently_open, window, cx);
                }
            });

            let toggle_for_a11y = on_toggle_rc.clone();
            trigger =
                trigger.on_a11y_action(gpui::AccessibleAction::Click, move |_data, window, cx| {
                    if let Some(ref handler) = toggle_for_a11y {
                        handler(!currently_open, window, cx);
                    }
                });

            // Keyboard handler.
            // B2 fix: keyboard handling is always attached (not gated on on_toggle).
            // B3 fix: cx.stop_propagation() is only called for keys we actually handle.
            {
                let toggle_rc = on_toggle_rc.clone();
                let change_rc = on_change_rc.clone();
                let highlight_rc = on_highlight_rc.clone();
                let scroll_for_keys = scroll_handle.clone();
                trigger = trigger.on_key_down(move |event, window, cx| {
                    let handled = match event.keystroke.key.as_str() {
                        "space" | " " => {
                            if let Some(ref handler) = toggle_rc {
                                handler(!currently_open, window, cx);
                            }
                            true
                        }
                        "escape" if currently_open => {
                            if let Some(ref handler) = toggle_rc {
                                handler(false, window, cx);
                            }
                            true
                        }
                        "enter" if currently_open => {
                            if let Some((ref value, disabled)) = highlighted_option
                                && !disabled
                            {
                                if let Some(ref change_handler) = change_rc {
                                    change_handler(value, window, cx);
                                }
                                if let Some(ref handler) = toggle_rc {
                                    handler(false, window, cx);
                                }
                            }
                            true
                        }
                        "enter" => {
                            if let Some(ref handler) = toggle_rc {
                                handler(true, window, cx);
                            }
                            if let Some(ref handler) = highlight_rc {
                                handler(initial_highlight, window, cx);
                            }
                            true
                        }
                        "down" | "up" if currently_open => {
                            let len = disabled_flags.len();
                            let step_down = event.keystroke.key == "down";
                            let new_idx = if len == 0 {
                                None
                            } else {
                                let start = match current_highlight {
                                    Some(idx) if step_down => (idx + 1) % len,
                                    Some(idx) => (idx + len - 1) % len,
                                    None if step_down => 0,
                                    None => len - 1,
                                };
                                (0..len)
                                    .map(|offset| {
                                        if step_down {
                                            (start + offset) % len
                                        } else {
                                            (start + len - (offset % len)) % len
                                        }
                                    })
                                    .find(|&candidate| !disabled_flags[candidate])
                            };
                            if let Some(ref highlight_handler) = highlight_rc {
                                highlight_handler(new_idx, window, cx);
                            }
                            if let Some(index) = new_idx {
                                scroll_for_keys.scroll_to_item(index);
                                window.refresh();
                            }
                            true
                        }
                        _ => false,
                    };
                    if handled {
                        cx.stop_propagation();
                    }
                });
            }
        }

        // Display value or placeholder
        let display_text = if let Some(label) = self.selected_label {
            div().text_color(theme.text_color).child(label)
        } else if let Some(placeholder) = self.placeholder {
            div().text_color(theme.placeholder_color).child(placeholder)
        } else {
            div().text_color(theme.placeholder_color).child("Select...")
        };

        trigger = trigger
            .debug_selector(|| format!("{dropdown_id}-trigger"))
            .child(
                display_text
                    .debug_selector(|| format!("{dropdown_id}-label"))
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis(),
            );

        // Measure the trigger in window coordinates so the dropdown
        // can flip upward instead of clipping at the window bottom.
        let placement_id = dropdown_id.clone();
        let max_height = self.dropdown_max_height;
        trigger = trigger.relative().child(
            gpui::canvas(
                move |bounds, window, _cx| {
                    let placement = dropdown_placement(
                        window.viewport_size().height.into(),
                        bounds.top().into(),
                        bounds.bottom().into(),
                        max_height,
                    );
                    SELECT_PLACEMENTS.with(|placements| {
                        placements
                            .borrow_mut()
                            .insert(placement_id.clone(), placement);
                    });
                },
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        );

        // Dropdown arrow (font-independent vector triangle so minimal-font WASM never renders tofu)
        let arrow_color = theme.arrow_color;
        trigger = trigger.child(
            div()
                .debug_selector(|| format!("{dropdown_id}-arrow"))
                .flex_shrink_0()
                .w(px(8.0))
                .h(px(6.0))
                .child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _cx| {
                            let mut path = gpui::PathBuilder::fill();
                            path.move_to(gpui::point(bounds.left(), bounds.top() + px(0.5)));
                            path.line_to(gpui::point(bounds.right(), bounds.top() + px(0.5)));
                            path.line_to(gpui::point(
                                bounds.left() + bounds.size.width * 0.5,
                                bounds.bottom() - px(0.5),
                            ));
                            path.close();
                            if let Ok(built) = path.build() {
                                window.paint_path(built, arrow_color);
                            }
                        },
                    )
                    .size_full(),
                ),
        );

        let trigger_debug_id = dropdown_id.clone();
        container = container.child(
            div()
                .debug_selector(move || trigger_debug_id.to_string())
                .child(apply_native_accessibility(
                    trigger,
                    native_label,
                    &native_props,
                )),
        );

        // Dropdown menu (only shown when open)
        // Use deferred() to ensure the dropdown renders on top of other content
        if self.is_open {
            let mut options_list = div().py_1();

            for (idx, option) in self.options.iter().enumerate() {
                let is_selected = self.selected.as_ref() == Some(&option.value);
                let is_highlighted = self.highlighted_index == Some(idx);
                let option_value = option.value.clone();

                // L4 fix: scope option IDs to parent to avoid collision when
                // multiple Select components exist on the same screen.
                // Option IDs are precomputed when options change, so render no
                // longer performs a per-option to_string allocation.
                let option_id = self.option_ids[idx].clone();
                let option_debug_id = option_id.clone();
                let mut option_el = div()
                    .id(option_id)
                    .debug_selector(move || option_debug_id.to_string())
                    .role(gpui::Role::ListBoxOption)
                    .aria_label(option.label.clone())
                    .aria_selected(is_selected)
                    .px_3()
                    .py(px(6.0))
                    .cursor_pointer();

                // Apply text size
                option_el = match self.size {
                    SelectSize::Xs => option_el.text_xs(),
                    SelectSize::Sm => option_el.text_xs(),
                    SelectSize::Md => option_el.text_sm(),
                    SelectSize::Lg => option_el,
                };

                if option.disabled {
                    option_el = option_el
                        .bg(theme.dropdown_bg)
                        .text_color(theme.disabled_color)
                        .cursor_not_allowed();
                } else {
                    // Apply styling based on state
                    if is_selected {
                        option_el = option_el
                            .bg(theme.selected_bg)
                            .text_color(theme.selected_text_color);
                    } else if is_highlighted {
                        // Highlight option for keyboard navigation
                        option_el = option_el
                            .bg(theme.option_hover_bg)
                            .text_color(theme.option_text_color);
                    } else {
                        let hover_bg = theme.option_hover_bg;
                        option_el = option_el
                            .bg(theme.dropdown_bg)
                            .text_color(theme.option_text_color)
                            .hover(move |s| s.bg(hover_bg));
                    }

                    // Add click handler for ALL non-disabled options
                    let change_handler = on_change_rc.clone();
                    let toggle_handler = on_toggle_rc.clone();
                    option_el =
                        option_el.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                            // Call change handler if provided
                            if let Some(ref handler) = change_handler {
                                handler(&option_value, window, cx);
                            }
                            // Close the dropdown
                            if let Some(ref handler) = toggle_handler {
                                handler(false, window, cx);
                            }
                        });
                }

                option_el = option_el.child(option.label.clone());
                options_list = options_list.child(option_el);
            }

            // Options scroll inside a ScrollArea so the overflow is
            // visible (thumb) instead of a bare clipping div.
            let (open_up, height_cap) = SELECT_PLACEMENTS.with(|placements| {
                placements
                    .borrow()
                    .get(&dropdown_id)
                    .copied()
                    .unwrap_or((false, self.dropdown_max_height))
            });
            let mut dropdown = div()
                .id((dropdown_id.clone(), "dropdown"))
                .font_family(font_family.clone())
                .absolute()
                .left_0()
                .min_w_full(); // Ensure dropdown is at least as wide as trigger
            dropdown = if open_up {
                dropdown.bottom_full().mb_1()
            } else {
                dropdown.top_full().mt_1()
            };
            let mut dropdown = dropdown
                .bg(theme.dropdown_bg)
                .border_1()
                .border_color(theme.dropdown_border)
                .rounded_md()
                .shadow_lg()
                .overflow_hidden()
                .child(
                    crate::scroll_area::ScrollArea::new(
                        (dropdown_id, "dropdown-scroll"),
                        options_list,
                    )
                    .max_height(px(height_cap))
                    .track_scroll(&scroll_handle),
                )
                .occlude(); // Block mouse events from passing through

            // Backdrop overlay to catch outside clicks and close the dropdown
            let toggle_for_backdrop = on_toggle_rc.clone();
            let backdrop = div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                move |_event, window, cx| {
                    if let Some(ref handler) = toggle_for_backdrop {
                        handler(false, window, cx);
                    }
                },
            );

            // Stop propagation on the dropdown so clicks inside it don't reach the backdrop
            dropdown = dropdown.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            });

            container = container.child(deferred(backdrop).with_priority(0));
            container = container.child(deferred(dropdown).with_priority(1));
        }

        container
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Register in accessibility tree. The accessible name carries
        // the current value ("Speaker: KEF R3") like a native combobox.
        let base_label = self
            .aria_label
            .clone()
            .or_else(|| self.label.clone())
            .or_else(|| self.placeholder.clone())
            .unwrap_or_default();
        let effective_label = match &self.selected_label {
            Some(selected) if !base_label.is_empty() => {
                SharedString::from(format!("{base_label}: {selected}"))
            }
            _ => base_label,
        };
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: effective_label,
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Combobox))
                .state(AriaState::Expanded(self.is_open))
                .maybe_state(self.disabled, AriaState::Disabled),
        });

        // Expose the open menu's options to assistive technology
        // (and to a11y tree snapshots in tests), one node per option.
        if self.is_open {
            for (idx, option) in self.options.iter().enumerate() {
                let is_selected = self.selected.as_ref() == Some(&option.value);
                cx.register_accessible(AccessibilityNode {
                    element_id: self.option_ids[idx].clone(),
                    label: option.label.clone(),
                    props: AriaProps::with_role(AriaRole::Option)
                        .state(AriaState::Selected(is_selected))
                        .maybe_state(option.disabled, AriaState::Disabled),
                });
            }
        }

        let theme = self
            .theme
            .clone()
            .unwrap_or_else(|| SelectTheme::from(cx.theme()));

        self.build(&theme, window, cx)
    }
}
