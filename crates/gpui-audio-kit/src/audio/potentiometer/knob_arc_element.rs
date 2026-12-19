use d3rs::render2d::{Renderer2D, VelloBackend};
use gpui::prelude::*;
use gpui::*;

#[cfg(feature = "vello")]
mod vello_cache {
    use super::KnobArcElement;
    use d3rs::vello2d::ChartScene;
    use d3rs::vello2d::kurbo::{BezPath, PathEl};
    use d3rs::vello2d::peniko::{Brush, Color, Gradient};
    use gpui::Rgba;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::Arc;

    pub(super) const KNOB_ARC_SCENE_CACHE_CAPACITY: usize = 128;

    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub(super) struct KnobArcSceneCacheKey {
        center_x_q: i32,
        center_y_q: i32,
        knob_size_q: i32,
        normalized_q: i32,
        arc_color: [u32; 4],
        arc_width_q: i32,
        track_arc_width_q: i32,
        arc_glow_q: i32,
        arc_start_bits: u32,
        arc_end_bits: u32,
        arc_segments: u32,
    }

    fn quantize_f32(value: f32, scale: f32) -> i32 {
        if value.is_nan() {
            return i32::MIN;
        }
        if value.is_infinite() {
            return if value.is_sign_positive() {
                i32::MAX
            } else {
                i32::MIN + 1
            };
        }
        (value * scale).round() as i32
    }

    fn canonical_f32_bits(value: f32) -> u32 {
        if value.is_nan() {
            f32::NAN.to_bits()
        } else if value == 0.0 {
            0.0_f32.to_bits()
        } else {
            value.to_bits()
        }
    }

    fn rgba_bits(color: Rgba) -> [u32; 4] {
        [
            canonical_f32_bits(color.r),
            canonical_f32_bits(color.g),
            canonical_f32_bits(color.b),
            canonical_f32_bits(color.a),
        ]
    }

    impl KnobArcSceneCacheKey {
        pub(super) fn from_element(element: &KnobArcElement) -> Self {
            let center_x = element.knob_offset_x + element.knob_size / 2.0;
            let center_y = element.knob_offset_y + element.knob_size / 2.0;
            Self {
                center_x_q: quantize_f32(center_x, 16.0),
                center_y_q: quantize_f32(center_y, 16.0),
                knob_size_q: quantize_f32(element.knob_size, 16.0),
                normalized_q: quantize_f32(element.normalized, 2048.0),
                arc_color: rgba_bits(element.arc_color),
                arc_width_q: quantize_f32(element.arc_width, 16.0),
                track_arc_width_q: quantize_f32(element.track_arc_width, 16.0),
                arc_glow_q: quantize_f32(element.arc_glow, 256.0),
                arc_start_bits: canonical_f32_bits(element.arc_start_rad),
                arc_end_bits: canonical_f32_bits(element.arc_end_rad),
                arc_segments: element.arc_segments,
            }
        }
    }

    thread_local! {
        pub(super) static KNOB_ARC_SCENE_CACHE: RefCell<HashMap<KnobArcSceneCacheKey, Arc<ChartScene>>> =
            RefCell::new(HashMap::new());
    }

    pub(super) fn cached_knob_arc_scene(element: &KnobArcElement) -> Arc<ChartScene> {
        let key = KnobArcSceneCacheKey::from_element(element);
        KNOB_ARC_SCENE_CACHE.with(|cache| {
            if let Some(scene) = cache.borrow().get(&key) {
                return Arc::clone(scene);
            }
            let scene = Arc::new(build_knob_arc_scene(element));
            let mut cache = cache.borrow_mut();
            if cache.len() >= KNOB_ARC_SCENE_CACHE_CAPACITY
                && let Some(evicted_key) = cache.keys().next().copied()
            {
                cache.remove(&evicted_key);
            }
            cache.insert(key, Arc::clone(&scene));
            scene
        })
    }

