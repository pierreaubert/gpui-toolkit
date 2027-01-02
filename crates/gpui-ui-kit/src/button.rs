//! Button component with variants and sizes
//!
//! Provides a flexible button component with different visual styles.

use crate::accessibility::{
    AccessibilityExt, AccessibilityNode, AriaProps, AriaRole, AriaState, apply_native_accessibility,
};
use crate::theme::{ThemeExt, glow_shadow};
use gpui::prelude::{
    InteractiveElement, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement, Styled,
};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, FocusHandle, KeyDownEvent, KeyboardClickEvent,
    Rems, Rgba, ScrollAnchor, SharedString, Stateful, Window, WindowId, div, rems,
};
use gpui_design::DesignSystem;
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

thread_local! {
    /// Bounded pre-registration table for callers of `Button::focus_handle_for`
    /// before a button renders; consumed into window-scoped keyed state on init.
    static BUTTON_FOCUS_HANDLES: RefCell<FxHashMap<ElementId, FocusHandle>> =
        RefCell::new(FxHashMap::default());
    static BUTTON_SCROLL_ANCHORS: RefCell<FxHashMap<(WindowId, ElementId), ScrollAnchor>> =
        RefCell::new(FxHashMap::default());
    static BUTTON_WINDOW_CLEANUP_HOOKS: RefCell<FxHashSet<WindowId>> =
        RefCell::new(FxHashSet::default());
}

const MAX_BUTTON_SCROLL_ANCHORS: usize = 1024;

struct ButtonKeyedState {
    focus_handle: FocusHandle,
    scroll_anchor: Option<ScrollAnchor>,
}

fn ensure_button_window_cleanup(window_id: WindowId, cx: &mut App) {
    let needs_hook = BUTTON_WINDOW_CLEANUP_HOOKS.with(|hooks| hooks.borrow_mut().insert(window_id));
    if needs_hook {
        std::mem::forget(cx.on_window_closed(move |_cx, closed_id| {
            if closed_id == window_id {
                BUTTON_WINDOW_CLEANUP_HOOKS.with(|hooks| {
                    hooks.borrow_mut().remove(&closed_id);
                });
                BUTTON_SCROLL_ANCHORS.with(|anchors| {
                    anchors.borrow_mut().retain(|(wid, _), _| *wid != closed_id);
                });
            }
        }));
    }
}

fn set_button_scroll_anchor_for_window(
    window_id: WindowId,
    id: &ElementId,
    anchor: Option<&ScrollAnchor>,
) {
    let key = (window_id, id.clone());
    BUTTON_SCROLL_ANCHORS.with(|anchors| {
        let mut anchors = anchors.borrow_mut();
        if let Some(anchor) = anchor {
            if !anchors.contains_key(&key) {
                while anchors.len() >= MAX_BUTTON_SCROLL_ANCHORS {
                    if let Some(evicted) = anchors.keys().next().cloned() {
                        anchors.remove(&evicted);
                    } else {
                        break;
                    }
                }
            }
            anchors.insert(key, anchor.clone());
        } else {
            anchors.remove(&key);
        }
    });
}

mod button_size;
mod misc;
mod types;

pub use button_size::ButtonSize;
use misc::{button_focus_handle, take_preregistered_button_focus_handle};
pub use types::{ButtonTheme, ButtonVariant};

/// A styled button component
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    size: ButtonSize,
    disabled: bool,
    selected: bool,
    /// Disclosure expanded state (`aria-expanded`). `None` (default) omits
    /// the state so plain buttons and toggle buttons keep selected/pressed
    /// semantics; set it for disclosure controls like accordion headers.
    expanded: Option<bool>,
    full_width: bool,
    align_left: bool,
    width: Option<Rems>,
    min_width: Option<Rems>,
    icon_left: Option<SharedString>,
    custom_icon_left: Option<AnyElement>,
    icon_right: Option<SharedString>,
    custom_icon_right: Option<AnyElement>,
    focus_handle: Option<FocusHandle>,
    theme: Option<ButtonTheme>,
    design: Option<Arc<DesignSystem>>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
    scroll_anchor: Option<ScrollAnchor>,
}

