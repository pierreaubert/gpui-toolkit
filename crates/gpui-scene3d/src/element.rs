//! Retained GPUI scene presentation with a DPI-aware software fallback,
//! interactive orbit/pan/zoom, `MeshBvh`/GPU picking, and draggable `ColorBarHandles`.

// Rust guideline compliant 2026-02-21

use crate::camera::Camera;
use crate::legend::{ColorBarHandle, ColorBarHandles, Rect};
use crate::picking::{MeshBvh, VirtualMicProbe};
use crate::presentation::{RenderKey, physical_size};
use crate::raster::render_into;
use crate::retained::SceneRevision;
use crate::scene::{Actor, Scene};
use crate::transfer::TransferFunction;
use gpui::{
    App, Bounds, Corners, DispatchPhase, Element, ElementId, GlobalElementId, Hitbox,
    HitboxBehavior, InspectorElementId, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point, RenderImage, Rgba, ScrollDelta, ScrollWheelEvent,
    Size, Style, Window, fill, point, px, relative, size,
};
use gpui_mesh::CellType;
use image::{Frame, RgbaImage};
use std::cell::RefCell;
use std::collections::HashMap;
use std::panic;
use std::rc::Rc;
use std::sync::Arc;

/// Shared camera state for a scene element.
///
/// Hosts mutate it from mouse handlers (drag to orbit, wheel to dolly) and
/// request a repaint; the element reads it on every paint.
pub type SceneCamera = Rc<RefCell<Camera>>;

/// Creates shared camera state fitted to a scene's bounds.
#[must_use]
pub fn fitted_camera(scene: &Scene) -> SceneCamera {
    let camera = scene.bounds().map_or_else(Camera::default, Camera::fitted);
    Rc::new(RefCell::new(camera))
}

/// Picked surface intersection and virtual probe emitted by [`SceneElement`].
#[derive(Debug, Clone, PartialEq)]
pub struct ScenePick {
    /// Index of the picked visible actor in `Scene::actors`.
    pub actor_index: usize,
    /// Zero-based hit triangle index inside the actor dataset.
    pub triangle_index: usize,
    /// Optional CAD / solver `LeafFaceId` associated with the hit triangle.
    pub leaf_face_id: Option<u32>,
    /// Exact 3D world-space intersection coordinates.
    pub position: [f64; 3],
    /// Virtual mic probe anchored at `position` with `leaf_face_id`.
    pub probe: VirtualMicProbe,
}

type PickCallback = Rc<dyn Fn(ScenePick, &mut Window, &mut App)>;
type RangeChangeCallback = Rc<dyn Fn([f64; 2], &mut Window, &mut App)>;

/// A GPUI element that fills its layout bounds with the rendered scene.
///
/// Give the element a stable [`Self::id`] to retain presentation resources.
/// With `gpui-gpu`, supported scenes use the host wgpu device and command
/// encoder. Other hosts use a cached image from the software rasterizer.
#[derive(Clone)]
pub struct SceneElement {
    scene: Scene,
    camera: SceneCamera,
    id: Option<ElementId>,
    on_pick: Option<PickCallback>,
    colorbar_handles: Option<Rc<RefCell<ColorBarHandles>>>,
    on_range_change: Option<RangeChangeCallback>,
    interactive: bool,
}

#[derive(Debug, Clone, Copy)]
enum DragMode {
    None,
    ColorBar,
    Orbit {
        last_pos: Point<Pixels>,
        moved: bool,
        pan: bool,
    },
}

struct InteractionState {
    drag: DragMode,
}

impl Default for InteractionState {
    fn default() -> Self {
        Self {
            drag: DragMode::None,
        }
    }
}

#[derive(Default)]
struct ElementState {
    image: Option<(RenderKey, Arc<RenderImage>)>,
    /// Reusable software-rasterizer depth buffer across fallback repaints.
    depth: Vec<f32>,
    #[cfg(feature = "gpui-gpu")]
    gpu: Option<crate::gpu_element::RegisteredSceneDraw>,
    bvh_cache: Option<(SceneRevision, Vec<Option<MeshBvh>>)>,
    interaction: Rc<RefCell<InteractionState>>,
}

/// Per-window slot table retaining software fallback images for unkeyed
/// [`SceneElement`]s across draw epochs so previous-frame textures are evicted
/// via `Window::drop_image` instead of leaking into GPUI's GPU sprite atlas.
#[derive(Default)]
struct UnkeyedWindowState {
    initialized: bool,
    epoch: u64,
    used_in_epoch: usize,
    slots: Vec<ElementState>,
    close_subscription: Option<gpui::Subscription>,
}

impl UnkeyedWindowState {
    fn begin_slot(&mut self, epoch: u64) -> (usize, Vec<Arc<RenderImage>>) {
        let mut evicted = Vec::new();
        if self.initialized && self.epoch != epoch {
            for mut stale in self.slots.drain(self.used_in_epoch..) {
                if let Some((_, image)) = stale.image.take() {
                    evicted.push(image);
                }
            }
            self.epoch = epoch;
            self.used_in_epoch = 0;
        } else if !self.initialized {
            self.initialized = true;
            self.epoch = epoch;
            self.used_in_epoch = 0;
        }
        let slot = self.used_in_epoch;
        self.used_in_epoch += 1;
        if slot == self.slots.len() {
            self.slots.push(ElementState::default());
        }
        (slot, evicted)
    }

