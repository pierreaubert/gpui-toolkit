//! Comprehensive regression, algorithmic, scale, feature, and GPUI interaction tests
//! for `gpui-px` core fixes (`carbon-20261205.md` §1, §2, and §3 Part A).

use d3rs::render2d::{Renderer2D, VelloBackend};
use d3rs::shape::{LinePoint, ScatterPoint};
use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, Render, VisualTestContext, Window, div, point, px,
};
use gpui_px::interaction::{
    ChartInteraction, InteractionMode, InteractiveChartConfig, InteractiveChartState, interactive,
    nearest_point_index, nearest_point_index_monotonic, nearest_point_index_scaled,
};
use gpui_px::{
    AreaMode, BarMode, BarOrientation, BoxPlotOrientation, ChartAnnotation, ColorRange, ColorScale,
    Colorbar, ColorbarOrientation, LegendPosition, ScaleType, StaticSvgOptions, SymbolType,
    TilingMethod, TreemapNode, area, bar, boxplot, contour, decimate_line_points_in_viewport,
    decimate_scatter_points, decimate_scatter_points_in_viewport, grid_bin_2d_indices, heatmap,
    isoline, line, pie, scatter, surface3d, treemap,
};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

// ============================================================================
// 1. Treemap: [0, 1] Rgba colors, Bruls–Huizing–van Wijk squarify, Vello clicks
// ============================================================================

#[test]
fn treemap_tile_fills_preserve_unit_rgb_channels_without_255_double_division() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("Alpha", 45.0))
        .add_child(TreemapNode::new("Beta", 35.0))
        .add_child(TreemapNode::new("Gamma", 20.0));

    let fills = treemap(&root)
        .padding(0.0)
        .tile_fills(400.0, 300.0)
        .expect("tile_fills should succeed");
    assert_eq!(fills.len(), 3);

    for (rect, fill) in &fills {
        assert!(
            fill.r <= 1.0 && fill.g <= 1.0 && fill.b <= 1.0 && fill.a <= 1.0,
            "tile {} channel exceeded 1.0: {fill:?}",
            rect.name
        );
        // Tableau10 colors have bright channels > 0.15; double-division by 255 yielded < 0.004!
        let max_channel = fill.r.max(fill.g).max(fill.b);
        assert!(
            max_channel > 0.2,
            "tile {} looks near-black ({fill:?}) — RGB double-division regression",
            rect.name
        );
    }
}

#[test]
fn treemap_squarify_matches_bruls_huizing_van_wijk_low_aspect_ratios() {
    // Classic Bruls–Huizing–van Wijk (2000) paper benchmark: [6, 6, 4, 3, 2, 2, 1] in 600x400.
    let weights = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
    let mut root = TreemapNode::new("Root", 0.0);
    for (i, w) in weights.iter().enumerate() {
        root = root.add_child(TreemapNode::new(format!("N{i}"), *w));
    }

    let rects = treemap(&root)
        .tiling_method(TilingMethod::Squarify)
        .padding(0.0)
        .layout(600.0, 400.0)
        .expect("squarify layout should succeed");
    assert_eq!(rects.len(), weights.len());

    let total_area: f64 = rects.iter().map(|r| (r.x1 - r.x0) * (r.y1 - r.y0)).sum();
    assert!((total_area - 240_000.0).abs() < 1e-6);

    let max_aspect = rects
        .iter()
        .map(|r| {
            let w = r.x1 - r.x0;
            let h = r.y1 - r.y0;
            (w / h).max(h / w)
        })
        .fold(0.0_f64, f64::max);

    // Exact analytical Bruls–Huizing–van Wijk (2000, Fig. 4g) worst aspect ratio on
    // [6, 6, 4, 3, 2, 2, 1] in 6x4 is (5/3) / (3/5) = 25/9 ≈ 2.7778
    // (whereas the prior dimensional-mismatch bug put all 7 items in one row with aspect 36.0!).
    assert!(
        (max_aspect - 25.0 / 9.0).abs() < 1e-6,
        "expected exact Bruls–Huizing–van Wijk worst aspect 25/9 (2.7778), got {max_aspect:.6}"
    );
}

struct TreemapClickView {
    root: TreemapNode,
    clicked: Rc<RefCell<Vec<(String, f64)>>>,
}

impl Render for TreemapClickView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let clicked = Rc::clone(&self.clicked);
        div().size(px(400.0)).child(
            treemap(&self.root)
                .size(400.0, 400.0)
                .padding(0.0)
                .renderer_2d(Renderer2D::Vello)
                .vello_backend(VelloBackend::Cpu)
                .on_click(move |name, val| {
                    clicked.borrow_mut().push((name.to_string(), val));
                })
                .build()
                .expect("treemap Vello build should succeed"),
        )
    }
}

#[gpui::test]
fn treemap_vello_render_path_invokes_on_click_callback(cx: &mut gpui::TestAppContext) {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("West", 60.0))
        .add_child(TreemapNode::new("East", 40.0));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let clicked_read = Rc::clone(&clicked);

    let window = cx.add_window(move |_window, _cx| TreemapClickView { root, clicked });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _app| {
        window.refresh();
    });
    vcx.run_until_parked();

    // Click inside the first tile ("West", occupying the left 60% of the 400x400 treemap).
    vcx.simulate_click(point(px(80.0), px(180.0)), Modifiers::none());
    vcx.run_until_parked();

    let events = clicked_read.borrow();
    assert_eq!(
        events.len(),
        1,
        "expected click on Vello treemap tile to fire"
    );
    assert_eq!(events[0], ("West".to_string(), 60.0));
}

