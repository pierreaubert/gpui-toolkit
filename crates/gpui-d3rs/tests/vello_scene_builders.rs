use d3rs::contour::{Contour, ContourRing};
use d3rs::scale::LinearScale;
use d3rs::shape::{
    BarConfig, BarDatum, ContourConfig, HeatmapData, LineConfig, LinePoint, bar_chart_scene,
    contour_chart_scene, heatmap_chart_scene, line_chart_scene, line_scene_geometry,
};
use d3rs::vello2d::{ChartCmd, CpuRasterizer};

#[test]
fn line_and_bar_scene_builders_have_deterministic_cpu_output() {
    let x_scale = LinearScale::new().domain(0.0, 2.0).range(0.0, 80.0);
    let y_scale = LinearScale::new().domain(0.0, 10.0).range(40.0, 0.0);

    let line_config = LineConfig::new().show_points(true).point_radius(3.0);
    let geometry = line_scene_geometry(
        &x_scale,
        &y_scale,
        &[LinePoint::new(0.0, 2.0), LinePoint::new(2.0, 8.0)],
        &line_config,
    );
    let line = line_chart_scene(&geometry, &line_config, 80.0, 40.0);
    assert_eq!(line.len(), 2, "stroke plus batched point fill");

    let bars = bar_chart_scene(
        &x_scale,
        &y_scale,
        &[BarDatum::new("one", 3.0), BarDatum::new("two", 7.0)],
        &BarConfig::new().border_radius(3.0),
        80.0,
        40.0,
    );
    assert_eq!(bars.len(), 2, "one rounded fill command per bar");

    let mut rasterizer = CpuRasterizer::new(80, 40);
    let pixels = rasterizer.rasterize(&line, 80, 40, 1.0);
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
}

#[test]
fn contour_scene_matches_legacy_jump_and_fill_rules() {
    let x_scale = LinearScale::new().domain(0.0, 1.0).range(0.0, 100.0);
    let y_scale = LinearScale::new().domain(0.0, 1.0).range(100.0, 0.0);
    let contour = Contour {
        value: 0.5,
        coordinates: vec![ContourRing::new(vec![
            d3rs::shape::Point::new(0.0, 0.5),
            d3rs::shape::Point::new(0.05, 0.5),
            d3rs::shape::Point::new(0.10, 0.5),
            d3rs::shape::Point::new(0.95, 0.5),
            d3rs::shape::Point::new(1.0, 0.5),
            d3rs::shape::Point::new(0.0, 0.5),
        ])],
    };
    let config = ContourConfig::new()
        .fill(true)
        .smooth_strokes(true)
        .smoothing_iterations(1)
        .smoothing_max_deviation_px(100.0);

    let scene = contour_chart_scene(&[contour], &x_scale, &y_scale, &config, 100.0, 100.0);
    assert_eq!(scene.len(), 1, "jumped closed ring must not be filled");
    assert!(matches!(scene.commands()[0], ChartCmd::Stroke { .. }));
}

