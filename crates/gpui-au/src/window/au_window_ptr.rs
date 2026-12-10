//! Multi-instance main-thread lease registry for the AU binding.
//!
//! GPUI owns each `AuWindow` box (`Box<dyn PlatformWindow>` returned from
//! `AuPlatform::open_window`). Because a DAW can instantiate multiple `AUv3`
//! editors on the same main thread inside one extension process, each
//! `AuContext` carries a non-reused [`EditorHandle`] mapped to its own
//! leased slot here:
//!
//! - Per-instance isolation: [`with_au_window_handle`] resolves only the
//!   window registered for that [`EditorHandle`]; closing instance A never
//!   affects instance B.
//! - Checked resolution with leases: [`unregister_au_window_handle`] closes
//!   the slot immediately (later calls resolve to `None`), while destruction
//!   deferred through [`defer_until_instance_idle`] waits until the last
//!   active lease on that instance returns.
//! - Main-thread confinement in every build profile: foreign threads resolve
//!   to `None` instead of dereferencing `!Send` `AuWindow` state.

use super::au_window::AuWindow;
use crate::params::AuParameterTree;
use gpui_foreign_parent::{EditorHandle, EditorHandleExhausted};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT_AU_HANDLE: AtomicUsize = AtomicUsize::new(1);

fn next_editor_handle() -> Result<EditorHandle, EditorHandleExhausted> {
    let mut current = NEXT_AU_HANDLE.load(Ordering::Relaxed);
    loop {
        let next = current
            .checked_add(1)
            .filter(|_| current != 0)
            .ok_or(EditorHandleExhausted)?;
        match NEXT_AU_HANDLE.compare_exchange_weak(
            current,
            next,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return EditorHandle::from_usize(current).ok_or(EditorHandleExhausted),
            Err(actual) => current = actual,
        }
    }
}

#[cfg(not(test))]
fn is_main_thread() -> bool {
    use objc::{
        class, msg_send,
        runtime::{BOOL, YES},
        sel, sel_impl,
    };
    // SAFETY: `NSThread` and its `isMainThread` class method always
    // exist; the message takes no arguments and returns a `BOOL`.
    unsafe {
        let is_main: BOOL = msg_send![class!(NSThread), isMainThread];
        is_main == YES
    }
}

#[cfg(test)]
fn is_main_thread() -> bool {
    // Unit tests run on harness threads; the slot confinement under test
    // is the lease/close logic, not AppKit thread identity.
    true
}

/// Runs once the last lease drains after close (or immediately when idle).
type DeferredDrop = Box<dyn FnOnce()>;

#[derive(Default)]
struct AuWindowSlot {
    window: Option<NonNull<AuWindow>>,
    leases: usize,
    closing: bool,
    deferred: Vec<DeferredDrop>,
}

#[derive(Default)]
struct AuWindowRegistry {
    slots: HashMap<EditorHandle, AuWindowSlot>,
    latest: Option<EditorHandle>,
}

thread_local! {
    static AU_WINDOWS: RefCell<AuWindowRegistry> = RefCell::new(AuWindowRegistry::default());
    static LAST_OPENED_INSTANCE: RefCell<Option<(EditorHandle, Arc<AuParameterTree>)>> =
        const { RefCell::new(None) };
}

fn finish_slot_if_idle(registry: &mut AuWindowRegistry, handle: EditorHandle) -> Vec<DeferredDrop> {
    let should_remove = registry
        .slots
        .get(&handle)
        .is_some_and(|slot| slot.leases == 0 && slot.closing);
    if !should_remove {
        return Vec::new();
    }
    let removed = registry.slots.remove(&handle);
    if registry.latest == Some(handle) {
        registry.latest = None;
    }
    if registry.slots.is_empty() {
        registry.slots = HashMap::new();
    }
    removed.map_or_default(|slot| slot.deferred)
}

struct InstanceLeaseGuard(EditorHandle);

impl Drop for InstanceLeaseGuard {
    fn drop(&mut self) {
        let deferred = AU_WINDOWS.with(|registry| {
            let mut registry = registry.borrow_mut();
            if let Some(slot) = registry.slots.get_mut(&self.0) {
                slot.leases = slot.leases.saturating_sub(1);
            }
            finish_slot_if_idle(&mut registry, self.0)
        });
        for drop_deferred in deferred {
            drop_deferred();
        }
    }
}

/// Take the `(EditorHandle, Arc<AuParameterTree>)` stashed by the most recent
/// `AuPlatform::open_window` call on this thread.
pub(crate) fn take_last_opened_instance() -> Option<(EditorHandle, Arc<AuParameterTree>)> {
    LAST_OPENED_INSTANCE.with(|cell| cell.borrow_mut().take())
}

/// Clear any unclaimed `LAST_OPENED_INSTANCE` handoff on failed attach.
pub(crate) fn clear_last_opened_instance() {
    LAST_OPENED_INSTANCE.with(|cell| {
        cell.borrow_mut().take();
    });
}