    fn take_slot(&mut self, slot: usize) -> ElementState {
        std::mem::take(&mut self.slots[slot])
    }

    fn restore_slot(&mut self, slot: usize, state: ElementState) {
        self.slots[slot] = state;
    }

    fn drain_unused(&mut self, epoch: u64) -> Vec<Arc<RenderImage>> {
        let mut evicted = Vec::new();
        if self.initialized && self.epoch != epoch {
            for mut stale in self.slots.drain(self.used_in_epoch..) {
                if let Some((_, image)) = stale.image.take() {
                    evicted.push(image);
                }
            }
        }
        evicted
    }
}

thread_local! {
    static UNKEYED_WINDOWS: RefCell<HashMap<gpui::WindowId, UnkeyedWindowState>> =
        RefCell::new(HashMap::new());
}

/// Returns the number of windows currently retaining unkeyed [`SceneElement`] slot state.
#[must_use]
pub fn unkeyed_window_count() -> usize {
    UNKEYED_WINDOWS.with(|windows| windows.borrow().len())
}

enum PaintSource {
    Image(Arc<RenderImage>),
    #[cfg(feature = "gpui-gpu")]
    Custom(gpui::CustomDrawId),
}

impl ElementState {
    fn clear_image(&mut self, evict: &mut impl FnMut(Arc<RenderImage>)) {
        if let Some((_, old_image)) = self.image.take() {
            evict(old_image);
        }
    }

    fn ensure_bvhs(&mut self, scene: &Scene) -> &[Option<MeshBvh>] {
        let up_to_date = self
            .bvh_cache
            .as_ref()
            .and_then(|(rev, _)| rev.matches(scene).ok())
            .unwrap_or(false);
        if !up_to_date && let Ok(rev) = SceneRevision::new(scene) {
            let bvhs = scene.actors.iter().map(build_actor_bvh).collect();
            self.bvh_cache = Some((rev, bvhs));
        }
        self.bvh_cache
            .as_ref()
            .map_or(&[], |(_, bvhs)| bvhs.as_slice())
    }

    #[cfg(test)]
    fn prepare(
        &mut self,
        scene: &Scene,
        camera: Camera,
        size: [u32; 2],
        gpu_available: bool,
    ) -> Result<PaintSource, crate::SceneError> {
        self.prepare_with_evict(scene, camera, size, gpu_available, |_| {})
    }

    fn prepare_with_evict(
        &mut self,
        scene: &Scene,
        camera: Camera,
        size: [u32; 2],
        gpu_available: bool,
        mut evict: impl FnMut(Arc<RenderImage>),
    ) -> Result<PaintSource, crate::SceneError> {
        if let Err(error) = crate::RenderLimits::default().pixel_count(size[0], size[1], 8) {
            self.clear_image(&mut evict);
            self.depth = Vec::new();
            #[cfg(feature = "gpui-gpu")]
            drop(self.gpu.take());
            return Err(error);
        }
        #[cfg(feature = "gpui-gpu")]
        if gpu_available {
            let draw = self
                .gpu
                .get_or_insert_with(crate::gpu_element::RegisteredSceneDraw::new);
            match draw.update(scene, camera, size) {
                Ok(true) => {
                    let draw_id = draw.id();
                    self.clear_image(&mut evict);
                    self.depth = Vec::new();
                    return Ok(PaintSource::Custom(draw_id));
                }
                Ok(false) => {}
                Err(error) => {
                    self.clear_image(&mut evict);
                    self.depth = Vec::new();
                    drop(self.gpu.take());
                    return Err(error);
                }
            }
        } else {
            drop(self.gpu.take());
        }
        #[cfg(not(feature = "gpui-gpu"))]
        let _ = gpu_available;
        self.image_with_evict(scene, camera, size, &mut evict)
            .map(PaintSource::Image)
    }

    #[cfg(test)]
    fn image(
        &mut self,
        scene: &Scene,
        camera: Camera,
        size: [u32; 2],
    ) -> Result<Arc<RenderImage>, crate::SceneError> {
        self.image_with_evict(scene, camera, size, &mut |_| {})
    }

    fn image_with_evict(
        &mut self,
        scene: &Scene,
        camera: Camera,
        size: [u32; 2],
        evict: &mut impl FnMut(Arc<RenderImage>),
    ) -> Result<Arc<RenderImage>, crate::SceneError> {
        if let Some((key, image)) = &self.image {
            match key.matches(scene, camera, size) {
                Ok(true) => return Ok(image.clone()),
                Ok(false) => {}
                Err(error) => {
                    self.clear_image(evict);
                    return Err(error);
                }
            }
        }
        // Drop and evict the previous frame from the window GPU atlas before allocating a replacement.
        self.clear_image(evict);
        let key = RenderKey::new(scene, camera, size)?;
        let mut rgba = Vec::new();
        render_into(scene, &camera, size[0], size[1], &mut rgba, &mut self.depth)?;
        let rgba_image = RgbaImage::from_raw(size[0], size[1], rgba)
            .expect("renderer returned a complete RGBA frame");
        let image = Arc::new(RenderImage::new(vec![Frame::new(rgba_image)]));
        self.image = Some((key, image.clone()));
        Ok(image)
    }
}