struct TitledTreemapClickView {
    root: TreemapNode,
    clicked: Rc<RefCell<Vec<(String, f64)>>>,
}

impl Render for TitledTreemapClickView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let clicked = Rc::clone(&self.clicked);
        div().size(px(400.0)).child(
            treemap(&self.root)
                .title("Regional Split")
                .size(400.0, 400.0)
                .padding(0.0)
                .renderer_2d(Renderer2D::Vello)
                .vello_backend(VelloBackend::Cpu)
                .on_click(move |name, val| {
                    clicked.borrow_mut().push((name.to_string(), val));
                })
                .build()
                .expect("titled treemap build should succeed"),
        )
    }
}

#[gpui::test]
fn treemap_single_overlay_hit_testing_handles_title_offset_and_multiple_tiles(
    cx: &mut gpui::TestAppContext,
) {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("West", 60.0))
        .add_child(TreemapNode::new("East", 40.0));
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let clicked_read = Rc::clone(&clicked);

    let window = cx.add_window(move |_window, _cx| TitledTreemapClickView { root, clicked });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _app| {
        window.refresh();
    });
    vcx.run_until_parked();

    // Click in title area (y = 10) should NOT hit a tile.
    vcx.simulate_click(point(px(80.0), px(10.0)), Modifiers::none());
    // Click inside West (left 60%) and East (right 40%) below the title.
    vcx.simulate_click(point(px(80.0), px(200.0)), Modifiers::none());
    vcx.simulate_click(point(px(320.0), px(200.0)), Modifiers::none());
    vcx.run_until_parked();

    let events = clicked_read.borrow();
    assert_eq!(
        *events,
        vec![("West".to_string(), 60.0), ("East".to_string(), 40.0)]
    );
}

// ============================================================================
// 2. Decimation: 2D scatter spatial preservation & viewport line decimation
// ============================================================================

#[test]
fn scatter_decimation_preserves_interior_2d_clusters_and_filters_viewport() {
    // 20,000 points (> DECIMATION_THRESHOLD = 10,000):
    // Every 25-point index block has 2 extreme Y outliers (-500, +500) that previously
    // tricked 1D `min_max_indices(&y)` into deleting 100% of interior 2D clusters!
    let cluster_centers = [(20.0, 20.0), (20.0, 80.0), (80.0, 20.0), (80.0, 80.0)];
    let mut x = Vec::with_capacity(20_000);
    let mut y = Vec::with_capacity(20_000);
    let mut pts = Vec::with_capacity(20_000);

    for i in 0..20_000 {
        let (px, py) = match i % 25 {
            0 => (0.0, -500.0),
            1 => (100.0, 500.0),
            k => {
                let (cx, cy) = cluster_centers[k % 4];
                let jitter_x = ((i * 7) % 19) as f64 * 0.25 - 2.25;
                let jitter_y = ((i * 13) % 19) as f64 * 0.25 - 2.25;
                (cx + jitter_x, cy + jitter_y)
            }
        };
        x.push(px);
        y.push(py);
        pts.push(ScatterPoint::new(px, py));
    }

    let shared_pts: Arc<[ScatterPoint]> = Arc::from(pts);
    let kept_indices = grid_bin_2d_indices(&x, &y, None, None, 400);
    assert!(!kept_indices.is_empty() && kept_indices.len() <= 400);

    let kept = decimate_scatter_points(&shared_pts);
    assert!(!kept.is_empty() && kept.len() <= gpui_px::DECIMATION_BUDGET);

    for &(cx, cy) in &cluster_centers {
        let cluster_hits = kept
            .iter()
            .filter(|p| (p.x - cx).abs() <= 5.0 && (p.y - cy).abs() <= 5.0)
            .count();
        assert!(
            cluster_hits > 0,
            "2D cluster at ({cx}, {cy}) was wiped out by scatter decimation"
        );
    }

    // Viewport-filtered scatter decimation retains only the visible [15..25] x [15..25] cluster.
    let viewport_pts =
        decimate_scatter_points_in_viewport(&shared_pts, Some([15.0, 25.0]), Some([15.0, 25.0]), 64);
    assert!(!viewport_pts.is_empty() && viewport_pts.len() <= 64);
    assert!(
        viewport_pts
            .iter()
            .all(|p| (15.0..=25.0).contains(&p.x) && (15.0..=25.0).contains(&p.y))
    );
}

#[test]
fn line_decimation_slices_visible_viewport_with_boundary_neighbors() {
    let raw: Arc<[LinePoint]> = (0..50_000_usize)
        .map(|i| LinePoint::new(i as f64, (i as f64 * 0.05).sin()))
        .collect();

    // Small unclipped input returns exact same Arc without cloning.
    let small: Arc<[LinePoint]> = (0..100_usize)
        .map(|i| LinePoint::new(i as f64, i as f64))
        .collect();
    let untouched = decimate_line_points_in_viewport(&small, None, 4_000);
    assert!(Arc::ptr_eq(&small, &untouched));

    // Zoomed viewport [10_000.0, 10_050.0] keeps 1 neighbor outside each edge (9_999 and 10_051).
    let zoomed = decimate_line_points_in_viewport(&raw, Some([10_000.0, 10_050.0]), 4_000);
    assert_eq!(zoomed.len(), 53);
    assert_eq!(zoomed.first().unwrap().x, 9_999.0);
    assert_eq!(zoomed.last().unwrap().x, 10_051.0);
}

