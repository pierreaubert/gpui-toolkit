use super::EDIT_STATES;
use super::FOCUS_HANDLES;
use super::FOCUS_SUBS;
use super::INPUT_ENTITIES;
use super::TEXT_ORIGINS;
use gpui::{ElementId, Keystroke};

pub(super) const MAX_THREAD_LOCAL_INPUT_STATES: usize = 1000;

fn remove_key_across_input_maps(id: &ElementId) -> (usize, usize, usize) {
    let focus_removed = usize::from(FOCUS_HANDLES.with(|handles| handles.borrow_mut().remove(id).is_some()));
    let edit_removed = usize::from(EDIT_STATES.with(|states| states.borrow_mut().remove(id).is_some()));
    let origins_removed = usize::from(TEXT_ORIGINS.with(|origins| origins.borrow_mut().remove(id).is_some()));
    FOCUS_SUBS.with(|subs| {
        subs.borrow_mut().remove(id);
    });
    INPUT_ENTITIES.with(|entities| {
        entities.borrow_mut().remove(id);
    });
    (focus_removed, edit_removed, origins_removed)
}

fn any_input_map_over_limit() -> bool {
    FOCUS_HANDLES.with(|h| h.borrow().len() > MAX_THREAD_LOCAL_INPUT_STATES)
        || EDIT_STATES.with(|s| s.borrow().len() > MAX_THREAD_LOCAL_INPUT_STATES)
        || TEXT_ORIGINS.with(|o| o.borrow().len() > MAX_THREAD_LOCAL_INPUT_STATES)
        || FOCUS_SUBS.with(|s| s.borrow().len() > MAX_THREAD_LOCAL_INPUT_STATES)
        || INPUT_ENTITIES.with(|e| e.borrow().len() > MAX_THREAD_LOCAL_INPUT_STATES)
}

/// Evict stale entries if thread-local storage exceeds maximum size,
/// always evicting the same `ElementId` across all maps simultaneously
/// and never evicting `preserve` (the currently-rendered element).
/// Returns the number of entries evicted from `(focus, edit, origins)`.
pub(super) fn trim_thread_local_storage_preserving(
    preserve: Option<&ElementId>,
) -> (usize, usize, usize) {
    if !any_input_map_over_limit() {
        return (0, 0, 0);
    }

    let mut focus_evicted = 0;
    let mut edit_evicted = 0;
    let mut origins_evicted = 0;

    // Reclaim entries whose cached GPUI entity has already been dropped first,
    // so live visible inputs are not evicted unnecessarily.
    let dead_keys: Vec<ElementId> = INPUT_ENTITIES.with(|entities| {
        entities
            .borrow()
            .iter()
            .filter(|(id, weak)| preserve != Some(*id) && weak.upgrade().is_none())
            .map(|(id, _)| id.clone())
            .collect()
    });
    for key in dead_keys {
        let is_editing = EDIT_STATES.with(|states| {
            states
                .borrow()
                .get(&key)
                .is_some_and(|state| state.borrow().editing)
        });
        if !is_editing {
            let (f, e, o) = remove_key_across_input_maps(&key);
            focus_evicted += f;
            edit_evicted += e;
            origins_evicted += o;
        }
    }

    loop {
        let candidate = EDIT_STATES
            .with(|states| {
                let s = states.borrow();
                (s.len() > MAX_THREAD_LOCAL_INPUT_STATES).then(|| {
                    s.iter()
                        .find(|(k, v)| preserve != Some(*k) && !v.borrow().editing)
                        .or_else(|| s.iter().find(|(k, _)| preserve != Some(*k)))
                        .map(|(k, _)| k.clone())
                })
            })
            .flatten()
            .or_else(|| {
                FOCUS_HANDLES.with(|handles| {
                    let h = handles.borrow();
                    (h.len() > MAX_THREAD_LOCAL_INPUT_STATES)
                        .then(|| h.keys().find(|k| preserve != Some(*k)).cloned())
                })?
            })
            .or_else(|| {
                FOCUS_SUBS.with(|subs| {
                    let s = subs.borrow();
                    (s.len() > MAX_THREAD_LOCAL_INPUT_STATES)
                        .then(|| s.keys().find(|k| preserve != Some(*k)).cloned())
                })?
            })
            .or_else(|| {
                TEXT_ORIGINS.with(|origins| {
                    let o = origins.borrow();
                    (o.len() > MAX_THREAD_LOCAL_INPUT_STATES)
                        .then(|| o.keys().find(|k| preserve != Some(*k)).cloned())
                })?
            })
            .or_else(|| {
                INPUT_ENTITIES.with(|entities| {
                    let e = entities.borrow();
                    (e.len() > MAX_THREAD_LOCAL_INPUT_STATES)
                        .then(|| e.keys().find(|k| preserve != Some(*k)).cloned())
                })?
            });

        match candidate {
            Some(key) => {
                let (f, e, o) = remove_key_across_input_maps(&key);
                focus_evicted += f;
                edit_evicted += e;
                origins_evicted += o;
            }
            None => break,
        }
    }

    (focus_evicted, edit_evicted, origins_evicted)
}

/// Evict oldest entries if thread-local storage exceeds maximum size.
/// This prevents unbounded memory growth when cleanup functions are not called.
/// Returns the number of entries evicted from each map.
fn trim_thread_local_storage() -> (usize, usize, usize) {
    trim_thread_local_storage_preserving(None)
}