impl SceneElement {
    /// Creates an element for a scene with shared camera state.
    pub fn new(scene: Scene, camera: SceneCamera) -> Self {
        Self {
            scene,
            camera,
            id: None,
            on_pick: None,
            colorbar_handles: None,
            on_range_change: None,
            interactive: true,
        }
    }

    /// Gives this view stable window-owned presentation state.
    ///
    /// Use a unique ID within its GPUI scope. Identified views retain one
    /// physical-size image and, with `gpui-gpu`, their host GPU resources.
    #[must_use]
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Registers a click-pick callback invoked with [`ScenePick`] and [`VirtualMicProbe`].
    #[must_use]
    pub fn on_pick(mut self, callback: impl Fn(ScenePick, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(callback));
        self
    }

    /// Attaches interactive [`ColorBarHandles`] rendered and draggable on the right edge.
    #[must_use]
    pub fn colorbar_handles(mut self, handles: Rc<RefCell<ColorBarHandles>>) -> Self {
        self.colorbar_handles = Some(handles);
        self
    }

    /// Registers a callback invoked when [`ColorBarHandles`] min/max range changes via drag.
    #[must_use]
    pub fn on_range_change(
        mut self,
        callback: impl Fn([f64; 2], &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_range_change = Some(Rc::new(callback));
        self
    }

    /// Enables or disables built-in mouse orbit, zoom, picking, and colorbar interactions.
    #[must_use]
    pub fn interactive(mut self, enabled: bool) -> Self {
        self.interactive = enabled;
        self
    }

    /// Performs a raycast/ID pick at normalized viewport coordinates `(u_norm, v_norm)` in `[0, 1]`.
    #[must_use]
    pub fn pick_at_normalized(
        &self,
        bvhs: &[Option<MeshBvh>],
        u_norm: f32,
        v_norm: f32,
        aspect: f32,
        gpu_pick: Option<(usize, u32)>,
    ) -> Option<ScenePick> {
        let camera = *self.camera.borrow();
        let (origin, dir) = camera.pick_ray(u_norm, v_norm, aspect);
        let mut best: Option<(usize, crate::picking::RayHit)> = None;
        for (actor_idx, (actor, bvh)) in self.scene.actors.iter().zip(bvhs.iter()).enumerate() {
            if !actor.visible {
                continue;
            }
            let Some(bvh) = bvh else {
                continue;
            };
            if let Some(hit) = bvh.raycast(origin, dir)
                && best.as_ref().is_none_or(|(_, b)| hit.distance < b.distance)
            {
                best = Some((actor_idx, hit));
            }
        }
        if let Some((actor_idx, hit)) = best {
            let tri_idx = gpu_pick
                .filter(|&(ga, _)| ga == actor_idx)
                .map_or(hit.triangle_index, |(_, gt)| gt as usize);
            let probe = VirtualMicProbe {
                label: format!("Probe {}", hit.leaf_face_id.unwrap_or(tri_idx as u32)),
                position_m: hit.position,
                leaf_face_id: hit.leaf_face_id,
                spl_spectrum_db: Vec::new(),
                phase_spectrum_rad: Vec::new(),
            };
            return Some(ScenePick {
                actor_index: actor_idx,
                triangle_index: tri_idx,
                leaf_face_id: hit.leaf_face_id,
                position: hit.position,
                probe,
            });
        }
        None
    }

    fn paint_retained(
        &self,
        state: &mut ElementState,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        retained: bool,
    ) {
        let Some(size) = physical_size(
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
            window.scale_factor(),
        ) else {
            state.clear_image(&mut |old_image| {
                let _ = window.drop_image(old_image);
            });
            return;
        };
        let camera = *self.camera.borrow();
        #[cfg(feature = "gpui-gpu")]
        let gpu_available = retained && gpui::wgpu_custom_draw_available();
        #[cfg(not(feature = "gpui-gpu"))]
        let gpu_available = {
            let _ = retained;
            false
        };
        match state.prepare_with_evict(&self.scene, camera, size, gpu_available, |old_image| {
            let _ = window.drop_image(old_image);
        }) {
            Ok(PaintSource::Image(image)) => {
                let _ = window.paint_image(bounds, bounds, Corners::default(), image, 0, false);
            }
            #[cfg(feature = "gpui-gpu")]
            Ok(PaintSource::Custom(id)) => window.paint_custom(id, bounds),
            Err(_) => {}
        }
    }

    fn paint_unkeyed(
        &self,
        bounds: Bounds<Pixels>,
        hitbox: Option<&Hitbox>,
        window: &mut Window,
        cx: &mut App,
    ) {
        let window_id = window.window_handle().window_id();
        let epoch = window.draw_epoch();
        let (slot, mut state, evicted, install_close_hook) = UNKEYED_WINDOWS.with(|windows| {
            let mut windows = windows.borrow_mut();
            let entry = windows.entry(window_id).or_default();
            let install_close_hook = entry.close_subscription.is_none();
            let (slot, evicted) = entry.begin_slot(epoch);
            let state = entry.take_slot(slot);
            (slot, state, evicted, install_close_hook)
        });
        if install_close_hook {
            let subscription = cx.on_window_closed(move |_, closed_id| {
                if closed_id == window_id {
                    UNKEYED_WINDOWS.with(|windows| {
                        windows.borrow_mut().remove(&window_id);
                    });
                }
            });
            UNKEYED_WINDOWS.with(|windows| {
                if let Some(entry) = windows.borrow_mut().get_mut(&window_id) {
                    entry.close_subscription = Some(subscription);
                }
            });
        }
        for old_image in evicted {
            let _ = window.drop_image(old_image);
        }
        self.paint_retained(&mut state, bounds, window, false);
        self.paint_interactive(&mut state, bounds, hitbox, window);
        UNKEYED_WINDOWS.with(|windows| {
            if let Some(entry) = windows.borrow_mut().get_mut(&window_id)
                && slot < entry.slots.len()
            {
                entry.restore_slot(slot, state);
            }
        });
    }

    fn paint_interactive(
        &self,
        state: &mut ElementState,
        bounds: Bounds<Pixels>,
        hitbox: Option<&Hitbox>,
        window: &mut Window,
    ) {
        let bvhs: Vec<Option<MeshBvh>> = state.ensure_bvhs(&self.scene).to_vec();
        if let Some(handles) = &self.colorbar_handles {
            let transfer = self
                .scene
                .actors
                .iter()
                .find_map(|a| a.visible.then(|| a.active_transfer()).flatten())
                .cloned()
                .unwrap_or_else(|| TransferFunction::viridis(handles.borrow().domain));
            paint_colorbar_overlay(window, bounds, &transfer, &handles.borrow());
        }
        let Some(hb) = hitbox.cloned() else {
            return;
        };
        if !self.interactive {
            return;
        }
        let interaction = state.interaction.clone();
        let handles_opt = self.colorbar_handles.clone();
        let bar_rect = colorbar_rect_local(bounds);
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _cx| {
            if phase != DispatchPhase::Bubble || event.button != MouseButton::Left {
                return;
            }
            if !hb.is_hovered(window) && !bounds.contains(&event.position) {
                return;
            }
            let local_x = f32::from(event.position.x - bounds.origin.x);
            let local_y = f32::from(event.position.y - bounds.origin.y);
            if let Some(handles) = &handles_opt
                && local_x >= (bar_rect.x as f32 - 8.0)
                && local_x <= ((bar_rect.x + bar_rect.width) as f32 + 8.0)
                && let Some(hit_handle) = handles.borrow().hit_test(bar_rect, local_y, 10.0)
            {
                handles.borrow_mut().dragging = Some(hit_handle);
                interaction.borrow_mut().drag = DragMode::ColorBar;
                return;
            }
            interaction.borrow_mut().drag = DragMode::Orbit {
                last_pos: event.position,
                moved: false,
                pan: event.modifiers.shift,
            };
        });

        let interaction_move = state.interaction.clone();
        let camera_move = self.camera.clone();
        let handles_move = self.colorbar_handles.clone();
        let on_range_move = self.on_range_change.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let mode = interaction_move.borrow().drag;
            match mode {
                DragMode::None => {}
                DragMode::ColorBar => {
                    if let Some(handles) = &handles_move {
                        let local_y = f32::from(event.position.y - bounds.origin.y);
                        let new_range = {
                            let mut h = handles.borrow_mut();
                            h.drag_to_y(bar_rect, local_y);
                            h.active_range
                        };
                        if let Some(cb) = &on_range_move {
                            cb(new_range, window, cx);
                        }
                        window.refresh();
                    }
                }
                DragMode::Orbit {
                    last_pos,
                    moved,
                    pan,
                } => {
                    let dx = f32::from(event.position.x - last_pos.x);
                    let dy = f32::from(event.position.y - last_pos.y);
                    let did_move = moved || dx.hypot(dy) > 2.0;
                    if pan {
                        camera_move.borrow_mut().pan(dx, dy);
                    } else {
                        camera_move.borrow_mut().orbit(-dx * 0.008, dy * 0.008);
                    }
                    interaction_move.borrow_mut().drag = DragMode::Orbit {
                        last_pos: event.position,
                        moved: did_move,
                        pan,
                    };
                    window.refresh();
                }
            }
        });

        let interaction_up = state.interaction.clone();
        let handles_up = self.colorbar_handles.clone();
        let on_pick_up = self.on_pick.clone();
        let scene_elem_up = self.clone();
        #[cfg(all(feature = "gpui-gpu", not(target_family = "wasm")))]
        let gpu_pick_probe = {
            let scale = window.scale_factor();
            let w_px = (f32::from(bounds.size.width) * scale).round().max(1.0);
            let h_px = (f32::from(bounds.size.height) * scale).round().max(1.0);
            state.gpu.as_ref().map(|g| (g.pick_handle(), w_px, h_px))
        };
        let scale = window.scale_factor();
        let _ = scale;
        window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
            if phase != DispatchPhase::Capture && phase != DispatchPhase::Bubble {
                return;
            }
            let prev = interaction_up.borrow().drag;
            interaction_up.borrow_mut().drag = DragMode::None;
            if let Some(handles) = &handles_up {
                handles.borrow_mut().dragging = None;
            }
            if let DragMode::Orbit { moved: false, .. } = prev
                && bounds.contains(&event.position)
                && let Some(cb) = &on_pick_up
            {
                let w = f32::from(bounds.size.width).max(1.0);
                let h = f32::from(bounds.size.height).max(1.0);
                let u_norm = (f32::from(event.position.x - bounds.origin.x) / w).clamp(0.0, 1.0);
                let v_norm = (f32::from(event.position.y - bounds.origin.y) / h).clamp(0.0, 1.0);
                #[cfg(all(feature = "gpui-gpu", not(target_family = "wasm")))]
                let gpu_pick = gpu_pick_probe.as_ref().and_then(|(handle, w_px, h_px)| {
                    let px = ((u_norm * *w_px) as u32).min(*w_px as u32 - 1);
                    let py = ((v_norm * *h_px) as u32).min(*h_px as u32 - 1);
                    handle.pick_pixel([px, py])
                });
                #[cfg(not(all(feature = "gpui-gpu", not(target_family = "wasm"))))]
                let gpu_pick = None;
                if let Some(pick) =
                    scene_elem_up.pick_at_normalized(&bvhs, u_norm, v_norm, w / h, gpu_pick)
                {
                    cb(pick, window, cx);
                }
            }
        });

        let camera_scroll = self.camera.clone();
        let hb_scroll = hitbox.cloned();
        window.on_mouse_event(move |event: &ScrollWheelEvent, phase, window, _cx| {
            if phase != DispatchPhase::Bubble {
                return;
            }
            let hovered = hb_scroll
                .as_ref()
                .is_some_and(|h| h.is_hovered(window))
                || bounds.contains(&event.position);
            if !hovered {
                return;
            }
            let dy = match event.delta {
                ScrollDelta::Lines(pt) => pt.y * 16.0,
                ScrollDelta::Pixels(pt) => f32::from(pt.y),
            };
            let factor = if dy < 0.0 { 1.1 } else { 0.9 };
            camera_scroll.borrow_mut().dolly(factor);
            window.refresh();
        });
    }

    /// Orbits the shared camera and marks it changed for the next paint.
    pub fn orbit(&self, d_azimuth: f32, d_elevation: f32) {
        self.camera.borrow_mut().orbit(d_azimuth, d_elevation);
    }

    /// Dollies the shared camera.
    pub fn dolly(&self, factor: f32) {
        self.camera.borrow_mut().dolly(factor);
    }
}