// ============================================================================
// 3. Expanded ScaleType & ColorScale variants
// ============================================================================

#[test]
fn expanded_scale_types_roundtrip_format_and_render() {
    let scales = [
        (ScaleType::Linear, -25.0, false),
        (ScaleType::Log, 125.0, true),
        (ScaleType::LogBase(2.0), 64.0, true),
        (ScaleType::Symlog { constant: 10.0 }, -150.0, false),
        (ScaleType::Pow { exponent: 2.5 }, 16.0, false),
        (ScaleType::Sqrt, 81.0, false),
        (ScaleType::Time, 1_700_000_000.0, false),
    ];

    for (scale, sample, req_pos) in scales {
        assert_eq!(scale.requires_positive(), req_pos);
        let t = scale.transform(sample);
        let back = scale.invert(t);
        assert!(
            (back - sample).abs() < 1e-6,
            "round-trip failed for {scale:?}: {sample} -> {t} -> {back}"
        );
    }

    // Time scale formats Unix seconds and milliseconds into human-readable date/time ticks.
    let formatted_sec = ScaleType::Time.format_tick(1_704_067_200.0); // 2024-01-01T00:00:00Z
    assert!(
        formatted_sec.contains("2024"),
        "expected year in formatted time tick, got {formatted_sec}"
    );
    let formatted_ms = ScaleType::Time.format_tick(1_704_067_200_000.0);
    assert!(formatted_ms.contains("2024"));

    // Symlog handles negative + zero + positive values in LineChart & SVG export.
    let svg = line(&[-100.0, -10.0, 0.0, 10.0, 100.0], &[-50.0, -2.0, 0.0, 2.0, 50.0])
        .x_scale(ScaleType::Symlog { constant: 5.0 })
        .y_scale(ScaleType::Sqrt)
        .to_svg()
        .expect("symlog/sqrt line SVG should succeed");
    assert!(svg.contains("<polyline") && !svg.contains("NaN"));
}

#[test]
fn expanded_color_scales_produce_distinct_valid_chromatic_ramps() {
    let palettes = [
        ColorScale::Cividis,
        ColorScale::Turbo,
        ColorScale::Warm,
        ColorScale::Cool,
        ColorScale::YlGnBu,
        ColorScale::YlOrRd,
        ColorScale::RdBu,
        ColorScale::Spectral,
        ColorScale::Sinebow,
    ];

    let z = [0.0, 0.5, 1.0, 1.5];
    for palette in palettes {
        let c0 = palette.map(0.0);
        let cm = palette.map(0.5);
        let c1 = palette.map(1.0);
        for c in [c0, cm, c1] {
            assert!((0.0..=1.0).contains(&c.r));
            assert!((0.0..=1.0).contains(&c.g));
            assert!((0.0..=1.0).contains(&c.b));
        }
        // Palette must vary across [0, 1] (Sinebow wraps 0 and 1, so check 0 vs 0.5 too).
        let diff_mid = (c0.r - cm.r).abs() + (c0.g - cm.g).abs() + (c0.b - cm.b).abs();
        assert!(diff_mid > 0.05, "{palette:?} did not vary between 0.0 and 0.5");

        let svg = heatmap(&z, 2, 2)
            .color_scale(palette)
            .to_svg()
            .expect("heatmap with expanded palette should export SVG");
        assert!(svg.contains("gpui-px-heatmap"));
    }
}

// ============================================================================
// 4. Scatter: multi-series Vello IDs, symbols, bubble sizes, point_colors, error bars
// ============================================================================

struct MultiSeriesScatterView;

impl Render for MultiSeriesScatterView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        scatter(&[1.0, 2.0, 3.0], &[10.0, 20.0, 30.0])
            .label("S1")
            .symbol(SymbolType::Diamond)
            .add_series(
                &[1.5, 2.5, 3.5],
                &[15.0, 25.0, 35.0],
                Some("S2"),
                0xff7f0e,
                5.0,
                0.9,
            )
            .series_symbol(0, SymbolType::Triangle)
            .raster_backend(VelloBackend::Cpu)
            .build()
            .expect("multi-series Vello scatter should build")
    }
}

#[gpui::test]
fn scatter_multi_series_vello_and_bubble_channels_render_and_export_svg(
    cx: &mut gpui::TestAppContext,
) {
    let window = cx.add_window(|_window, _cx| MultiSeriesScatterView);
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _app| window.refresh());
    vcx.run_until_parked();

    let chart = scatter(&[10.0, 20.0, 30.0], &[5.0, 15.0, 25.0])
        .symbol(SymbolType::Star)
        .sizes(&[4.0, 9.0, 14.0])
        .point_colors(&[0.1, 0.5, 0.9])
        .color_scale(ColorScale::Turbo)
        .show_colorbar(true)
        .x_label("Time (s)")
        .y_label("Velocity")
        .error_x(&[1.0, 1.5, 2.0])
        .error_y(&[2.0, 2.5, 3.0]);

    let svg = chart.to_svg().expect("bubble/colorbar/error scatter SVG");
    assert!(svg.contains("gpui-px-error-bars"));
    assert!(svg.contains("gpui-px-colorbar"));
    assert!(svg.contains("Time (s)"));
    assert!(svg.contains("Velocity"));
    chart.build().expect("GPUI bubble scatter build");
}

// ============================================================================
// 5. Bar: BandScale category labels, opacity, Stacked/Percent/Horizontal, error_y
// ============================================================================