/// Bounded eviction triggered on insertion, preserving `preserve`.
pub(super) fn trim_input_storage_if_needed(preserve: &ElementId) {
    let _ = trim_thread_local_storage_preserving(Some(preserve));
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
    EDIT_STATES.with(|states| states.borrow().values().any(|state| state.borrow().editing))
}

/// Get the current count of stored input states.
///
/// Useful for debugging memory leaks. If this number grows beyond
/// `MAX_THREAD_LOCAL_INPUT_STATES`, older entries will be automatically evicted.
///
/// # Returns
/// A tuple of (`focus_handle_count`, `edit_state_count`)
pub fn input_state_count() -> (usize, usize, usize) {
    let _ = trim_thread_local_storage();
    let focus_count = FOCUS_HANDLES.with(|handles| handles.borrow().len());
    let edit_count = EDIT_STATES.with(|states| states.borrow().len());
    let origins_count = TEXT_ORIGINS.with(|origins| origins.borrow().len());
    (focus_count, edit_count, origins_count)
}

/// Clear all input states.
///
/// This removes all thread-local state for all Input components.
/// Use with caution - this will reset all input editing state.
pub fn clear_all_input_states() {
    FOCUS_HANDLES.with(|handles| {
        handles.borrow_mut().clear();
    });
    EDIT_STATES.with(|states| {
        states.borrow_mut().clear();
    });
    FOCUS_SUBS.with(|subs| {
        subs.borrow_mut().clear();
    });
    TEXT_ORIGINS.with(|origins| {
        origins.borrow_mut().clear();
    });
    INPUT_ENTITIES.with(|entities| {
        entities.borrow_mut().clear();
    });
}

#[cfg(test)]
mod tests {
    use super::{
        EDIT_STATES, MAX_THREAD_LOCAL_INPUT_STATES, TEXT_ORIGINS, clear_all_input_states,
        input_state_count, is_input_editing, keystroke_to_char, trim_thread_local_storage,
    };
    use gpui::{ElementId, Keystroke, Modifiers, SharedString};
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
    fn test_text_origins_trimmed() {
        // Fill TEXT_ORIGINS beyond the limit
        TEXT_ORIGINS.with(|origins| {
            let mut origins = origins.borrow_mut();
            origins.clear();
            for i in 0..=MAX_THREAD_LOCAL_INPUT_STATES {
                origins.insert(
                    ElementId::Name(SharedString::from(format!("origin-{i}"))),
                    i as f32,
                );
            }
        });

        let (_, _, evicted) = trim_thread_local_storage();
        assert!(evicted > 0, "TEXT_ORIGINS should have been trimmed");

        let count = TEXT_ORIGINS.with(|origins| origins.borrow().len());
        assert!(
            count <= MAX_THREAD_LOCAL_INPUT_STATES,
            "TEXT_ORIGINS count {count} should be <= {MAX_THREAD_LOCAL_INPUT_STATES}"
        );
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

        EDIT_STATES.with(|states| {
            let mut states = states.borrow_mut();
            states.insert(
                ElementId::Name(SharedString::from("test-edit")),
                Rc::new(RefCell::new(super::super::EditState::new("x"))),
            );
        });
        assert!(is_input_editing());
        clear_all_input_states();
    }

    #[test]
    fn input_state_count_trims_all_maps() {
        clear_all_input_states();
        TEXT_ORIGINS.with(|origins| {
            origins
                .borrow_mut()
                .insert(ElementId::Name(SharedString::from("count-test")), 42.0);
        });
        let (focus, edit, origins) = input_state_count();
        assert_eq!(focus, 0);
        assert_eq!(edit, 0);
        assert_eq!(origins, 1);
        clear_all_input_states();
    }

    #[test]
    fn bounded_eviction_preserves_current_id_over_1200_ephemeral_inputs() {
        clear_all_input_states();

        let total = MAX_THREAD_LOCAL_INPUT_STATES + 250;
        let mut last_id = ElementId::Name(SharedString::from("ephemeral-0"));
        for i in 0..total {
            let id = ElementId::Name(SharedString::from(format!("ephemeral-{i}")));
            EDIT_STATES.with(|states| {
                states.borrow_mut().insert(
                    id.clone(),
                    Rc::new(RefCell::new(super::super::EditState::default())),
                );
            });
            TEXT_ORIGINS.with(|origins| {
                origins.borrow_mut().insert(id.clone(), i as f32);
            });
            super::trim_input_storage_if_needed(&id);

            assert!(
                EDIT_STATES.with(|s| s.borrow().contains_key(&id)),
                "currently rendered id {id} must not be evicted"
            );
            assert!(
                TEXT_ORIGINS.with(|o| o.borrow().contains_key(&id)),
                "currently rendered origin {id} must not be evicted"
            );
            assert!(
                EDIT_STATES.with(|s| s.borrow().len()) <= MAX_THREAD_LOCAL_INPUT_STATES,
                "EDIT_STATES must remain bounded"
            );
            assert!(
                TEXT_ORIGINS.with(|o| o.borrow().len()) <= MAX_THREAD_LOCAL_INPUT_STATES,
                "TEXT_ORIGINS must remain bounded"
            );
            last_id = id;
        }

        assert!(EDIT_STATES.with(|s| s.borrow().contains_key(&last_id)));
        assert!(TEXT_ORIGINS.with(|o| o.borrow().contains_key(&last_id)));
        clear_all_input_states();
    }
}
