use super::number_edit_state::NumberEditState;
use gpui::{App, ElementId, Keystroke, WindowId};
use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::rc::{Rc, Weak};

pub(super) const MAX_NUMBER_INPUT_STATES: usize = 500;

type ActiveNumberInputKey = (Option<WindowId>, ElementId);

thread_local! {
    /// Window-scoped weak registry of live mounted `NumberInput` edit states
    /// for window-free `is_number_input_editing()` queries.
    static ACTIVE_NUMBER_INPUTS: RefCell<FxHashMap<ActiveNumberInputKey, Weak<RefCell<NumberEditState>>>> =
        RefCell::new(FxHashMap::default());
    static NUMBER_INPUT_WINDOW_CLEANUP_HOOKS: RefCell<FxHashSet<WindowId>> =
        RefCell::new(FxHashSet::default());
}

fn ensure_window_cleanup_hook(window_id: WindowId, cx: &mut App) {
    let needs_hook =
        NUMBER_INPUT_WINDOW_CLEANUP_HOOKS.with(|hooks| hooks.borrow_mut().insert(window_id));
    if needs_hook {
        std::mem::forget(cx.on_window_closed(move |_cx, closed_id| {
            if closed_id == window_id {
                NUMBER_INPUT_WINDOW_CLEANUP_HOOKS.with(|hooks| {
                    hooks.borrow_mut().remove(&closed_id);
                });
                ACTIVE_NUMBER_INPUTS.with(|inputs| {
                    inputs.borrow_mut().retain(|(wid, _), weak| {
                        *wid != Some(closed_id) && weak.strong_count() > 0
                    });
                });
            }
        }));
    }
}

/// Returns true if any `NumberInput` is currently in editing mode.
/// Useful for parent views that need to suppress keybindings during text entry.
pub fn is_number_input_editing() -> bool {
    ACTIVE_NUMBER_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        inputs.retain(|_, weak| weak.strong_count() > 0);
        inputs
            .values()
            .any(|weak| weak.upgrade().is_some_and(|rc| rc.borrow().editing))
    })
}

fn trim_number_input_storage_preserving(preserve: Option<&ActiveNumberInputKey>) {
    ACTIVE_NUMBER_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        inputs.retain(|k, weak| Some(k) == preserve || weak.strong_count() > 0);
        while inputs.len() > MAX_NUMBER_INPUT_STATES {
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
                }
                None => break,
            }
        }
    });
}

pub(super) fn register_active_number_input(
    window_id: WindowId,
    id: &ElementId,
    weak: Weak<RefCell<NumberEditState>>,
    cx: &mut App,
) {
    ensure_window_cleanup_hook(window_id, cx);
    let key = (Some(window_id), id.clone());
    let over_limit = ACTIVE_NUMBER_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        inputs.insert(key.clone(), weak);
        inputs.len() > MAX_NUMBER_INPUT_STATES
    });
    if over_limit {
        trim_number_input_storage_preserving(Some(&key));
    }
}

pub(super) fn unregister_active_number_input(
    window_id: Option<WindowId>,
    id: &ElementId,
    edit_state: &Rc<RefCell<NumberEditState>>,
) {
    let key = (window_id, id.clone());
    ACTIVE_NUMBER_INPUTS.with(|inputs| {
        let mut inputs = inputs.borrow_mut();
        if let Some(existing) = inputs.get(&key)
            && Weak::ptr_eq(existing, &Rc::downgrade(edit_state))
        {
            inputs.remove(&key);
        }
    });
}

