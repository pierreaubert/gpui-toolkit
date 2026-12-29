//! `ConfirmDialog` component
//!
//! A specialized dialog for confirmation prompts with confirm/cancel actions.
//!
//! # Usage
//!
//! ```ignore
//! ConfirmDialog::new("delete-confirm")
//!     .title("Delete Album")
//!     .message("Are you sure you want to delete this album? This action cannot be undone.")
//!     .variant(ConfirmDialogVariant::Destructive)
//!     .confirm_label("Delete")
//!     .on_confirm(|window, cx| { /* perform delete */ })
//!     .on_cancel(|window, cx| { /* dismiss */ })
//! ```

use crate::ComponentTheme;
use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole};
use crate::button::{Button, ButtonVariant};
use crate::theme::ThemeExt;
use gpui::prelude::{
    InteractiveElement, IntoElement, ParentElement, RenderOnce, StatefulInteractiveElement, Styled,
};
use gpui::{
    App, Div, ElementId, FocusHandle, FontWeight, KeyDownEvent, MouseButton, Rems, Rgba,
    SharedString, Window, div,
};
use gpui_design::DesignSystem;
use std::rc::Rc;
use std::sync::Arc;

/// Confirm dialog variant
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConfirmDialogVariant {
    /// Standard confirmation (blue accent)
    #[default]
    Default,
    /// Destructive action (red accent)
    Destructive,
    /// Warning (yellow accent)
    Warning,
}

/// Theme colors for confirm dialog
#[derive(Debug, Clone, ComponentTheme)]
pub struct ConfirmDialogTheme {
    /// Backdrop background
    #[theme(default = 0x00000088, from = overlay_bg)]
    pub backdrop: Rgba,
    /// Dialog background
    #[theme(default = 0x1e1e1eff, from = surface)]
    pub background: Rgba,
    /// Dialog border
    #[theme(default = 0x3a3a3aff, from = border)]
    pub border: Rgba,
    /// Title text color
    #[theme(default = 0xffffffff, from = text_primary)]
    pub title: Rgba,
    /// Message text color
    #[theme(default = 0xccccccff, from = text_secondary)]
    pub message: Rgba,
    /// Destructive accent color
    #[theme(default = 0xdc2626ff, from = error)]
    pub destructive: Rgba,
    /// Warning accent color
    #[theme(default = 0xf59e0bff, from = warning)]
    pub warning: Rgba,
}

/// A confirmation dialog component
#[derive(gpui::IntoElement)]
pub struct ConfirmDialog {
    id: ElementId,
    title: Option<SharedString>,
    message: SharedString,
    variant: ConfirmDialogVariant,
    confirm_label: SharedString,
    cancel_label: SharedString,
    focus_handle: Option<FocusHandle>,
    restore_focus_to: Option<FocusHandle>,
    /// Trap Tab inside the dialog while it is focused (Radix-Dialog parity).
    trap_focus: bool,
    /// Focus handles that Tab/Shift+Tab cycle through while the trap is active.
    trap_targets: Vec<FocusHandle>,
    on_confirm: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    on_cancel: Option<Box<dyn Fn(&mut Window, &mut App) + 'static>>,
    aria_label: Option<SharedString>,
    aria_role: Option<AriaRole>,
    design: Option<Arc<DesignSystem>>,
}

