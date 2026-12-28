//! iOS showcase staticlib — bridges gpui-showcase into the iOS app.
//!
//! This crate compiles to a static library (.a) that the Xcode project links.
//! The Swift `AppDelegate` calls `showcase_ios_start()` to launch the GPUI app.

#[cfg(any(target_os = "ios", target_os = "tvos"))]
mod imp {
    use super::misc::ffi_guard;
    use gpui::*;
    use gpui_showcase::Showcase;
    use gpui_ui_kit::accessibility::AccessibilityTree;
    use gpui_ui_kit::i18n::I18nState;
    use gpui_ui_kit::theme::{ThemeState, ThemeVariant};
    use gpui_ui_kit::DesignSystemState;

    /// Called from Swift to start the GPUI application.
    #[unsafe(no_mangle)]
    pub extern "C" fn showcase_ios_start() {
        ffi_guard(|| {
            // Set up logging to os_log
            oslog::OsLogger::new("org.spinorama.gpui-showcase")
                .level_filter(log::LevelFilter::Info)
                .init()
                .ok();

            log::info!("showcase_ios_start: registering app callback");

            gpui_ios::ios::ffi::set_app_callback(Box::new(|cx: &mut App| {
                log::info!("GPUI app callback: setting up showcase");

                // Initialize theme, design system, accessibility tree, and i18n
                cx.set_global(ThemeState::with_variant(ThemeVariant::Dark));
                cx.set_global(DesignSystemState::new());
                cx.set_global(AccessibilityTree::new());
                cx.set_global(I18nState::new());

                // Open a fullscreen window with the full showcase
                let open_result = cx.open_window(
                    WindowOptions {
                        window_bounds: None,
                        ..Default::default()
                    },
                    |_, cx| cx.new(Showcase::new),
                );

                if let Err(error) = open_result {
                    log::error!("[iOS] Failed to open showcase window: {error}");
                    return;
                }

                cx.activate(true);
            }));

            log::info!("showcase_ios_start: calling run_app");
            gpui_ios::ios::ffi::run_app();
        })
    }
}

#[cfg(any(target_os = "ios", target_os = "tvos"))]
mod misc;
