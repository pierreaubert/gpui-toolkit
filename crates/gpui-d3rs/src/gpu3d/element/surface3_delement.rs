use super::super::camera::Camera3D;
use super::super::config::Surface3DConfig;
use super::super::config::SurfacePlotType;
use super::super::data::SurfaceData;
use super::super::mesh::SurfaceMesh;
use super::super::renderer::Surface3DRenderer;
use super::super::surface_wgpu_draw::{SurfaceWgpuDraw, SurfaceWgpuRegistration};
use super::cartesian::cartesian_grid_lines;
use super::consts::{MAX_SURFACE_RENDER_DIMENSION, MAX_SURFACE_RENDER_PIXELS};
use super::image_frame::surface_image_frame_bgra;
use super::misc::project_world_to_screen;
use super::paint::{push_depth_clipped_stroke_segment, push_stroke_segment};
use super::projected_depth_buffer::ProjectedDepthBuffer;
use super::surface3_dstate::Surface3DState;
use super::ticks::{CartesianTickPlan, cartesian_tick_plan};
use super::types::CartesianGridLineKind;
use crate::color::D3Color;
use crate::contour::ContourGenerator;
use crate::gputext::billboard::WorldLabel;
use crate::shape::contour_smoothing::StrokePoint;
use crate::text::{
    GlyphTextConfig, HorizontalTextAnchor, VerticalTextAnchor, measure_glyph_text,
    paint_chart_text_at,
};
use glam::{Vec2, Vec3};
use gpui::*;
use std::cell::RefCell;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::panic;
use std::rc::Rc;
use std::sync::Arc;

/// CPU readback cache for the surface blit: headless QA captures plus the
/// runtime fallback that serves renderers without wgpu custom draws (Metal).
#[derive(Clone)]
pub(super) struct SurfaceTextureCache {
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub render_image: Arc<RenderImage>,
}

/// Camera-invariant paint geometry: 3D world-space isoline segments plus
/// pre-computed tick plans and formatted label strings.
///
/// Keyed solely by `(data_revision, plot_type, isoline/tick config)` so camera
/// orbit frames never re-run contour extraction or string formatting.
pub(super) struct StaticSurfaceGeometryCache {
    pub key: u64,
    pub isoline_world_segments: Vec<(Vec3, Vec3)>,
    pub tick_plan: CartesianTickPlan,
    pub azimuth_ticks: Vec<f64>,
    pub azimuth_labels: Vec<String>,
    pub elevation_ticks: Vec<f64>,
    pub elevation_labels: Vec<String>,
    pub colorbar_labels: Vec<String>,
}

/// View-dependent projected geometry: screen-space isoline segments and the
/// projected surface depth buffer for the current camera and bounds.
pub(super) struct ProjectedSurfaceGeometryCache {
    pub key: u64,
    pub isoline_segments: Vec<(Vec3, Vec3)>,
    pub depth_buffer: Option<ProjectedDepthBuffer>,
}

/// GPUI Element for interactive 3D surface visualization
#[derive(Clone)]
pub struct Surface3DElement {
    pub(super) data: SurfaceData,
    data_revision: u64,
    mesh_revision: u64,
    config_revision: u64,
    pub(super) config: Surface3DConfig,
    pub(super) state: Rc<RefCell<Surface3DState>>,
    pub(super) renderer: Rc<RefCell<Option<Surface3DRenderer>>>,
    pub(super) mesh: Rc<RefCell<Option<SurfaceMesh>>>,
    pub(super) surface_cache: Rc<RefCell<Option<SurfaceTextureCache>>>,
    /// Retired `RenderImage` textures queued when `set_data` / `set_config`
    /// invalidate `surface_cache` outside `paint`, drained via `window.drop_image`.
    pub(super) stale_images: Rc<RefCell<Vec<Arc<RenderImage>>>>,
    gpu_draw: Rc<SurfaceWgpuRegistration>,
    pub(super) static_geometry_cache: Rc<RefCell<Option<StaticSurfaceGeometryCache>>>,
    pub(super) geometry_cache: Rc<RefCell<Option<ProjectedSurfaceGeometryCache>>>,
    /// World-anchored labels collected by the stage-4 axes painters and read
    /// by the wgpu custom draw after paint completes. Stage 2 (surface
    /// submit) only shares the cell; it never reads it, so collecting in
    /// stage 4 lands in the same frame with no one-frame lag.
    pub(super) labels_cell: Rc<RefCell<Vec<WorldLabel>>>,
}

impl Surface3DElement {
    /// Create a new 3D surface element
    pub fn new(data: SurfaceData, config: Surface3DConfig) -> Self {
        let state = Surface3DState::new(
            config.camera_distance,
            config.camera_azimuth,
            config.camera_elevation,
        );

        let renderer = Rc::new(RefCell::new(None));
        let mesh = Rc::new(RefCell::new(None));
        let labels_cell = Rc::new(RefCell::new(Vec::new()));
        let gpu_draw = SurfaceWgpuDraw::register(
            Rc::clone(&renderer),
            Rc::clone(&mesh),
            Rc::clone(&labels_cell),
        );
        Self {
            data,
            data_revision: 0,
            mesh_revision: 0,
            config_revision: 0,
            config,
            state: Rc::new(RefCell::new(state)),
            renderer,
            mesh,
            surface_cache: Rc::new(RefCell::new(None)),
            stale_images: Rc::new(RefCell::new(Vec::new())),
            gpu_draw,
            static_geometry_cache: Rc::new(RefCell::new(None)),
            geometry_cache: Rc::new(RefCell::new(None)),
            labels_cell,
        }
    }

    /// Create with default configuration
    pub fn from_data(data: SurfaceData) -> Self {
        Self::new(data, Surface3DConfig::default())
    }

    /// Update the surface data
    pub fn set_data(&mut self, data: SurfaceData) {
        self.data = data;
        self.data_revision = self.data_revision.wrapping_add(1);
        self.mesh_revision = self.mesh_revision.wrapping_add(1);
        // Clear cached mesh, surface render, and paint geometry to force regeneration
        *self.mesh.borrow_mut() = None;
        self.retire_cached_surface_image();
        *self.static_geometry_cache.borrow_mut() = None;
        *self.geometry_cache.borrow_mut() = None;
    }

    fn retire_cached_surface_image(&self) {
        if let Some(old) = self.surface_cache.borrow_mut().take() {
            self.stale_images.borrow_mut().push(old.render_image);
        }
    }

    fn drain_stale_surface_images(&self, window: &mut Window) {
        for img in self.stale_images.borrow_mut().drain(..) {
            let _ = window.drop_image(img);
        }
    }

    /// Update configuration
    pub fn set_config(&mut self, config: Surface3DConfig) {
        // If plot type changes, we need to regenerate the mesh
        if self.config.plot_type != config.plot_type {
            *self.mesh.borrow_mut() = None;
            self.mesh_revision = self.mesh_revision.wrapping_add(1);
        }
        // If any render-relevant setting changes, invalidate the cached surface texture.
        if surface_render_config_changed(&self.config, &config) {
            self.retire_cached_surface_image();
            self.config_revision = self.config_revision.wrapping_add(1);
        } else if self.config.colormap != config.colormap
            || self.config.color_bands != config.color_bands
        {
            // The GPU reads these from uniforms, so it can keep the mesh and pipeline.
            self.retire_cached_surface_image();
        }
        // Projected isolines/depth depend on render/isoline settings; keep the
        // camera-invariant static cache intact unless its key changes.
        let prev_static_key = self.compute_static_geometry_cache_key();
        *self.geometry_cache.borrow_mut() = None;
        self.config = config;
        if self.compute_static_geometry_cache_key() != prev_static_key {
            *self.static_geometry_cache.borrow_mut() = None;
        }
        if let Some(renderer) = self.renderer.borrow_mut().as_mut() {
            renderer.set_config(self.config.clone());
        }
    }