impl Button {
    /// The stable focus handle used by a button with this ID.
    pub fn focus_handle_for(id: impl Into<ElementId>, cx: &mut App) -> FocusHandle {
        button_focus_handle(&id.into(), cx)
    }
    /// Create a new button with a label
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::default(),
            size: ButtonSize::default(),
            disabled: false,
            selected: false,
            expanded: None,
            full_width: false,
            align_left: false,
            width: None,
            min_width: None,
            icon_left: None,
            custom_icon_left: None,
            icon_right: None,
            custom_icon_right: None,
            focus_handle: None,
            theme: None,
            design: None,
            on_click: None,
            aria_label: None,
            aria_role: None,
            scroll_anchor: None,
        }
    }

    /// Set the button variant
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set the button size
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// Keep this button visible when keyboard navigation moves focus to it.
    pub fn scroll_anchor(mut self, anchor: ScrollAnchor) -> Self {
        self.scroll_anchor = Some(anchor);
        self
    }

    /// Disable the button
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Set button selected state (for toggle buttons)
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Set disclosure expanded state (`aria-expanded`) for controls that
    /// show/hide a section (e.g. accordion headers, disclosure triangles).
    /// Unlike [`Self::selected`], this does not affect visuals, only
    /// accessibility semantics.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// Make button full width
    pub fn full_width(mut self, full_width: bool) -> Self {
        self.full_width = full_width;
        self
    }

    /// Left-align button content instead of centering it (useful for sidebar navigation items).
    pub fn align_left(mut self, align_left: bool) -> Self {
        self.align_left = align_left;
        self
    }

    /// Set an explicit width in rems (scales with font zoom).
    pub fn width(mut self, width: Rems) -> Self {
        self.width = Some(width);
        self
    }

    /// Set a minimum width in rems (scales with font zoom).
    pub fn min_width(mut self, min_width: Rems) -> Self {
        self.min_width = Some(min_width);
        self
    }

    /// Supply a caller-owned focus handle for keyboard focus coordination.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Add an icon to the left of the label
    pub fn icon_left(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon_left = Some(icon.into());
        self
    }

    /// Add a custom element to the left of the label.
    pub fn custom_icon_left(mut self, icon: impl IntoElement) -> Self {
        self.custom_icon_left = Some(icon.into_any_element());
        self
    }

    /// Add an icon to the right of the label
    pub fn icon_right(mut self, icon: impl Into<SharedString>) -> Self {
        self.icon_right = Some(icon.into());
        self
    }

    /// Add a custom element to the right of the label.
    pub fn custom_icon_right(mut self, icon: impl IntoElement) -> Self {
        self.custom_icon_right = Some(icon.into_any_element());
        self
    }

    /// Set custom theme colors
    pub fn theme(mut self, theme: ButtonTheme) -> Self {
        self.theme = Some(theme);
        self
    }

    /// Set an explicit design system override.
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set the click handler that ignores the event payload.
    ///
    /// Use this when the handler doesn't need the `ClickEvent` itself —
    /// e.g. simple state updates, navigation, dispatching app actions.
    /// For handlers that integrate with `cx.listener(|view, event, ...|)`,
    /// use [`Self::on_click_event`] instead, which takes the same 3-arg
    /// shape that `cx.listener` produces.
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        let handler = Rc::new(handler);
        self.on_click = Some(Rc::new(move |_event: &ClickEvent, window, cx| {
            handler(window, cx);
        }));
        self
    }

    /// Set the click handler with access to the `ClickEvent` payload.
    ///
    /// Matches the signature `cx.listener(...)` produces, so call sites
    /// that previously did `.build().on_click(cx.listener(...))` can drop
    /// the `.build()` and call this directly:
    ///
    /// ```ignore
    /// Button::new("save", "Save")
    ///     .theme(theme.to_button_theme())
    ///     .on_click_event(cx.listener(|view, _: &ClickEvent, _window, cx| {
    ///         view.save(cx);
    ///     }))
    /// ```
    pub fn on_click_event(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    /// Set an explicit ARIA label (overrides the button's text label)
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Button)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Compute colors based on variant and selected state
    /// Returns (bg, `bg_hover`, `text_color`, `border_color`)
    fn compute_colors(
        variant: ButtonVariant,
        selected: bool,
        theme: &ButtonTheme,
    ) -> (Rgba, Rgba, Rgba, Rgba) {
        if selected {
            (
                theme.accent,
                theme.accent_hover,
                theme.text_on_accent,
                theme.accent,
            )
        } else {
            match variant {
                ButtonVariant::Primary => (
                    theme.accent,
                    theme.accent_hover,
                    theme.text_on_accent,
                    theme.accent,
                ),
                ButtonVariant::Secondary => (
                    theme.surface,
                    theme.surface_hover,
                    theme.text_secondary,
                    theme.border,
                ),
                ButtonVariant::Destructive => (
                    theme.error,
                    theme.error_hover,
                    theme.text_on_accent,
                    theme.error,
                ),
                ButtonVariant::Warning => {
                    let luminance =
                        0.299 * theme.warning.r + 0.587 * theme.warning.g + 0.114 * theme.warning.b;
                    let text = if luminance > 0.55 {
                        gpui::rgb(0x111827)
                    } else {
                        theme.text_on_accent
                    };
                    (theme.warning, theme.warning_hover, text, theme.warning)
                }
                ButtonVariant::Ghost => (
                    theme.transparent,
                    theme.surface_hover,
                    theme.text_secondary,
                    theme.transparent,
                ),
                ButtonVariant::Outline => (
                    theme.transparent,
                    theme.surface,
                    theme.text_secondary,
                    theme.border,
                ),
            }
        }
    }

    fn padding_for_size(size: ButtonSize, design: &DesignSystem) -> (Rems, Rems) {
        let px_base = design.spacing.scaled_control_padding_x();
        let py_base = design.spacing.scaled_control_padding_y();
        let (hx, hy) = match size {
            ButtonSize::Xs => (px_base * 0.5, py_base * 0.25),
            ButtonSize::Sm => (px_base * 0.7, py_base * 0.35),
            ButtonSize::Md => (px_base, py_base * 0.5),
            ButtonSize::Lg => (px_base * 1.5, py_base * 0.75),
        };
        (rems(hx / 16.0), rems(hy / 16.0))
    }

    fn apply_text_size(
        el: Stateful<Div>,
        size: ButtonSize,
        design: &DesignSystem,
    ) -> Stateful<Div> {
        let text_size = match size {
            ButtonSize::Xs | ButtonSize::Sm => crate::text::TextSize::Xs,
            ButtonSize::Md => crate::text::TextSize::Sm,
            ButtonSize::Lg => crate::text::TextSize::Md,
        };
        el.text_size(text_size.to_rems_for_design(design))
    }

    /// Build the button into a `Stateful<Div>` that can have additional handlers added.
    /// Use this when you need to add a `cx.listener()` handler.
    ///
    /// Note: This bypasses accessibility registration. Prefer using the component
    /// directly via `RenderOnce` for automatic accessibility tree integration.
    pub fn build(self) -> Stateful<Div> {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        let mut this = self;
        let theme = this.theme.take().unwrap_or_default();
        this.build_with_theme_and_design(&theme, &design)
    }

    /// Build with explicit theme and design defaults.
    pub fn build_with_theme_and_design(
        self,
        theme: &ButtonTheme,
        design: &DesignSystem,
    ) -> Stateful<Div> {
        let native_label = self
            .aria_label
            .clone()
            .unwrap_or_else(|| self.label.clone());
        let mut native_props = AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Button))
            .maybe_state(self.disabled, AriaState::Disabled)
            .maybe_state(self.selected, AriaState::Pressed(true));
        if let Some(expanded) = self.expanded {
            native_props = native_props.state(AriaState::Expanded(expanded));
        }
        let (bg, bg_hover, text_color, border_color) =
            Self::compute_colors(self.variant, self.selected, theme);

        let (px_val, py_val) = Self::padding_for_size(self.size, design);
        let min_height = crate::ComponentSize::from(self.size).control_height_rems(design);

        let icon_gap = rems((design.spacing.scaled_control_gap() * 0.75).max(4.0) / 16.0);
        let debug_id = self.id.clone();
        let mut el = div()
            .id(self.id)
            .debug_selector(move || debug_id.to_string())
            .flex()
            .items_center()
            .gap(icon_gap)
            .min_h(min_height)
            .px(px_val)
            .py(py_val)
            .rounded(crate::design::control_radius(design))
            .bg(bg)
            .text_color(text_color)
            .border(crate::design::border_width(design))
            .border_color(border_color);

        el = if self.align_left {
            el.justify_start()
        } else {
            el.justify_center()
        };
        el = Self::apply_text_size(el, self.size, design);

        // Apply full width / explicit widths
        if self.full_width {
            el = el.w_full();
        }
        if let Some(width) = self.width {
            el = el.w(width);
        }
        if let Some(min_width) = self.min_width {
            el = el.min_w(min_width);
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else {
            el = el.cursor_pointer().hover(|style| style.bg(bg_hover));
        }

        // Add icon left
        if let Some(icon) = self.custom_icon_left {
            el = el.child(icon);
        } else if let Some(icon) = self.icon_left {
            el = el.child(icon);
        }

        // Add label
        el = el.child(self.label);

        // Add icon right
        if let Some(icon) = self.custom_icon_right {
            el = el.child(icon);
        } else if let Some(icon) = self.icon_right {
            el = el.child(icon);
        }

        apply_native_accessibility(el, native_label, &native_props)
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Register in accessibility tree
        let mut access_props = AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Button))
            .maybe_state(self.disabled, AriaState::Disabled)
            .maybe_state(self.selected, AriaState::Pressed(true));
        if let Some(expanded) = self.expanded {
            access_props = access_props.state(AriaState::Expanded(expanded));
        }
        let native_label = self
            .aria_label
            .clone()
            .unwrap_or_else(|| self.label.clone());
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: native_label.clone(),
            props: access_props.clone(),
        });

        let window_id = window.window_handle().window_id();
        ensure_button_window_cleanup(window_id, cx);

        // Resolve design and keyed focus handle before borrowing the theme.
        let design = crate::design::resolve_design(self.design.clone(), cx);
        let init_id = self.id.clone();
        let init_anchor = self.scroll_anchor.clone();
        let keyed_state = window.use_keyed_state(
            ElementId::from((self.id.clone(), "button-state")),
            cx,
            move |_, cx| ButtonKeyedState {
                focus_handle: take_preregistered_button_focus_handle(&init_id)
                    .unwrap_or_else(|| cx.focus_handle()),
                scroll_anchor: init_anchor,
            },
        );
        let next_anchor = self.scroll_anchor.clone();
        let state_handle = keyed_state.update(cx, |state, _| {
            state.scroll_anchor = next_anchor;
            state.focus_handle.clone()
        });
        let focus_handle = self
            .focus_handle
            .unwrap_or(state_handle)
            .tab_stop(!self.disabled);
        set_button_scroll_anchor_for_window(window_id, &self.id, self.scroll_anchor.as_ref());

        let global_theme = cx.theme();
        let theme = self
            .theme
            .unwrap_or_else(|| ButtonTheme::from(global_theme.as_ref()));
        let (bg, bg_hover, text_color, border_color) =
            Self::compute_colors(self.variant, self.selected, &theme);

        let (px_val, py_val) = Self::padding_for_size(self.size, &design);
        let min_height = crate::ComponentSize::from(self.size).control_height_rems(&design);

        let focus_ring_color = theme.focus_ring;

        let debug_id = self.id.clone();
        let mut el = div()
            .id(self.id.clone())
            .debug_selector(move || debug_id.to_string())
            // Let host apps scope Enter/Space shortcuts away from a focused
            // button so its own keyboard activation handler can run.
            .key_context("ToolkitButton")
            .track_focus_element(&focus_handle)
            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "tab" {
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                    if let Some(id) = window.focused_element_id(cx) {
                        BUTTON_SCROLL_ANCHORS.with(|anchors| {
                            if let Some(anchor) = anchors.borrow().get(&(window_id, id)) {
                                anchor.scroll_into_view(window, cx);
                            }
                        });
                    }
                    cx.stop_propagation();
                }
            })
            .font_family(global_theme.font_family.clone())
            .flex()
            .items_center()
            .gap(rems(
                (design.spacing.scaled_control_gap() * 0.75).max(4.0) / 16.0,
            ))
            .min_h(min_height)
            .px(px_val)
            .py(py_val)
            .rounded(crate::design::control_radius(&design))
            .bg(bg)
            .text_color(text_color)
            .border(crate::design::border_width(&design))
            .border_color(border_color)
            .cursor_pointer()
            // CSS `:focus-visible` analogue — only renders when the user
            // arrived at the button via keyboard (Tab), not via mouse click.
            // Uses the active design system's focus-ring width token.
            .focus_visible({
                let focus_width = crate::design::focus_ring_width(&design);
                move |style| style.border(focus_width).border_color(focus_ring_color)
            });

        if let Some(anchor) = self.scroll_anchor {
            el = el.anchor_scroll(Some(anchor));
        }

        el = if self.align_left {
            el.justify_start()
        } else {
            el.justify_center()
        };
        // Apply text size based on button size
        el = Self::apply_text_size(el, self.size, &design);

        // Apply full width / explicit widths
        if self.full_width {
            el = el.w_full();
        }
        if let Some(width) = self.width {
            el = el.w(width);
        }
        if let Some(min_width) = self.min_width {
            el = el.min_w(min_width);
        }

        if self.disabled {
            el = el.opacity(0.5).cursor_not_allowed();
        } else {
            el = el.hover(move |style| style.bg(bg_hover).shadow(glow_shadow(bg_hover)));
            if let Some(handler) = self.on_click {
                let mouse_handler = handler.clone();
                el = el.on_click(move |event: &ClickEvent, window, cx| {
                    mouse_handler(event, window, cx);
                });
                // Keyboard activation — Enter and Space mirror the click
                // handler with a synthesized `ClickEvent::Keyboard` payload.
                // Required for WCAG 2.1.1 (Keyboard accessible).
                let key_handler = handler;
                el = el.on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let key = event.keystroke.key.as_str();
                    if key == "enter" || key == "space" {
                        let click = ClickEvent::Keyboard(KeyboardClickEvent::default());
                        key_handler(&click, window, cx);
                        cx.stop_propagation();
                    }
                });
            }
        }

        // Add icon left
        if let Some(icon) = self.custom_icon_left {
            el = el.child(icon);
        } else if let Some(icon) = self.icon_left {
            el = el.child(icon);
        }

        // Add label
        el = el.child(self.label);

        // Add icon right
        if let Some(icon) = self.custom_icon_right {
            el = el.child(icon);
        } else if let Some(icon) = self.icon_right {
            el = el.child(icon);
        }

        apply_native_accessibility(el, native_label, &access_props)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rack_anchor_is_removed_when_same_button_renders_without_it() {
        let id: ElementId = "cms-graph-button".into();
        let win_a = WindowId::from(1);
        let win_b = WindowId::from(2);
        let anchor = ScrollAnchor::for_handle(gpui::ScrollHandle::new());
        set_button_scroll_anchor_for_window(win_a, &id, Some(&anchor));
        set_button_scroll_anchor_for_window(win_b, &id, Some(&anchor));
        BUTTON_SCROLL_ANCHORS.with(|anchors| {
            let anchors = anchors.borrow();
            assert!(anchors.contains_key(&(win_a, id.clone())));
            assert!(anchors.contains_key(&(win_b, id.clone())));
        });
        set_button_scroll_anchor_for_window(win_a, &id, None);
        BUTTON_SCROLL_ANCHORS.with(|anchors| {
            let anchors = anchors.borrow();
            assert!(!anchors.contains_key(&(win_a, id.clone())));
            assert!(anchors.contains_key(&(win_b, id.clone())));
        });
        set_button_scroll_anchor_for_window(win_b, &id, None);
    }

    #[test]
    fn secondary_buttons_draw_a_visible_border() {
        let theme = ButtonTheme::default();
        let (_bg, _hover, _text, border) =
            Button::compute_colors(ButtonVariant::Secondary, false, &theme);
        assert_eq!(border, theme.border);
        assert_ne!(border, theme.surface);
    }
}
