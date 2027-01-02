//! Shared interaction handling for continuous value controls
//!
//! This module provides common interaction patterns for sliders, knobs, and potentiometers:
//! - Keyboard navigation (arrows, page up/down, home/end, escape)
//! - Mouse drag with delta-based value changes
//! - Scroll wheel adjustment (with shift for fine control)
//! - Double-click to reset
//!
//! The drag state is stored in thread-local storage to survive component re-renders
//! triggered by `cx.notify()`.

use crate::scale::Scale;
use gpui::{ElementId, Modifiers, ScrollDelta, WindowId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// Shared semantic action emitted by overlay keyboard handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKeyAction {
    Dismiss,
    Activate,
}

/// Normalize overlay keyboard semantics across dialogs, menus, and popovers.
///
/// Unfocused overlays never consume a key. Escape dismisses; Enter and either
/// GPUI spelling of Space activate the focused overlay item.
pub fn overlay_key_action(key: &str, focused: bool) -> Option<OverlayKeyAction> {
    if !focused {
        return None;
    }
    match key {
        "escape" => Some(OverlayKeyAction::Dismiss),
        "enter" | "space" | " " => Some(OverlayKeyAction::Activate),
        _ => None,
    }
}

/// Drag state that persists across re-renders
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DragState {
    pub start_pos: f32,   // Starting position (y for vertical, x for horizontal)
    pub start_value: f64, // Value when drag started
}

type DragKey = (Option<WindowId>, ElementId);

thread_local! {
    static DRAG_STATES: RefCell<HashMap<DragKey, DragState>> = RefCell::new(HashMap::new());
    static DRAG_MOVED_STATES: RefCell<HashSet<DragKey>> = RefCell::new(HashSet::new());
}

const MAX_DRAG_STATES: usize = 1024;

fn store_drag_state_scoped(
    window_id: Option<WindowId>,
    element_key: ElementId,
    start_pos: f32,
    start_value: f64,
) {
    let key = (window_id, element_key);
    DRAG_MOVED_STATES.with(|states| {
        states.borrow_mut().remove(&key);
    });
    DRAG_STATES.with(|states| {
        let mut states = states.borrow_mut();
        if !states.contains_key(&key) {
            while states.len() >= MAX_DRAG_STATES {
                if let Some(evicted) = states.keys().next().cloned() {
                    states.remove(&evicted);
                    DRAG_MOVED_STATES.with(|moved| {
                        moved.borrow_mut().remove(&evicted);
                    });
                } else {
                    break;
                }
            }
        }
        states.insert(
            key,
            DragState {
                start_pos,
                start_value,
            },
        );
    });
}

fn mark_drag_moved_scoped(window_id: Option<WindowId>, element_key: &ElementId) {
    let key = (window_id, element_key.clone());
    DRAG_MOVED_STATES.with(|states| {
        let mut states = states.borrow_mut();
        if !states.contains(&key) {
            while states.len() >= MAX_DRAG_STATES {
                if let Some(evicted) = states.iter().next().cloned() {
                    states.remove(&evicted);
                } else {
                    break;
                }
            }
        }
        states.insert(key);
    });
}

fn drag_has_moved_scoped(window_id: Option<WindowId>, element_key: &ElementId) -> bool {
    let key = (window_id, element_key.clone());
    DRAG_MOVED_STATES.with(|states| states.borrow().contains(&key))
}

fn get_drag_state_scoped(
    window_id: Option<WindowId>,
    element_key: &ElementId,
) -> Option<DragState> {
    let key = (window_id, element_key.clone());
    DRAG_STATES.with(|states| states.borrow().get(&key).copied())
}

fn clear_drag_state_scoped(window_id: Option<WindowId>, element_key: ElementId) {
    let key = (window_id, element_key);
    DRAG_MOVED_STATES.with(|states| {
        states.borrow_mut().remove(&key);
    });
    DRAG_STATES.with(|states| {
        states.borrow_mut().remove(&key);
    });
}

