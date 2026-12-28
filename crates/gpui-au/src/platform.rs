//! AU Platform implementation — implements the GPUI Platform trait for
//! macOS Audio Unit extensions (embedded in a host DAW's process).
//!
//! Key differences from a standalone macOS app platform:
//! - `run()` does NOT call [`NSApp` run] — the host DAW owns the event loop
//! - No `NSApplication` access (`EXTENSION_SAFE_API_ONLY`)
//! - No menus, dock menu, file dialogs, or other app-level features
//! - Clipboard uses `NSPasteboard` (macOS) instead of `UIPasteboard`

use super::AuDisplay;
use super::{AuDispatcher, AuTextSystem};
use anyhow::anyhow;
use futures::channel::oneshot;
use gpui::{
    Action, ActivityGuard, AnyWindowHandle, BackgroundExecutor, ClipboardItem, CursorStyle,
    DummyKeyboardMapper, ForegroundExecutor, Keymap, Menu, MenuItem, PathPromptOptions, Platform,
    PlatformDisplay, PlatformKeyboardLayout, PlatformKeyboardMapper, PlatformTextSystem,
    PlatformWindow, Result, Task, ThermalState, WindowAppearance, WindowParams,
};
use objc::runtime::{Object, Sel};
use objc::{class, msg_send, sel, sel_impl};
use parking_lot::Mutex;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use super::AuWindow;
use crate::params::AuParameterTree;
use gpui_foreign_parent::EditorHandle;
use gpui_wgpu::GpuContext;

pub struct AuPlatform {
    // Executors and the text system are cloneable handles kept outside the
    // mutex so hot query paths (`background_executor`, `foreground_executor`,
    // `text_system`) never lock.
    background_executor: BackgroundExecutor,
    foreground_executor: ForegroundExecutor,
    text_system: Arc<dyn PlatformTextSystem>,
    /// Shared main-thread `GpuContext` held across all live AU instances via
    /// a `Weak` singleton so multiple plugin instances share one GPU device.
    gpu_context: GpuContext,
    parameters: Arc<AuParameterTree>,
    opened_handle: Mutex<Option<EditorHandle>>,
    state: Mutex<AuPlatformState>,
}

struct AuPlatformState {
    cursor_style: CursorStyle,
    cursor_visible: bool,
    _finish_launching: Option<Box<dyn FnOnce()>>,
}

impl Default for AuPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl AuPlatform {
    pub fn new() -> Self {
        let dispatcher = Arc::new(AuDispatcher);
        let text_system: Arc<dyn PlatformTextSystem> = AuTextSystem::shared();
        let gpu_context = super::window::shared_au_gpu_context();

        Self {
            background_executor: BackgroundExecutor::new(dispatcher.clone()),
            foreground_executor: ForegroundExecutor::new(dispatcher),
            text_system,
            gpu_context,
            parameters: Arc::new(AuParameterTree::with_default_plugin_params()),
            opened_handle: Mutex::new(None),
            state: Mutex::new(AuPlatformState {
                cursor_style: CursorStyle::Arrow,
                cursor_visible: true,
                _finish_launching: None,
            }),
        }
    }

    pub(crate) fn opened_handle(&self) -> Option<EditorHandle> {
        *self.opened_handle.lock()
    }

    pub(crate) fn parameters(&self) -> Arc<AuParameterTree> {
        Arc::clone(&self.parameters)
    }
}

struct AuKeyboardLayout;

impl PlatformKeyboardLayout for AuKeyboardLayout {
    fn id(&self) -> &'static str {
        "au-default"
    }

    fn name(&self) -> &'static str {
        "AU Default"
    }
}

