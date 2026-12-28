use super::PlatformView;
use super::platform_view_id::PlatformViewId;
use super::platform_view_registry::PlatformViewRegistry;
use super::types::PlatformViewBounds;
use super::types::SwiftPlatformViewCallbacks;
use std::ffi::c_void;
use std::sync::Mutex;

pub(super) struct SwiftPlatformView {
    pub(super) id: PlatformViewId,
    pub(super) view_type: String,
    pub(super) native_view: usize,
    pub(super) callbacks: SwiftPlatformViewCallbacks,
    pub(super) disposed: Mutex<bool>,
}

impl SwiftPlatformView {
    pub(super) fn native_view(&self) -> *mut c_void {
        self.native_view as *mut c_void
    }
}

impl PlatformView for SwiftPlatformView {
    fn id(&self) -> PlatformViewId {
        self.id
    }

    fn view_type(&self) -> &str {
        &self.view_type
    }

    fn set_bounds(&self, bounds: PlatformViewBounds) {
        if let Some(callback) = self.callbacks.update_bounds {
            callback(
                self.native_view(),
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
            );
        }
        PlatformViewRegistry::global().update_view_bounds(self.id, bounds);
    }

    fn set_visible(&self, visible: bool) {
        if let Some(callback) = self.callbacks.set_visible {
            callback(self.native_view(), u8::from(visible));
        }
        PlatformViewRegistry::global().update_view_visibility(self.id, visible);
    }

    fn set_z_index(&self, z_index: i32) {
        if let Some(callback) = self.callbacks.set_z_index {
            callback(self.native_view(), z_index);
        }
        PlatformViewRegistry::global().update_view_z_index(self.id, z_index);
    }

    fn dispose(&self) {
        let mut disposed = self.disposed.lock().unwrap();
        if *disposed {
            return;
        }
        if let Some(callback) = self.callbacks.dispose {
            callback(self.native_view());
        }
        PlatformViewRegistry::global().remove_view(self.id);
        *disposed = true;
    }

    fn is_disposed(&self) -> bool {
        *self.disposed.lock().unwrap()
    }
}
