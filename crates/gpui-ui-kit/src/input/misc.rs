use super::edit_state::EditState;
use gpui::{App, ElementId, Keystroke, WindowId};
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub(super) const MAX_ACTIVE_INPUT_STATES: usize = 1000;

pub(super) type ActiveInputKey = (Option<WindowId>, ElementId);

thread_local! {
    /// Window-scoped weak registry of live mounted `Input` edit states for
    /// window-free `is_input_editing()` / `input_state_count()` queries.
    pub(super) static ACTIVE_INPUTS: RefCell<FxHashMap<ActiveInputKey, Weak<RefCell<EditState>>>> =
        RefCell::new(FxHashMap::default());
    static INPUT_WINDOW_CLEANUP_HOOKS: RefCell<FxHashSet<WindowId>> =
        RefCell::new(FxHashSet::default());
}

fn ensure_window_cleanup_hook(window_id: WindowId, cx: &mut App) {
    let needs_hook = INPUT_WINDOW_CLEANUP_HOOKS.with(|hooks| hooks.borrow_mut().insert(window_id));
    if needs_hook {
        std::mem::forget(cx.on_window_closed(move |_cx, closed_id| {
            if closed_id == window_id {
                INPUT_WINDOW_CLEANUP_HOOKS.with(|hooks| {
                    hooks.borrow_mut().remove(&closed_id);
                });
                ACTIVE_INPUTS.with(|inputs| {
                    inputs.borrow_mut().retain(|(wid, _), weak| {
                        *wid != Some(closed_id) && weak.strong_count() > 0
                    });
                });
            }
        }));
    }
}

pub(super) fn trim_active_inputs_preserving(preserve: Option<&ActiveInputKey>) -> usize {
    ACTIVE_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        let before = inputs.len();
        inputs.retain(|k, weak| Some(k) == preserve || weak.strong_count() > 0);
        let mut evicted = before.saturating_sub(inputs.len());
        while inputs.len() > MAX_ACTIVE_INPUT_STATES {
            let candidate = inputs
                .iter()
                .find(|(k, weak)| {
                    Some(*k) != preserve && weak.upgrade().is_none_or(|rc| !rc.borrow().editing)
                })
                .or_else(|| {
                    inputs
                        .keys()
                        .find(|k| Some(*k) != preserve)
                        .map(|k| (k, &inputs[k]))
                })
                .map(|(k, _)| k.clone());
            match candidate {
                Some(key) => {
                    inputs.remove(&key);
                    evicted += 1;
                }
                None => break,
            }
        }
        evicted
    })
}

pub(super) fn register_active_input(
    window_id: WindowId,
    id: &ElementId,
    weak: Weak<RefCell<EditState>>,
    cx: &mut App,
) {
    ensure_window_cleanup_hook(window_id, cx);
    let key = (Some(window_id), id.clone());
    let over_limit = ACTIVE_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        inputs.insert(key.clone(), weak);
        inputs.len() > MAX_ACTIVE_INPUT_STATES
    });
    if over_limit {
        let _ = trim_active_inputs_preserving(Some(&key));
    }
}

pub(super) fn unregister_active_input(
    window_id: Option<WindowId>,
    id: &ElementId,
    edit_state: &Rc<RefCell<EditState>>,
) {
    let key = (window_id, id.clone());
    ACTIVE_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        if let Some(existing) = inputs.get(&key)
            && Weak::ptr_eq(existing, &Rc::downgrade(edit_state))
        {
            inputs.remove(&key);
        }
    });
}

/// Convert a keystroke to an insertable character, explicitly handling the
/// space key so it works even when GPUI reports `key_char == None`.
pub(super) fn keystroke_to_char(keystroke: &Keystroke) -> Option<char> {
    if keystroke.key == "space" || keystroke.key == " " {
        Some(' ')
    } else {
        keystroke.key_char.as_ref().and_then(|s| s.chars().next())
    }
}

/// Returns true if any `Input` component is currently in editing mode.
/// Useful for parent views that need to suppress keybindings during text entry.
pub fn is_input_editing() -> bool {
    ACTIVE_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        inputs.retain(|_, weak| weak.strong_count() > 0);
        inputs
            .values()
            .any(|weak| weak.upgrade().is_some_and(|rc| rc.borrow().editing))
    })
}

/// Get the current count of tracked active input states.
///
/// Useful for debugging memory leaks. Dead entries whose keyed entities have
/// been released are pruned automatically before counting.
///
/// # Returns
/// A tuple of (`focus_handle_count`, `edit_state_count`, `text_origin_count`)
pub fn input_state_count() -> (usize, usize, usize) {
    let _ = trim_active_inputs_preserving(None);
    let count = ACTIVE_INPUTS.with(|inputs| inputs.borrow().len());
    (count, count, count)
}

