//! Metal/wgpu renderer lifecycle for [`IosWindow`](super::ios_window::IosWindow).
//!
//! Extracted from `ios_window.rs`: renderer construction (previously inline
//! in `IosWindow::new`), per-frame draws, and cached `sprite_atlas` access.

use super::fallback_atlas::FallbackAtlas;
use super::ios_raw_handles::IosRawHandles;
use super::ios_window::IosWindow;
use gpui::{AnyWindowHandle, GpuSpecs, PlatformAtlas, Scene, Size};
use gpui_wgpu::{GpuContext, WgpuContext, WgpuRenderer, WgpuSurfaceConfig, wgpu};
use objc::{msg_send, runtime::{BOOL, Object, YES}, sel, sel_impl};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
    sync::Arc,
};

/// Set once the unsupported-surfaces warning has been logged, so a
/// surface-heavy app warns a single time instead of per frame.
static SURFACES_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    /// Process-wide (main-thread) shared Metal `GpuContext` held via `Weak`.
    ///
    /// Multiple `IosWindow` instances (multi-window iPadOS scenes, embedded
    /// AUv3 views) reuse one `wgpu::Instance`, `MTLDevice`, and
    /// `MTLCommandQueue` instead of allocating a separate GPU device per
    /// window. Because each `WgpuRenderer` owns an `Rc` clone of the
    /// `GpuContext`, dropping the last window cleanly drops the GPU context
    /// and expires this `Weak`.
    static SHARED_METAL_GPU_CONTEXT: RefCell<Weak<RefCell<Option<WgpuContext>>>> =
        const { RefCell::new(Weak::new()) };
}

/// Configure the window's `CAMetalLayer` for smooth triple-buffered presentation
/// (`maximumDrawableCount = 3`) where supported by the OS.
///
/// # Safety
///
/// `view` must be null or a live Metal-backed `UIView` on the main thread.
unsafe fn configure_metal_layer(view: *mut Object) {
    if view.is_null() {
        return;
    }
    // SAFETY: `view` is null-checked above and live on the main thread;
    // `layer` and `respondsToSelector:` are standard UIKit/NSObject selectors,
    // and `setMaximumDrawableCount:` takes an `NSUInteger` (`usize`).
    unsafe {
        let layer: *mut Object = msg_send![view, layer];
        if layer.is_null() {
            return;
        }
        let supports_max_drawables: BOOL =
            msg_send![layer, respondsToSelector: sel!(setMaximumDrawableCount:)];
        if supports_max_drawables == YES {
            let _: () = msg_send![layer, setMaximumDrawableCount: 3_usize];
        }
    }
}

fn try_shared_metal_context() -> Option<(GpuContext, wgpu::Instance)> {
    SHARED_METAL_GPU_CONTEXT.with(|slot| {
        let shared = slot.borrow().upgrade()?;
        let borrow = shared.borrow();
        let ctx = borrow.as_ref()?;
        if ctx.device_lost() {
            return None;
        }
        let instance = ctx.instance.clone();
        drop(borrow);
        Some((shared, instance))
    })
}

impl IosWindow {
    pub(super) fn draw_scene(&self, scene: &Scene) {
        // The wgpu renderer silently drops `PrimitiveBatch::Surfaces`
        // (they are only implemented by the macOS Metal renderer), so a
        // `surface()` element would otherwise vanish with no signal.
        if !scene.surfaces.is_empty()
            && !SURFACES_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
        {
            log::warn!(
                "GPUI iOS: {} surface() element(s) will not render: CVPixelBuffer \
                 surfaces are not implemented by the wgpu renderer on iOS/tvOS; \
                 use a platform view (e.g. AVPlayerLayer via gpui-ios platform \
                 views) for video instead",
                scene.surfaces.len()
            );
        }
        // Never block the display-link thread on the renderer: when a
        // resize holds the lock, skip the frame instead of stalling.
        let mut guard = match self.renderer.try_lock() {
            Some(guard) => guard,
            None => {
                if self.window.is_null() {
                    self.foreign.note_dropped_frame();
                }
                // The caller (GPUI's frame callback) believes this scene
                // was presented, so nothing else will mark the window dirty
                // again. Ask the display link for a forced render on its
                // next tick or the skipped frame stays on screen
                // indefinitely (stale/missing glyphs after a resize).
                self.request_forced_frame();
                return;
            }
        };
        if let Some(renderer) = guard.as_mut() {
            renderer.draw(scene);
        } else {
            log::trace!("GPUI iOS: draw called but no renderer available");
        }
    }

    pub(super) fn cached_sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        if let Some(atlas) = self.sprite_atlas.lock().as_ref() {
            return atlas.clone();
        }

        let (atlas, cacheable): (Arc<dyn PlatformAtlas>, bool) = {
            let guard = self.renderer.lock();
            if let Some(renderer) = guard.as_ref() {
                (renderer.sprite_atlas().clone(), true)
            } else {
                // Fallback: return a dummy atlas so GPUI doesn't panic before
                // the renderer is initialised. Never cache it: the dummy
                // hands out tiles at bounds (0, 0) of texture 0, so pinning
                // it here would silently replace the real GPU atlas for the
                // window's lifetime and corrupt every sprite lookup.
                log::warn!(
                    "GPUI iOS: sprite_atlas requested before renderer init; using fallback atlas"
                );
                (Arc::new(FallbackAtlas::new()), false)
            }
        };

        if cacheable {
            *self.sprite_atlas.lock() = Some(atlas.clone());
        }
        atlas
    }

    pub(super) fn renderer_gpu_specs(&self) -> Option<GpuSpecs> {
        let guard = self.renderer.lock();
        guard.as_ref().map(|r| r.gpu_specs())
    }
}

