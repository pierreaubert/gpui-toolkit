//! CPU-vs-GPU vello snapshot comparison for the backend-compare story.
//!
//! Builds small antialiasing-sensitive [`ChartScene`] presets, renders each
//! through [`CpuRasterizer`] and the headless [`snapshot_scene_gpu`] path at
//! the same physical size and scale, and returns display-ready images plus a
//! [`PixelDiff`]. Pure enough to unit-test without a window; the story render
//! fn in `component_lab.rs` owns caching and layout.

use d3rs::vello2d::kurbo::{Rect, Stroke};
use d3rs::vello2d::peniko::{Brush, Color};
use d3rs::vello2d::{
    ChartScene, CpuRasterizer, PixelDiff, SnapshotError, compare_rgba, diff_image_rgba,
    snapshot_scene_gpu,
};
use gpui::RenderImage;
use image::{Frame, RgbaImage};
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// Logical scene size for every compare preset.
pub(super) const COMPARE_LOGICAL_W: f32 = 160.0;
pub(super) const COMPARE_LOGICAL_H: f32 = 120.0;

/// Cache key identifying one CPU-vs-GPU backend comparison snapshot.
///
/// Captures story identity, preset, prop revision, logical dimensions, and
/// pixel scale so snapshots are recomputed only when any visible input changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BackendCompareKey {
    pub story_id: String,
    pub preset: String,
    pub props_revision: u64,
    pub width_bits: u32,
    pub height_bits: u32,
    pub scale_bits: u32,
}

impl BackendCompareKey {
    pub(super) fn new(
        story_id: &str,
        preset: &str,
        props_revision: u64,
        logical_width: f32,
        logical_height: f32,
        scale: f32,
    ) -> Self {
        Self {
            story_id: story_id.to_owned(),
            preset: preset.to_owned(),
            props_revision,
            width_bits: logical_width.to_bits(),
            height_bits: logical_height.to_bits(),
            scale_bits: scale.to_bits(),
        }
    }
}

/// Display-ready result of one CPU-vs-GPU comparison.
#[derive(Clone)]
pub(super) struct BackendCompareResult {
    pub cpu: Arc<RenderImage>,
    pub gpu: Option<Arc<RenderImage>>,
    pub diff: Option<Arc<RenderImage>>,
    pub stats: Option<PixelDiff>,
    pub gpu_error: Option<String>,
    pub cpu_ms: f64,
    pub gpu_ms: f64,
}

/// Keyed asynchronous snapshot cache for the backend-compare story.
///
/// Tracks the last completed snapshot and any in-flight background capture so
/// `render()` never blocks on GPU readback or pixel swizzling, deduplicates
/// concurrent requests for the same key (e.g. across matrix cells), discards
/// stale out-of-order completions, and queues replaced `RenderImage`s for
/// `window.drop_image(...)`.
#[derive(Default)]
pub(super) struct BackendCompareCache {
    completed_key: Option<BackendCompareKey>,
    pending_key: Option<BackendCompareKey>,
    generation: u64,
    completed_generation: u64,
    result: Option<BackendCompareResult>,
    stale_images: Vec<Arc<RenderImage>>,
}

impl BackendCompareCache {
    /// Returns the cached snapshot when it matches `key`.
    pub(super) fn result_for(&self, key: &BackendCompareKey) -> Option<BackendCompareResult> {
        if self.completed_key.as_ref() == Some(key) {
            self.result.clone()
        } else {
            None
        }
    }