/// Store drag state for an element (call on `mouse_down`)
pub fn store_drag_state(element_key: ElementId, start_pos: f32, start_value: f64) {
    store_drag_state_scoped(None, element_key, start_pos, start_value);
}

/// Store drag state for an element partitioned by `WindowId` (call on `mouse_down`)
pub fn store_drag_state_for_window(
    window_id: WindowId,
    element_key: ElementId,
    start_pos: f32,
    start_value: f64,
) {
    store_drag_state_scoped(Some(window_id), element_key, start_pos, start_value);
}

/// Mark an active drag as having received pointer movement.
///
/// This is stored separately from `DragState` to preserve its public shape for
/// callers that construct it directly in interaction tests.
pub fn mark_drag_moved(element_key: &ElementId) {
    mark_drag_moved_scoped(None, element_key);
}

/// Mark an active window-scoped drag as having received pointer movement.
pub fn mark_drag_moved_for_window(window_id: WindowId, element_key: &ElementId) {
    mark_drag_moved_scoped(Some(window_id), element_key);
}

/// Return whether the current drag received pointer movement.
pub fn drag_has_moved(element_key: &ElementId) -> bool {
    drag_has_moved_scoped(None, element_key)
}

/// Return whether the current window-scoped drag received pointer movement.
pub fn drag_has_moved_for_window(window_id: WindowId, element_key: &ElementId) -> bool {
    drag_has_moved_scoped(Some(window_id), element_key)
}

/// Get drag state for an element (call on `mouse_move`)
pub fn get_drag_state(element_key: &ElementId) -> Option<DragState> {
    get_drag_state_scoped(None, element_key)
}

/// Get drag state for a window-scoped element (call on `mouse_move`)
pub fn get_drag_state_for_window(
    window_id: WindowId,
    element_key: &ElementId,
) -> Option<DragState> {
    get_drag_state_scoped(Some(window_id), element_key)
}

/// Clear drag state for an element (call on `mouse_up`)
pub fn clear_drag_state(element_key: ElementId) {
    clear_drag_state_scoped(None, element_key);
}

/// Clear drag state for a window-scoped element (call on `mouse_up`)
pub fn clear_drag_state_for_window(window_id: WindowId, element_key: ElementId) {
    clear_drag_state_scoped(Some(window_id), element_key);
}

/// Clear all drag states associated with a closed or torn-down window.
pub fn clear_window_drag_states(window_id: WindowId) {
    DRAG_MOVED_STATES.with(|states| {
        states
            .borrow_mut()
            .retain(|(win, _)| *win != Some(window_id));
    });
    DRAG_STATES.with(|states| {
        states
            .borrow_mut()
            .retain(|(win, _), _| *win != Some(window_id));
    });
}

/// Orientation for drag calculations
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragOrientation {
    /// Vertical drag (sliders) - up increases value
    Vertical,
    /// Horizontal drag - right increases value
    Horizontal,
    /// Circular/rotational drag (knobs) - up or right increases value
    Rotational,
}

/// Configuration for interaction handlers
#[derive(Clone)]
pub struct InteractionConfig {
    pub min: f64,
    pub max: f64,
    pub scale: Scale,
    pub orientation: DragOrientation,
    pub track_size: f32, // Height for vertical, width for horizontal
    /// Enable media key support (for volume controls)
    pub media_keys: bool,
}

impl InteractionConfig {
    pub fn vertical(min: f64, max: f64, scale: Scale, track_height: f32) -> Self {
        Self {
            min,
            max,
            scale,
            orientation: DragOrientation::Vertical,
            track_size: track_height,
            media_keys: false,
        }
    }

    pub fn horizontal(min: f64, max: f64, scale: Scale, track_width: f32) -> Self {
        Self {
            min,
            max,
            scale,
            orientation: DragOrientation::Horizontal,
            track_size: track_width,
            media_keys: false,
        }
    }