impl Platform for AuPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.background_executor.clone()
    }

    fn foreground_executor(&self) -> ForegroundExecutor {
        self.foreground_executor.clone()
    }

    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        Arc::clone(&self.text_system)
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        use crate::helpers::nslog_verbose;
        nslog_verbose(b"SOTF AuPlatform::run: calling on_finish_launching immediately");
        // AU extensions don't own the application event loop.
        // Call on_finish_launching immediately — the host DAW's run loop is already active.
        on_finish_launching();
        nslog_verbose(b"SOTF AuPlatform::run: on_finish_launching completed");
    }

    fn quit(&self) {
        log::warn!("AU extensions cannot quit the host application");
    }

    fn restart(&self, _binary_path: Option<PathBuf>, _arguments: Vec<OsString>) {
        log::warn!("AU extensions cannot restart");
    }

    fn activate(&self, _ignoring_other_apps: bool) {}
    fn hide(&self) {}
    fn hide_other_apps(&self) {}
    fn unhide_other_apps(&self) {}

    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![Rc::new(AuDisplay::main()) as Rc<dyn PlatformDisplay>]
    }

    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::new(AuDisplay::main()))
    }

    fn active_window(&self) -> Option<AnyWindowHandle> {
        None
    }

    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        use crate::helpers::nslog_verbose;
        nslog_verbose(b"SOTF AuPlatform::open_window: entry");
        let window = Box::new(AuWindow::with_parameters_and_gpu_context(
            handle,
            options,
            Arc::clone(&self.parameters),
            Rc::clone(&self.gpu_context),
        ));
        let editor_handle = super::window::register_au_window_instance(&window)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        *self.opened_handle.lock() = Some(editor_handle);
        nslog_verbose(b"SOTF AuPlatform::open_window: done");
        Ok(window)
    }

    fn window_appearance(&self) -> WindowAppearance {
        // Query the effective appearance from NSApp (if available in extension context)
        // SAFETY: `NSAppearance` messaging is null-checked at each step, so
        // only live objects are messaged; unknown states fall back to Light.
        unsafe {
            let appearance_name: *mut objc::runtime::Object = {
                let app: *mut objc::runtime::Object =
                    msg_send![class!(NSAppearance), currentDrawingAppearance];
                if app.is_null() {
                    return WindowAppearance::Light;
                }
                msg_send![app, name]
            };
            if appearance_name.is_null() {
                return WindowAppearance::Light;
            }
            if crate::helpers::is_dark_aqua_appearance_name(appearance_name) {
                WindowAppearance::Dark
            } else {
                WindowAppearance::Light
            }
        }
    }

    fn open_url(&self, _url: &str) {
        // Extension-safe: cannot open URLs
    }

    fn on_open_urls(&self, _callback: Box<dyn FnMut(Vec<String>)>) {}

    fn register_url_scheme(&self, _url: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }

    fn prompt_for_paths(
        &self,
        _options: PathPromptOptions,
    ) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Err(anyhow!("File picker not available in AU extension")));
        rx
    }

    fn prompt_for_new_path(
        &self,
        _directory: &Path,
        _suggested_name: Option<&str>,
    ) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        let (tx, rx) = oneshot::channel();
        let _ = tx.send(Err(anyhow!("Save dialog not available in AU extension")));
        rx
    }

    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }

    fn reveal_path(&self, _path: &Path) {}
    fn open_with_system(&self, _path: &Path) {}
    fn on_quit(&self, _callback: Box<dyn FnMut() -> bool>) {}
    fn on_reopen(&self, _callback: Box<dyn FnMut()>) {}
    fn on_displays_changed(&self, _callback: Box<dyn FnMut()>) {}
    fn on_system_sleep(&self, _callback: Box<dyn FnMut()>) {}
    fn on_system_wake(&self, _callback: Box<dyn FnMut()>) {}

    fn prevent_idle_sleep(&self, reason: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Err(anyhow!(
            "Idle sleep prevention for {reason:?} is not supported in an AU extension; the host owns power management"
        )))
    }
    fn set_menus(&self, _menus: Vec<Menu>, _keymap: &Keymap) {}
    fn set_dock_menu(&self, _menu: Vec<MenuItem>, _keymap: &Keymap) {}
    fn on_app_menu_action(&self, _callback: Box<dyn FnMut(&dyn Action)>) {}
    fn on_will_open_app_menu(&self, _callback: Box<dyn FnMut()>) {}
    fn on_validate_app_menu_command(&self, _callback: Box<dyn FnMut(&dyn Action) -> bool>) {}

    fn app_path(&self) -> Result<PathBuf> {
        // SAFETY: `mainBundle`/`bundlePath` always exist; the `UTF8String`
        // pointer is null-checked and stays valid while `path` is alive.
        unsafe {
            let bundle: *mut objc::runtime::Object = msg_send![class!(NSBundle), mainBundle];
            let path: *mut objc::runtime::Object = msg_send![bundle, bundlePath];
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

    fn set_cursor_style(&self, style: CursorStyle) {
        let action = au_cursor_action(style);
        {
            let mut state = self.state.lock();
            state.cursor_style = style;
            state.cursor_visible = action != AuCursorAction::HideUntilMouseMoves;
        };

        apply_au_cursor_action(action);
    }

    fn hide_cursor_until_mouse_moves(&self) {
        self.state.lock().cursor_visible = false;
        apply_au_cursor_action(AuCursorAction::HideUntilMouseMoves);
    }

    fn is_cursor_visible(&self) -> bool {
        self.state.lock().cursor_visible
    }

    fn should_auto_hide_scrollbars(&self) -> bool {
        true
    }

    fn write_to_clipboard(&self, item: ClipboardItem) {
        let Some(text) = clipboard_text_to_write(&item) else {
            return;
        };
        // SAFETY: `NSPasteboard`/`NSArray` classes and selectors always
        // exist; the array holds the freshly created string for the call.
        unsafe {
            let pasteboard: *mut objc::runtime::Object =
                msg_send![class!(NSPasteboard), generalPasteboard];
            if pasteboard.is_null() {
                return;
            }
            let _: () = msg_send![pasteboard, clearContents];
            let ns_string = crate::helpers::ns_string_from_str(&text);
            let array: *mut objc::runtime::Object =
                msg_send![class!(NSArray), arrayWithObject: ns_string];
            let _: bool = msg_send![pasteboard, writeObjects: array];
        }
    }

    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        // SAFETY: pasteboard and string pointers are null-checked; the
        // `UTF8String` bytes are copied out before anything is released.
        unsafe {
            let pasteboard: *mut objc::runtime::Object =
                msg_send![class!(NSPasteboard), generalPasteboard];
            let string_type: *mut objc::runtime::Object = msg_send![
                class!(NSString),
                stringWithUTF8String: c"public.utf8-plain-text".as_ptr()
            ];
            let string: *mut objc::runtime::Object =
                msg_send![pasteboard, stringForType: string_type];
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
        let url = url.to_owned();
        let username = username.to_owned();
        let password = password.to_vec();
        self.background_executor()
            .spawn(async move { crate::keychain::write_credentials(&url, &username, &password) })
    }

    fn read_credentials(&self, url: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        let url = url.to_owned();
        self.background_executor()
            .spawn(async move { crate::keychain::read_credentials(&url) })
    }

    fn delete_credentials(&self, url: &str) -> Task<Result<()>> {
        let url = url.to_owned();
        self.background_executor()
            .spawn(async move { crate::keychain::delete_credentials(&url) })
    }

    fn on_keyboard_layout_change(&self, _callback: Box<dyn FnMut()>) {}

    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }

    fn on_thermal_state_change(&self, _callback: Box<dyn FnMut()>) {}

    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(AuKeyboardLayout)
    }

    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }

    fn read_from_find_pasteboard(&self) -> Option<ClipboardItem> {
        None
    }

    fn write_to_find_pasteboard(&self, _item: ClipboardItem) {}
}

