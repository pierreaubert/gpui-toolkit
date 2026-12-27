//! iOS Platform implementation — implements the GPUI Platform trait.

use super::{IosDispatcher, IosDisplay, IosWindow};
use anyhow::anyhow;
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, BackgroundExecutor, ClipboardItem, CursorStyle,
    DummyKeyboardMapper, ForegroundExecutor, Keymap, Menu, MenuItem, PathPromptOptions, Platform,
    PlatformDisplay, PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem,
    PlatformWindow, Result, Task, ThermalState, WindowAppearance, WindowParams,
};
use objc::{class, msg_send, runtime::Object, sel, sel_impl};
use parking_lot::Mutex;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

#[inline]
fn is_main_thread() -> bool {
    unsafe extern "C" {
        fn pthread_main_np() -> std::ffi::c_int;
    }
    // SAFETY: `pthread_main_np` is a thread-safe Darwin libSystem query taking
    // no arguments and returning non-zero on the main thread.
    unsafe { pthread_main_np() != 0 }
}

pub struct IosPlatform {
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    state: Mutex<IosPlatformState>,
    /// Foreign-parent mode: no app-delegate launch flow. `run()` invokes
    /// the launch callback synchronously (the host owns the loop) and
    /// `open_window` routes to the foreign constructor when the create
    /// entry point stashed a parent view.
    foreign: bool,
}

pub(crate) struct IosPlatformState {
    finish_launching: Option<Box<dyn FnOnce()>>,
    quit_callback: Option<Box<dyn FnMut() -> bool>>,
    open_urls_callback: Option<Box<dyn FnMut(Vec<String>)>>,
}

impl Default for IosPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl IosPlatform {
    pub fn new() -> Self {
        let dispatcher = Arc::new(IosDispatcher);
        let background_executor = BackgroundExecutor::new(dispatcher.clone());
        let foreground_executor = ForegroundExecutor::new(dispatcher);
        let text_system: Arc<dyn PlatformTextSystem> = Arc::new(super::IosTextSystem::new());

        Self {
            background_executor,
            foreground_executor,
            text_system,
            state: Mutex::new(IosPlatformState {
                finish_launching: None,
                quit_callback: None,
                open_urls_callback: None,
            }),
            foreign: false,
        }
    }

    /// Platform for foreign-parent embedding (extension hosts).
    pub fn new_foreign() -> Self {
        let mut platform = Self::new();
        platform.foreign = true;
        platform
    }
}

struct IosKeyboardLayout;

impl PlatformKeyboardLayout for IosKeyboardLayout {
    fn id(&self) -> &str {
        "ios-default"
    }

    fn name(&self) -> &str {
        "iOS Default"
    }
}