#[test]
fn heatmap_scene_ignores_nan_cells_and_rasterizes_valid_cells() {
    let x_scale = LinearScale::new().domain(0.0, 2.0).range(0.0, 32.0);
    let y_scale = LinearScale::new().domain(0.0, 2.0).range(0.0, 32.0);
    let data = HeatmapData::new(
        vec![0.0, 1.0],
        vec![0.0, 1.0],
        vec![0.0, f64::NAN, 1.0, 0.5],
    );

    // Uniform color batches all 3 valid cells into 1 fill command while skipping NaN.
    let uniform_scene =
        heatmap_chart_scene(&data, &x_scale, &y_scale, &ContourConfig::new(), 32.0, 32.0);
    assert_eq!(uniform_scene.len(), 1);
    let mut rasterizer = CpuRasterizer::new(32, 32);
    let pixels = rasterizer.rasterize(&uniform_scene, 32, 32, 1.0);
    // Cell (0, 0) center at (8, 8) is covered; NaN cell (1, 0) center at (24, 8) is transparent.
    let valid_alpha = pixels[(8 * 32 + 8) * 4 + 3];
    let nan_alpha = pixels[(8 * 32 + 24) * 4 + 3];
    assert!(valid_alpha != 0, "valid cell should be rasterized");
    assert_eq!(nan_alpha, 0, "NaN cell must not be painted");

    // Distinct colors via color_scale produce one batched command per unique color (3 valid cells).
    let scaled_config = ContourConfig::new().color_scale(|t| {
        let r = (t.clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = ((1.0 - t).clamp(0.0, 1.0) * 255.0).round() as u8;
        d3rs::color::D3Color::rgb(r, g, 128)
    });
    let scaled_scene = heatmap_chart_scene(&data, &x_scale, &y_scale, &scaled_config, 32.0, 32.0);
    assert_eq!(scaled_scene.len(), 3);
}

#[test]
fn heatmap_scene_batches_large_grid_by_quantized_color() {
    let n = 100usize;
    let xs: Vec<f64> = (0..n).map(|i| i as f64).collect();
    let ys: Vec<f64> = (0..n).map(|i| i as f64).collect();
    let mut values = Vec::with_capacity(n * n);
    for r in 0..n {
        for c in 0..n {
            values.push((r + c) as f64 / (2 * n) as f64);
        }
    }
    let data = HeatmapData::new(xs, ys, values);
    let x_scale = LinearScale::new().domain(0.0, n as f64).range(0.0, 200.0);
    let y_scale = LinearScale::new().domain(0.0, n as f64).range(200.0, 0.0);
    let config = ContourConfig::new().fill_opacity(1.0).color_scale(|t| {
        let v = (t.clamp(0.0, 1.0) * 255.0).round() as u8;
        d3rs::color::D3Color::rgb(v, v, v)
    });

    let scene = heatmap_chart_scene(&data, &x_scale, &y_scale, &config, 200.0, 200.0);
    // 10,000 cells across grayscale ramp quantize into at most 256 commands.
    assert!(!scene.is_empty());
    assert!(
        scene.len() <= 256,
        "10,000-cell grayscale heatmap should batch to <= 256 commands, got {}",
        scene.len()
    );
}

#[cfg(feature = "gpu-2d")]
#[test]
fn lod_scatter_batches_direct_drilldown_and_density_scenes() {
    use d3rs::gpu2d::{LodScatter, LodScatterConfig};
    use d3rs::lod::LodBounds;

    let points: Vec<(f64, f64)> = (0..2_000_i32)
        .map(|i| {
            let t = f64::from(i) / 2_000.0;
            (t, (t * 7.0).sin() * 0.4 + 0.5)
        })
        .collect();
    let scatter = LodScatter::from_normalized(points, 64);

    // Direct mode: 2,000 points -> 1 batched BezPath fill command.
    let direct_cfg = LodScatterConfig::new();
    let direct_scene = scatter.build_scene_for_testing(&direct_cfg, 200.0, 200.0);
    assert_eq!(direct_scene.len(), 1);

    // Drill-down mode: tight viewport out-resolves finest pyramid cell -> 1 batched BezPath.
    let drilldown_cfg = LodScatterConfig::new()
        .direct_point_budget(10)
        .viewport(LodBounds::new(0.25, 0.251, 0.0, 1.0).expect("valid viewport"));
    let drilldown_scene = scatter.build_scene_for_testing(&drilldown_cfg, 200.0, 200.0);
    assert_eq!(drilldown_scene.len(), 1);

    // Density mode: 10,000 points on a 64x64 grid -> <= 255 quantized alpha fill commands.
    let mut dense_pts = Vec::with_capacity(10_000);
    for yi in 0..100_i32 {
        for xi in 0..100_i32 {
            dense_pts.push(((f64::from(xi) + 0.5) / 100.0, (f64::from(yi) + 0.5) / 100.0));
        }
    }
    let dense_scatter = LodScatter::from_normalized(dense_pts, 64);
    let density_cfg = LodScatterConfig::new().direct_point_budget(10);
    let density_scene = dense_scatter.build_scene_for_testing(&density_cfg, 64.0, 64.0);
    assert!(!density_scene.is_empty());
    assert!(
        density_scene.len() <= 255,
        "density grid should batch to <= 255 quantized alpha paths, got {}",
        density_scene.len()
    );
    let mut rasterizer = CpuRasterizer::new(64, 64);
    assert!(
        rasterizer
            .rasterize(&density_scene, 64, 64, 1.0)
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] != 0)
    );

    // Cache key is stable for identical inputs and sensitive to data/viewport changes.
    let s1 = LodScatter::from_normalized(vec![(0.1, 0.2), (0.8, 0.9)], 64);
    let s2 = LodScatter::from_normalized(vec![(0.1, 0.2), (0.8, 0.9)], 64);
    let s3 = LodScatter::from_normalized(vec![(0.1, 0.2), (0.7, 0.9)], 64);
    assert_eq!(
        s1.scene_cache_key_for_testing(&direct_cfg),
        s2.scene_cache_key_for_testing(&direct_cfg)
    );
    assert_ne!(
        s1.scene_cache_key_for_testing(&direct_cfg),
        s3.scene_cache_key_for_testing(&direct_cfg)
    );
    assert_ne!(
        s1.scene_cache_key_for_testing(&direct_cfg),
        s1.scene_cache_key_for_testing(&drilldown_cfg)
    );
}