/// Execute a callback with a leased reference to the AU window identified by
/// `handle`. Off the main thread or after close this resolves to `None`.
pub(crate) fn with_au_window_handle<F, R>(handle: EditorHandle, f: F) -> Option<R>
where
    F: FnOnce(&AuWindow) -> R,
{
    if !is_main_thread() {
        return None;
    }
    let window = AU_WINDOWS.with(|registry| {
        let mut registry = registry.borrow_mut();
        let slot = registry.slots.get_mut(&handle)?;
        if slot.closing {
            return None;
        }
        let window = slot.window?;
        slot.leases = slot.leases.saturating_add(1);
        Some(window)
    })?;
    let _lease = InstanceLeaseGuard(handle);
    // SAFETY: `window` names the live `AuWindow` boxed by GPUI in
    // `AuPlatform::open_window`; `_lease` defers `AuContext` drop past this
    // call, and access is confined to the main thread.
    Some(f(unsafe { window.as_ref() }))
}

/// Execute a callback on the most recently registered AU window (legacy/test helper).
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn with_au_window<F, R>(f: F) -> Option<R>
where
    F: FnOnce(&AuWindow) -> R,
{
    if !is_main_thread() {
        return None;
    }
    let handle = AU_WINDOWS.with(|registry| registry.borrow().latest)?;
    with_au_window_handle(handle, f)
}

/// Register a newly boxed `AuWindow` under a fresh [`EditorHandle`].
///
/// # Errors
///
/// Returns [`EditorHandleExhausted`] when the handle space is exhausted,
/// so window creation fails cleanly instead of panicking.
pub(crate) fn register_au_window_instance(
    boxed: &AuWindow,
) -> Result<EditorHandle, EditorHandleExhausted> {
    assert!(
        is_main_thread(),
        "AuWindow must only be used on the main thread"
    );
    let ptr = NonNull::from(boxed);
    let handle = next_editor_handle()?;
    AU_WINDOWS.with(|registry| {
        let mut registry = registry.borrow_mut();
        registry.slots.insert(
            handle,
            AuWindowSlot {
                window: Some(ptr),
                leases: 0,
                closing: false,
                deferred: Vec::new(),
            },
        );
        registry.latest = Some(handle);
    });
    LAST_OPENED_INSTANCE.with(|cell| {
        *cell.borrow_mut() = Some((handle, boxed.parameters_arc()));
    });
    let msg = format!(
        "SOTF AuWindow: registered handle={} at {ptr:p}",
        handle.as_usize()
    );
    crate::helpers::nslog_verbose(msg.as_bytes());
    Ok(handle)
}

/// Register a window and ignore the returned handle (unit-test helper).
#[cfg(test)]
pub(crate) fn register_au_window(boxed: &AuWindow) {
    let _ = register_au_window_instance(boxed);
    clear_last_opened_instance();
}

/// Close one instance's slot immediately; deferred drops run once active
/// leases for `handle` drain.
pub(crate) fn unregister_au_window_handle(handle: EditorHandle) {
    if !is_main_thread() {
        return;
    }
    let deferred = AU_WINDOWS.with(|registry| {
        let mut registry = registry.borrow_mut();
        if let Some(slot) = registry.slots.get_mut(&handle) {
            slot.closing = true;
            slot.window = None;
        }
        finish_slot_if_idle(&mut registry, handle)
    });
    for drop_deferred in deferred {
        drop_deferred();
    }
}

/// Close the most recently registered slot (unit-test helper).
#[cfg(test)]
pub(crate) fn unregister_au_window() {
    if !is_main_thread() {
        return;
    }
    let latest = AU_WINDOWS.with(|registry| registry.borrow().latest);
    if let Some(handle) = latest {
        unregister_au_window_handle(handle);
    }
}

/// Run `drop_deferred` immediately when `handle` has no active lease, or once
/// its last active lease returns.
pub(crate) fn defer_until_instance_idle(
    handle: Option<EditorHandle>,
    drop_deferred: impl FnOnce() + 'static,
) {
    if !is_main_thread() {
        drop_deferred();
        return;
    }
    let Some(handle) = handle else {
        drop_deferred();
        return;
    };
    let queued = AU_WINDOWS.with(|registry| {
        let mut registry = registry.borrow_mut();
        if let Some(slot) = registry.slots.get_mut(&handle)
            && slot.leases > 0
        {
            slot.deferred.push(Box::new(drop_deferred));
            None
        } else {
            // Ensure a closed idle slot is cleaned up.
            let extra = finish_slot_if_idle(&mut registry, handle);
            Some((drop_deferred, extra))
        }
    });
    if let Some((immediate, extra)) = queued {
        for deferred in extra {
            deferred();
        }
        immediate();
    }
}

/// Legacy single-slot `defer_until_idle` helper for existing unit tests.
#[cfg(test)]
pub(crate) fn defer_until_idle(drop_deferred: impl FnOnce() + 'static) {
    if !is_main_thread() {
        drop_deferred();
        return;
    }
    // Check if any slot currently has an active lease (after `unregister_au_window`
    // cleared `latest`, the closing slot is still in `slots` while `leases > 0`).
    let active_handle = AU_WINDOWS.with(|registry| {
        let registry = registry.borrow();
        registry.latest.or_else(|| {
            registry
                .slots
                .iter()
                .find(|(_, slot)| slot.leases > 0)
                .map(|(&h, _)| h)
        })
    });
    defer_until_instance_idle(active_handle, drop_deferred);
}