#[test]
fn bar_category_band_ticks_modes_orientations_and_error_bars() {
    let cats = ["Q1", "Q2", "Q3"];
    let v1 = [30.0, 50.0, 20.0];
    let v2 = [70.0, 50.0, 80.0];

    let chart = bar(&cats, &v1)
        .label("Product A")
        .opacity(0.65)
        .add_series(&v2, Some("Product B"), 0xff7f0e, 0.45)
        .mode(BarMode::Percent)
        .x_label("Quarter")
        .y_label("Share")
        .error_y(&[3.0, 4.0, 2.0]);

    // Live GPUI category ticks use BandScale centers with category strings instead of 0, 1, 2.
    let ticks = chart.category_tick_labels(300.0);
    assert_eq!(ticks.len(), 3);
    assert_eq!(ticks[0].1, "Q1");
    assert_eq!(ticks[1].1, "Q2");
    assert_eq!(ticks[2].1, "Q3");
    assert!(ticks[0].0 > 0.0 && ticks[1].0 > ticks[0].0 && ticks[2].0 < 300.0);

    let svg_pct = chart.to_svg().expect("percent bar SVG");
    assert!(svg_pct.contains(">Q1<") && svg_pct.contains(">Q2<") && svg_pct.contains(">Q3<"));
    assert!(svg_pct.contains("opacity=\"0.650\""));
    assert!(svg_pct.contains("opacity=\"0.450\""));
    assert!(svg_pct.contains("Quarter") && svg_pct.contains("Share"));
    chart.build().expect("percent bar GPUI build");

    // Horizontal stacked bars + error_y whiskers.
    let horiz = bar(&cats, &v1)
        .add_series(&v2, Some("B"), 0x2ca02c, 0.85)
        .mode(BarMode::Stacked)
        .orientation(BarOrientation::Horizontal)
        .error_y(&[2.0, 3.0, 1.5]);
    let svg_horiz = horiz.to_svg().expect("horizontal stacked bar SVG");
    assert!(svg_horiz.contains("gpui-px-bars"));
    assert!(svg_horiz.contains("gpui-px-error-bars"));
    horiz.build().expect("horizontal stacked bar GPUI build");
}

// ============================================================================
// 6. Area: axes, grid, legend, Vello, Stacked / Percent / Streamgraph (Wiggle)
// ============================================================================

#[test]
fn area_modes_streamgraph_wiggle_and_legend_parity() {
    let x = [0.0, 1.0, 2.0, 3.0, 4.0];
    let y1 = [10.0, 25.0, 15.0, 30.0, 20.0];
    let y2 = [20.0, 10.0, 35.0, 15.0, 25.0];
    let y3 = [15.0, 20.0, 10.0, 25.0, 30.0];

    let stream = area(&x, &y1)
        .label("Rock")
        .add_series(&y2, Some("Jazz"), 0xff7f0e, 0.7)
        .add_series(&y3, Some("Synth"), 0x2ca02c, 0.7)
        .mode(AreaMode::Streamgraph)
        .legend_position(LegendPosition::Right)
        .x_label("Year")
        .y_label("Streams");

    let summary = stream.legend_summary();
    assert_eq!(summary.items.len(), 3);

    let bounds = stream
        .stacked_series_bounds()
        .expect("streamgraph stacked bounds");
    assert_eq!(bounds.len(), 3);
    // Streamgraph wiggle shifts the baseline below zero for balanced visual flow.
    let min_baseline = bounds[0]
        .1
        .iter()
        .map(|&[y0, _]| y0)
        .fold(f64::INFINITY, f64::min);
    assert!(
        min_baseline < 0.0,
        "expected Streamgraph Wiggle baseline < 0.0, got {min_baseline}"
    );

    let svg = stream.to_svg().expect("streamgraph area SVG");
    assert_eq!(svg.matches("class=\"gpui-px-area\"").count(), 3);
    assert!(svg.contains("Year") && svg.contains("Streams"));
    stream.build().expect("streamgraph area GPUI build");

    // Percent area normalizes total stack top to 1.0 at every x.
    let pct = area(&x, &y1)
        .add_series(&y2, Some("B"), 0xff7f0e, 0.7)
        .mode(AreaMode::Percent);
    let pct_bounds = pct
        .stacked_series_bounds()
        .expect("percent area stacked bounds");
    for &[_, top] in &pct_bounds[1].1 {
        assert!((top - 1.0).abs() < 1e-9);
    }
}

// ============================================================================
// 7. Line, BoxPlot, Pie, and Horizontal Colorbar
// ============================================================================

#[test]
fn line_custom_series_x_and_hidden_series_domains_plus_tick_format_and_error_y() {
    let chart = line(&[10.0, 20.0], &[1.0, 2.0])
        .label("Primary")
        .add_series_with_x(
            &[5.0, 80.0],
            &[1.0, 500.0],
            Some("OutlierSeries"),
            0xd62728,
            2.0,
            1.0,
        )
        .x_tick_format(".1f")
        .y_tick_format(|v: f64| format!("{v:.0} dB"))
        .tick_count(5)
        .error_y(&[0.2, 0.3]);

    // With OutlierSeries visible (index 1), auto X domain spans <= 5..>= 80 and Y spans >= 500.
    let ((x0_vis, x1_vis), (y0_vis, y1_vis)) =
        chart.effective_domains().expect("visible domains");
    assert!(x0_vis <= 5.0 && x1_vis >= 80.0);
    assert!(y1_vis >= 500.0 && y0_vis <= 1.0);

    // When OutlierSeries (series index 1) is hidden, auto X/Y domain shrinks to Primary only!
    let chart_hidden = chart.clone().hidden_series(&[1usize]);
    let ((x0_hid, x1_hid), (_, y1_hid)) =
        chart_hidden.effective_domains().expect("hidden domains");
    assert!(x0_hid > 8.0 && x1_hid < 25.0);
    assert!(y1_hid < 5.0);

    let svg = chart.to_svg().expect("line SVG with custom format & error_y");
    assert!(svg.contains(" dB<"));
    assert!(svg.contains("gpui-px-error-bars"));
}