    fn build_knob_arc_scene(element: &KnobArcElement) -> ChartScene {
        let center_x = element.knob_offset_x + element.knob_size / 2.0;
        let center_y = element.knob_offset_y + element.knob_size / 2.0;
        let start_rad = element.arc_start_rad;
        let end_rad = element.arc_end_rad;
        let value_rad = start_rad + (end_rad - start_rad) * element.normalized;
        let segments = element.arc_segments;
        let total_span = end_rad - start_rad;

        let mut scene = ChartScene::new();
        let mut sector = |from: f32, to: f32, outer: f32, inner: f32, brush: Brush| {
            let span = to - from;
            if span <= 0.01 || outer <= inner {
                return;
            }
            let count = ((segments as f32 * span.abs() / total_span.abs().max(0.0001))
                .ceil()
                .max(4.0)) as usize;
            let mut path = BezPath::from_vec(Vec::with_capacity(count * 2 + 3));
            for i in 0..=count {
                let t = i as f32 / count as f32;
                let angle = from + span * t;
                let point = (
                    center_x + outer * angle.cos(),
                    center_y + outer * angle.sin(),
                );
                path.push(if i == 0 {
                    PathEl::MoveTo(point.into())
                } else {
                    PathEl::LineTo(point.into())
                });
            }
            for i in (0..=count).rev() {
                let t = i as f32 / count as f32;
                let angle = from + span * t;
                path.push(PathEl::LineTo(
                    (
                        center_x + inner * angle.cos(),
                        center_y + inner * angle.sin(),
                    )
                        .into(),
                ));
            }
            path.push(PathEl::ClosePath);
            scene.fill_path(path, brush);
        };
        if element.arc_glow > 0.0 && element.normalized > 0.005 {
            let base = element.arc_glow.clamp(0.0, 1.0) * 0.45 * element.arc_color.a;
            let outer = element.knob_size / 2.0 + 1.0;
            let halo_outer = outer + 4.5;
            let halo_inner = (outer - element.arc_width - 4.5).max(element.knob_size / 2.0);
            let stop = |radius: f32, alpha: f32| {
                (
                    (radius / halo_outer).clamp(0.0, 1.0),
                    Color::new([
                        element.arc_color.r,
                        element.arc_color.g,
                        element.arc_color.b,
                        alpha,
                    ]),
                )
            };
            // One radial gradient has the same soft falloff as the old
            // three nested sectors, while issuing one fill command.
            sector(
                start_rad,
                value_rad,
                halo_outer,
                halo_inner,
                Brush::Gradient(
                    Gradient::new_radial((f64::from(center_x), f64::from(center_y)), halo_outer)
                        .with_stops([
                            stop(halo_inner, 0.0),
                            stop(outer, base * 0.55),
                            stop(halo_outer, 0.0),
                        ]),
                ),
            );
        }
        let outer = element.knob_size / 2.0 + 1.0;
        if element.normalized > 0.005 {
            sector(
                start_rad,
                value_rad,
                outer,
                outer - element.arc_width,
                Brush::Solid(Color::new([
                    element.arc_color.r,
                    element.arc_color.g,
                    element.arc_color.b,
                    element.arc_color.a,
                ])),
            );
        }
        if element.track_arc_width > 0.0 {
            sector(
                value_rad,
                end_rad,
                outer,
                outer - element.track_arc_width,
                Brush::Solid(Color::new([
                    element.arc_color.r,
                    element.arc_color.g,
                    element.arc_color.b,
                    element.arc_color.a * 0.12,
                ])),
            );
        }
        scene
    }
}

