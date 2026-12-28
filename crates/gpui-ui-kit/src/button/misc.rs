use super::BUTTON_FOCUS_HANDLES;
use gpui::{App, ElementId, FocusHandle};

pub(super) const MAX_BUTTON_FOCUS_HANDLES: usize = 1024;

pub(super) fn button_focus_handle(id: &ElementId, cx: &mut App) -> FocusHandle {
    BUTTON_FOCUS_HANDLES.with(|handles| {
        let mut handles = handles.borrow_mut();
        if let Some(handle) = handles.get(id) {
            return handle.clone();
        }
        while handles.len() >= MAX_BUTTON_FOCUS_HANDLES {
            if let Some(key) = handles.keys().next().cloned() {
                handles.remove(&key);
            } else {
                break;
            }
        }
        let handle = cx.focus_handle();
        handles.insert(id.clone(), handle.clone());
        handle
    })
}

pub(super) fn take_preregistered_button_focus_handle(id: &ElementId) -> Option<FocusHandle> {
    BUTTON_FOCUS_HANDLES.with(|handles| handles.borrow_mut().remove(id))
}