/// Clean up active-editor tracking for a `NumberInput` element.
///
/// Primary state lives inside `window.use_keyed_state` and is released
/// automatically when the element unmounts or its window closes. This helper
/// removes any tracked weak entry matching `id` across windows.
pub fn cleanup_number_input_state(id: &ElementId) {
    ACTIVE_NUMBER_INPUTS.with(|inputs| {
        inputs
            .borrow_mut()
            .retain(|(_, entry_id), weak| entry_id != id && weak.strong_count() > 0);
    });
    trim_number_input_storage_preserving(None);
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

#[cfg(test)]
mod tests {
    use super::super::NumberEditState;
    use super::{
        ACTIVE_NUMBER_INPUTS, MAX_NUMBER_INPUT_STATES, cleanup_number_input_state,
        is_number_input_editing, keystroke_to_char, trim_number_input_storage_preserving,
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
    fn keystroke_to_char_regular_key() {
        let ks = Keystroke {
            key: "1".into(),
            key_char: Some("1".into()),
            modifiers: Modifiers::default(),
        };
        assert_eq!(keystroke_to_char(&ks), Some('1'));
    }

    #[test]
    fn is_number_input_editing_reflects_state() {
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());
        assert!(!is_number_input_editing());

        let state = Rc::new(RefCell::new(NumberEditState::new("5")));
        ACTIVE_NUMBER_INPUTS.with(|inputs| {
            inputs.borrow_mut().insert(
                (
                    Some(WindowId::from(1)),
                    ElementId::Name(SharedString::from("num-edit")),
                ),
                Rc::downgrade(&state),
            );
        });
        assert!(is_number_input_editing());

        drop(state);
        assert!(!is_number_input_editing());
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());
    }

    #[test]
    fn cleanup_number_input_state_removes_edit_state() {
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());
        let id = ElementId::Name(SharedString::from("cleanup-test"));
        let state = Rc::new(RefCell::new(NumberEditState::default()));
        ACTIVE_NUMBER_INPUTS.with(|inputs| {
            inputs
                .borrow_mut()
                .insert((Some(WindowId::from(1)), id.clone()), Rc::downgrade(&state));
        });

        cleanup_number_input_state(&id);
        assert!(
            !ACTIVE_NUMBER_INPUTS.with(|s| s.borrow().keys().any(|(_, entry_id)| entry_id == &id))
        );
    }

    #[test]
    fn trim_number_input_storage_evicts_oldest() {
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());
        let mut live_states = Vec::with_capacity(MAX_NUMBER_INPUT_STATES + 1);

        for i in 0..=MAX_NUMBER_INPUT_STATES {
            let state = Rc::new(RefCell::new(NumberEditState::default()));
            ACTIVE_NUMBER_INPUTS.with(|inputs| {
                inputs.borrow_mut().insert(
                    (
                        Some(WindowId::from(1)),
                        ElementId::Name(SharedString::from(format!("s-{i}"))),
                    ),
                    Rc::downgrade(&state),
                );
            });
            live_states.push(state);
        }

        cleanup_number_input_state(&ElementId::Name(SharedString::from("unused")));
        let count = ACTIVE_NUMBER_INPUTS.with(|s| s.borrow().len());
        assert!(count <= MAX_NUMBER_INPUT_STATES);
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());
    }

    #[test]
    fn bounded_eviction_preserves_current_id_over_1200_ephemeral_number_inputs() {
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());

        let total = 1200;
        let window_id = WindowId::from(7);
        let mut live_states = Vec::with_capacity(total);
        let mut last_key = (
            Some(window_id),
            ElementId::Name(SharedString::from("num-ephemeral-0")),
        );

        for i in 0..total {
            let key = (
                Some(window_id),
                ElementId::Name(SharedString::from(format!("num-ephemeral-{i}"))),
            );
            let state = Rc::new(RefCell::new(NumberEditState::default()));
            ACTIVE_NUMBER_INPUTS.with(|inputs| {
                inputs
                    .borrow_mut()
                    .insert(key.clone(), Rc::downgrade(&state));
            });
            live_states.push(state);
            trim_number_input_storage_preserving(Some(&key));

            assert!(
                ACTIVE_NUMBER_INPUTS.with(|s| s.borrow().contains_key(&key)),
                "currently rendered key {key:?} must not be evicted"
            );
            assert!(
                ACTIVE_NUMBER_INPUTS.with(|s| s.borrow().len()) <= MAX_NUMBER_INPUT_STATES,
                "ACTIVE_NUMBER_INPUTS must remain bounded"
            );
            last_key = key;
        }

        assert!(ACTIVE_NUMBER_INPUTS.with(|s| s.borrow().contains_key(&last_key)));
        ACTIVE_NUMBER_INPUTS.with(|inputs| inputs.borrow_mut().clear());
    }
}