/// Custom element that paints an arc indicating the current knob value.
///
/// The arc sweeps from the start angle (7:30 position) clockwise to the
/// current value angle. It is rendered as a filled annular sector using
/// `PathBuilder`, sitting just outside the knob circle.
pub(super) struct KnobArcElement {
    pub(super) id: ElementId,
    /// Width of the container (matches `knob_container`)
    pub(super) container_width: f32,
    /// Height of the container (matches `knob_container`)
    pub(super) container_height: f32,
    /// Horizontal offset of the knob within the container
    pub(super) knob_offset_x: f32,
    /// Vertical offset of the knob within the container
    pub(super) knob_offset_y: f32,
    /// Knob diameter
    pub(super) knob_size: f32,
    /// Normalized value [0, 1]
    pub(super) normalized: f32,
    /// Arc color (typically the plugin accent color)
    pub(super) arc_color: Rgba,
    /// Arc thickness in pixels (filled / value portion)
    pub(super) arc_width: f32,
    /// Track (unfilled) arc thickness in pixels. `0.0` hides the track.
    pub(super) track_arc_width: f32,
    /// Glow intensity [0.0, 1.0]. 0.0 disables the outer halo.
    pub(super) arc_glow: f32,
    /// Arc start angle in radians (from design tokens)
    pub(super) arc_start_rad: f32,
    /// Arc end angle in radians (from design tokens)
    pub(super) arc_end_rad: f32,
    /// Number of segments for arc smoothness (from design tokens)
    pub(super) arc_segments: u32,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    pub(super) renderer_2d: Renderer2D,
    #[cfg_attr(not(feature = "vello"), allow(dead_code))]
    pub(super) vello_backend: VelloBackend,
    #[cfg(feature = "vello")]
    pub(super) painter: d3rs::vello2d::VelloScenePainter,
}

impl IntoElement for KnobArcElement {
    type Element = Self;
    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for KnobArcElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let layout_id = window.request_layout(
            Style {
                size: Size {
                    width: px(self.container_width).into(),
                    height: px(self.container_height).into(),
                },
                ..Default::default()
            },
            [],
            cx,
        );
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        #[cfg(not(feature = "vello"))]
        let _ = id;

        #[cfg(feature = "vello")]
        if self.renderer_2d == Renderer2D::Vello {
            let scene = vello_cache::cached_knob_arc_scene(self);
            self.painter.set_backend(self.vello_backend);
            self.painter
                .paint_retained(id, scene.as_ref(), bounds, window);
            return;
        }

        let origin_x = bounds.origin.x;
        let origin_y = bounds.origin.y;

        let center_x = self.knob_offset_x + self.knob_size / 2.0;
        let center_y = self.knob_offset_y + self.knob_size / 2.0;

        let start_rad = self.arc_start_rad;
        let end_rad = self.arc_end_rad;
        let value_rad = start_rad + (end_rad - start_rad) * self.normalized;
        let segments = self.arc_segments;
        let total_span = end_rad - start_rad;

        // Helper that builds a filled annular sector path between two angles.
        let build_sector = |from_rad: f32,
                            to_rad: f32,
                            outer_r: f32,
                            inner_r: f32|
         -> Option<gpui::Path<Pixels>> {
            let span = to_rad - from_rad;
            if span <= 0.01 || outer_r <= inner_r {
                return None;
            }
            let actual_segments = ((segments as f32 * (span / total_span.max(0.0001)))
                .ceil()
                .max(4.0)) as usize;

            let mut builder = PathBuilder::fill();
            let start_x = center_x + outer_r * from_rad.cos();
            let start_y = center_y + outer_r * from_rad.sin();
            builder.move_to(point(origin_x + px(start_x), origin_y + px(start_y)));

            for i in 1..=actual_segments {
                let t = i as f32 / actual_segments as f32;
                let angle = from_rad + span * t;
                let x = center_x + outer_r * angle.cos();
                let y = center_y + outer_r * angle.sin();
                builder.line_to(point(origin_x + px(x), origin_y + px(y)));
            }
            for i in 0..=actual_segments {
                let t = 1.0 - (i as f32 / actual_segments as f32);
                let angle = from_rad + span * t;
                let x = center_x + inner_r * angle.cos();
                let y = center_y + inner_r * angle.sin();
                builder.line_to(point(origin_x + px(x), origin_y + px(y)));
            }

            builder.build().ok()
        };

        // Geometry: arc sits just outside the knob border.
        let outer_radius = self.knob_size / 2.0 + 1.0;
        let value_inner_radius = outer_radius - self.arc_width;

