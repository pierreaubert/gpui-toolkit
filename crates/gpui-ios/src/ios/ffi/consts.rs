use super::app_callback_cell::AppCallbackCell;
use super::asset_source_cell::AssetSourceCell;
use super::ios_app_state::IosAppState;
use super::window_list_wrapper::WindowListWrapper;
use std::backtrace::Backtrace;
use std::panic::{self};
use std::sync::{Once, OnceLock, atomic::AtomicBool};

pub(super) static IOS_APP_STATE: OnceLock<IosAppState> = OnceLock::new();

pub(super) static REQUEST_FRAME_DISABLED: AtomicBool = AtomicBool::new(false);

pub(super) static IOS_PANIC_HOOK: Once = Once::new();

pub(crate) static IOS_WINDOW_LIST: OnceLock<WindowListWrapper> = OnceLock::new();

pub(super) static PRIMARY_SCENE: OnceLock<std::sync::Mutex<crate::scene_state::PrimaryScene>> =
    OnceLock::new();

/// The claimed-primary-scene state machine (see `crate::scene_state`).
pub(crate) fn primary_scene_state() -> &'static std::sync::Mutex<crate::scene_state::PrimaryScene> {
    PRIMARY_SCENE.get_or_init(|| std::sync::Mutex::new(crate::scene_state::PrimaryScene::new()))
}

/// The primary `UIWindowScene*` as a raw pointer, or null before any
/// scene connects (app-delegate-only hosts).
pub(crate) fn current_primary_scene() -> *mut std::ffi::c_void {
    primary_scene_state()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .primary()
        .map_or(std::ptr::null_mut(), |scene| scene as *mut std::ffi::c_void)
}

/// Initialise and return the app window list.
///
/// Scene-based and foreign-parent hosts never call `run_app`, so the list
/// cannot depend on it (or on `gpui_ios_initialize`) having run first.
pub(crate) fn ensure_window_list() -> &'static WindowListWrapper {
    IOS_WINDOW_LIST.get_or_init(WindowListWrapper::new)
}

/// Snapshot all registered window addresses so callers can release the lock
/// before invoking callbacks that may re-enter `register_window` or
/// `unregister_window`.
pub(crate) fn window_snapshot() -> smallvec::SmallVec<[usize; 4]> {
    ensure_window_list().0.lock().clone()
}

/// Invoke `f` for each currently registered window without holding the window
/// list lock across `f`. Re-validates membership before each step so a callback
/// that unregisters a sibling window never causes a stale dereference.
pub(crate) fn for_each_registered_window(
    mut f: impl FnMut(&'static super::super::window::IosWindow),
) {
    let snapshot = window_snapshot();
    for addr in snapshot {
        if addr == 0 {
            continue;
        }
        if !ensure_window_list().0.lock().contains(&addr) {
            continue;
        }
        // SAFETY: `addr` was verified in the live window registry immediately
        // before use on the UIKit main thread.
        let window = unsafe { &*(addr as *const super::super::window::IosWindow) };
        f(window);
    }
}

pub(crate) fn register_window(window: *const super::super::window::IosWindow) {
    if window.is_null() {
        return;
    }
    let addr = window as usize;
    let mut windows = ensure_window_list().0.lock();
    if !windows.contains(&addr) {
        windows.push(addr);
    }
    drop(windows);
    log::info!("GPUI iOS: Registered window {:p}", window);
}

pub(crate) fn unregister_window(window: *const super::super::window::IosWindow) {
    if let Some(wrapper) = IOS_WINDOW_LIST.get() {
        let addr = window as usize;
        wrapper.0.lock().retain(|w| *w != addr);
        log::info!("GPUI iOS: Unregistered window {:p}", window);
    }
}

pub(crate) fn current_window() -> *const super::super::window::IosWindow {
    if let Some(wrapper) = IOS_WINDOW_LIST.get()
        && let Some(&addr) = wrapper.0.lock().last()
    {
        return addr as *const super::super::window::IosWindow;
    }
    std::ptr::null()
}

pub(crate) fn registered_window(
    window: *const super::super::window::IosWindow,
) -> Option<&'static super::super::window::IosWindow> {
    if window.is_null() {
        return None;
    }

    if let Some(wrapper) = IOS_WINDOW_LIST.get() {
        let addr = window as usize;
        if wrapper.0.lock().contains(&addr) {
            // SAFETY: `window` is registered in `IOS_WINDOW_LIST` and remains
            // boxed until `unregister_window` runs on teardown.
            return unsafe { Some(&*window) };
        }
    }

    None
}

pub(super) static APP_CALLBACK: OnceLock<AppCallbackCell> = OnceLock::new();

pub(super) static ASSET_SOURCE: OnceLock<AssetSourceCell> = OnceLock::new();

pub(super) fn install_ios_panic_hook() {
    IOS_PANIC_HOOK.call_once(|| {
        let previous_hook = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            log::error!(
                "GPUI iOS: Rust panic: {info}\n{}",
                Backtrace::force_capture()
            );
            previous_hook(info);
        }));
    });
}