    /// Get mutable access to state for external control
    pub fn state(&self) -> Rc<RefCell<Surface3DState>> {
        self.state.clone()
    }

    /// Set external state for the element (allows sharing state with view)
    pub fn with_state(mut self, state: Rc<RefCell<Surface3DState>>) -> Self {
        self.state = state;
        self
    }

    /// Run a callback when this surface can no longer draw.
    ///
    /// Register before the first paint. The callback runs once during paint
    /// or GPU command encoding. Defer any updates to the owning view.
    pub fn with_failure_handler(self, handler: impl FnOnce() + 'static) -> Self {
        self.gpu_draw.draw.set_failure_handler(handler);
        self
    }

    /// Return whether painting or encoding this surface failed.
    pub fn render_failed(&self) -> bool {
        self.gpu_draw.draw.failed()
    }

    pub(super) fn ensure_renderer(&self) -> bool {
        let mut renderer_ref = self.renderer.borrow_mut();
        if renderer_ref.is_none() {
            *renderer_ref = Surface3DRenderer::new(self.config.clone());
        }
        renderer_ref.is_some()
    }

    pub(super) fn ensure_mesh(&self) {
        let mut mesh_ref = self.mesh.borrow_mut();
        if mesh_ref.is_none() {
            let mesh = SurfaceMesh::from_data(&self.data, self.config.plot_type);
            *mesh_ref = Some(mesh);
        }
    }

    /// Compute a cache key for the offscreen surface render.
    ///
    /// The key covers everything that affects the rendered surface texture:
    /// render size, camera, data, and render-relevant configuration.
    pub fn compute_surface_cache_key(
        &self,
        bounds: &Bounds<Pixels>,
        scale_factor: f32,
        camera: &Camera3D,
    ) -> u64 {
        let mut hasher = DefaultHasher::new();

        // Render size
        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        width.to_bits().hash(&mut hasher);
        height.to_bits().hash(&mut hasher);
        scale_factor.to_bits().hash(&mut hasher);

        // Camera
        camera.position.x.to_bits().hash(&mut hasher);
        camera.position.y.to_bits().hash(&mut hasher);
        camera.position.z.to_bits().hash(&mut hasher);
        camera.target.x.to_bits().hash(&mut hasher);
        camera.target.y.to_bits().hash(&mut hasher);
        camera.target.z.to_bits().hash(&mut hasher);
        camera.up.x.to_bits().hash(&mut hasher);
        camera.up.y.to_bits().hash(&mut hasher);
        camera.up.z.to_bits().hash(&mut hasher);
        camera.fov.to_bits().hash(&mut hasher);
        camera.aspect.to_bits().hash(&mut hasher);
        camera.near.to_bits().hash(&mut hasher);
        camera.far.to_bits().hash(&mut hasher);

        // Surface data is only replaceable through `set_data`, which advances
        // this revision and clears both dependent caches. Hashing the revision
        // keeps ordinary paint calls independent of grid resolution.
        self.data_revision.hash(&mut hasher);

        // Render-relevant config
        (self.config.colormap as i32).hash(&mut hasher);
        self.config.color_bands.hash(&mut hasher);
        self.config.wireframe.hash(&mut hasher);
        self.config.wireframe_color[0].to_bits().hash(&mut hasher);
        self.config.wireframe_color[1].to_bits().hash(&mut hasher);
        self.config.wireframe_color[2].to_bits().hash(&mut hasher);
        self.config.ambient.to_bits().hash(&mut hasher);
        self.config.diffuse.to_bits().hash(&mut hasher);
        self.config.light_direction.x.to_bits().hash(&mut hasher);
        self.config.light_direction.y.to_bits().hash(&mut hasher);
        self.config.light_direction.z.to_bits().hash(&mut hasher);
        self.config.msaa_samples.hash(&mut hasher);
        self.config.opacity.to_bits().hash(&mut hasher);
        (self.config.plot_type as i32).hash(&mut hasher);

        hasher.finish()
    }

    /// Compute a camera-invariant cache key for 3D world-space isolines and
    /// formatted axis/colorbar tick labels.
    ///
    /// Depends only on `data_revision`, `plot_type`, isoline extraction
    /// parameters, and tick metadata — never on the camera or viewport bounds —
    /// so orbiting the camera hits this cache on every frame.
    pub fn compute_static_geometry_cache_key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();

        self.data_revision.hash(&mut hasher);
        (self.config.plot_type as i32).hash(&mut hasher);

        let isolines_active = self.config.isolines
            && self.config.isoline_opacity > 0.0
            && self.config.isoline_width_px > 0.0;
        isolines_active.hash(&mut hasher);
        if isolines_active {
            self.config.isoline_step.to_bits().hash(&mut hasher);
            self.config.isoline_upsample_factor.hash(&mut hasher);
        }

        if let Some(ticks) = &self.data.x_ticks {
            for v in ticks {
                v.to_bits().hash(&mut hasher);
            }
        }
        if let Some(ticks) = &self.data.y_ticks {
            for v in ticks {
                v.to_bits().hash(&mut hasher);
            }
        }
        if let Some(ticks) = &self.data.z_ticks {
            for v in ticks {
                v.to_bits().hash(&mut hasher);
            }
        }
        self.data.z_min.to_bits().hash(&mut hasher);
        self.data.z_max.to_bits().hash(&mut hasher);