/// Clear all tracked active input states.
pub fn clear_all_input_states() {
    ACTIVE_INPUTS.with(|inputs| {
        inputs.borrow_mut().clear();
    });
}

#[cfg(test)]
mod tests {
    use super::{
        ACTIVE_INPUTS, MAX_ACTIVE_INPUT_STATES, clear_all_input_states, input_state_count,
        is_input_editing, keystroke_to_char, trim_active_inputs_preserving,
    };
    use gpui::{ElementId, Keystroke, Modifiers, SharedString, WindowId};
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn test_keystroke_to_char_space() {
        let ks = Keystroke {
            key: "space".into(),
            key_char: None,
            modifiers: Modifiers::default(),
        };
        assert_eq!(keystroke_to_char(&ks), Some(' '));
    }

    #[test]
    fn dropped_weak_entries_are_pruned_on_trim_and_count() {
        clear_all_input_states();
        let live_state = Rc::new(RefCell::new(super::super::EditState::new("live")));
        {
            let dead_state = Rc::new(RefCell::new(super::super::EditState::new("dead")));
            ACTIVE_INPUTS.with(|inputs| {
                let mut inputs = inputs.borrow_mut();
                inputs.insert(
                    (
                        Some(WindowId::from(1)),
                        ElementId::Name(SharedString::from("dead-input")),
                    ),
                    Rc::downgrade(&dead_state),
                );
                inputs.insert(
                    (
                        Some(WindowId::from(2)),
                        ElementId::Name(SharedString::from("live-input")),
                    ),
                    Rc::downgrade(&live_state),
                );
            });
        };

        let evicted = trim_active_inputs_preserving(None);
        assert_eq!(evicted, 1);
        assert_eq!(input_state_count(), (1, 1, 1));
        assert!(is_input_editing());

        drop(live_state);
        assert!(!is_input_editing());
        assert_eq!(input_state_count(), (0, 0, 0));
        clear_all_input_states();
    }

    #[test]
    fn keystroke_to_char_regular_key() {
        let ks = Keystroke {
            key: "a".into(),
            key_char: Some("a".into()),
            modifiers: Modifiers::default(),
        };
        assert_eq!(keystroke_to_char(&ks), Some('a'));
    }

    #[test]
    fn is_input_editing_reflects_state() {
        clear_all_input_states();
        assert!(!is_input_editing());

        let state = Rc::new(RefCell::new(super::super::EditState::new("x")));
        ACTIVE_INPUTS.with(|inputs| {
            inputs.borrow_mut().insert(
                (
                    Some(WindowId::from(1)),
                    ElementId::Name(SharedString::from("test-edit")),
                ),
                Rc::downgrade(&state),
            );
        });
        assert!(is_input_editing());

        state.borrow_mut().editing = false;
        assert!(!is_input_editing());
        clear_all_input_states();
    }

    #[test]
    fn input_state_count_tracks_live_entries() {
        clear_all_input_states();
        assert_eq!(input_state_count(), (0, 0, 0));

        let state = Rc::new(RefCell::new(super::super::EditState::default()));
        ACTIVE_INPUTS.with(|inputs| {
            inputs.borrow_mut().insert(
                (
                    Some(WindowId::from(1)),
                    ElementId::Name(SharedString::from("count-test")),
                ),
                Rc::downgrade(&state),
            );
        });
        assert_eq!(input_state_count(), (1, 1, 1));
        clear_all_input_states();
    }

    #[test]
    fn bounded_eviction_preserves_current_id_over_1200_ephemeral_inputs() {
        clear_all_input_states();

        let total = MAX_ACTIVE_INPUT_STATES + 250;
        let window_id = WindowId::from(42);
        let mut live_states = Vec::with_capacity(total);
        let mut last_key = (
            Some(window_id),
            ElementId::Name(SharedString::from("ephemeral-0")),
        );

        for i in 0..total {
            let key = (
                Some(window_id),
                ElementId::Name(SharedString::from(format!("ephemeral-{i}"))),
            );
            let state = Rc::new(RefCell::new(super::super::EditState::default()));
            ACTIVE_INPUTS.with(|inputs| {
                inputs
                    .borrow_mut()
                    .insert(key.clone(), Rc::downgrade(&state));
            });
            live_states.push(state);
            let _ = trim_active_inputs_preserving(Some(&key));

            assert!(
                ACTIVE_INPUTS.with(|s| s.borrow().contains_key(&key)),
                "currently rendered key {key:?} must not be evicted"
            );
            assert!(
                ACTIVE_INPUTS.with(|s| s.borrow().len()) <= MAX_ACTIVE_INPUT_STATES,
                "ACTIVE_INPUTS must remain bounded"
            );
            last_key = key;
        }

        assert!(ACTIVE_INPUTS.with(|s| s.borrow().contains_key(&last_key)));
        clear_all_input_states();
    }
}
