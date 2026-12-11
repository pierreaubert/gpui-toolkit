//! iOS display handling using UIScreen.
//!
//! UIKit's `UIScreen` is main-actor-confined, while GPUI's `PlatformDisplay`
//! requires `Send + Sync`. `IosDisplay` eagerly snapshots all screen geometry,
//! scale factors, and refresh cadence on the main thread at construction time
//! so `PlatformDisplay` queries and `Drop` are pure-Rust, lock-free, and safe
//! on any thread without retaining or messaging `UIScreen` off-main.

use core_graphics::geometry::{CGPoint, CGRect, CGSize};
use gpui::{Bounds, DisplayId, Pixels, PlatformDisplay, px, size};
use objc::{class, msg_send, runtime::Object, sel, sel_impl};
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone, Copy)]
pub(crate) struct IosDisplay {
    screen_id: u64,
    bounds_points: CGRect,
    scale: f32,
    refresh_interval: Option<Duration>,
    uuid: Uuid,
}

impl IosDisplay {
    pub fn main() -> Self {
        unsafe {
            let screen: *mut Object = msg_send![class!(UIScreen), mainScreen];
            Self::snapshot(screen)
        }
    }

    pub fn all() -> Vec<Self> {
        unsafe {
            let screens: *mut Object = msg_send![class!(UIScreen), screens];
            if screens.is_null() {
                return Vec::new();
            }
            let count: usize = msg_send![screens, count];
            let mut result = Vec::with_capacity(count);
            for i in 0..count {
                let screen: *mut Object = msg_send![screens, objectAtIndex: i];
                result.push(Self::snapshot(screen));
            }
            result
        }
    }

    unsafe fn snapshot(screen: *mut Object) -> Self {
        if screen.is_null() {
            let empty_bounds = CGRect::new(&CGPoint::new(0.0, 0.0), &CGSize::new(0.0, 0.0));
            return Self {
                screen_id: 0,
                bounds_points: empty_bounds,
                scale: 1.0,
                refresh_interval: None,
                uuid: Uuid::new_v5(&Uuid::NAMESPACE_OID, b"ios-screen-0-0-100"),
            };
        }
        let bounds_points: CGRect = unsafe { msg_send![screen, bounds] };
        let scale_f64: f64 = unsafe { msg_send![screen, scale] };
        let native_scale_f64: f64 = unsafe { msg_send![screen, nativeScale] };
        let max_fps: i64 = unsafe { msg_send![screen, maximumFramesPerSecond] };
        let scale = scale_f64 as f32;
        let native_scale = native_scale_f64 as f32;
        let refresh_interval = (max_fps > 0).then(|| Duration::from_secs(1) / max_fps as u32);
        let bytes = format!(
            "ios-screen-{}-{}-{}",
            bounds_points.size.width as u32,
            bounds_points.size.height as u32,
            (native_scale * 100.0) as u32
        );
        let uuid = Uuid::new_v5(&Uuid::NAMESPACE_OID, bytes.as_bytes());
        Self {
            screen_id: screen as u64,
            bounds_points,
            scale,
            refresh_interval,
            uuid,
        }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }
}

impl PlatformDisplay for IosDisplay {
    fn refresh_interval(&self) -> Option<Duration> {
        self.refresh_interval
    }

    fn id(&self) -> DisplayId {
        DisplayId::new(self.screen_id)
    }

    fn uuid(&self) -> anyhow::Result<Uuid> {
        Ok(self.uuid)
    }

    fn bounds(&self) -> Bounds<Pixels> {
        Bounds {
            origin: Default::default(),
            size: size(
                px(self.bounds_points.size.width as f32),
                px(self.bounds_points.size.height as f32),
            ),
        }
    }
}