        hasher.finish()
    }

    /// Compute a cache key for view-dependent paint-time geometry (projected
    /// isolines and projected surface depth buffer).
    ///
    /// Covers the surface render key plus camera-invariant geometry and isoline
    /// appearance so that changes to camera, bounds, or line configuration
    /// invalidate the projected cache without recomputing camera-invariant 3D
    /// isolines or tick labels.
    pub fn compute_geometry_cache_key(
        &self,
        bounds: &Bounds<Pixels>,
        scale_factor: f32,
        camera: &Camera3D,
    ) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.compute_surface_cache_key(bounds, scale_factor, camera)
            .hash(&mut hasher);
        self.compute_static_geometry_cache_key().hash(&mut hasher);

        // Isoline appearance / overlay toggles
        self.config.isolines.hash(&mut hasher);
        self.config.isoline_step.to_bits().hash(&mut hasher);
        self.config.isoline_opacity.to_bits().hash(&mut hasher);
        self.config.isoline_width_px.to_bits().hash(&mut hasher);
        self.config.isoline_color[0].to_bits().hash(&mut hasher);
        self.config.isoline_color[1].to_bits().hash(&mut hasher);
        self.config.isoline_color[2].to_bits().hash(&mut hasher);
        self.config.isoline_upsample_factor.hash(&mut hasher);
        self.config.show_grid.hash(&mut hasher);
        self.config.show_axes.hash(&mut hasher);
        self.config.show_colorbar.hash(&mut hasher);

        hasher.finish()
    }

    /// Ensure the camera-invariant geometry cache (3D world-space isoline
    /// segments, tick plans, and formatted label strings) is populated.
    ///
    /// Never invalidated by camera orbit or viewport resize.
    pub(super) fn ensure_static_geometry_cache(&self) {
        let key = self.compute_static_geometry_cache_key();
        if self
            .static_geometry_cache
            .borrow()
            .as_ref()
            .is_some_and(|c| c.key == key)
        {
            return;
        }

        let isoline_world_segments = if self.config.isolines
            && self.config.isoline_opacity > 0.0
            && self.config.isoline_width_px > 0.0
            && self.data.x_count() >= 2
            && self.data.y_count() >= 2
        {
            let levels = self.isoline_levels();
            self.ensure_mesh();
            let mesh = self.mesh.borrow();
            if let Some(mesh) = mesh.as_ref().filter(|mesh| mesh.has_gaps()) {
                // Only draw isolines on triangles backed by measured samples.
                mesh.isoline_segments(&levels).collect()
            } else {
                let values = self.normalized_z_grid();
                let generator = ContourGenerator::new(self.data.x_count(), self.data.y_count())
                    .x_values(self.data.x_values.clone())
                    .y_values(self.data.y_values.clone())
                    .x_log_interpolation(self.data.x_log)
                    .y_log_interpolation(self.data.y_log)
                    .upsample_factor(self.config.isoline_upsample_factor);
                generator
                    .contour_segments(&values, &levels)
                    .into_iter()
                    .map(|segment| {
                        (
                            self.isoline_world_position(
                                segment.start.x,
                                segment.start.y,
                                segment.value,
                            ),
                            self.isoline_world_position(
                                segment.end.x,
                                segment.end.y,
                                segment.value,
                            ),
                        )
                    })
                    .collect()
            }
        } else {
            Vec::new()
        };

        // One plan feeds label strings, paint-loop positions, and grid
        // majors alike, so the three can never drift apart.
        let tick_plan = cartesian_tick_plan(&self.data);

        let azimuth_ticks = self
            .data
            .y_ticks
            .clone()
            .unwrap_or_else(|| vec![-180.0, -90.0, 0.0, 90.0, 180.0]);
        let azimuth_labels: Vec<String> =
            azimuth_ticks.iter().map(|&az| format!("{az}°")).collect();

        let elevation_ticks = self
            .data
            .x_ticks
            .clone()
            .unwrap_or_else(|| vec![-90.0, -45.0, 0.0, 45.0, 90.0]);
        let elevation_labels: Vec<String> =
            elevation_ticks.iter().map(|&el| format!("{el}°")).collect();

        let (z_min, z_max) = (self.data.z_min, self.data.z_max);
        let num_ticks = 5;
        let colorbar_labels: Vec<String> = (0..=num_ticks)
            .map(|i| {
                let t = f64::from(i) / f64::from(num_ticks);
                let value = z_min + t * (z_max - z_min);
                format!("{value:.0}")
            })
            .collect();

        *self.static_geometry_cache.borrow_mut() = Some(StaticSurfaceGeometryCache {
            key,
            isoline_world_segments,
            tick_plan,
            azimuth_ticks,
            azimuth_labels,
            elevation_ticks,
            elevation_labels,
            colorbar_labels,
        });
    }

    /// Ensure the view-dependent projected geometry cache (projected isoline
    /// segments and surface depth buffer) is populated for the current camera,
    /// bounds, scale factor, and configuration.
    ///
    /// Reuses the camera-invariant 3D isoline segments from
    /// [`Self::ensure_static_geometry_cache`] so orbiting the camera only runs
    /// cheap world-to-screen projection instead of marching squares.
    pub(super) fn ensure_geometry_cache(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        scale_factor: f32,
        camera: &Camera3D,
    ) {
        self.ensure_static_geometry_cache();

        let key = self.compute_geometry_cache_key(&bounds, scale_factor, camera);
        if self
            .geometry_cache
            .borrow()
            .as_ref()
            .is_some_and(|c| c.key == key)
        {
            return;
        }

        let view_projection = camera.view_projection_matrix();

        let isoline_segments = {
            let static_cache = self.static_geometry_cache.borrow();
            let world_segments = static_cache
                .as_ref()
                .map_or(&[][..], |c| c.isoline_world_segments.as_slice());
            let mut segments = Vec::with_capacity(world_segments.len());
            for &(start_world, end_world) in world_segments {
                if let (Some(start), Some(end)) = (
                    project_world_to_screen(view_projection, start_world, width, height),
                    project_world_to_screen(view_projection, end_world, width, height),
                ) {
                    segments.push((start, end));
                }
            }
            segments
        };

        let depth_buffer = if self.config.isolines
            && self.config.opacity > 0.0
            && self.data.x_count() >= 2
            && self.data.y_count() >= 2
        {
            self.ensure_mesh();
            let mesh_ref = self.mesh.borrow();
            mesh_ref.as_ref().and_then(|mesh| {
                ProjectedDepthBuffer::from_mesh(mesh, view_projection, width, height)
            })
        } else {
            None
        };

        *self.geometry_cache.borrow_mut() = Some(ProjectedSurfaceGeometryCache {
            key,
            isoline_segments,
            depth_buffer,
        });
    }

    pub(super) fn normalized_z_grid(&self) -> Vec<f64> {
        let x_count = self.data.x_count();
        let y_count = self.data.y_count();
        let mut values = Vec::with_capacity(x_count * y_count);
        for y in 0..y_count {
            for x in 0..x_count {
                let z = self.data.z_at(x, y).unwrap_or(self.data.z_min);
                values.push(f64::from(self.data.normalize_z(z).clamp(0.0, 1.0)));
            }
        }
        values
    }

    pub(super) fn isoline_levels(&self) -> Vec<f64> {
        let step = f64::from(self.config.isoline_step.max(0.001));
        let mut level = step;
        let mut levels = Vec::new();
        while level < 1.0 {
            levels.push(level);
            level += step;
        }
        levels
    }

    pub(super) fn isoline_world_position(&self, x: f64, y: f64, normalized_z: f64) -> Vec3 {
        let nx = self.data.normalize_x(x);
        let ny = self.data.normalize_y(y);
        let nz = normalized_z as f32;
        match self.config.plot_type {
            SurfacePlotType::Cartesian => Vec3::new(nx, nz - 0.5, ny),
            SurfacePlotType::Spherical => {
                let phi = nx * std::f32::consts::FRAC_PI_2;
                let theta = ny * std::f32::consts::PI;
                let radius = 1.0;
                let y_pos = radius * phi.sin();
                let r_xz = radius * phi.cos();
                let x_pos = r_xz * theta.sin();
                let z_pos = r_xz * theta.cos();
                Vec3::new(x_pos, y_pos, z_pos)
            }
        }
    }

    pub(super) fn paint_projected_isolines(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        scale_factor: f32,
        camera: &Camera3D,
        window: &mut Window,
    ) {
        if !self.config.isolines
            || self.config.isoline_opacity <= 0.0
            || self.config.isoline_width_px <= 0.0
            || self.data.x_count() < 2
            || self.data.y_count() < 2
        {
            return;
        }

        self.ensure_geometry_cache(bounds, width, height, scale_factor, camera);
        let cache = self.geometry_cache.borrow();
        let cache = cache.as_ref().expect("geometry cache just ensured");

        if cache.isoline_segments.is_empty() {
            return;
        }

        let mut stroke_color = D3Color {
            r: self.config.isoline_color[0].clamp(0.0, 1.0),
            g: self.config.isoline_color[1].clamp(0.0, 1.0),
            b: self.config.isoline_color[2].clamp(0.0, 1.0),
            a: 1.0,
        }
        .to_rgba();
        stroke_color.a *= self.config.isoline_opacity.clamp(0.0, 1.0);

        let mut builder = PathBuilder::stroke(px(self.config.isoline_width_px));
        let mut has_segments = false;
        if let Some(depth_buffer) = cache.depth_buffer.as_ref() {
            let mut visible_run = Vec::new();
            for &(start, end) in &cache.isoline_segments {
                has_segments |= push_depth_clipped_stroke_segment(
                    &mut builder,
                    start,
                    end,
                    depth_buffer,
                    bounds,
                    &mut visible_run,
                );
            }
        } else {
            for &(start, end) in &cache.isoline_segments {
                has_segments |= push_stroke_segment(
                    &mut builder,
                    &[
                        StrokePoint::new(start.x, start.y),
                        StrokePoint::new(end.x, end.y),
                    ],
                    bounds,
                );
            }
        }

        if has_segments && let Ok(path) = builder.build() {
            window.paint_path(path, stroke_color);
        }
    }

    pub(super) fn paint_projected_grid(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        camera: &Camera3D,
        overlay_color: Rgba,
        window: &mut Window,
    ) {
        if !self.config.show_grid
            || !self.config.show_axes
            || self.config.plot_type != SurfacePlotType::Cartesian
        {
            return;
        }

        let mut minor_builder = PathBuilder::stroke(px(0.75));
        let mut major_builder = PathBuilder::stroke(px(1.0));
        let mut border_builder = PathBuilder::stroke(px(1.25));
        let mut has_minor = false;
        let mut has_major = false;
        let mut has_border = false;

        for line in cartesian_grid_lines(&self.data, camera) {
            let Some(start) = camera.project_to_screen(line.start, width, height) else {
                continue;
            };
            let Some(end) = camera.project_to_screen(line.end, width, height) else {
                continue;
            };
            let pts = [
                StrokePoint::new(start.x, start.y),
                StrokePoint::new(end.x, end.y),
            ];
            match line.kind {
                CartesianGridLineKind::Minor => {
                    has_minor |= push_stroke_segment(&mut minor_builder, &pts, bounds);
                }
                CartesianGridLineKind::Major => {
                    has_major |= push_stroke_segment(&mut major_builder, &pts, bounds);
                }
                CartesianGridLineKind::Border => {
                    has_border |= push_stroke_segment(&mut border_builder, &pts, bounds);
                }
            }
        }

        for (has_any, builder, alpha) in [
            (has_minor, minor_builder, 0.18_f32),
            (has_major, major_builder, 0.36_f32),
            (has_border, border_builder, 0.68_f32),
        ] {
            if has_any && let Ok(path) = builder.build() {
                let mut color = overlay_color;
                color.a *= alpha;
                window.paint_path(path, color);
            }
        }
    }

    pub(super) fn paint_chart_background(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let [r, g, b] = self.config.background_color;
        window.paint_quad(PaintQuad {
            bounds,
            corner_radii: Corners::default(),
            background: Rgba {
                r: r.clamp(0.0, 1.0),
                g: g.clamp(0.0, 1.0),
                b: b.clamp(0.0, 1.0),
                a: 1.0,
            }
            .into(),
            border_widths: Edges::default(),
            border_color: transparent_black(),
            border_style: Default::default(),
        });
    }

    /// Paint the retained GPU surface directly into GPUI's WGPU frame.
    ///
    /// The custom draw owns the same-device offscreen texture and composites
    /// it without creating a `RenderImage` or mapping a staging buffer.
    pub(super) fn paint_gpu_surface(
        &self,
        bounds: Bounds<Pixels>,
        camera: &Camera3D,
        texture_size: [u32; 2],
        window: &mut Window,
    ) {
        self.ensure_mesh();
        let log_settings = self
            .data
            .x_log
            .then_some((self.data.x_min as f32, self.data.x_max as f32));
        self.gpu_draw.draw.update(
            camera.clone(),
            self.config.clone(),
            log_settings,
            texture_size,
            self.mesh_revision,
            self.config_revision,
        );
        window.paint_custom(self.gpu_draw.id, bounds);
    }

    /// Paint the cached surface texture, rendering and caching it on a cache miss.
    ///
    /// Serves headless QA captures and, at runtime, renderers without wgpu
    /// custom draws (Metal): an offscreen render plus image blit. A miss
    /// blocks on a full GPU render and readback, so continuous rotation
    /// re-renders every frame; static scenes blit for free.
    pub(super) fn paint_cached_surface(
        &self,
        bounds: Bounds<Pixels>,
        width_u32: u32,
        height_u32: u32,
        scale_factor: f32,
        camera: &Camera3D,
        window: &mut Window,
    ) -> bool {
        let key = self.compute_surface_cache_key(&bounds, scale_factor, camera);

        // Reuse the cached image if the key and dimensions match.
        {
            let cache = self.surface_cache.borrow();
            if let Some(cache) = cache.as_ref()
                && cache.key == key
                && cache.width == width_u32
                && cache.height == height_u32
            {
                return window
                    .paint_image(
                        bounds,
                        bounds,
                        Corners::default(),
                        cache.render_image.clone(),
                        0,
                        false,
                    )
                    .is_ok();
            }
        }

        // Render to texture and cache the result.
        if !self.ensure_renderer() {
            return false;
        }
        self.ensure_mesh();

        let mut renderer = self.renderer.borrow_mut();
        let Some(renderer) = renderer.as_mut() else {
            return false;
        };
        renderer.resize(width_u32, height_u32);
        // Only upload mesh buffers to the GPU when `mesh_revision` changes,
        // avoiding redundant buffer reallocations during camera orbit frames.
        if let Some(mesh) = self.mesh.borrow().as_ref() {
            renderer.sync_mesh(self.mesh_revision, mesh);
        }

        let log_settings = self
            .data
            .x_log
            .then_some((self.data.x_min as f32, self.data.x_max as f32));

        let Some(frame) = renderer
            .render_transparent_bgra(camera, log_settings)
            .and_then(|pixels| surface_image_frame_bgra(width_u32, height_u32, pixels))
        else {
            return false;
        };
        let render_image = Arc::new(RenderImage::new(vec![frame]));
        if let Some(old) = self.surface_cache.borrow_mut().replace(SurfaceTextureCache {
            key,
            width: width_u32,
            height: height_u32,
            render_image: render_image.clone(),
        }) {
            let _ = window.drop_image(old.render_image);
        }
        window
            .paint_image(bounds, bounds, Corners::default(), render_image, 0, false)
            .is_ok()
    }
}

