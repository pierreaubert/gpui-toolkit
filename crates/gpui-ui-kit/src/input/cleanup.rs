use super::misc::ACTIVE_INPUTS;
use gpui::ElementId;

/// Clean up active-editor tracking for an Input element.
///
/// Primary state lives inside `window.use_keyed_state` and is released
/// automatically when the element unmounts or its window closes. This helper
/// removes any tracked weak entry matching `id` across windows.
pub fn cleanup_input_state(id: &ElementId) {
    ACTIVE_INPUTS.with(|inputs| {
        inputs
            .borrow_mut()
            .retain(|(_, entry_id), weak| entry_id != id && weak.strong_count() > 0);
    });
}

/// Clean up active-editor tracking for Input elements whose IDs are not in the retained set.
pub fn cleanup_stale_input_states<S: std::hash::BuildHasher>(
    retained_ids: &std::collections::HashSet<ElementId, S>,
) {
    ACTIVE_INPUTS.with(|inputs| {
        inputs
            .borrow_mut()
            .retain(|(_, entry_id), weak| retained_ids.contains(entry_id) && weak.strong_count() > 0);
    });
}