impl Platform for IosPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text_system.clone()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        if self.foreign {
            // Extension hosts own the run loop; there is no app-delegate
            // launch flow to wait for.
            log::info!("GPUI iOS: foreign Platform::run() invoking launch callback now");
            on_finish_launching();
            return;
        }
        let mut state = self.state.lock();
        state.finish_launching = Some(on_finish_launching);
        if let Some(callback) = state.finish_launching.take() {
            drop(state);
            super::ffi::set_finish_launching_callback(callback);
        }
        log::info!("GPUI iOS: Platform::run() completed, waiting for app delegate callback");
    }

    fn quit(&self) {
        log::warn!("iOS apps cannot programmatically quit");
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<OsString>) {
        log::warn!("iOS apps cannot restart themselves");
    }

    fn activate(&self, _ignoring_other_apps: bool) {}

    fn hide(&self) {}

    fn hide_other_apps(&self) {}

    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        IosDisplay::all()
            .into_iter()
            .map(|display| Rc::new(display) as Rc<dyn PlatformDisplay>)
            .collect()
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::new(IosDisplay::main()))
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        if let Some(info) = super::window::take_pending_parent() {
            let editor_id = info.editor_id;
            let window = Box::new(IosWindow::new_in_parent_view(handle, options, info)?);
            super::ffi::register_foreign_window(editor_id, &window);
            window.register_foreign_with_ffi();
            return Ok(window);
        }
        let window = Box::new(IosWindow::new(handle, options)?);
        window.register_with_ffi();
        Ok(window)
    }

    fn window_appearance(&self) -> WindowAppearance {
        if !is_main_thread() {
            log::warn!("GPUI iOS: window_appearance called off main thread; returning Light");
            return WindowAppearance::Light;
        }
        unsafe {
            let style: i64 = {
                let app: *mut Object = msg_send![class!(UIApplication), sharedApplication];
                let key_window: *mut Object = msg_send![app, keyWindow];
                if key_window.is_null() {
                    return WindowAppearance::Light;
                }
                let trait_collection: *mut Object = msg_send![key_window, traitCollection];
                msg_send![trait_collection, userInterfaceStyle]
            };
            match style {
                2 => WindowAppearance::Dark,
                _ => WindowAppearance::Light,
            }
        }
    }

    fn open_url(&self, url: &str) {
        if !is_main_thread() {
            log::warn!("GPUI iOS: open_url called off main thread; ignoring");
            return;
        }
        unsafe {
            let url_string = super::ns_string_from_str(url);
            let url: *mut Object = msg_send![class!(NSURL), URLWithString: url_string];
            let app: *mut Object = msg_send![class!(UIApplication), sharedApplication];
            let _: () = msg_send![app, openURL: url options: std::ptr::null::<Object>() completionHandler: std::ptr::null::<Object>()];
        }
    }

    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.state.lock().open_urls_callback = Some(callback);
    }

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        #[cfg(target_os = "ios")]
        {
            super::document_picker::prompt_for_paths(options)
        }
        #[cfg(target_os = "tvos")]
        {
            let _ = options;
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Err(anyhow!("Document pickers are unavailable on tvOS")));
            rx
        }
    }

    fn prompt_for_new_path(
        &self,
        directory: &Path,
        suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        #[cfg(target_os = "ios")]
        {
            super::document_picker::prompt_for_new_path(directory, suggested_name)
        }
        #[cfg(target_os = "tvos")]
        {
            let _ = (directory, suggested_name);
            let (tx, rx) = oneshot::channel();
            let _ = tx.send(Err(anyhow!("Document pickers are unavailable on tvOS")));
            rx
        }
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}

    fn open_with_system(&self, _path: &Path) {}

    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.state.lock().quit_callback = Some(callback);
    }

    fn on_reopen(&self, _callback: Box<dyn FnMut()>) {}

    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}

    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn prevent_idle_sleep(&self, reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Err(anyhow!(
            "Idle sleep prevention for {reason:?} is not supported on iOS"
        )))
    }

    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}

    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}

    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}

    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}

    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    fn app_path(&self) -> Result<PathBuf> {
        unsafe {
            let bundle: *mut Object = msg_send![class!(NSBundle), mainBundle];
            let path: *mut Object = msg_send![bundle, bundlePath];
            let utf8: *const i8 = msg_send![path, UTF8String];
            if utf8.is_null() {
                return Err(anyhow!("Failed to get bundle path"));
            }
            let path_str = std::ffi::CStr::from_ptr(utf8).to_str()?;
            Ok(PathBuf::from(path_str))
        }
    }

    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        let app_path = self.app_path()?;
        Ok(app_path.join(name))
    }

    fn set_cursor_style(&self, _style: CursorStyle) {}

    fn hide_cursor_until_mouse_moves(&self) {}

    fn is_cursor_visible(&self) -> bool {
        true
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        if !is_main_thread() {
            log::warn!("GPUI iOS: write_to_clipboard called off main thread; ignoring");
            return;
        }
        unsafe {
            let pasteboard: *mut Object = msg_send![class!(UIPasteboard), generalPasteboard];
            if let Some(text) = item.text() {
                let ns_string = super::ns_string_from_str(&text);
                let _: () = msg_send![pasteboard, setString: ns_string];
            }
        }
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        if !is_main_thread() {
            log::warn!("GPUI iOS: read_from_clipboard called off main thread; returning None");
            return None;
        }
        unsafe {
            let pasteboard: *mut Object = msg_send![class!(UIPasteboard), generalPasteboard];
            let string: *mut Object = msg_send![pasteboard, string];
            if string.is_null() {
                return None;
            }
            let utf8: *const i8 = msg_send![string, UTF8String];
            if utf8.is_null() {
                return None;
            }
            let text = std::ffi::CStr::from_ptr(utf8).to_str().ok()?;
            Some(ClipboardItem::new_string(text.to_string()))
        }
    }

    fn write_credentials(&self, url: &str, username: &str, password: &[u8]) -> Task<Result<()>> {
        let url = url.to_string();
        let username = username.to_string();
        let password = password.to_vec();
        self.background_executor()
            .spawn(async move { super::keychain::write_credentials(&url, &username, &password) })
    }

    fn read_credentials(&self, url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        let url = url.to_string();
        self.background_executor()
            .spawn(async move { super::keychain::read_credentials(&url) })
    }

    fn delete_credentials(&self, url: &str) -> Task<Result<()>> {
        let url = url.to_string();
        self.background_executor()
            .spawn(async move { super::keychain::delete_credentials(&url) })
    }

    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        crate::set_keyboard_layout_change_callback(Some(callback));
    }

    fn thermal_state(&self) -> ThermalState {
        current_thermal_state()
    }

    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        // Same plumbing as the keyboard-layout callback: the Swift
        // host observes NSProcessInfoThermalStateDidChange and calls
        // `gpui_ios_notify_thermal_state_changed`, which dispatches here.
        crate::set_thermal_state_change_callback(Some(callback));
    }

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(IosKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }
}

/// Map an `NSProcessInfoThermalState` value (0 nominal .. 3 critical).
pub(crate) fn thermal_state_from_ns(value: isize) -> ThermalState {
    match value {
        0 => ThermalState::Nominal,
        1 => ThermalState::Fair,
        2 => ThermalState::Serious,
        _ => ThermalState::Critical,
    }
}

/// The live system thermal state from `NSProcessInfo`.
pub(crate) fn current_thermal_state() -> ThermalState {
    // SAFETY: `NSProcessInfo.processInfo` and its `thermalState`
    // property always exist on supported OS versions; the message
    // takes no arguments and returns an NSInteger.
    unsafe {
        let info: *mut Object = msg_send![class!(NSProcessInfo), processInfo];
        if info.is_null() {
            return ThermalState::Nominal;
        }
        let value: isize = msg_send![info, thermalState];
        thermal_state_from_ns(value)
    }
}