/// Returns `true` if a configuration change should invalidate the cached surface texture.
fn surface_render_config_changed(old: &Surface3DConfig, new: &Surface3DConfig) -> bool {
    old.wireframe != new.wireframe
        || old.wireframe_color != new.wireframe_color
        || old.ambient.to_bits() != new.ambient.to_bits()
        || old.diffuse.to_bits() != new.diffuse.to_bits()
        || old.light_direction != new.light_direction
        || old.msaa_samples != new.msaa_samples
        || old.opacity.to_bits() != new.opacity.to_bits()
        || old.plot_type != new.plot_type
}

/// Overlay text/axis color for a surface background: dark text on light
/// backgrounds, white text on dark ones. Pure helper extracted from `paint`
/// so the overlay stage is unit-testable.
pub fn overlay_color_for_background(bg: [f32; 3]) -> Rgba {
    let luminance = 0.299 * bg[0] + 0.587 * bg[1] + 0.114 * bg[2];
    if luminance > 0.5 {
        gpui::rgba(0x000000ff) // dark text on light background
    } else {
        gpui::rgba(0xffffffff) // white text on dark background
    }
}

/// Clamp the scaled surface render size to the per-axis and total-pixel
/// budgets. Pure helper extracted from `paint`; never returns a zero dimension.
pub fn clamp_render_dimensions(width: f32, height: f32, scale_factor: f32) -> (u32, u32) {
    let mut render_width = width * scale_factor;
    let mut render_height = height * scale_factor;
    let max_render_dimension = render_width.max(render_height);
    if max_render_dimension > MAX_SURFACE_RENDER_DIMENSION {
        let downscale = MAX_SURFACE_RENDER_DIMENSION / max_render_dimension;
        render_width *= downscale;
        render_height *= downscale;
    }
    let render_pixels = render_width * render_height;
    if render_pixels > MAX_SURFACE_RENDER_PIXELS {
        let downscale = (MAX_SURFACE_RENDER_PIXELS / render_pixels).sqrt();
        render_width *= downscale;
        render_height *= downscale;
    }
    (
        render_width.ceil().max(1.0) as u32,
        render_height.ceil().max(1.0) as u32,
    )
}