    pub fn rotational(min: f64, max: f64, scale: Scale, drag_distance: f32) -> Self {
        Self {
            min,
            max,
            scale,
            orientation: DragOrientation::Rotational,
            track_size: drag_distance,
            media_keys: false,
        }
    }

    pub fn with_media_keys(mut self) -> Self {
        self.media_keys = true;
        self
    }
}

/// Shared value tracker for event handlers
///
/// This is needed because events may fire faster than re-renders,
/// and multiple handlers need to see the same up-to-date value.
pub type ValueTracker = Rc<std::cell::Cell<f64>>;

/// Create a new value tracker initialized with a value
pub fn value_tracker(initial: f64) -> ValueTracker {
    Rc::new(std::cell::Cell::new(initial))
}

/// Handle keyboard events for value adjustment
///
/// Returns the new value if the key was handled, None otherwise.
pub fn handle_keyboard(
    key: &str,
    modifiers: &Modifiers,
    current_value: f64,
    config: &InteractionConfig,
) -> Option<f64> {
    let scale = config.scale;
    let min = config.min;
    let max = config.max;

    // Determine step size based on modifiers
    // Shift = Fine (1%)
    // Ctrl/Cmd = Large (10%)
    // Default = Normal (5%)
    let step_size = if modifiers.shift {
        0.01
    } else if modifiers.control || modifiers.platform {
        0.10
    } else {
        0.05
    };

    match key {
        // Standard navigation keys
        "up" | "right" => Some(scale.step_value(current_value, min, max, 1.0, step_size)),
        "down" | "left" => Some(scale.step_value(current_value, min, max, -1.0, step_size)),
        "pageup" => Some(scale.step_value(current_value, min, max, 1.0, 0.10)),
        "pagedown" => Some(scale.step_value(current_value, min, max, -1.0, 0.10)),
        "home" => Some(min),
        "end" => Some(max),
        _ => {
            // Media keys (only if enabled)
            if config.media_keys {
                match key {
                    "audiomute" | "audiovolumemute" | "f10" => None,
                    // Handled separately by the mute toggle.
                    "audiolowervolume" | "f11" => {
                        Some(scale.step_value(current_value, min, max, -1.0, 0.05))
                    }
                    "audioraisevolume" | "f12" => {
                        Some(scale.step_value(current_value, min, max, 1.0, 0.05))
                    }
                    _ => None,
                }
            } else {
                None
            }
        }
    }
}

/// Handle scroll wheel events for value adjustment
///
/// Returns the new value based on scroll delta.
/// Shift modifier enables fine control (0.5% vs 5%).
pub fn handle_scroll(
    delta: &ScrollDelta,
    modifiers: &Modifiers,
    current_value: f64,
    config: &InteractionConfig,
) -> Option<f64> {
    let (delta_x, delta_y): (f32, f32) = match delta {
        ScrollDelta::Pixels(point) => (point.x.into(), point.y.into()),
        ScrollDelta::Lines(point) => (point.x, point.y),
    };

    // Determine primary scroll direction based on orientation
    let scroll_delta = match config.orientation {
        DragOrientation::Vertical | DragOrientation::Rotational => {
            if delta_y.abs() > 0.0001 {
                delta_y
            } else if delta_x.abs() > 0.0001 {
                delta_x
            } else {
                return None;
            }
        }
        DragOrientation::Horizontal => {
            if delta_x.abs() > 0.0001 {
                delta_x
            } else if delta_y.abs() > 0.0001 {
                // Vertical wheel over a horizontal slider: wheel up (negative Y)
                // increases the value just like vertical/rotational controls.
                -delta_y
            } else {
                return None;
            }
        }
    };

    let direction = match config.orientation {
        DragOrientation::Horizontal => {
            // Horizontal controls follow fader convention: right increases.
            if scroll_delta > 0.0 { 1.0 } else { -1.0 }
        }
        DragOrientation::Vertical | DragOrientation::Rotational => {
            // Scroll up/left = negative delta = increase value.
            if scroll_delta < 0.0 { 1.0 } else { -1.0 }
        }
    };
    let step_size = if modifiers.shift { 0.005 } else { 0.05 };

    Some(
        config
            .scale
            .step_value(current_value, config.min, config.max, direction, step_size),
    )
}