fn colorbar_rect_local(bounds: Bounds<Pixels>) -> Rect {
    let w = f32::from(bounds.size.width).max(1.0) as u32;
    let h = f32::from(bounds.size.height).max(1.0) as u32;
    let bar_w = 18u32.min(w.saturating_sub(4)).max(4);
    let x = w.saturating_sub(bar_w + 14);
    let y = 16u32.min(h / 4);
    let height = h.saturating_sub(2 * y).max(24);
    Rect {
        x,
        y,
        width: bar_w,
        height,
    }
}

fn paint_colorbar_overlay(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    transfer: &TransferFunction,
    handles: &ColorBarHandles,
) {
    let bar = colorbar_rect_local(bounds);
    let steps = 24usize;
    let step_h = bar.height as f32 / steps as f32;
    for i in 0..steps {
        let t = 1.0 - (i as f64 + 0.5) / steps as f64;
        let val = transfer.range[0] + t * (transfer.range[1] - transfer.range[0]);
        let c = transfer.map(val);
        let q_bounds = Bounds {
            origin: point(
                bounds.origin.x + px(bar.x as f32),
                bounds.origin.y + px(bar.y as f32 + i as f32 * step_h),
            ),
            size: size(px(bar.width as f32), px(step_h + 0.5)),
        };
        window.paint_quad(fill(
            q_bounds,
            Rgba {
                r: c[0],
                g: c[1],
                b: c[2],
                a: 0.95,
            },
        ));
    }
    let span = (handles.domain[1] - handles.domain[0]).max(1.0e-12);
    for (handle, val) in [
        (ColorBarHandle::Min, handles.active_range[0]),
        (ColorBarHandle::Max, handles.active_range[1]),
    ] {
        let t = ((val - handles.domain[0]) / span).clamp(0.0, 1.0);
        let y_local = bar.y as f32 + ((1.0 - t) as f32) * (bar.height.max(1) as f32);
        let color = if handles.dragging == Some(handle) {
            Rgba {
                r: 1.0,
                g: 0.85,
                b: 0.15,
                a: 1.0,
            }
        } else {
            Rgba {
                r: 0.95,
                g: 0.95,
                b: 0.95,
                a: 1.0,
            }
        };
        let marker = Bounds {
            origin: point(
                bounds.origin.x + px(bar.x as f32 - 3.0),
                bounds.origin.y + px(y_local - 2.0),
            ),
            size: size(px(bar.width as f32 + 6.0), px(4.0)),
        };
        window.paint_quad(fill(marker, color));
    }
}