/// Normalize a billboard label angle to the readable `[-90 degrees, 90 degrees]` range.
/// Pure helper extracted from `paint`.
pub fn upright_rotation_angle(angle: f32) -> f32 {
    if !angle.is_finite() {
        return 0.0;
    }
    if (-std::f32::consts::FRAC_PI_2..=std::f32::consts::FRAC_PI_2).contains(&angle) {
        return angle;
    }
    (angle + std::f32::consts::FRAC_PI_2).rem_euclid(std::f32::consts::PI)
        - std::f32::consts::FRAC_PI_2
}

impl Surface3DElement {
    /// Stage 1 of `paint`: chart background plus the projected grid the
    /// surface is composited over.
    pub(super) fn paint_background_and_grid(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        overlay_color: Rgba,
        window: &mut Window,
    ) {
        self.paint_chart_background(bounds, window);

        // Paint the Cartesian grid below the surface image. The offscreen
        // surface renderer clears to transparent, so the surface naturally
        // occludes grid strokes when composited over them.
        let camera = &self.state.borrow().camera;
        self.paint_projected_grid(bounds, width, height, camera, overlay_color, window);
    }

    /// Stage 2 of `paint`: scaled offscreen surface submitted to the frame.
    /// Returns the window scale and the number of texture pixels per logical pixel.
    pub(super) fn paint_surface_image(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        window: &mut Window,
    ) -> (f32, f32) {
        let scale_factor = window.scale_factor().clamp(1.0, 3.0);
        let (width_u32, height_u32) = clamp_render_dimensions(width, height, scale_factor);

        if width > 0.0 && height > 0.0 && !self.render_failed() {
            let camera = self.state.borrow().camera.clone();
            if super::super::gpu_custom_draw_available() {
                self.paint_gpu_surface(bounds, &camera, [width_u32, height_u32], window);
            } else if !cfg!(target_arch = "wasm32")
                && !self.paint_cached_surface(
                    bounds,
                    width_u32,
                    height_u32,
                    scale_factor,
                    &camera,
                    window,
                )
            {
                self.gpu_draw.draw.report_failure();
            }
        }

        (scale_factor, width_u32 as f32 / width.max(1.0))
    }

    /// Collect a world-anchored label for the wgpu billboard pass. Returns
    /// `true` when the label was accepted (billboards enabled, text
    /// non-empty, anchor projects in depth range); axis painters fall back
    /// to screen-space text on `false`, so the flag-off path is untouched.
    ///
    /// Collection is also refused when the active renderer cannot dispatch
    /// wgpu custom draws (notably macOS Metal, which silently skips them):
    /// suppressing screen text there would leave no text at all.
    pub(super) fn collect_billboard_label(
        &self,
        camera: &Camera3D,
        width: f32,
        height: f32,
        overlay_color: Rgba,
        text: &str,
        anchor: glam::Vec3,
        size_px: f32,
        horizontal: HorizontalTextAnchor,
        vertical: VerticalTextAnchor,
        screen_offset_px: [f32; 2],
    ) -> bool {
        if !self.config.billboard_labels || text.is_empty() {
            return false;
        }
        if !super::super::gpu_custom_draw_available() {
            return false;
        }
        let Some(projected) = camera.project_to_screen(anchor, width, height) else {
            return false;
        };
        if !(0.0..=1.0).contains(&projected.z) {
            return false;
        }
        self.labels_cell.borrow_mut().push(WorldLabel {
            text: text.to_string(),
            anchor,
            size_px,
            color: [
                overlay_color.r,
                overlay_color.g,
                overlay_color.b,
                overlay_color.a,
            ],
            horizontal,
            vertical,
            screen_offset_px,
        });
        true
    }

    /// Screen-space rotation keeping a label at `pos` upright.
    pub(super) fn billboard_rotation_angle(
        camera: &Camera3D,
        pos: Vec3,
        width: f32,
        height: f32,
    ) -> f32 {
        let (right, _) = camera.billboard_axes();
        if let (Some(a), Some(b)) = (
            camera.project_to_screen(pos, width, height),
            camera.project_to_screen(pos + right * 0.08, width, height),
        ) {
            upright_rotation_angle((b.y - a.y).atan2(b.x - a.x))
        } else {
            0.0
        }
    }