#[test]
fn boxplot_log_multiplicative_padding_log_x_binning_and_linear_time_quartiles() {
    // Multi-decade X (1..10_000) and strictly positive Y (1..1_000).
    let mut x = Vec::new();
    let mut y = Vec::new();
    for decade in 0..4 {
        let base_x = 10_f64.powi(decade);
        for k in 1..=25_i32 {
            x.push(base_x * (1.0 + f64::from(k) * 0.02));
            y.push(1.0 + f64::from(k) * 10.0);
        }
    }

    let bp = boxplot(&x, &y)
        .bins(4)
        .x_scale(ScaleType::Log)
        .y_scale(ScaleType::Log)
        .orientation(BoxPlotOrientation::Horizontal)
        .show_outliers(false)
        .x_label("Freq")
        .y_label("Level");

    let (x_dom, y_dom, boxes) = bp
        .computed_domains_and_boxes(400.0)
        .expect("log boxplot domain computation");
    // Multiplicative padding keeps min > 0.5 (never subtracting 5% of 1000 to hit <= 0 -> 1e-10!).
    assert!(
        x_dom.0 > 0.5 && y_dom.0 > 0.5,
        "log boxplot domain collapsed toward zero: x={x_dom:?}, y={y_dom:?}"
    );
    // Log-space binning places 1 populated bin per decade (4 bins total, whereas linear binning crammed 3 decades into bin 0!).
    assert_eq!(boxes.len(), 4, "expected 4 populated log-spaced bins, got {}", boxes.len());

    let svg = bp.to_svg().expect("horizontal log boxplot SVG");
    assert!(svg.contains("gpui-px-boxplot"));
    bp.build().expect("horizontal log boxplot GPUI build");
}

#[test]
fn pie_labels_legend_corner_radius_callouts_and_horizontal_colorbar() {
    let p = pie(&[50.0, 30.0, 20.0])
        .labels(&["Alpha", "Beta", "Gamma"])
        .corner_radius(6.0)
        .legend_position(LegendPosition::Bottom);
    let legend = p.legend_summary();
    assert_eq!(legend.items.len(), 3);
    assert_eq!(legend.items[0].label, "Alpha");

    let pie_svg = p.to_svg().expect("pie SVG with labels & callouts");
    assert!(pie_svg.contains("gpui-px-pie-callout"));
    assert!(pie_svg.contains("Alpha (50.0%)"));
    p.build().expect("pie GPUI build");

    let cb_v = Colorbar::new("Temp")
        .color_scale(ColorScale::Viridis)
        .range(ColorRange::Fixed { min: -10.0, max: 40.0 })
        .orientation(ColorbarOrientation::Vertical);
    let cb_h = Colorbar::new("Temp")
        .color_scale(ColorScale::Viridis)
        .range(ColorRange::Fixed { min: -10.0, max: 40.0 })
        .orientation(ColorbarOrientation::Horizontal);

    let svg_v = cb_v.to_svg(10.0, 10.0, 200.0);
    let svg_h = cb_h.to_svg(10.0, 10.0, 200.0);
    assert_ne!(svg_v, svg_h);
    assert!(svg_h.contains("width=\"200"));

    let design = gpui_design::DesignSystem::neutral();
    let _ = cb_v.render(&design, 200.0);
    let _ = cb_h.render(&design, 200.0);
}

// ============================================================================
// 8. Contour, Isoline, Heatmap, Surface3D: Arc<[f64]> & memoized caches
// ============================================================================

#[test]
fn contour_isoline_heatmap_and_surface3d_share_arc_and_memoize_geometry() {
    let shared_z: Arc<[f64]> = Arc::from(vec![
        0.0, 1.0, 2.0, 3.0, //
        1.0, 4.0, 5.0, 2.0, //
        2.0, 5.0, 6.0, 3.0, //
        3.0, 2.0, 3.0, 1.0,
    ]);

    let c = contour(&[], 4, 4)
        .with_shared_z(Arc::clone(&shared_z))
        .x_label("X")
        .y_label("Y")
        .show_colorbar(true);
    assert!(Arc::ptr_eq(c.z_arc(), &shared_z));
    assert_eq!(c.marching_squares_runs(), 0);

    let svg1 = c.to_svg().expect("contour svg 1");
    assert_eq!(c.marching_squares_runs(), 1);
    let _svg2 = c.clone().to_svg().expect("contour svg 2 (memoized)");
    c.clone().build().expect("contour GPUI build (memoized)");
    assert_eq!(
        c.marching_squares_runs(),
        1,
        "ContourChart recomputed Marching Squares despite unchanged inputs"
    );
    assert!(svg1.contains("gpui-px-colorbar") && svg1.contains("gpui-px-axis-label"));

    // Changing thresholds invalidates the memoized key cleanly.
    let c_new = c.thresholds(vec![0.0, 2.0, 4.0, 6.0]);
    let _ = c_new.contour_bands().expect("recomputed bands");
    assert_eq!(c_new.marching_squares_runs(), 2);

    // Isoline memoization + colorbar + labels.
    let iso = isoline(&[], 4, 4)
        .with_shared_z(Arc::clone(&shared_z))
        .x_label("Freq")
        .y_label("SPL")
        .show_colorbar(true);
    let iso_svg = iso.to_svg().expect("isoline svg");
    iso.clone().build().expect("isoline build 1");
    iso.clone().build().expect("isoline build 2");
    assert_eq!(iso.marching_squares_runs(), 1);
    assert!(iso_svg.contains("gpui-px-colorbar"));

    // Heatmap shared Arc + colorbar + labels.
    let hm = heatmap(&[], 4, 4)
        .with_shared_z(Arc::clone(&shared_z))
        .x_label("Col")
        .y_label("Row")
        .show_colorbar(true);
    assert!(Arc::ptr_eq(hm.z_arc(), &shared_z));
    let hm_svg = hm.to_svg().expect("heatmap svg");
    assert!(hm_svg.contains("gpui-px-colorbar"));

    // Surface3DChart reuses prepared Surface3DElement across repeated cloned builds,
    // even when intervening heap allocations occur between builds.
    let surf = surface3d(&[], 4, 4).with_shared_z(Arc::clone(&shared_z));
    assert_eq!(surf.prepared_build_count(), 0);
    surf.clone().build().expect("surface3d build 1");
    let _intervening_design = Arc::new(gpui_design::DesignSystem::neutral());
    surf.clone().build().expect("surface3d build 2");
    surf.clone().build().expect("surface3d build 3");
    assert_eq!(
        surf.prepared_build_count(),
        1,
        "Surface3DChart rebuilt SurfaceData/Surface3DElement on unchanged data"
    );
}