fn build_actor_bvh(actor: &Actor) -> Option<MeshBvh> {
    if !actor.visible {
        return None;
    }
    let mut tris = Vec::new();
    let mut leaf_ids = Vec::new();
    let explicit_leaf_ids = actor
        .dataset
        .cell_data
        .iter()
        .find(|f| f.name.as_ref() == "leaf_face_id")
        .and_then(|f| f.as_scalar());
    for (cell_idx, &cell_type) in actor.dataset.cells.types.iter().enumerate() {
        let start = actor.dataset.cells.offsets[cell_idx] as usize;
        let end = actor.dataset.cells.offsets[cell_idx + 1] as usize;
        let nodes = &actor.dataset.cells.connectivity[start..end];
        let lid = explicit_leaf_ids
            .and_then(|s| s.get(cell_idx).copied())
            .filter(|v| v.is_finite() && *v >= 0.0)
            .map_or(cell_idx as u32, |v| v as u32);
        match cell_type {
            CellType::Triangle | CellType::Tri6 if nodes.len() >= 3 => {
                tris.push([nodes[0], nodes[1], nodes[2]]);
                leaf_ids.push(lid);
            }
            CellType::Quad | CellType::Quad8 | CellType::Quad9 | CellType::Polygon
                if nodes.len() >= 4 =>
            {
                for k in 1..(nodes.len() - 1) {
                    tris.push([nodes[0], nodes[k], nodes[k + 1]]);
                    leaf_ids.push(lid);
                }
            }
            CellType::Tetra if nodes.len() >= 4 => {
                for f in [
                    [nodes[0], nodes[2], nodes[1]],
                    [nodes[0], nodes[1], nodes[3]],
                    [nodes[1], nodes[2], nodes[3]],
                    [nodes[2], nodes[0], nodes[3]],
                ] {
                    tris.push(f);
                    leaf_ids.push(lid);
                }
            }
            _ => {}
        }
    }
    if tris.is_empty() {
        return None;
    }
    Some(MeshBvh::build(&actor.dataset.positions, &tris, &leaf_ids))
}

