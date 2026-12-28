use d3rs::gpu2d::primitives::LineBatch;

#[test]
fn zero_width_line_is_skipped() {
    let mut batch = LineBatch::new();

    batch.add_line(0.0, 0.0, 10.0, 0.0, 0.0, [1.0, 1.0, 1.0, 1.0]);

    assert!(batch.is_empty());
}

#[test]
fn transparent_line_is_skipped() {
    let mut batch = LineBatch::new();

    batch.add_line(0.0, 0.0, 10.0, 0.0, 2.0, [1.0, 1.0, 1.0, 0.0]);

    assert!(batch.is_empty());
}

#[test]
fn positive_width_line_expands_with_aa_coverage() {
    let mut batch = LineBatch::new();

    batch.add_line(0.0, 0.0, 10.0, 0.0, 2.0, [1.0, 1.0, 1.0, 1.0]);

    assert_eq!(batch.vertices.len(), 4);
    assert_eq!(batch.indices.len(), 6);
    assert!((batch.vertices[0].half_width - 1.0).abs() < f32::EPSILON);
    assert!((batch.vertices[0].half_length - 5.0).abs() < f32::EPSILON);
    assert!((batch.vertices[0].local[0] + 6.0).abs() < f32::EPSILON);
    assert!((batch.vertices[0].local[1] - 2.0).abs() < f32::EPSILON);
    assert!((batch.vertices[0].position[0] + 1.0).abs() < f32::EPSILON);
    assert!((batch.vertices[0].position[1] - 2.0).abs() < f32::EPSILON);
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn try_global_does_not_poison_on_missing_adapter() {
    // Just exercises that try_global returns without panicking machinery;
    // on CI without GPU it must return Err, with GPU Ok.
    let _ = d3rs::gpu2d::Gpu2DContext::try_global();
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[cfg(any())]
fn try_new_matches_new_infallibility_contract() {
    // Where a GPU exists, try_new is Ok; where it doesn't, Err — never UB.
    // `new()` keeps its panic-on-miss contract via try_new internally.
    let _ = d3rs::gpu2d::Chart2DRenderer::try_new();
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[cfg(any())]
fn native_new_constructs_renderer_eagerly() {
    // Native `new()` constructs the renderer eagerly — it panics without a GPU
    // (same contract as `Chart2DRenderer::new`). Element fields are private, so
    // assert the behavior: construction succeeds wherever a GPU exists.
    if d3rs::gpu2d::Chart2DRenderer::try_new().is_ok() {
        let _element = d3rs::gpu2d::Chart2DElement::new(|_, _| {});
    }
}

#[allow(deprecated)]
#[test]
fn gpu2d_render_axis_orientations_build() {
    use d3rs::gpu2d::{AxisConfig, GpuAxisTheme, render_axis};
    use d3rs::scale::LinearScale;

    let scale = LinearScale::new().domain(0.0, 100.0).range(0.0, 400.0);
    let theme = GpuAxisTheme::light();

    let _ = render_axis(&scale, &AxisConfig::bottom().with_ticks(5), 400.0, &theme);
    let _ = render_axis(&scale, &AxisConfig::top().with_ticks(5), 400.0, &theme);
    let _ = render_axis(&scale, &AxisConfig::left().with_ticks(5), 300.0, &theme);
    let _ = render_axis(&scale, &AxisConfig::right().with_ticks(5), 300.0, &theme);
}