impl ConfirmDialog {
    /// Create a new confirm dialog
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            title: None,
            message: "Are you sure?".into(),
            variant: ConfirmDialogVariant::default(),
            confirm_label: "Confirm".into(),
            cancel_label: "Cancel".into(),
            focus_handle: None,
            restore_focus_to: None,
            trap_focus: true,
            trap_targets: Vec::new(),
            on_confirm: None,
            on_cancel: None,
            aria_label: None,
            aria_role: None,
            design: None,
        }
    }

    /// Set the design system (falls back to the app-global design when unset)
    pub fn design(mut self, design: impl Into<Arc<DesignSystem>>) -> Self {
        self.design = Some(design.into());
        self
    }

    /// Set the title
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the message
    pub fn message(mut self, message: impl Into<SharedString>) -> Self {
        self.message = message.into();
        self
    }

    /// Set the variant
    pub fn variant(mut self, variant: ConfirmDialogVariant) -> Self {
        self.variant = variant;
        self
    }

    /// Set the confirm button label
    pub fn confirm_label(mut self, label: impl Into<SharedString>) -> Self {
        self.confirm_label = label.into();
        self
    }

    /// Set the cancel button label
    pub fn cancel_label(mut self, label: impl Into<SharedString>) -> Self {
        self.cancel_label = label.into();
        self
    }

    /// Set the focus handle used for dialog-level keyboard dismissal.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Set the focus handle to restore before confirm or cancel callbacks run.
    pub fn restore_focus_to(mut self, handle: FocusHandle) -> Self {
        self.restore_focus_to = Some(handle);
        self
    }

    /// Trap Tab key presses inside the dialog while it is focused.
    ///
    /// Enabled by default. Requires [`Self::focus_handle`] for key handling.
    pub fn trap_focus(mut self, trap: bool) -> Self {
        self.trap_focus = trap;
        self
    }

    /// Cycle Tab/Shift+Tab through these focus handles while the trap is active.
    ///
    /// Pass the handles of the dialog's interactive children. Requires
    /// [`Self::focus_handle`] for key handling.
    pub fn trap_targets(mut self, handles: impl IntoIterator<Item = FocusHandle>) -> Self {
        self.trap_targets = handles.into_iter().collect();
        self
    }

    /// Add one focus handle to the Tab trap cycle.
    pub fn trap_target(mut self, handle: FocusHandle) -> Self {
        self.trap_targets.push(handle);
        self
    }

    /// Set the confirm handler
    pub fn on_confirm(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_confirm = Some(Box::new(handler));
        self
    }

    /// Set the cancel handler
    pub fn on_cancel(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_cancel = Some(Box::new(handler));
        self
    }

    /// Set an explicit ARIA label (overrides the dialog's title)
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.aria_label = Some(label.into());
        self
    }

    /// Override the default ARIA role (Alertdialog)
    pub fn aria_role(mut self, role: AriaRole) -> Self {
        self.aria_role = Some(role);
        self
    }

    /// Build the confirm dialog with theme (uses neutral design fallback)
    pub fn build_with_theme(self, theme: &ConfirmDialogTheme) -> Div {
        let design = self
            .design
            .clone()
            .unwrap_or_else(crate::design::neutral_design);
        self.build_with_theme_and_design(theme, &design)
    }

    /// Build the confirm dialog with explicit theme and design system
    pub fn build_with_theme_and_design(
        self,
        theme: &ConfirmDialogTheme,
        design: &DesignSystem,
    ) -> Div {
        let pad_x = crate::design::card_padding_rems(design);
        let chrome_py = crate::design::chrome_padding_y_rems(design);
        let gap = crate::design::control_gap_rems(design);
        let border_w = crate::design::border_width(design);
        let focus_handle = self.focus_handle.clone();
        let restore_focus_to = self.restore_focus_to.clone();
        let on_confirm_rc: Option<Rc<dyn Fn(&mut Window, &mut App)>> =
            self.on_confirm.map(|f| Rc::from(f));
        let on_cancel_rc: Option<Rc<dyn Fn(&mut Window, &mut App)>> =
            self.on_cancel.map(|f| Rc::from(f));

        // Backdrop
        let mut backdrop = div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.backdrop)
            .on_scroll_wheel(|_event, _window, _cx| {});

        // Click backdrop to cancel
        if let Some(ref handler) = on_cancel_rc {
            let handler = handler.clone();
            let restore_focus_to = restore_focus_to.clone();
            backdrop = backdrop.on_mouse_down(MouseButton::Left, move |_event, window, cx| {
                if let Some(ref handle) = restore_focus_to {
                    window.focus(handle, cx);
                }
                handler(window, cx);
            });
        }

        // Determine border accent color based on variant
        let accent_border = match self.variant {
            ConfirmDialogVariant::Default => theme.border,
            ConfirmDialogVariant::Destructive => theme.destructive,
            ConfirmDialogVariant::Warning => theme.warning,
        };

        // Dialog container
        let mut dialog = div()
            .id(self.id.clone())
            .w(Rems(26.0))
            .bg(theme.background)
            .border(border_w)
            .border_color(accent_border)
            .rounded(crate::design::container_radius(design))
            .shadow_lg()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, |_event, _window, _cx| {});

        let trap_focus = self.trap_focus;
        let trap_targets = self.trap_targets;
        // Tab trap without dismissal still needs a key handler when the caller
        // registered trap targets; Escape dismissal keeps its existing gate.
        if let Some(handle) = focus_handle
            && (on_cancel_rc.is_some() || (trap_focus && !trap_targets.is_empty()))
        {
            let handler = on_cancel_rc.clone();
            let restore_focus_to = restore_focus_to.clone();
            dialog = dialog.track_focus(&handle).focusable().on_key_down(
                move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                    if trap_focus
                        && event.keystroke.key.as_str() == "tab"
                        && !trap_targets.is_empty()
                    {
                        let current = trap_targets
                            .iter()
                            .position(|target| target.is_focused(window));
                        if let Some(index) = crate::focus::FocusTrap::cycle_index(
                            trap_targets.len(),
                            current,
                            event.keystroke.modifiers.shift,
                        ) {
                            window.focus(&trap_targets[index], cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    let Some(handler) = handler.as_ref() else {
                        return;
                    };
                    // `contains_focused`, not `is_focused`: Escape must also
                    // dismiss when a footer button (Cancel/Confirm) has focus.
                    if crate::interaction::overlay_key_action(
                        event.keystroke.key.as_str(),
                        handle.contains_focused(window, cx),
                    ) != Some(crate::interaction::OverlayKeyAction::Dismiss)
                    {
                        return;
                    }

                    cx.stop_propagation();
                    if let Some(ref handle) = restore_focus_to {
                        window.focus(handle, cx);
                    }
                    handler(window, cx);
                },
            );
        }

        // Title
        if let Some(title) = self.title {
            dialog = dialog.child(
                div()
                    .px(pad_x)
                    .pt(pad_x)
                    .pb(gap)
                    .text_size(crate::text::TextSize::Lg.to_rems_for_design(design))
                    .font_weight(FontWeight::BOLD)
                    .text_color(theme.title)
                    .child(title),
            );
        }

        // Message
        dialog = dialog.child(
            div()
                .px(pad_x)
                .pb(pad_x)
                .pt(gap)
                .text_size(crate::text::TextSize::Md.to_rems_for_design(design))
                .text_color(theme.message)
                .child(self.message),
        );

        // Footer with buttons
        let confirm_variant = match self.variant {
            ConfirmDialogVariant::Default => ButtonVariant::Primary,
            ConfirmDialogVariant::Destructive => ButtonVariant::Destructive,
            ConfirmDialogVariant::Warning => ButtonVariant::Warning,
        };

        let mut cancel_btn = Button::new((self.id.clone(), "cancel"), self.cancel_label)
            .variant(ButtonVariant::Ghost);

        if let Some(ref handler) = on_cancel_rc {
            let handler = handler.clone();
            let restore_focus_to = restore_focus_to.clone();
            cancel_btn = cancel_btn.on_click(move |window, cx| {
                if let Some(ref handle) = restore_focus_to {
                    window.focus(handle, cx);
                }
                handler(window, cx);
            });
        }

        let mut confirm_btn =
            Button::new((self.id.clone(), "confirm"), self.confirm_label).variant(confirm_variant);

        if let Some(ref handler) = on_confirm_rc {
            let handler = handler.clone();
            let restore_focus_to = restore_focus_to.clone();
            confirm_btn = confirm_btn.on_click(move |window, cx| {
                if let Some(ref handle) = restore_focus_to {
                    window.focus(handle, cx);
                }
                handler(window, cx);
            });
        }

        dialog = dialog.child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(gap)
                .px(pad_x)
                .py(chrome_py)
                .border_t(border_w)
                .border_color(theme.border)
                .child(cancel_btn)
                .child(confirm_btn),
        );

        backdrop.child(dialog)
    }
}