        // Glow halo behind the value arc — three concentric copies with falling
        // alpha to fake a soft outer bloom. Skipped at zero glow or zero value.
        if self.arc_glow > 0.0 && self.normalized > 0.005 {
            let glow_alpha_base = (self.arc_glow.clamp(0.0, 1.0) * 0.45) * self.arc_color.a;
            for (i, mult) in [(1.0_f32, 0.55_f32), (2.5, 0.30), (4.5, 0.15)] {
                let halo_color = Rgba {
                    r: self.arc_color.r,
                    g: self.arc_color.g,
                    b: self.arc_color.b,
                    a: (glow_alpha_base * mult).clamp(0.0, 1.0),
                };
                let halo_outer = outer_radius + i;
                let halo_inner = (value_inner_radius - i).max(self.knob_size / 2.0);
                if let Some(path) = build_sector(start_rad, value_rad, halo_outer, halo_inner) {
                    window.paint_path(path, halo_color);
                }
            }
        }

        // Value arc (filled portion).
        if self.normalized > 0.005
            && let Some(path) = build_sector(start_rad, value_rad, outer_radius, value_inner_radius)
        {
            window.paint_path(path, self.arc_color);
        }

        // Track (unfilled portion). Hidden when the configured track width is 0.
        if self.track_arc_width > 0.0 {
            let track_outer = outer_radius;
            let track_inner = outer_radius - self.track_arc_width;
            let track_color = Rgba {
                r: self.arc_color.r,
                g: self.arc_color.g,
                b: self.arc_color.b,
                a: 0.12,
            };
            if let Some(path) = build_sector(value_rad, end_rad, track_outer, track_inner) {
                window.paint_path(path, track_color);
            }
        }
    }
}

#[cfg(all(test, feature = "vello"))]
mod tests {
    use super::KnobArcElement;
    use super::vello_cache::{
        KNOB_ARC_SCENE_CACHE, KNOB_ARC_SCENE_CACHE_CAPACITY, cached_knob_arc_scene,
    };
    use d3rs::render2d::{Renderer2D, VelloBackend};
    use gpui::{ElementId, rgba};
    use std::sync::Arc;

    fn sample_arc(normalized: f32) -> KnobArcElement {
        KnobArcElement {
            id: ElementId::from("test-knob-arc"),
            container_width: 80.0,
            container_height: 80.0,
            knob_offset_x: 10.0,
            knob_offset_y: 10.0,
            knob_size: 60.0,
            normalized,
            arc_color: rgba(0x38bdf8ff),
            arc_width: 3.0,
            track_arc_width: 2.0,
            arc_glow: 0.4,
            arc_start_rad: 135.0_f32.to_radians(),
            arc_end_rad: 405.0_f32.to_radians(),
            arc_segments: 48,
            renderer_2d: Renderer2D::Vello,
            vello_backend: VelloBackend::default(),
            painter: d3rs::vello2d::VelloScenePainter::new(),
        }
    }

    #[test]
    fn static_knob_arc_reuses_cached_scene_and_revision() {
        let a = cached_knob_arc_scene(&sample_arc(0.5));
        let b = cached_knob_arc_scene(&sample_arc(0.5));
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(a.revision(), b.revision());
        assert!(!a.is_empty());

        let c = cached_knob_arc_scene(&sample_arc(0.75));
        assert!(!Arc::ptr_eq(&a, &c));
        assert_ne!(a.revision(), c.revision());
    }

    #[test]
    fn knob_arc_scene_cache_is_bounded() {
        for step in 0..=(KNOB_ARC_SCENE_CACHE_CAPACITY + 8) {
            let normalized = step as f32 / (KNOB_ARC_SCENE_CACHE_CAPACITY as f32 + 16.0);
            let _ = cached_knob_arc_scene(&sample_arc(normalized));
        }
        KNOB_ARC_SCENE_CACHE.with(|cache| {
            assert!(cache.borrow().len() <= KNOB_ARC_SCENE_CACHE_CAPACITY);
        });
    }
}