/// Build the Metal-backed wgpu renderer for a newly created window.
///
/// `gpui_wgpu::WgpuContext::instance()` only enables Vulkan+GL, so this
/// creates a dedicated Metal instance, builds the surface from the
/// UIView's raw window handle, and pre-populates the shared GpuContext so
/// `WgpuRenderer` reuses it instead of falling back to Vulkan+GL.
pub(super) fn init_metal_renderer(
    window: &IosWindow,
    handle: AnyWindowHandle,
    pixel_size: Size<gpui::DevicePixels>,
) -> anyhow::Result<()> {
    let _handle = handle; // consumed but not stored
    // Create the wgpu renderer using the Metal backend.
    //
    // `gpui_wgpu::WgpuContext::instance()` only enables Vulkan+GL,
    // so we create our own wgpu instance with Metal enabled, build
    // a surface from the UIView's raw window handle, construct the
    // WgpuContext with that instance, and pre-populate the
    // shared GpuContext so WgpuRenderer::new() reuses it.
    // GPUI calls `set_background_appearance` right after window creation,
    // which reconfigures the surface alpha mode via `update_transparency`.
    let make_config = || WgpuSurfaceConfig {
        size: pixel_size,
        transparent: false,
        preferred_present_mode: None,
    };

    // Build raw-window-handle wrapper for the renderer. We can't
    // pass `&IosWindow` directly because WgpuRenderer::new requires
    // `Debug + Clone + Send + Sync + 'static`.
    let window_handle = window
        .window_handle()
        .expect("iOS window handle unavailable");
    let display_handle = window
        .display_handle()
        .expect("iOS display handle unavailable");
    let raw_handles = IosRawHandles {
        window: window_handle.as_raw(),
        display: display_handle.as_raw(),
    };

    // SAFETY: `window.view` is this window's live Metal-backed `UIView` on the
    // main thread; `configure_metal_layer` null-checks and probes selectors.
    unsafe {
        configure_metal_layer(window.view);
    }

    // Reuse the process-wide shared Metal `WgpuContext` and `wgpu::Instance`
    // when another window is already active and the device has not been lost.
    if let Some((shared_gpu_context, shared_instance)) = try_shared_metal_context() {
        let target = wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: None,
            raw_window_handle: raw_handles.window,
        };
        // SAFETY: `target` borrows the live UIView's raw handles owned by this
        // window; the surface is consumed by the renderer below before the view
        // can be destroyed.
        match unsafe { shared_instance.create_surface_unsafe(target) } {
            Ok(surface) => {
                match WgpuRenderer::new_from_existing_surface(
                    Rc::clone(&shared_gpu_context),
                    surface,
                    make_config(),
                    None,
                ) {
                    Ok(renderer) => {
                        log::info!("iOS wgpu renderer created (reusing shared Metal context)");
                        *window.renderer.lock() = Some(renderer);
                        return Ok(());
                    }
                    Err(e) => {
                        log::warn!(
                            "iOS shared Metal WgpuContext incompatible with new surface ({e:#}); \
                             falling back to a fresh context"
                        );
                    }
                }
            }
            Err(e) => {
                log::warn!(
                    "iOS shared Metal instance surface creation failed ({e:#}); \
                     falling back to a fresh instance"
                );
            }
        }
    }

    let metal_instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::METAL,
        flags: wgpu::InstanceFlags::default(),
        backend_options: wgpu::BackendOptions::default(),
        memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
        display: Some(Box::new(raw_handles.clone())),
    });

    let target = wgpu::SurfaceTargetUnsafe::RawHandle {
        // The display is attached to the instance. WgpuRenderer::new
        // uses the same convention when it recreates this surface.
        raw_display_handle: None,
        raw_window_handle: raw_handles.window,
    };

    // Build a Metal-backed WgpuContext, pre-populate the shared
    // GpuContext (Rc<RefCell<Option<WgpuContext>>>), then call
    // WgpuRenderer::new_from_existing_surface which reuses our context
    // instead of falling back to the Vulkan+GL default.
    // SAFETY: `target` borrows the live UIView's raw handles owned by this
    // window; the surface is consumed by the renderer below before the view
    // can be destroyed (same guarantee as the pre-extraction inline code).
    let surface_result = unsafe { metal_instance.create_surface_unsafe(target) };
    match surface_result {
        Ok(surface) => match WgpuContext::new(metal_instance, &surface, None) {
            Ok(context) => {
                let gpu_context: GpuContext = Rc::new(RefCell::new(Some(context)));
                match WgpuRenderer::new_from_existing_surface(
                    Rc::clone(&gpu_context),
                    surface,
                    make_config(),
                    None,
                ) {
                    Ok(renderer) => {
                        SHARED_METAL_GPU_CONTEXT.with(|slot| {
                            *slot.borrow_mut() = Rc::downgrade(&gpu_context);
                        });
                        log::info!("iOS wgpu renderer created (Metal)");
                        *window.renderer.lock() = Some(renderer);
                    }
                    Err(e) => {
                        return Err(anyhow::anyhow!("failed to create iOS wgpu renderer: {e:#}"));
                    }
                }
            }
            Err(e) => {
                return Err(anyhow::anyhow!("failed to create iOS WgpuContext: {e:#}"));
            }
        },
        Err(e) => {
            return Err(anyhow::anyhow!(
                "failed to create iOS wgpu Metal surface: {e:#}"
            ));
        }
    }
    Ok(())
}