/// Handle drag movement for value adjustment
///
/// Returns the new value based on drag delta from start position.
pub fn handle_drag(
    current_pos: f32,
    drag_state: &DragState,
    config: &InteractionConfig,
) -> Option<f64> {
    let delta = match config.orientation {
        DragOrientation::Vertical => {
            // Vertical: dragging up (negative delta) increases value
            drag_state.start_pos - current_pos
        }
        DragOrientation::Horizontal => {
            // Horizontal: dragging right (positive delta) increases value
            current_pos - drag_state.start_pos
        }
        DragOrientation::Rotational => {
            // Rotational: up or right increases (use vertical movement primarily)
            drag_state.start_pos - current_pos
        }
    };

    // Minimum movement threshold to avoid spurious updates on click
    if delta.abs() < 2.0 {
        return None;
    }

    if !config.track_size.is_finite() || config.track_size <= 0.0 {
        return None;
    }

    // Map pixel delta to normalized change
    let delta_norm = f64::from(delta / config.track_size);

    Some(config.scale.step_value(
        drag_state.start_value,
        config.min,
        config.max,
        delta_norm,
        1.0,
    ))
}

#[cfg(test)]
mod shared_contract_tests {
    use super::*;

    #[test]
    fn overlay_keys_are_focus_gated_and_normalized() {
        assert_eq!(
            overlay_key_action("escape", true),
            Some(OverlayKeyAction::Dismiss)
        );
        assert_eq!(
            overlay_key_action("enter", true),
            Some(OverlayKeyAction::Activate)
        );
        assert_eq!(
            overlay_key_action("space", true),
            Some(OverlayKeyAction::Activate)
        );
        assert_eq!(
            overlay_key_action(" ", true),
            Some(OverlayKeyAction::Activate)
        );
        assert_eq!(overlay_key_action("escape", false), None);
        assert_eq!(overlay_key_action("tab", true), None);
    }

    #[test]
    fn drag_state_is_partitioned_by_window_id() {
        let id = ElementId::Name("shared-slider".into());
        let win_a = WindowId::from(101);
        let win_b = WindowId::from(202);

        store_drag_state(id.clone(), 5.0, 0.25);
        store_drag_state_for_window(win_a, id.clone(), 10.0, 0.5);
        store_drag_state_for_window(win_b, id.clone(), 20.0, 0.75);
        mark_drag_moved_for_window(win_a, &id);

        assert_eq!(
            get_drag_state(&id),
            Some(DragState {
                start_pos: 5.0,
                start_value: 0.25
            })
        );
        assert_eq!(
            get_drag_state_for_window(win_a, &id),
            Some(DragState {
                start_pos: 10.0,
                start_value: 0.5
            })
        );
        assert_eq!(
            get_drag_state_for_window(win_b, &id),
            Some(DragState {
                start_pos: 20.0,
                start_value: 0.75
            })
        );
        assert!(!drag_has_moved(&id));
        assert!(drag_has_moved_for_window(win_a, &id));
        assert!(!drag_has_moved_for_window(win_b, &id));

        clear_window_drag_states(win_a);
        assert_eq!(get_drag_state_for_window(win_a, &id), None);
        assert!(!drag_has_moved_for_window(win_a, &id));
        assert!(get_drag_state(&id).is_some());
        assert!(get_drag_state_for_window(win_b, &id).is_some());

        clear_drag_state(id.clone());
        clear_drag_state_for_window(win_b, id.clone());
        assert_eq!(get_drag_state(&id), None);
        assert_eq!(get_drag_state_for_window(win_b, &id), None);
    }
}