// ============================================================================
// 9. Rendered ChartAnnotations & InteractiveChart (brush, zoom_back, log pick)
// ============================================================================

#[test]
fn chart_annotations_render_all_shapes_in_svg_and_gpui() {
    let anns = vec![
        ChartAnnotation::text("peak", "Peak Callout", 2.0, 20.0).color(0xd62728),
        ChartAnnotation::hline("thr", "Threshold", 15.0).color(0x2ca02c),
        ChartAnnotation::vline("on", "Onset", 3.0).color(0x9467bd),
        ChartAnnotation::hrect("hb", "HBand", 10.0, 12.0)
            .color(0x1f77b4)
            .opacity(0.2),
        ChartAnnotation::vrect("vb", "VBand", 1.0, 1.5)
            .color(0xff7f0e)
            .opacity(0.2),
        ChartAnnotation::arrow("arr", "Pointer", 1.0, 25.0, 2.0, 20.0).color(0x111111),
    ];

    let l = line(&[0.0, 1.0, 2.0, 3.0, 4.0], &[5.0, 12.0, 20.0, 14.0, 8.0])
        .annotations(anns.clone());
    let svg = l
        .to_svg_with_options(StaticSvgOptions::new(500.0, 320.0))
        .expect("annotated line SVG");

    assert!(svg.contains("class=\"gpui-px-annotations\""));
    assert!(svg.contains("Peak Callout"));
    assert!(svg.contains("Threshold"));
    assert!(svg.contains("Onset"));
    assert!(svg.contains("Pointer"));
    assert!(svg.contains("stroke-dasharray=\"4,3\"")); // reference lines
    l.build().expect("annotated line GPUI build");

    scatter(&[0.0, 2.0, 4.0], &[5.0, 20.0, 8.0])
        .annotations(anns.clone())
        .build()
        .expect("annotated scatter GPUI build");
    bar(&["A", "B", "C"], &[10.0, 20.0, 15.0])
        .annotations(anns.clone())
        .build()
        .expect("annotated bar GPUI build");
    area(&[0.0, 2.0, 4.0], &[5.0, 20.0, 8.0])
        .annotations(anns)
        .build()
        .expect("annotated area GPUI build");
}

#[test]
fn log_scale_and_monotonic_nearest_point_lookup_are_accurate_and_fast() {
    // 100,000 log-spaced points across 20 Hz .. 20,000 Hz on a 600x300 plot.
    let n = 100_000usize;
    let points: Vec<(f64, f64)> = (0..n)
        .map(|i| {
            let t = i as f64 / (n - 1) as f64;
            let freq = 20.0 * 1000.0_f64.powf(t);
            (freq, (t * std::f64::consts::TAU).sin() * 10.0)
        })
        .collect();

    let interaction = ChartInteraction::new(20.0, 20_000.0, -20.0, 20.0)
        .with_log_x(true)
        .with_size(600.0, 300.0);

    // Target near 15,000 Hz (within ~4 px on log scale, which would be >21 px under linear span!).
    let target_idx = 95_000;
    let target = points[target_idx];
    let click = (target.0 * 1.03, target.1 + 0.2);

    let hit_method = interaction
        .nearest_point_index(&points, click, 10.0)
        .expect("log-scale nearest_point_index should find high-frequency point");
    let dist_px = {
        let (x0, y0) = interaction.domain_to_pixel(points[hit_method].0, points[hit_method].1);
        let (x1, y1) = interaction.domain_to_pixel(click.0, click.1);
        f64::from((x0 - x1).hypot(y0 - y1))
    };
    assert!(dist_px <= 10.0, "matched point is {dist_px} px away");

    let hit_mono = nearest_point_index_monotonic(
        &points,
        click,
        (20.0, 20_000.0),
        (-20.0, 20.0),
        ScaleType::Log,
        ScaleType::Linear,
        (600.0, 300.0),
        10.0,
    );
    assert_eq!(hit_mono, Some(hit_method));

    // At 50 Hz, 80 Hz is ~40.8 px away on a 600 px 20..20kHz log axis (must NOT match within 10 px!).
    let sparse = [(50.0, 0.0), (5_000.0, 0.0)];
    assert_eq!(
        nearest_point_index_scaled(
            &sparse,
            (80.0, 0.0),
            (20.0, 20_000.0),
            (-20.0, 20.0),
            ScaleType::Log,
            ScaleType::Linear,
            (600.0, 300.0),
            10.0,
        ),
        None
    );
    // Backwards-compatible linear helper still works.
    assert_eq!(
        nearest_point_index(&[(10.0, 10.0), (50.0, 50.0)], (50.5, 49.5), (0.0, 100.0), (0.0, 100.0), (400.0, 400.0), 8.0),
        Some(1)
    );
}