    /// Stage 4a of `paint`: Cartesian axis ticks, labels, and titles.
    #[allow(
        clippy::too_many_arguments,
        reason = "paint stage threads one explicit context; callers pass it through unchanged"
    )]
    pub(super) fn paint_cartesian_axes(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        camera: &Camera3D,
        cache: &StaticSurfaceGeometryCache,
        overlay_color: Rgba,
        texture_scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        let text_scale = self.config.effective_axis_text_scale();
        let title_size = 10.0 * text_scale;
        let tick_size = 8.0 * text_scale;
        let viewport = Vec2::new(width, height);
        let occupied = RefCell::new(Vec::<Bounds<f32>>::new());
        let reserve = |at: Vec2, text: &str, font_size: f32, keep_inside: bool| {
            let metrics = measure_glyph_text(text, font_size);
            let half = Vec2::new(metrics.width, metrics.height) * 0.5 + Vec2::splat(1.0);
            let end = viewport - half;
            if text.is_empty() || !half.cmple(end).all() {
                return None;
            }
            let at = if keep_inside { at.clamp(half, end) } else { at };
            if !at.cmpge(half).all() || !at.cmple(end).all() {
                return None;
            }
            let candidate = Bounds {
                origin: point(at.x - half.x, at.y - half.y),
                size: size(2.0 * half.x, 2.0 * half.y),
            };
            let mut occupied = occupied.borrow_mut();
            if occupied.iter().any(|placed| placed.intersects(&candidate)) {
                return None;
            }
            occupied.push(candidate);
            Some(at)
        };

        let to_screen = |pos: Vec3| {
            let p = camera.project_to_screen(pos, width, height)?;
            (0.0..=1.0).contains(&p.z).then_some(p)
        };
        let draw_label = |window: &mut Window,
                          text: &str,
                          anchor: Vec3,
                          projected: Vec2,
                          at: Vec2,
                          font_size: f32| {
            let offset = (at - projected) * texture_scale;
            if self.collect_billboard_label(
                camera,
                width,
                height,
                overlay_color,
                text,
                anchor,
                font_size * texture_scale,
                HorizontalTextAnchor::Middle,
                VerticalTextAnchor::Middle,
                offset.to_array(),
            ) {
                return;
            }
            let text_config = GlyphTextConfig::rotated(
                font_size,
                overlay_color,
                Self::billboard_rotation_angle(camera, anchor, width, height),
            );
            paint_chart_text_at(
                window,
                cx,
                text,
                at.x + f32::from(bounds.origin.x),
                at.y + f32::from(bounds.origin.y),
                &text_config,
                HorizontalTextAnchor::Middle,
                VerticalTextAnchor::Middle,
            );
        };

        let draw_title = |window: &mut Window, text: &str, pos: Vec3, edge: Vec3| {
            let (Some(screen), Some(edge)) = (to_screen(pos), to_screen(edge)) else {
                return;
            };
            let screen = screen.truncate();
            // Short viewports compress the world-space gap between a title and its ticks.
            let extra = (screen - edge.truncate()).normalize_or_zero() * title_size;
            if let Some(at) = [1.25, 0.5, 0.0]
                .into_iter()
                .find_map(|step| reserve(screen + extra * step, text, title_size, true))
            {
                draw_label(window, text, pos, screen, at, title_size);
            }
        };

        // Shared helper to draw a single tick and its label
        let draw_tick_and_label =
            |window: &mut Window, pos: glam::Vec3, tick_vec: glam::Vec3, label: &str| {
                // Draw tick
                let tick_end = pos + tick_vec;
                if let (Some(s_start), Some(s_end)) = (to_screen(pos), to_screen(tick_end)) {
                    let p1 = gpui::Point {
                        x: px(s_start.x) + bounds.origin.x,
                        y: px(s_start.y) + bounds.origin.y,
                    };
                    let p2 = gpui::Point {
                        x: px(s_end.x) + bounds.origin.x,
                        y: px(s_end.y) + bounds.origin.y,
                    };
                    let mut builder = gpui::PathBuilder::stroke(px(1.0));
                    builder.move_to(p1);
                    builder.line_to(p2);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, overlay_color);
                    }
                }

                // Draw label with offset to avoid overlapping tick line
                // Position label past the tick end, then offset perpendicular in screen space
                let label_pos_3d = pos + tick_vec * 1.5;
                if let (Some(tick_start_screen), Some(tick_end_screen), Some(label_screen)) =
                    (to_screen(pos), to_screen(tick_end), to_screen(label_pos_3d))
                {
                    // Compute tick direction in screen space
                    let tick_dx = tick_end_screen.x - tick_start_screen.x;
                    let tick_dy = tick_end_screen.y - tick_start_screen.y;
                    let tick_len = (tick_dx * tick_dx + tick_dy * tick_dy).sqrt();

                    // Compute perpendicular offset in screen space
                    // This ensures label doesn't overlap tick even when viewed along tick axis
                    let (offset_x, offset_y) = if tick_len > 0.1 {
                        // Perpendicular to tick direction, biased downward (positive y in screen)
                        let perp_x = -tick_dy / tick_len;
                        let perp_y = tick_dx / tick_len;
                        // Choose direction that moves label down/right (more readable)
                        let offset_amount = tick_size * 0.8;
                        if perp_y >= 0.0 {
                            (perp_x * offset_amount, perp_y * offset_amount)
                        } else {
                            (-perp_x * offset_amount, -perp_y * offset_amount)
                        }
                    } else {
                        // Tick is very short in screen space, just offset down
                        (0.0, tick_size * 0.8)
                    };

                    let screen = label_screen.truncate();
                    let offset = Vec2::new(offset_x, offset_y);
                    if let Some(at) = [1.0, 1.8]
                        .into_iter()
                        .find_map(|step| reserve(screen + offset * step, label, tick_size, false))
                    {
                        draw_label(window, label, label_pos_3d, screen, at, tick_size);
                    }
                }
            };

        // Dynamic X Axis (Freq)
        // candidates: (y=-0.5, z=1) "Front", (y=-0.5, z=-1) "Back"
        let x_candidates = [
            (glam::Vec3::new(0.0, -0.5, 1.0), 1.0),   // Front edge center
            (glam::Vec3::new(0.0, -0.5, -1.0), -1.0), // Back edge center
        ];

        let mut best_x_z_val = x_candidates[0].1;
        let mut max_screen_y = -f32::INFINITY;

        for (pos, z_val) in x_candidates {
            if let Some(screen_pos) = to_screen(pos)
                && screen_pos.y > max_screen_y
            {
                max_screen_y = screen_pos.y;
                best_x_z_val = z_val;
            }
        }

        // X Axis Title
        draw_title(
            window,
            self.data.x_label.as_deref().unwrap_or("Freq. (Hz)"),
            glam::Vec3::new(
                0.0,
                -0.5,
                best_x_z_val + 0.4 * (if best_x_z_val > 0.0 { 1.0 } else { -1.0 }),
            ),
            Vec3::new(0.0, -0.5, best_x_z_val),
        );

        // Dynamic Z Axis (Angle)
        let z_candidates = [
            (glam::Vec3::new(1.0, -0.5, 0.0), 1.0),   // Right edge center
            (glam::Vec3::new(-1.0, -0.5, 0.0), -1.0), // Left edge center
        ];

        let mut best_z_x_val = z_candidates[0].1;
        max_screen_y = -f32::INFINITY;

        for (pos, x_val) in z_candidates {
            if let Some(screen_pos) = to_screen(pos)
                && screen_pos.y > max_screen_y
            {
                max_screen_y = screen_pos.y;
                best_z_x_val = x_val;
            }
        }

        // Angle Axis Title
        draw_title(
            window,
            self.data.y_label.as_deref().unwrap_or("Angle"),
            glam::Vec3::new(
                best_z_x_val + 0.3 * (if best_z_x_val > 0.0 { 1.0 } else { -1.0 }),
                -0.5,
                0.0,
            ),
            Vec3::new(best_z_x_val, -0.5, 0.0),
        );

        // Dynamic Y Axis (SPL)
        let y_candidates = [
            (glam::Vec3::new(1.0, 0.0, 1.0), 1.0, 1.0),
            (glam::Vec3::new(1.0, 0.0, -1.0), 1.0, -1.0),
            (glam::Vec3::new(-1.0, 0.0, 1.0), -1.0, 1.0),
            (glam::Vec3::new(-1.0, 0.0, -1.0), -1.0, -1.0),
        ];

        let mut best_y_x = y_candidates[0].1;
        let mut best_y_z = y_candidates[0].2;
        let mut min_screen_x = f32::INFINITY;

        for (pos, x_val, z_val) in y_candidates {
            if let Some(screen_pos) = to_screen(pos)
                && screen_pos.x < min_screen_x
            {
                min_screen_x = screen_pos.x;
                best_y_x = x_val;
                best_y_z = z_val;
            }
        }

        draw_title(
            window,
            self.data.z_label.as_deref().unwrap_or("SPL"),
            glam::Vec3::new(best_y_x * 1.4, 0.0, best_y_z * 1.4),
            Vec3::new(best_y_x, 0.0, best_y_z),
        );

        let ticks = &cache.tick_plan;
        // X axis tick labels (positions share the cache's tick plan)
        for (i, &tick) in ticks.x_ticks.iter().enumerate() {
            let x = self.data.normalize_x(tick);
            let pos = glam::Vec3::new(x, -0.5, best_x_z_val);
            let tick_dir_z = if best_x_z_val > 0.0 { 1.0 } else { -1.0 };
            let tick_vec = glam::Vec3::new(0.0, 0.0, 0.1 * tick_dir_z);

            let label = ticks
                .x_labels
                .get(i)
                .map_or("", std::string::String::as_str);
            draw_tick_and_label(window, pos, tick_vec, label);
        }

        // Y axis tick labels (positions share the cache's tick plan)
        for (i, &tick) in ticks.y_ticks.iter().enumerate() {
            let z = self.data.normalize_y(tick);
            let pos = glam::Vec3::new(best_z_x_val, -0.5, z);
            let tick_dir_x = if best_z_x_val > 0.0 { 1.0 } else { -1.0 };
            let tick_vec = glam::Vec3::new(0.1 * tick_dir_x, 0.0, 0.0);

            let label = ticks
                .y_labels
                .get(i)
                .map_or("", std::string::String::as_str);
            draw_tick_and_label(window, pos, tick_vec, label);
        }

        // Z axis tick labels (positions share the cache's tick plan)
        // Generate dynamic ticks based on actual data range
        for (i, &tick) in ticks.z_ticks.iter().enumerate() {
            let y = self.data.normalize_z(tick) - 0.5;
            let pos = glam::Vec3::new(best_y_x, y, best_y_z);
            let tick_vec = glam::Vec3::new(best_y_x * 0.1, 0.0, best_y_z * 0.1);

            let label = ticks
                .z_labels
                .get(i)
                .map_or("", std::string::String::as_str);
            draw_tick_and_label(window, pos, tick_vec, label);
        }
        // SPL Axis Title
    }

    /// Stage 4b of `paint`: spherical (azimuth/elevation) labels.
    #[allow(
        clippy::too_many_arguments,
        reason = "paint stage threads one explicit context; callers pass it through unchanged"
    )]
    pub(super) fn paint_spherical_axes(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        camera: &Camera3D,
        cache: &StaticSurfaceGeometryCache,
        overlay_color: Rgba,
        texture_scale: f32,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Helper to get screen position of a 3D point
        let to_screen = |pos: glam::Vec3| -> Option<glam::Vec3> {
            let p = camera.project_to_screen(pos, width, height)?;
            // In Sphere mode, we might see back of sphere?
            // Just use z-buffer check [0,1]
            (p.z >= 0.0 && p.z <= 1.0).then_some(p)
        };

        // Shared helper to draw a single tick and its label
        // Re-defining for simplicity as scope is separate
        let draw_tick_and_label =
            |window: &mut Window, pos: glam::Vec3, tick_vec: glam::Vec3, label: &str| {
                let tick_end = pos + tick_vec;
                if let (Some(s_start), Some(s_end)) = (to_screen(pos), to_screen(tick_end)) {
                    let p1 = gpui::Point {
                        x: px(s_start.x) + bounds.origin.x,
                        y: px(s_start.y) + bounds.origin.y,
                    };
                    let p2 = gpui::Point {
                        x: px(s_end.x) + bounds.origin.x,
                        y: px(s_end.y) + bounds.origin.y,
                    };
                    let mut builder = gpui::PathBuilder::stroke(px(1.0));
                    builder.move_to(p1);
                    builder.line_to(p2);
                    if let Ok(path) = builder.build() {
                        window.paint_path(path, overlay_color);
                    }
                }

                // Draw label with offset to avoid overlapping tick line
                let label_pos_3d = pos + tick_vec * 1.5;
                if let (Some(tick_start_screen), Some(tick_end_screen), Some(label_screen)) =
                    (to_screen(pos), to_screen(tick_end), to_screen(label_pos_3d))
                {
                    let font_size = 8.0 * self.config.effective_axis_text_scale();

                    // Compute tick direction in screen space
                    let tick_dx = tick_end_screen.x - tick_start_screen.x;
                    let tick_dy = tick_end_screen.y - tick_start_screen.y;
                    let tick_len = (tick_dx * tick_dx + tick_dy * tick_dy).sqrt();

                    // Compute perpendicular offset in screen space
                    let (offset_x, offset_y) = if tick_len > 0.1 {
                        let perp_x = -tick_dy / tick_len;
                        let perp_y = tick_dx / tick_len;
                        let offset_amount = font_size * 0.8;
                        if perp_y >= 0.0 {
                            (perp_x * offset_amount, perp_y * offset_amount)
                        } else {
                            (-perp_x * offset_amount, -perp_y * offset_amount)
                        }
                    } else {
                        (0.0, font_size * 0.8)
                    };

                    if self.collect_billboard_label(
                        camera,
                        width,
                        height,
                        overlay_color,
                        label,
                        label_pos_3d,
                        font_size * texture_scale,
                        HorizontalTextAnchor::Middle,
                        VerticalTextAnchor::Middle,
                        [offset_x * texture_scale, offset_y * texture_scale],
                    ) {
                        return;
                    }

                    let text_config = GlyphTextConfig::rotated(
                        font_size,
                        overlay_color,
                        Self::billboard_rotation_angle(camera, label_pos_3d, width, height),
                    );
                    paint_chart_text_at(
                        window,
                        cx,
                        label,
                        label_screen.x + f32::from(bounds.origin.x) + offset_x,
                        label_screen.y + f32::from(bounds.origin.y) + offset_y,
                        &text_config,
                        HorizontalTextAnchor::Middle,
                        VerticalTextAnchor::Middle,
                    );
                }
            };

        // Draw Azimuth Labels (Equator)
        // Y data is Azimuth (-180..180).
        for (i, &az) in cache.azimuth_ticks.iter().enumerate() {
            // Convert Azimuth to 3D pos on sphere equator (Phi=0)
            // normalize_y maps Azimuth to [-1, 1]
            // mesh.rs: theta = ny * PI => [-PI, PI]
            let ny = self.data.normalize_y(az);
            let theta = ny * std::f32::consts::PI;
            let radius = 1.0;

            // Phi = 0 => y_pos = 0, r_xz=radius
            let x = radius * theta.sin();
            let z = radius * theta.cos();
            let pos = glam::Vec3::new(x, 0.0, z);

            let tick_vec = pos.normalize() * 0.15; // Point out
            let label = cache
                .azimuth_labels
                .get(i)
                .map_or("", std::string::String::as_str);
            draw_tick_and_label(window, pos, tick_vec, label);
        }

        // Draw Elevation Labels (Meridian)
        // X data is Elevation (-90..90).
        // Draw on Prime Meridian (Theta=0 -> Y=0 in data, Z positive)
        for (i, &el) in cache.elevation_ticks.iter().enumerate() {
            if el.abs() > 89.0 {
                continue;
            } // Skip poles to avoid clutter

            let nx = self.data.normalize_x(el);
            let phi = nx * std::f32::consts::FRAC_PI_2;
            let radius = 1.0;

            // Theta = 0
            let y = radius * phi.sin();
            let r_xz = radius * phi.cos();
            let x = 0.0;
            let z = r_xz * 1.0; // theta=0 -> sin=0, cos=1

            let pos = glam::Vec3::new(x, y, z);
            let tick_vec = pos.normalize() * 0.1;
            let label = cache
                .elevation_labels
                .get(i)
                .map_or("", std::string::String::as_str);

            draw_tick_and_label(window, pos, tick_vec, label);
        }
    }

    /// Stage 4c of `paint`: colorbar legend with tick labels and title.
    #[allow(
        clippy::too_many_arguments,
        reason = "paint stage threads one explicit context; callers pass it through unchanged"
    )]
    pub(super) fn paint_colorbar(
        &self,
        bounds: Bounds<Pixels>,
        width: f32,
        height: f32,
        cache: &StaticSurfaceGeometryCache,
        overlay_color: Rgba,
        window: &mut Window,
        cx: &mut App,
    ) {
        let colorbar_width: f32 = 20.0;
        let colorbar_height: f32 = height * 0.6;
        let colorbar_x = f32::from(bounds.origin.x) + width - colorbar_width - 50.0;
        let colorbar_y = f32::from(bounds.origin.y) + (height - colorbar_height) / 2.0;
        let banded = self.config.color_bands > 1;
        let num_segments = if banded { self.config.color_bands } else { 50 };

        // Draw colorbar segments
        for i in 0..num_segments {
            let t = i as f32 / num_segments as f32;
            let segment_height = colorbar_height / num_segments as f32;
            let y =
                colorbar_y + colorbar_height - (t + 1.0 / num_segments as f32) * colorbar_height;

            // Get color from colormap
            let sample = if banded {
                (i as f32 + 0.5) / num_segments as f32
            } else {
                t
            };
            let color = self.config.colormap.color_at(sample);
            let rgba = gpui::rgba(
                ((color.0 * 255.0) as u32) << 24
                    | ((color.1 * 255.0) as u32) << 16
                    | ((color.2 * 255.0) as u32) << 8
                    | 0xFF,
            );

            window.paint_quad(gpui::PaintQuad {
                bounds: gpui::Bounds::new(
                    gpui::point(px(colorbar_x), px(y)),
                    gpui::size(px(colorbar_width), px(segment_height + 1.0)),
                ),
                corner_radii: gpui::Corners::default(),
                background: rgba.into(),
                border_widths: gpui::Edges::default(),
                border_color: gpui::transparent_black(),
                border_style: Default::default(),
            });
        }

        // Draw border around colorbar
        let mut builder = gpui::PathBuilder::stroke(px(1.0));
        builder.move_to(gpui::point(px(colorbar_x), px(colorbar_y)));
        builder.line_to(gpui::point(px(colorbar_x + colorbar_width), px(colorbar_y)));
        builder.line_to(gpui::point(
            px(colorbar_x + colorbar_width),
            px(colorbar_y + colorbar_height),
        ));
        builder.line_to(gpui::point(
            px(colorbar_x),
            px(colorbar_y + colorbar_height),
        ));
        builder.line_to(gpui::point(px(colorbar_x), px(colorbar_y)));
        if let Ok(path) = builder.build() {
            window.paint_path(path, overlay_color);
        }

        // Draw tick labels for colorbar
        let num_ticks = 5;
        let font_size = 9.0;
        for i in 0..=num_ticks {
            let t = i as f64 / num_ticks as f64;
            let y = colorbar_y + colorbar_height * (1.0 - t as f32);

            // Draw tick line
            let mut builder = gpui::PathBuilder::stroke(px(1.0));
            builder.move_to(gpui::point(px(colorbar_x + colorbar_width), px(y)));
            builder.line_to(gpui::point(px(colorbar_x + colorbar_width + 4.0), px(y)));
            if let Ok(path) = builder.build() {
                window.paint_path(path, overlay_color);
            }

            // Draw label from cache
            let label = cache
                .colorbar_labels
                .get(i)
                .map_or("", std::string::String::as_str);
            let text_config = GlyphTextConfig::horizontal(font_size, overlay_color);
            paint_chart_text_at(
                window,
                cx,
                label,
                colorbar_x + colorbar_width + 6.0,
                y,
                &text_config,
                HorizontalTextAnchor::Start,
                VerticalTextAnchor::Middle,
            );
        }

        // Draw colorbar title (Z label)
        if let Some(ref z_label) = self.data.z_label {
            let label_x = colorbar_x + colorbar_width / 2.0;
            let label_y = colorbar_y - 15.0;
            let text_config = GlyphTextConfig::horizontal(10.0, overlay_color);
            paint_chart_text_at(
                window,
                cx,
                z_label,
                label_x,
                label_y,
                &text_config,
                HorizontalTextAnchor::Middle,
                VerticalTextAnchor::Middle,
            );
        }
    }
}