impl RenderOnce for ConfirmDialog {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.focus_handle.is_none() {
            let handle = window
                .use_keyed_state((self.id.clone(), "confirm-dialog-focus"), cx, |_, cx| {
                    cx.focus_handle()
                })
                .read(cx)
                .clone();
            self.focus_handle = Some(handle);
        }
        // Register in accessibility tree
        let effective_label = self
            .aria_label
            .clone()
            .or_else(|| self.title.clone())
            .unwrap_or_default();
        cx.register_accessible(AccessibilityNode {
            element_id: self.id.clone(),
            label: effective_label,
            props: AriaProps::with_role(self.aria_role.unwrap_or(AriaRole::Alertdialog)),
        });

        let design = crate::design::resolve_design(self.design.clone(), cx);
        let global_theme = cx.theme();
        let theme = ConfirmDialogTheme::from(global_theme);
        self.build_with_theme_and_design(&theme, &design)
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfirmDialog, ConfirmDialogVariant};

    #[test]
    fn confirm_dialog_builder_records_keyboard_dismiss_contract() {
        let dialog = ConfirmDialog::new("delete")
            .title("Delete file")
            .message("Delete this file?")
            .variant(ConfirmDialogVariant::Destructive)
            .confirm_label("Delete")
            .cancel_label("Keep")
            .on_confirm(|_, _| {})
            .on_cancel(|_, _| {});

        assert_eq!(dialog.title.as_deref(), Some("Delete file"));
        assert_eq!(dialog.message.as_ref(), "Delete this file?");
        assert_eq!(dialog.variant, ConfirmDialogVariant::Destructive);
        assert_eq!(dialog.confirm_label.as_ref(), "Delete");
        assert_eq!(dialog.cancel_label.as_ref(), "Keep");
        assert!(dialog.on_confirm.is_some());
        assert!(dialog.on_cancel.is_some());
    }

    #[test]
    fn confirm_dialog_traps_focus_by_default_without_targets() {
        let dialog = ConfirmDialog::new("delete").on_cancel(|_, _| {});

        assert!(dialog.trap_focus);
        assert!(dialog.trap_targets.is_empty());

        let relaxed = ConfirmDialog::new("plain").trap_focus(false);
        assert!(!relaxed.trap_focus);
    }
}