/// Returns the plain-text payload to write to `NSPasteboard`, or `None` when
/// the clipboard item has no text content so the existing pasteboard is left
/// intact.
fn clipboard_text_to_write(item: &ClipboardItem) -> Option<String> {
    item.text()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AuCursorAction {
    HideUntilMouseMoves,
    Set(&'static str),
}

fn au_cursor_action(style: CursorStyle) -> AuCursorAction {
    match style {
        CursorStyle::Arrow => AuCursorAction::Set("arrowCursor"),
        CursorStyle::IBeam => AuCursorAction::Set("IBeamCursor"),
        CursorStyle::Crosshair => AuCursorAction::Set("crosshairCursor"),
        CursorStyle::ClosedHand => AuCursorAction::Set("closedHandCursor"),
        CursorStyle::OpenHand => AuCursorAction::Set("openHandCursor"),
        CursorStyle::PointingHand => AuCursorAction::Set("pointingHandCursor"),
        CursorStyle::ResizeLeftRight => AuCursorAction::Set("resizeLeftRightCursor"),
        CursorStyle::ResizeUpDown => AuCursorAction::Set("resizeUpDownCursor"),
        CursorStyle::ResizeLeft => AuCursorAction::Set("resizeLeftCursor"),
        CursorStyle::ResizeRight => AuCursorAction::Set("resizeRightCursor"),
        CursorStyle::ResizeColumn => AuCursorAction::Set("resizeLeftRightCursor"),
        CursorStyle::ResizeRow => AuCursorAction::Set("resizeUpDownCursor"),
        CursorStyle::ResizeUp => AuCursorAction::Set("resizeUpCursor"),
        CursorStyle::ResizeDown => AuCursorAction::Set("resizeDownCursor"),
        // AU extensions avoid private AppKit selectors for diagonal resize cursors.
        CursorStyle::ResizeUpLeftDownRight => AuCursorAction::Set("resizeLeftRightCursor"),
        CursorStyle::ResizeUpRightDownLeft => AuCursorAction::Set("resizeUpDownCursor"),
        CursorStyle::IBeamCursorForVerticalLayout => {
            AuCursorAction::Set("IBeamCursorForVerticalLayout")
        }
        CursorStyle::OperationNotAllowed => AuCursorAction::Set("operationNotAllowedCursor"),
        CursorStyle::DragLink => AuCursorAction::Set("dragLinkCursor"),
        CursorStyle::DragCopy => AuCursorAction::Set("dragCopyCursor"),
        CursorStyle::ContextualMenu => AuCursorAction::Set("contextualMenuCursor"),
    }
}

fn apply_au_cursor_action(action: AuCursorAction) {
    // SAFETY: `NSCursor` class methods always exist; the cursor from
    // `performSelector:` is null-checked before it is messaged or set.
    unsafe {
        match action {
            AuCursorAction::HideUntilMouseMoves => {
                let _: () = msg_send![class!(NSCursor), setHiddenUntilMouseMoves: true];
            }
            AuCursorAction::Set(selector_name) => {
                let selector = Sel::register(selector_name);
                let new_cursor: *mut Object =
                    msg_send![class!(NSCursor), performSelector: selector];
                if new_cursor.is_null() {
                    return;
                }

                let old_cursor: *mut Object = msg_send![class!(NSCursor), currentCursor];
                if new_cursor != old_cursor {
                    let _: () = msg_send![new_cursor, set];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AuCursorAction, au_cursor_action};
    use gpui::CursorStyle;

    #[test]
    fn cursor_style_maps_to_extension_safe_appkit_selectors() {
        let cases = [
            (CursorStyle::Arrow, AuCursorAction::Set("arrowCursor")),
            (CursorStyle::IBeam, AuCursorAction::Set("IBeamCursor")),
            (
                CursorStyle::Crosshair,
                AuCursorAction::Set("crosshairCursor"),
            ),
            (
                CursorStyle::ClosedHand,
                AuCursorAction::Set("closedHandCursor"),
            ),
            (CursorStyle::OpenHand, AuCursorAction::Set("openHandCursor")),
            (
                CursorStyle::PointingHand,
                AuCursorAction::Set("pointingHandCursor"),
            ),
            (
                CursorStyle::ResizeLeftRight,
                AuCursorAction::Set("resizeLeftRightCursor"),
            ),
            (
                CursorStyle::ResizeUpDown,
                AuCursorAction::Set("resizeUpDownCursor"),
            ),
            (
                CursorStyle::ResizeLeft,
                AuCursorAction::Set("resizeLeftCursor"),
            ),
            (
                CursorStyle::ResizeRight,
                AuCursorAction::Set("resizeRightCursor"),
            ),
            (
                CursorStyle::ResizeColumn,
                AuCursorAction::Set("resizeLeftRightCursor"),
            ),
            (
                CursorStyle::ResizeRow,
                AuCursorAction::Set("resizeUpDownCursor"),
            ),
            (CursorStyle::ResizeUp, AuCursorAction::Set("resizeUpCursor")),
            (
                CursorStyle::ResizeDown,
                AuCursorAction::Set("resizeDownCursor"),
            ),
            (
                CursorStyle::ResizeUpLeftDownRight,
                AuCursorAction::Set("resizeLeftRightCursor"),
            ),
            (
                CursorStyle::ResizeUpRightDownLeft,
                AuCursorAction::Set("resizeUpDownCursor"),
            ),
            (
                CursorStyle::IBeamCursorForVerticalLayout,
                AuCursorAction::Set("IBeamCursorForVerticalLayout"),
            ),
            (
                CursorStyle::OperationNotAllowed,
                AuCursorAction::Set("operationNotAllowedCursor"),
            ),
            (CursorStyle::DragLink, AuCursorAction::Set("dragLinkCursor")),
            (CursorStyle::DragCopy, AuCursorAction::Set("dragCopyCursor")),
            (
                CursorStyle::ContextualMenu,
                AuCursorAction::Set("contextualMenuCursor"),
            ),
        ];

        for (style, expected) in cases {
            assert_eq!(au_cursor_action(style), expected);
        }
    }

    #[test]
    fn multiple_au_platforms_share_text_system_and_gpu_context() {
        let first = super::AuPlatform::new();
        let second = super::AuPlatform::new();
        assert!(
            std::sync::Arc::ptr_eq(&first.text_system, &second.text_system),
            "multiple AU instances must share one AuTextSystem"
        );
        assert!(
            std::rc::Rc::ptr_eq(&first.gpu_context, &second.gpu_context),
            "multiple AU instances must share one GpuContext"
        );
        assert!(
            !std::sync::Arc::ptr_eq(&first.parameters, &second.parameters),
            "each AU instance must keep an isolated parameter tree"
        );
    }

    #[test]
    fn non_text_and_empty_clipboard_items_skip_pasteboard_clear() {
        let empty = gpui::ClipboardItem { entries: vec![] };
        assert_eq!(super::clipboard_text_to_write(&empty), None);

        let blank = gpui::ClipboardItem::new_string(String::new());
        assert_eq!(super::clipboard_text_to_write(&blank), None);

        let non_empty = gpui::ClipboardItem::new_string("hello au".to_owned());
        assert_eq!(
            super::clipboard_text_to_write(&non_empty),
            Some("hello au".to_owned())
        );
    }
}
