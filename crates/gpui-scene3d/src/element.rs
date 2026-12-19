//! Retained GPUI scene presentation with a DPI-aware software fallback.

// Rust guideline compliant 2026-02-21

use crate::camera::Camera;
use crate::presentation::{RenderKey, physical_size};
use crate::raster::render_into;
use crate::scene::Scene;
use gpui::{
    App, Bounds, Corners, Element, ElementId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, Pixels, RenderImage, Size, Style, Window, relative,
};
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
}

#[derive(Default)]
struct ElementState {
    image: Option<(RenderKey, Arc<RenderImage>)>,
    /// Reusable software-rasterizer depth buffer across fallback repaints.
    depth: Vec<f32>,
    #[cfg(feature = "gpui-gpu")]
    gpu: Option<crate::gpu_element::RegisteredSceneDraw>,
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

    fn paint_unkeyed(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let window_id = window.window_handle().window_id();
        let epoch = window.draw_epoch();
        let (slot, mut state, evicted) = UNKEYED_WINDOWS.with(|windows| {
            let mut windows = windows.borrow_mut();
            let entry = windows.entry(window_id).or_default();
            let (slot, evicted) = entry.begin_slot(epoch);
            let state = entry.take_slot(slot);
            (slot, state, evicted)
        });
        for old_image in evicted {
            let _ = window.drop_image(old_image);
        }
        self.paint_retained(&mut state, bounds, window, false);
        UNKEYED_WINDOWS.with(|windows| {
            if let Some(entry) = windows.borrow_mut().get_mut(&window_id)
                && slot < entry.slots.len()
            {
                entry.restore_slot(slot, state);
            }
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

impl IntoElement for SceneElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for SceneElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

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
        _: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut Self::RequestLayoutState,
        (): &mut Self::PrepaintState,
        window: &mut Window,
        _: &mut App,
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
                ((), state)
            });
        } else {
            self.paint_unkeyed(bounds, window);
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
}