impl IntoElement for Surface3DElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for Surface3DElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let style = Style {
            size: Size {
                width: relative(1.0).into(),
                height: relative(1.0).into(),
            },
            ..Default::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        // Update camera aspect ratio
        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        if height > 0.0 {
            self.state.borrow_mut().camera.aspect = width / height;
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Register mouse event handlers (must be done during paint)
        let _state = self.state.clone();

        // Mouse event handlers are now handled by the parent view

        // Release any invalidated offscreen surface textures from GPUI's atlas.
        self.drain_stale_surface_images(window);

        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        let overlay_color = overlay_color_for_background(self.config.background_color);
        // Snapshot the camera once so every stage below shares one view
        // without holding the state `RefCell` borrow across calls.
        let camera = self.state.borrow().camera.clone();

        // Stage 1 (background): chart background plus the projected grid the
        // surface is composited over.
        self.paint_background_and_grid(bounds, width, height, overlay_color, window);

        // Stage 2 (surface submit): scaled offscreen surface drawn into the frame.
        let (scale_factor, texture_scale) = self.paint_surface_image(bounds, width, height, window);

        // Projected isolines are depth-tested strokes drawn over the surface.
        self.paint_projected_isolines(bounds, width, height, scale_factor, &camera, window);

        // Stage 3 (tessellate/cache): ensure camera-invariant tick/colorbar
        // labels before drawing overlays (camera orbit hits cache without
        // recomputing isolines or depth buffer).
        self.ensure_static_geometry_cache();

        // Stage 4 (overlays): axis labels and colorbar legend on top.
        let static_cache = self.static_geometry_cache.borrow();
        let cache = static_cache.as_ref().expect("static geometry cache ensured");

        // Only render grid and labels if in Cartesian mode
        if self.config.plot_type == SurfacePlotType::Cartesian {
            self.paint_cartesian_axes(
                bounds,
                width,
                height,
                &camera,
                cache,
                overlay_color,
                texture_scale,
                window,
                cx,
            );
        } else if self.config.plot_type == SurfacePlotType::Spherical {
            self.paint_spherical_axes(
                bounds,
                width,
                height,
                &camera,
                cache,
                overlay_color,
                texture_scale,
                window,
                cx,
            );
        }

        // Draw colorbar legend if enabled
        if self.config.show_colorbar {
            self.paint_colorbar(bounds, width, height, cache, overlay_color, window, cx);
        }
    }
}