impl IntoElement for SceneElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SceneElement {
    type RequestLayoutState = ();
    type PrepaintState = Option<Hitbox>;

    fn id(&self) -> Option<ElementId> {
        self.id.clone()
    }

    fn source_location(&self) -> Option<&'static panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (
            window.request_layout(
                Style {
                    size: Size {
                        width: relative(1.0).into(),
                        height: relative(1.0).into(),
                    },
                    ..Default::default()
                },
                [],
                cx,
            ),
            (),
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        window: &mut Window,
        _: &mut App,
    ) -> Self::PrepaintState {
        self.interactive
            .then(|| window.insert_hitbox(bounds, HitboxBehavior::Normal))
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = id {
            let window_id = window.window_handle().window_id();
            let epoch = window.draw_epoch();
            let stale = UNKEYED_WINDOWS.with(|windows| {
                windows
                    .borrow_mut()
                    .get_mut(&window_id)
                    .map_or_else(Vec::new, |entry| entry.drain_unused(epoch))
            });
            for old_image in stale {
                let _ = window.drop_image(old_image);
            }
            window.with_element_state(id, |state: Option<ElementState>, window| {
                let mut state = state.unwrap_or_default();
                self.paint_retained(&mut state, bounds, window, true);
                self.paint_interactive(&mut state, bounds, prepaint.as_ref(), window);
                ((), state)
            });
        } else {
            self.paint_unkeyed(bounds, prepaint.as_ref(), window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Actor;
    use gpui_mesh::DataSet;

    #[test]
    #[cfg(feature = "gpui-gpu")]
    fn camera_precision_fallback_retains_image_and_recovers_without_source_changes() {
        let scene = Scene::new().with_actor(Actor::new(
            DataSet::structured_grid("camera", [2; 3], [-0.5; 3], [1.0; 3]).unwrap(),
        ));
        let good = Camera::fitted(scene.bounds().unwrap());
        let bad = Camera {
            target: [1e100; 3],
            ..good
        };
        bad.validate().unwrap();
        let mut state = ElementState::default();
        assert!(matches!(
            state.prepare(&scene, good, [32, 32], true).unwrap(),
            PaintSource::Custom(_)
        ));
        let PaintSource::Image(first) = state.prepare(&scene, bad, [32, 32], true).unwrap() else {
            panic!("unsupported actor-relative matrices must use software");
        };
        let PaintSource::Image(second) = state.prepare(&scene, bad, [32, 32], true).unwrap() else {
            panic!("software camera frame should stay cached");
        };
        assert!(Arc::ptr_eq(&first, &second));
        assert!(
            matches!(
                state.prepare(&scene, good, [32, 32], true).unwrap(),
                PaintSource::Custom(_)
            ),
            "camera precision must not poison the cached material/topology verdict"
        );
        assert!(state.image.is_none());
        assert_eq!(scene.preparation_stats().geometry_builds, 1);
    }

    #[test]
    #[cfg(feature = "gpui-gpu")]
    fn primitive_precision_fallback_retains_image_and_recovers_gpu_route() {
        let data = DataSet::new(
            "wide primitive",
            vec![[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0]],
            gpui_mesh::Cells::from_cells(&[
                (gpui_mesh::CellType::Line, &[0, 1]),
                (gpui_mesh::CellType::Vertex, &[0]),
            ]),
        )
        .with_field(gpui_mesh::Field::scalar("p", vec![1e300; 2]));
        let mut scene = Scene::new().with_actor(
            Actor::new(data).coloured_by("p", crate::TransferFunction::viridis([0.0, 1.0])),
        );
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut state = ElementState::default();
        let PaintSource::Image(first) = state.prepare(&scene, camera, [48, 48], true).unwrap()
        else {
            panic!("primitive precision needs actual software image");
        };
        let PaintSource::Image(second) = state.prepare(&scene, camera, [48, 48], true).unwrap()
        else {
            panic!("primitive precision image was not retained");
        };
        assert!(Arc::ptr_eq(&first, &second));
        scene.actors[0].dataset.point_data[0] = gpui_mesh::Field::scalar("p", vec![0.0, 1.0]);
        assert!(matches!(
            state.prepare(&scene, camera, [48, 48], true).unwrap(),
            PaintSource::Custom(_)
        ));
        assert!(state.image.is_none());
    }

    #[test]
    #[cfg(feature = "gpui-gpu")]
    fn actual_presentation_decision_uses_and_retains_precision_fallback_image() {
        let mut scene = crate::scene::coefficient_sensitive_scene();
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut state = ElementState::default();
        let PaintSource::Image(first) = state.prepare(&scene, camera, [32, 32], true).unwrap()
        else {
            panic!("precision fallback must paint an image");
        };
        let PaintSource::Image(second) = state.prepare(&scene, camera, [32, 32], true).unwrap()
        else {
            panic!("cached fallback must paint an image");
        };
        assert!(Arc::ptr_eq(&first, &second));
        scene.actors[0].clip_planes[0].normal = [0.0, 1.0, 0.0];
        let PaintSource::Custom(id) = state.prepare(&scene, camera, [32, 32], true).unwrap() else {
            panic!("representable clipping returns to GPU presentation");
        };
        assert!(state.image.is_none());
        assert!(gpui::lookup_custom_draw(id).is_some());
        drop(state);
        assert!(gpui::lookup_custom_draw(id).is_none());
    }

    #[test]
    fn retained_images_reuse_static_content_and_replace_changed_frames() {
        let mut scene = Scene::new().with_actor(Actor::new(
            DataSet::structured_grid("image", [2; 3], [0.0; 3], [1.0; 3]).unwrap(),
        ));
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut state = ElementState::default();
        let first = state.image(&scene, camera, [24, 24]).unwrap();
        assert!(Arc::ptr_eq(
            &first,
            &state.image(&scene, camera, [24, 24]).unwrap()
        ));
        scene.actors[0].color = [1.0, 0.0, 0.0, 1.0];
        let colored = state.image(&scene, camera, [24, 24]).unwrap();
        assert!(!Arc::ptr_eq(&first, &colored));
        assert!(!Arc::ptr_eq(
            &colored,
            &state.image(&scene, camera, [48, 48]).unwrap()
        ));
        assert_eq!(scene.preparation_stats().geometry_builds, 1);
    }

    #[test]
    fn eviction_callback_releases_replaced_and_invalidated_images() {
        let mut scene = Scene::new().with_actor(Actor::new(
            DataSet::structured_grid("evict", [2; 3], [0.0; 3], [1.0; 3]).unwrap(),
        ));
        let mut camera = Camera::fitted(scene.bounds().unwrap());
        let mut state = ElementState::default();
        let mut evicted: Vec<Arc<RenderImage>> = Vec::new();

        // Initial render: nothing to evict.
        let PaintSource::Image(img1) = state
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        assert!(evicted.is_empty());

        // Cache hit: must NOT evict the active image.
        let PaintSource::Image(img1_hit) = state
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        assert!(Arc::ptr_eq(&img1, &img1_hit));
        assert!(evicted.is_empty());

        // Camera orbit replaces frame: img1 must be evicted exactly once.
        camera.orbit(0.2, 0.1);
        let PaintSource::Image(img2) = state
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        assert_eq!(evicted.len(), 1);
        assert!(Arc::ptr_eq(&evicted[0], &img1));

        // Oversized viewport error invalidates cached image: img2 must be evicted.
        assert!(
            state
                .prepare_with_evict(&scene, camera, [u32::MAX, u32::MAX], false, |old| {
                    evicted.push(old);
                })
                .is_err()
        );
        assert_eq!(evicted.len(), 2);
        assert!(Arc::ptr_eq(&evicted[1], &img2));

        // Re-create image, then trigger material validation error: img3 must be evicted.
        let PaintSource::Image(img3) = state
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        scene.background = [f32::NAN; 4];
        assert!(
            state
                .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
                .is_err()
        );
        assert_eq!(evicted.len(), 3);
        assert!(Arc::ptr_eq(&evicted[2], &img3));
    }

    #[test]
    #[cfg(feature = "gpui-gpu")]
    fn wide_transfer_domain_uses_gpu_and_can_return_to_raw_transport() {
        let dataset = DataSet::structured_grid("wide", [2; 3], [-0.5; 3], [1.0; 3])
            .unwrap()
            .with_field(gpui_mesh::Field::scalar("p", vec![0.0; 8]));
        let mut scene = Scene::new().with_actor(
            Actor::new(dataset)
                .coloured_by("p", crate::TransferFunction::viridis([-f64::MAX, f64::MAX])),
        );
        let camera = Camera::fitted(scene.bounds().unwrap());
        let mut state = ElementState::default();
        for _ in 0..3 {
            assert!(matches!(
                state.prepare(&scene, camera, [24, 24], true).unwrap(),
                PaintSource::Custom(_)
            ));
        }
        let mut moved = camera;
        moved.orbit(0.1, 0.0);
        assert!(matches!(
            state.prepare(&scene, moved, [24, 24], true).unwrap(),
            PaintSource::Custom(_)
        ));
        scene.actors[0].transfer.as_mut().unwrap().range = [-1.0, 1.0];
        assert!(matches!(
            state.prepare(&scene, moved, [24, 24], true).unwrap(),
            PaintSource::Custom(_)
        ));
        assert!(state.image.is_none());
        assert_eq!(scene.preparation_stats().geometry_builds, 0);
    }

    #[test]
    fn unkeyed_slots_retain_and_evict_previous_frames_without_leaking() {
        let scene = Scene::new().with_actor(Actor::new(
            DataSet::structured_grid("unkeyed", [2; 3], [0.0; 3], [1.0; 3]).unwrap(),
        ));
        let mut camera = Camera::fitted(scene.bounds().unwrap());
        let mut table = UnkeyedWindowState::default();
        let mut evicted: Vec<Arc<RenderImage>> = Vec::new();

        // Epoch 0: two unkeyed scenes painted in the same frame stay alive together.
        let (slot0, drained) = table.begin_slot(0);
        assert!(drained.is_empty());
        let mut s0 = table.take_slot(slot0);
        let PaintSource::Image(img0_a) = s0
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        table.restore_slot(slot0, s0);

        let (slot1, drained) = table.begin_slot(0);
        assert_eq!(slot1, 1);
        assert!(drained.is_empty());
        let mut s1 = table.take_slot(slot1);
        let PaintSource::Image(img1_a) = s1
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        table.restore_slot(slot1, s1);
        assert!(evicted.is_empty());

        // Epoch 1: static cache hit on slot 0, and only 1 unkeyed scene rendered.
        let (slot0, drained) = table.begin_slot(1);
        assert_eq!(slot0, 0);
        assert!(drained.is_empty());
        let mut s0 = table.take_slot(slot0);
        let PaintSource::Image(img0_hit) = s0
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        assert!(Arc::ptr_eq(&img0_a, &img0_hit));
        assert!(evicted.is_empty());
        table.restore_slot(slot0, s0);

        // Epoch 2: unused slot 1 from epoch 0 is drained and evicted; orbiting camera
        // on slot 0 evicts img0_a before caching img0_b.
        let (slot0, drained) = table.begin_slot(2);
        assert_eq!(slot0, 0);
        assert_eq!(drained.len(), 1);
        assert!(Arc::ptr_eq(&drained[0], &img1_a));
        let mut s0 = table.take_slot(slot0);
        camera.orbit(0.25, 0.05);
        let PaintSource::Image(img0_b) = s0
            .prepare_with_evict(&scene, camera, [24, 24], false, |old| evicted.push(old))
            .unwrap()
        else {
            panic!("expected software image");
        };
        assert!(!Arc::ptr_eq(&img0_a, &img0_b));
        assert_eq!(evicted.len(), 1);
        assert!(Arc::ptr_eq(&evicted[0], &img0_a));
        table.restore_slot(slot0, s0);
    }

    #[test]
    fn scene_element_picking_resolves_mesh_bvh_and_virtual_probe() {
        let data = DataSet::surface(
            "panel",
            vec![[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.0, 1.0, 0.0]],
            &[[0, 1, 2]],
        )
        .with_field(gpui_mesh::Field::scalar("leaf_face_id", vec![42.0]).on_cells());
        let scene = Scene::new().with_actor(Actor::new(data));
        let cam = Rc::new(RefCell::new(Camera {
            target: [0.0, 0.0, 0.0],
            azimuth: 0.0,
            elevation: 0.0,
            distance: 4.0,
            ..Camera::default()
        }));
        let elem = SceneElement::new(scene.clone(), cam);
        let mut state = ElementState::default();
        let bvhs = state.ensure_bvhs(&scene).to_vec();
        let pick = elem
            .pick_at_normalized(&bvhs, 0.5, 0.5, 1.0, None)
            .expect("center ray hits triangle");
        assert_eq!(pick.actor_index, 0);
        assert_eq!(pick.triangle_index, 0);
        assert_eq!(pick.leaf_face_id, Some(42));
        assert!(pick.position[2].abs() < 1e-6);
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    async fn unkeyed_window_state_is_removed_when_window_closes(cx: &mut gpui::TestAppContext) {
        use gpui::{AnyWindowHandle, AppContext, Context, Render};

        struct UnkeyedSceneView {
            scene: Scene,
            camera: SceneCamera,
        }

        impl Render for UnkeyedSceneView {
            fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
                SceneElement::new(self.scene.clone(), self.camera.clone())
            }
        }

        let scene = Scene::new().with_actor(Actor::new(
            DataSet::structured_grid("unkeyed-close", [2; 3], [0.0; 3], [1.0; 3]).unwrap(),
        ));
        let camera = fitted_camera(&scene);
        let baseline = unkeyed_window_count();

        let window_a: AnyWindowHandle = cx
            .add_window({
                let scene = scene.clone();
                let camera = camera.clone();
                move |_, _| UnkeyedSceneView { scene, camera }
            })
            .into();
        let window_b: AnyWindowHandle = cx
            .add_window(move |_, _| UnkeyedSceneView { scene, camera })
            .into();

        for window in [window_a, window_b] {
            cx.update_window(window, |_, window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            })
            .unwrap();
        }
        cx.run_until_parked();
        assert_eq!(unkeyed_window_count(), baseline + 2);

        cx.update_window(window_a, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(unkeyed_window_count(), baseline + 1);

        cx.update_window(window_b, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
        assert_eq!(unkeyed_window_count(), baseline);
    }
}