struct InteractiveBrushTestView {
    state: InteractiveChartState,
}

impl Render for InteractiveBrushTestView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let (x0, x1) = self.state.x_domain();
        let (y0, y1) = self.state.y_domain();
        let inner = line(&[0.0, 50.0, 100.0], &[0.0, 50.0, 100.0])
            .x_range(x0, x1)
            .y_range(y0, y1)
            .size(460.0, 340.0)
            .build()
            .expect("inner line chart");
        div()
            .size(px(500.0))
            .child(interactive("test-interactive-brush", inner, self.state.clone()).build())
    }
}

#[gpui::test]
fn interactive_chart_brush_drag_invokes_callback_zooms_supports_zoom_back_and_tooltip(
    cx: &mut gpui::TestAppContext,
) {
    type BrushEvents = Arc<std::sync::Mutex<Vec<(f64, f64, f64, f64)>>>;
    let brush_events: BrushEvents = Arc::new(std::sync::Mutex::new(Vec::new()));
    let brush_events_cb = Arc::clone(&brush_events);
    let zoom_calls = Rc::new(AtomicUsize::new(0));
    let zoom_calls_cb = Rc::clone(&zoom_calls);

    let cfg = InteractiveChartConfig::for_chart(false, false, false, false);
    assert_eq!(cfg.top_margin, 0.0);
    assert!(cfg.auto_margins);

    let state = InteractiveChartState::new(0.0, 100.0, 0.0, 100.0)
        .with_size(400.0, 300.0)
        .with_config(
            InteractiveChartConfig::new()
                .with_left_margin(50.0)
                .with_top_margin(0.0),
        )
        .with_mode(InteractionMode::Brush)
        .with_hover_points(&[(10.0, 10.0), (50.0, 50.0), (90.0, 90.0)])
        .on_brush_end(move |sel| {
            brush_events_cb
                .lock()
                .unwrap()
                .push((sel.x0, sel.x1, sel.y0, sel.y1));
        })
        .on_zoom_change(move |_, _| {
            zoom_calls_cb.fetch_add(1, Ordering::Relaxed);
        });

    let state_check = state.clone();
    let window = cx.add_window(move |_window, _cx| InteractiveBrushTestView { state });
    let mut vcx = VisualTestContext::from_window(window.into(), cx);
    vcx.update(|window, _app| window.refresh());
    vcx.run_until_parked();

    // Hover near (50, 50) -> plot coords (200, 150) => window coords (250, 150).
    vcx.simulate_mouse_move(point(px(250.0), px(150.0)), None, Modifiers::none());
    vcx.run_until_parked();
    let snapped = state_check
        .hovered_nearest_point(12.0)
        .expect("hover should snap to (50, 50)");
    assert_eq!(snapped, (1, (50.0, 50.0)));

    // Brush drag from plot (100, 75) [window (150, 75)] to plot (300, 225) [window (350, 225)]
    // -> central 50% of [0..100] x [0..100] => [25..75] x [25..75]!
    vcx.simulate_mouse_down(
        point(px(150.0), px(75.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    vcx.simulate_mouse_move(
        point(px(350.0), px(225.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    assert!(
        state_check.current_brush_selection().is_some(),
        "brush selection should be active mid-drag"
    );
    vcx.update(|window, _app| window.refresh()); // exercises render_brush_overlay paint path!
    vcx.run_until_parked();

    vcx.simulate_mouse_up(
        point(px(350.0), px(225.0)),
        MouseButton::Left,
        Modifiers::none(),
    );
    vcx.run_until_parked();

    let recorded = brush_events.lock().unwrap().clone();
    assert_eq!(recorded.len(), 1, "BrushEndCallback must fire on mouse-up");
    let (bx0, bx1, by0, by1) = recorded[0];
    assert!((bx0 - 25.0).abs() < 1e-6 && (bx1 - 75.0).abs() < 1e-6);
    assert!((by0 - 25.0).abs() < 1e-6 && (by1 - 75.0).abs() < 1e-6);
    assert!(state_check.is_zoomed());
    assert!(zoom_calls.load(Ordering::Relaxed) >= 1);

    // Apply a second zoom, then `.zoom_back()` steps back to [25..75], then back to [0..100].
    state_check
        .interaction
        .borrow_mut()
        .zoom_to(40.0, 60.0, 40.0, 60.0);
    assert_eq!(state_check.zoom_level(), 2);
    assert!(state_check.zoom_back());
    assert_eq!(state_check.zoom_level(), 1);
    assert!((state_check.x_domain().0 - 25.0).abs() < 1e-6);
    assert!(state_check.zoom_back());
    assert!(!state_check.is_zoomed());
}

// ============================================================================
// A2: Colorbar stop registration + margin reservation (bugs-20251215.md)
// ============================================================================

/// Extract the `fill` of each colorbar stop rect from an SVG string, in
/// document order.
fn colorbar_stop_fills(svg: &str) -> Vec<String> {
    svg.split("class=\"gpui-px-colorbar-stop\"")
        .skip(1)
        .filter_map(|chunk| {
            let start = chunk.find("fill=\"")? + "fill=\"".len();
            let end = start + chunk[start..].find('"')?;
            Some(chunk[start..end].to_string())
        })
        .collect()
}

#[test]
fn colorbar_horizontal_stops_match_geometry() {
    // A2(b): horizontal and vertical Colorbar::to_svg must sample the same
    // endpoint-inclusive ramp (0/11..=11/11) so both 0.0 and 1.0 endpoints
    // render and both orientations agree (matching draw_svg_colorbar).
    let scale = ColorScale::default();
    let svg = Colorbar::new("t")
        .orientation(ColorbarOrientation::Horizontal)
        .to_svg(0.0, 0.0, 120.0);
    let fills = colorbar_stop_fills(&svg);
    assert_eq!(fills.len(), 12, "expected 12 horizontal stop rects");
    for (step, fill) in fills.iter().enumerate() {
        let t = step as f64 / 11.0;
        assert_eq!(
            fill,
            &scale.map(t).to_hex(),
            "horizontal stop {step}: fill != scale at sample t={t}"
        );
    }

    let vsvg = Colorbar::new("t").to_svg(0.0, 0.0, 120.0);
    let vfills = colorbar_stop_fills(&vsvg);
    assert_eq!(vfills.len(), 12, "expected 12 vertical stop rects");
    for (step, fill) in vfills.iter().enumerate() {
        let t = step as f64 / 11.0;
        assert_eq!(
            fill,
            &scale.map(1.0 - t).to_hex(),
            "vertical stop {step}: fill != scale at 1 - sample t={t}"
        );
    }
    // Endpoints: both orientations span exact 0.0 and 1.0.
    assert_eq!(fills.first().unwrap(), vfills.last().unwrap());
    assert_eq!(fills.last().unwrap(), vfills.first().unwrap());
}

fn parse_svg_width(svg: &str) -> f64 {
    let start = svg.find("width=\"").expect("svg width attr") + "width=\"".len();
    let end = start + svg[start..].find('"').expect("svg width end");
    svg[start..end].parse().expect("svg width parse")
}

/// The x positions of every `<text>` inside the chart-embedded colorbar
/// group, in document order.
fn colorbar_text_xs(svg: &str) -> Vec<f64> {
    let g_start = svg.find("class=\"gpui-px-colorbar\"").expect("colorbar group");
    let group = &svg[g_start..];
    let group = &group[..group.find("</g>").expect("colorbar group end")];
    group
        .split("<text x=\"")
        .skip(1)
        .filter_map(|chunk| chunk.split('"').next()?.parse().ok())
        .collect()
}

#[test]
fn colorbar_wide_domain_labels_fit_canvas() {
    // A2(c): chart-embedded colorbars reserved a flat 52px on the right;
    // wide tick labels (large-magnitude domains) overflowed the canvas and
    // got clipped. The reservation must grow with the widest "{:.2}" label.
    let z: Vec<f64> = (0..16).map(|i| f64::from(i) * 66_666.0).collect(); // domain ~ (0, 999_990)
    let svg = heatmap(&z, 4, 4)
        .show_colorbar(true)
        .to_svg()
        .expect("heatmap svg");

    let width = parse_svg_width(&svg);
    // Widest label: "999990.00" (9 chars) at font-size 9; conservative 6px/char.
    let label_w = 9.0_f64 * 6.0;
    let xs = colorbar_text_xs(&svg);
    assert!(!xs.is_empty(), "colorbar tick labels missing");
    for tx in xs {
        assert!(
            tx + label_w <= width,
            "colorbar label at x={tx:.2} + {label_w}px exceeds canvas width {width:.2} (clipped)"
        );
    }
}

#[test]
fn treemap_build_rejects_invalid_padding_like_layout() {
    // A5: Treemap::layout() rejects non-finite/negative padding
    // (treemap.rs:108-113), but build() passed self.padding straight to
    // compute_treemap — negative padding drew rects outside the viewport
    // and NaN produced NaN rect coords. Both live paths must reject
    // identically.
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("Alpha", 45.0))
        .add_child(TreemapNode::new("Beta", 35.0))
        .add_child(TreemapNode::new("Gamma", 20.0));

    for bad in [-5.0_f64, f64::NAN, f64::INFINITY] {
        // layout() is the reference behavior: already rejects (control).
        assert!(
            matches!(
                treemap(&root).padding(bad).layout(400.0, 300.0),
                Err(gpui_px::ChartError::InvalidData { field, .. }) if field == "padding"
            ),
            "layout() must reject padding {bad:?} with InvalidData(padding)"
        );

        // build() must match — pre-fix it silently accepted.
        assert!(
            matches!(
                treemap(&root).padding(bad).build(),
                Err(gpui_px::ChartError::InvalidData { field, .. }) if field == "padding"
            ),
            "build() must reject padding {bad:?} with InvalidData(padding), like layout() does"
        );
    }

    // Positive control: valid padding still builds and lays out.
    let _ = treemap(&root)
        .padding(2.0)
        .build()
        .expect("valid padding must build");
    let _ = treemap(&root)
        .padding(2.0)
        .layout(400.0, 300.0)
        .expect("valid padding must lay out");
}