    /// Registers a background capture request for `key`.
    ///
    /// Returns `Some(generation)` only when the caller should spawn a new
    /// background task; returns `None` if `key` is already cached or in flight.
    pub(super) fn request_snapshot(&mut self, key: BackendCompareKey) -> Option<u64> {
        if self.completed_key.as_ref() == Some(&key) || self.pending_key.as_ref() == Some(&key) {
            return None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.pending_key = Some(key);
        Some(self.generation)
    }

    /// Applies a finished background capture if its generation and key still
    /// match the active pending request.
    ///
    /// Returns `true` when the cache updated and the UI should be notified.
    pub(super) fn finish_snapshot(
        &mut self,
        key: BackendCompareKey,
        generation: u64,
        result: BackendCompareResult,
    ) -> bool {
        if self.generation != generation || self.pending_key.as_ref() != Some(&key) {
            return false;
        }
        if let Some(old) = self.result.replace(result) {
            self.stale_images.push(old.cpu);
            if let Some(gpu) = old.gpu {
                self.stale_images.push(gpu);
            }
            if let Some(diff) = old.diff {
                self.stale_images.push(diff);
            }
        }
        self.completed_key = Some(key);
        self.pending_key = None;
        self.completed_generation = generation;
        true
    }

    /// Invalidates any in-flight request when the comparison panel is hidden
    /// so its eventual completion will not trigger an unnecessary redraw.
    pub(super) fn cancel_pending(&mut self) {
        if self.pending_key.take().is_some() {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// Drains previously displayed images that have been replaced and must be
    /// evicted from the window's image atlas via `window.drop_image(...)`.
    pub(super) fn drain_stale_images(&mut self) -> std::vec::Drain<'_, Arc<RenderImage>> {
        self.stale_images.drain(..)
    }

    /// Monotonic generation of the last completed snapshot, used to notify
    /// `LabPreviewArea` when background results arrive.
    pub(super) const fn completed_generation(&self) -> u64 {
        self.completed_generation
    }
}

/// One of the `preset` story choices.
pub(super) fn compare_preset_scene(preset: &str) -> ChartScene {
    match preset {
        "spectrum" => spectrum_preset(),
        "strokes" => strokes_preset(),
        _ => knob_preset(),
    }
}

fn solid(r: u8, g: u8, b: u8) -> Brush {
    Brush::Solid(Color::from_rgb8(r, g, b))
}

fn translucent(r: u8, g: u8, b: u8, a: u8) -> Brush {
    Brush::Solid(Color::from_rgba8(r, g, b, a))
}

/// Knob-like shapes: thick arc, value wedge, thin tick ring, tick strokes.
fn knob_preset() -> ChartScene {
    let mut scene = ChartScene::new();
    let (cx, cy) = (80.0, 62.0);
    scene.stroke_arc(
        cx,
        cy,
        44.0,
        -2.4,
        4.8,
        Stroke::new(9.0),
        solid(150, 150, 160),
    );
    scene.fill_wedge(cx, cy, 33.0, -1.0, 1.6, solid(70, 170, 240));
    scene.stroke_arc(
        cx,
        cy,
        52.0,
        0.0,
        std::f64::consts::TAU,
        Stroke::new(1.5),
        solid(245, 245, 245),
    );
    // Eleven tick strokes along the arc sweep.
    for index in 0..11 {
        let angle = -2.4 + (4.8 + 2.4) * f64::from(index) / 10.0;
        let (inner, outer) = (56.0, 62.0);
        scene.stroke_polyline(
            &[
                (cx + inner * angle.cos(), cy + inner * angle.sin()),
                (cx + outer * angle.cos(), cy + outer * angle.sin()),
            ],
            Stroke::new(2.0),
            solid(200, 200, 210),
        );
    }
    scene
}

/// Spectrum-like shapes: bars, translucent threshold band, thin peak line.
fn spectrum_preset() -> ChartScene {
    let mut scene = ChartScene::new();
    for (index, level) in [18.0, 42.0, 76.0, 34.0, 92.0, 58.0, 24.0, 70.0]
        .into_iter()
        .enumerate()
    {
        let x = 6.0 + index as f64 * 19.0;
        scene.fill_rect(
            Rect::new(x, 112.0 - level, x + 14.0, 112.0),
            solid(40, 190, 120),
        );
    }
    scene.fill_rect(
        Rect::new(0.0, 30.0, f64::from(COMPARE_LOGICAL_W), 33.0),
        translucent(240, 180, 40, 150),
    );
    scene.stroke_polyline(
        &[(2.0, 20.0), (158.0, 20.0)],
        Stroke::new(1.0),
        solid(250, 80, 60),
    );
    scene
}

/// Stroke-heavy shapes: thin diagonals, overlapping translucent rects, ring.
fn strokes_preset() -> ChartScene {
    let mut scene = ChartScene::new();
    scene.stroke_polyline(
        &[(4.0, 116.0), (156.0, 4.0)],
        Stroke::new(1.0),
        solid(250, 80, 60),
    );
    scene.stroke_polyline(
        &[(4.0, 4.0), (156.0, 116.0)],
        Stroke::new(2.5),
        solid(40, 80, 220),
    );
    scene.fill_rect(
        Rect::new(20.0, 30.0, 90.0, 90.0),
        translucent(220, 80, 40, 128),
    );
    scene.fill_rect(
        Rect::new(60.0, 50.0, 130.0, 110.0),
        translucent(40, 120, 220, 128),
    );
    scene.stroke_arc(
        80.0,
        60.0,
        24.0,
        0.0,
        std::f64::consts::TAU,
        Stroke::new(1.0),
        solid(30, 30, 30),
    );
    scene
}

fn swizzle_to_bgra(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}

fn display_image(mut rgba: Vec<u8>, width: u32, height: u32) -> Arc<RenderImage> {
    // GPUI image atlases expect premultiplied BGRA (Metal is BGRA8Unorm);
    // both snapshot paths yield premultiplied RGBA, so swap R<->B.
    swizzle_to_bgra(&mut rgba);
    let image = RgbaImage::from_raw(width, height, rgba).expect("snapshot dims match payload");
    Arc::new(RenderImage::new(vec![Frame::new(image)]))
}

/// Test-only override forcing the missing-GPU path in [`run_backend_compare`]
/// without mutating the process environment (Rust 2024 `std::env::set_var` is
/// `unsafe`, and the workspace unsafe policy forbids `unsafe` outside explicit
/// FFI boundaries). Only exists in test builds.
#[cfg(test)]
static FORCE_NO_GPU_SNAPSHOT: AtomicBool = AtomicBool::new(false);

/// [`snapshot_scene_gpu`], honoring the test-only `FORCE_NO_GPU_SNAPSHOT`
/// override before consulting the process environment.
fn snapshot_for_compare(
    scene: &ChartScene,
    width: u32,
    height: u32,
    scale: f32,
) -> Result<Vec<u8>, SnapshotError> {
    #[cfg(test)]
    if FORCE_NO_GPU_SNAPSHOT.load(Ordering::Relaxed) {
        return Err(SnapshotError::NoAdapter);
    }
    snapshot_scene_gpu(scene, width, height, scale)
}

/// Render `preset` through both rasterizers at `scale` and compare.
/// `gpu_ms` only covers a successful snapshot; failures record `gpu_error`.
pub(super) fn run_backend_compare(preset: &str, scale: f32) -> BackendCompareResult {
    let scene = compare_preset_scene(preset);
    let width = ((COMPARE_LOGICAL_W * scale).ceil() as u32).max(1);
    let height = ((COMPARE_LOGICAL_H * scale).ceil() as u32).max(1);

    let cpu_start = Instant::now();
    let mut rasterizer = CpuRasterizer::new(width as u16, height as u16);
    let cpu_pixels = rasterizer.rasterize(&scene, width as u16, height as u16, scale);
    let cpu_ms = cpu_start.elapsed().as_secs_f64() * 1000.0;

    let gpu_start = Instant::now();
    let gpu_pixels = snapshot_for_compare(&scene, width, height, scale);
    let gpu_ms = gpu_start.elapsed().as_secs_f64() * 1000.0;

    match gpu_pixels {
        Ok(pixels) => {
            let stats = compare_rgba(&cpu_pixels, &pixels, 8);
            let diff = stats
                .and(diff_image_rgba(&cpu_pixels, &pixels, 4.0))
                .map(|rgba| display_image(rgba, width, height));
            let cpu = display_image(cpu_pixels, width, height);
            BackendCompareResult {
                cpu,
                gpu: Some(display_image(pixels, width, height)),
                diff,
                stats,
                gpu_error: None,
                cpu_ms,
                gpu_ms,
            }
        }
        Err(err) => BackendCompareResult {
            cpu: display_image(cpu_pixels, width, height),
            gpu: None,
            diff: None,
            stats: None,
            gpu_error: Some(err.to_string()),
            cpu_ms,
            gpu_ms,
        },
    }
}

#[cfg(test)]
mod backend_compare_tests {
    use super::{
        BackendCompareCache, BackendCompareKey, BackendCompareResult, COMPARE_LOGICAL_H,
        COMPARE_LOGICAL_W, FORCE_NO_GPU_SNAPSHOT, compare_preset_scene, display_image,
        run_backend_compare,
    };
    use d3rs::vello2d::CpuRasterizer;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;

    fn dummy_result(with_gpu: bool) -> BackendCompareResult {
        let cpu = display_image(vec![255, 0, 0, 255], 1, 1);
        let gpu = with_gpu.then(|| display_image(vec![0, 255, 0, 255], 1, 1));
        let diff = with_gpu.then(|| display_image(vec![0, 0, 255, 255], 1, 1));
        BackendCompareResult {
            cpu,
            gpu,
            diff,
            stats: None,
            gpu_error: None,
            cpu_ms: 1.0,
            gpu_ms: 2.0,
        }
    }

    #[test]
    fn presets_build_non_empty_scenes() {
        for preset in ["knob", "spectrum", "strokes", "unknown-falls-back-to-knob"] {
            let scene = compare_preset_scene(preset);
            assert!(!scene.is_empty(), "{preset} must build a scene");
            assert!(!scene.commands().is_empty());
        }
    }

    #[test]
    fn cpu_leg_matches_physical_size() {
        // GPU may be absent; the CPU leg alone must still fill the pixmap.
        let scene = compare_preset_scene("knob");
        let pixels = CpuRasterizer::new(320, 240).rasterize(&scene, 320, 240, 2.0);
        assert_eq!(pixels.len(), 320 * 240 * 4);
        assert!(
            pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 0),
            "knob preset must paint"
        );
    }

    #[test]
    fn compare_runner_survives_missing_gpu() {
        // Simulate the missing-GPU path deterministically instead of relying
        // on CI runner hardware: headless Windows drivers can abort the
        // process inside native graphics init rather than failing gracefully.
        // The override is an atomic flag rather than an environment mutation:
        // Rust 2024 `std::env::set_var` is `unsafe`, and the workspace unsafe
        // policy forbids it outside explicit FFI boundaries. No other test in
        // this binary touches the GPU snapshot path, so no concurrent snapshot
        // call can observe the override.
        FORCE_NO_GPU_SNAPSHOT.store(true, Ordering::Relaxed);
        let result = run_backend_compare("strokes", 1.0);
        FORCE_NO_GPU_SNAPSHOT.store(false, Ordering::Relaxed);
        assert!(result.stats.is_some() || result.gpu_error.is_some());
    }

    #[test]
    fn cache_deduplicates_pending_and_reuses_completed_snapshots() {
        let mut cache = BackendCompareCache::default();
        let key = BackendCompareKey::new(
            "audio-kit.backend-compare",
            "knob",
            0,
            COMPARE_LOGICAL_W,
            COMPARE_LOGICAL_H,
            2.0,
        );
        assert!(cache.result_for(&key).is_none());

        let gen1 = cache
            .request_snapshot(key.clone())
            .expect("first request spawns background capture");
        assert!(
            cache.request_snapshot(key.clone()).is_none(),
            "duplicate request while pending must not respawn"
        );

        let result = dummy_result(true);
        assert!(cache.finish_snapshot(key.clone(), gen1, result));
        assert_eq!(cache.completed_generation(), gen1);
        assert!(cache.result_for(&key).is_some());
        assert!(
            cache.request_snapshot(key).is_none(),
            "completed key must not respawn"
        );
    }

    #[test]
    fn cache_discards_stale_completion_and_queues_replaced_images_for_drop() {
        let mut cache = BackendCompareCache::default();
        let key_knob = BackendCompareKey::new(
            "audio-kit.backend-compare",
            "knob",
            1,
            COMPARE_LOGICAL_W,
            COMPARE_LOGICAL_H,
            2.0,
        );
        let key_spectrum = BackendCompareKey::new(
            "audio-kit.backend-compare",
            "spectrum",
            2,
            COMPARE_LOGICAL_W,
            COMPARE_LOGICAL_H,
            2.0,
        );

        let gen1 = cache.request_snapshot(key_knob.clone()).unwrap();
        let first = dummy_result(true);
        let first_cpu = Arc::clone(&first.cpu);
        assert!(cache.finish_snapshot(key_knob, gen1, first));

        let gen2 = cache.request_snapshot(key_spectrum.clone()).unwrap();
        let key_strokes = BackendCompareKey::new(
            "audio-kit.backend-compare",
            "strokes",
            3,
            COMPARE_LOGICAL_W,
            COMPARE_LOGICAL_H,
            1.0,
        );
        let gen3 = cache.request_snapshot(key_strokes.clone()).unwrap();

        // Out-of-order completion for superseded gen2 is ignored.
        assert!(!cache.finish_snapshot(key_spectrum, gen2, dummy_result(true)));
        assert_eq!(cache.drain_stale_images().count(), 0);

        // Current gen3 completes and queues all three images from `first` as stale.
        assert!(cache.finish_snapshot(key_strokes.clone(), gen3, dummy_result(false)));
        let stale: Vec<_> = cache.drain_stale_images().collect();
        assert_eq!(stale.len(), 3);
        assert!(Arc::ptr_eq(&stale[0], &first_cpu));
        assert!(cache.result_for(&key_strokes).is_some());
    }

    #[test]
    fn cache_cancel_pending_ignores_hidden_panel_completion() {
        let mut cache = BackendCompareCache::default();
        let key = BackendCompareKey::new(
            "audio-kit.backend-compare",
            "knob",
            0,
            COMPARE_LOGICAL_W,
            COMPARE_LOGICAL_H,
            2.0,
        );
        let gen1 = cache.request_snapshot(key.clone()).unwrap();
        cache.cancel_pending();
        assert!(!cache.finish_snapshot(key.clone(), gen1, dummy_result(true)));
        assert!(cache.result_for(&key).is_none());
        // Requesting again after panel becomes visible spawns a fresh generation.
        let gen2 = cache.request_snapshot(key).unwrap();
        assert_ne!(gen1, gen2);
    }
}
