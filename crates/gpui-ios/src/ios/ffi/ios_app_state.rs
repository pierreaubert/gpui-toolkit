use super::consts::IOS_APP_STATE;
use super::consts::ensure_window_list;
use super::consts::install_ios_panic_hook;
use super::misc::retain_application_for_process_lifetime;
use super::take::take_app_callback;
use super::take::take_asset_source;
use gpui::{App, AppContext, WindowOptions};
use std::rc::Rc;

/// Initialized marker; the launch callback itself is main-thread state.
pub(super) struct IosAppState;

std::thread_local! {
    /// Pending `Platform::run` completion callback.
    ///
    /// GPUI hands it over as a non-`Send` `Box<dyn FnOnce()>`, and both
    /// the store (`Platform::run`) and the takes (app-delegate launch,
    /// `run_app`) happen on the main thread, so a thread-local is the
    /// sound home for it — no `UnsafeCell` in a `static`.
    static FINISH_LAUNCHING: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Stash the launch-completion callback for the app-delegate callback.
pub(super) fn store_finish_launching_callback(callback: Box<dyn FnOnce()>) {
    FINISH_LAUNCHING.with(|pending| *pending.borrow_mut() = Some(callback));
}

/// Take the pending launch-completion callback, if any.
pub(super) fn take_finish_launching_callback() -> Option<Box<dyn FnOnce()>> {
    FINISH_LAUNCHING.with(|pending| pending.borrow_mut().take())
}

pub fn run_app() {
    install_ios_panic_hook();
    log::info!("GPUI iOS: Starting application");
    if IOS_APP_STATE.get().is_none() {
        let _ = IOS_APP_STATE.set(IosAppState);
        ensure_window_list();
    }

    let platform = Rc::new(super::super::IosPlatform::new());
    let app = gpui::Application::with_platform(platform);
    let app = if let Some(assets) = take_asset_source() {
        app.with_assets(assets)
    } else {
        app
    };
    retain_application_for_process_lifetime(&app);
    app.run(|cx: &mut App| {
        if let Some(cb) = take_app_callback() {
            cb(cx);
        } else {
            log::warn!("GPUI iOS: No app callback registered — opening default empty window");
            cx.open_window(
                WindowOptions {
                    window_bounds: None,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| gpui::Empty),
            )
            .expect("Failed to open default window");
            cx.activate(true);
        }
    });

    if let Some(callback) = take_finish_launching_callback() {
        callback();
    }
}