impl Surface3DElement {
    /// Integration-test hook verifying that camera orbit reuses the static
    /// 3D isoline and tick-label allocations without recomputing them while
    /// refreshing the projected cache key.
    #[doc(hidden)]
    pub fn verify_camera_orbit_reuses_static_cache_for_testing(
        &self,
        bounds: Bounds<Pixels>,
        scale_factor: f32,
        cam1: &Camera3D,
        cam2: &Camera3D,
    ) -> (bool, bool, usize) {
        let width: f32 = bounds.size.width.into();
        let height: f32 = bounds.size.height.into();
        self.ensure_geometry_cache(bounds, width, height, scale_factor, cam1);
        let (iso_ptr_1, labels_ptr_1, iso_count_1) = {
            let static_cache = self.static_geometry_cache.borrow();
            let cache = static_cache.as_ref().expect("static cache populated");
            (
                cache.isoline_world_segments.as_ptr(),
                cache.tick_plan.x_labels.as_ptr(),
                cache.isoline_world_segments.len(),
            )
        };
        let proj_key_1 = self
            .geometry_cache
            .borrow()
            .as_ref()
            .expect("projected cache populated")
            .key;

        self.ensure_geometry_cache(bounds, width, height, scale_factor, cam2);
        let (iso_ptr_2, labels_ptr_2, iso_count_2) = {
            let static_cache = self.static_geometry_cache.borrow();
            let cache = static_cache.as_ref().expect("static cache still populated");
            (
                cache.isoline_world_segments.as_ptr(),
                cache.tick_plan.x_labels.as_ptr(),
                cache.isoline_world_segments.len(),
            )
        };
        let proj_key_2 = self
            .geometry_cache
            .borrow()
            .as_ref()
            .expect("projected cache updated")
            .key;

        (
            iso_ptr_1 == iso_ptr_2 && labels_ptr_1 == labels_ptr_2 && iso_count_1 == iso_count_2,
            proj_key_1 != proj_key_2,
            iso_count_1,
        )
    }
}
