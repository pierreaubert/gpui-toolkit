//! Comprehensive unit, SVG export, validation, accessibility, and headless GPUI window
//! tests for all `gpui-px::express` chart builders.

use d3rs::contour::KernelType;
use d3rs::render2d::{Renderer2D, VelloBackend};
use gpui::{AppContext, Context, ParentElement, Render, Styled, TestAppContext, Window, div};
use gpui_px::express::*;
use gpui_px::{ChartError, ColorScale, TreemapNode, line};
use gpui_ui_kit::{AccessibilityTree, AriaRole};

fn assert_valid_svg(svg: &str, expected_class: &str) {
    assert!(
        svg.starts_with("<svg "),
        "SVG should start with <svg, got: {}",
        &svg[..svg.len().min(80)]
    );
    assert!(svg.trim_end().ends_with("</svg>"));
    assert!(
        svg.contains(&format!("class=\"gpui-px-{expected_class}\"")),
        "missing expected class gpui-px-{expected_class} in SVG"
    );
    assert!(!svg.contains("NaN"), "SVG must not contain NaN");
    assert!(!svg.contains("inf"), "SVG must not contain inf");
}

fn sample_hierarchy() -> HierarchyInputNode {
    HierarchyInputNode::branch(
        "Compute",
        [
            HierarchyInputNode::branch(
                "Frontend",
                [
                    HierarchyInputNode::new("UI Kit", 42.0),
                    HierarchyInputNode::new("Charts", 35.0),
                    HierarchyInputNode::new("Themes", 18.0),
                ],
            ),
            HierarchyInputNode::branch(
                "Backend",
                [
                    HierarchyInputNode::new("Mesh", 28.0),
                    HierarchyInputNode::new("Scene3D", 31.0),
                ],
            ),
            HierarchyInputNode::new("CLI", 14.0),
        ],
    )
}

// ===========================================================================
// 1. Statistical Distributions (`histogram`, `violin`, `ridgeline`)
// ===========================================================================

#[test]
fn histogram_validates_inputs_and_supports_all_norms_and_modes() {
    assert!(matches!(
        histogram(&[]).build(),
        Err(ChartError::EmptyData { field: "values" })
    ));
    assert!(matches!(
        histogram(&[1.0, f64::NAN, 3.0]).build(),
        Err(ChartError::InvalidData {
            field: "values",
            ..
        })
    ));
    assert!(matches!(
        histogram(&[1.0, 2.0, 3.0]).bins(0).build(),
        Err(ChartError::InvalidData { field: "bins", .. })
    ));
    assert!(matches!(
        histogram(&[1.0, 2.0, 3.0]).bin_edges(&[2.0, 1.0]).build(),
        Err(ChartError::InvalidData {
            field: "bin_edges",
            ..
        })
    ));

    let samples = [1.2, 2.1, 2.4, 3.0, 3.2, 3.8, 4.1, 4.9, 5.5, 6.2];
    let other = [2.0, 2.8, 3.5, 4.2, 4.6, 5.1, 5.8, 6.8];

    for method in [
        ThresholdMethod::Sturges,
        ThresholdMethod::Scott,
        ThresholdMethod::FreedmanDiaconis,
    ] {
        let chart = histogram(&samples)
            .title("Signal <Hist>")
            .threshold_method(method)
            .build()
            .expect("histogram with automatic threshold method should build");
        let svg = chart.to_svg();
        assert_valid_svg(&svg, "histogram");
        assert!(svg.contains("Signal &lt;Hist&gt;"));
        assert!(svg.contains("<rect"));
    }

    for norm in [
        HistNorm::Count,
        HistNorm::Probability,
        HistNorm::Density,
        HistNorm::Cumulative,
    ] {
        let chart = histogram(&samples)
            .label("A")
            .add_series("B", &other, 0xff7f0e)
            .bins(6)
            .histnorm(norm)
            .barmode(HistMode::Stacked)
            .x_label("Amplitude")
            .y_label("Frequency")
            .responsive()
            .build()
            .expect("stacked normalized multi-series histogram should build");
        let svg = chart.to_svg();
        assert_valid_svg(&svg, "histogram");
        assert!(svg.contains("gpui-px-legend"));
        let summary = chart.accessibility_summary();
        assert_eq!(summary.chart_type, "histogram");
        assert_eq!(summary.series_count, 2);
        assert_eq!(summary.datum_count, samples.len() + other.len());
    }
}

#[test]
fn violin_validates_inputs_and_renders_silhouettes_boxes_and_jitter() {
    let g1 = vec![1.0, 2.0, 2.5, 3.0, 4.2];
    let g2 = vec![2.2, 3.1, 3.4, 3.9, 5.0];

    assert!(matches!(
        violin::<&str>(&[], std::slice::from_ref(&g1)).build(),
        Err(ChartError::EmptyData {
            field: "categories"
        })
    ));
    assert!(matches!(
        violin(&["A", "B"], std::slice::from_ref(&g1)).build(),
        Err(ChartError::DataLengthMismatch { .. })
    ));
    assert!(matches!(
        violin(&["A"], &[vec![1.0, f64::INFINITY]]).build(),
        Err(ChartError::InvalidData {
            field: "groups",
            ..
        })
    ));
    assert!(matches!(
        violin(&["A"], std::slice::from_ref(&g1))
            .bandwidth(-0.5)
            .build(),
        Err(ChartError::InvalidData {
            field: "bandwidth",
            ..
        })
    ));

    let chart = violin(&["Control", "Treatment"], &[g1, g2])
        .title("Violin Distribution")
        .side(ViolinSide::Both)
        .show_box(true)
        .show_points(true)
        .color_scale(ColorScale::Plasma)
        .x_label("Cohort")
        .y_label("Response")
        .build()
        .expect("violin chart should build");

    let svg1 = chart.to_svg();
    let svg2 = chart.to_svg();
    assert_eq!(svg1, svg2, "violin jitter must be deterministic");
    assert_valid_svg(&svg1, "violin");
    assert!(svg1.contains("<polygon"));
    assert!(svg1.contains("<circle"));
    assert_eq!(chart.accessibility_summary().series_count, 2);
}

#[test]
fn ridgeline_validates_inputs_and_renders_stacked_joyplot_curves() {
    let s1 = vec![0.2, 0.8, 1.1, 1.5, 2.0];
    let s2 = vec![1.0, 1.6, 2.1, 2.4, 3.2];
    let s3 = vec![2.0, 2.5, 2.9, 3.5, 4.1];

    assert!(matches!(
        ridgeline::<&str>(&[], std::slice::from_ref(&s1)).build(),
        Err(ChartError::EmptyData { field: "labels" })
    ));
    assert!(matches!(
        ridgeline(&["Jan"], std::slice::from_ref(&s1))
            .overlap(-0.1)
            .build(),
        Err(ChartError::InvalidData {
            field: "overlap",
            ..
        })
    ));

    let chart = ridgeline(&["Winter", "Spring", "Summer"], &[s1, s2, s3])
        .title("Seasonal Temperatures")
        .overlap(0.75)
        .color_scale(ColorScale::Viridis)
        .x_label("Temp (°C)")
        .build()
        .expect("ridgeline chart should build");

    let svg = chart.to_svg();
    assert_valid_svg(&svg, "ridgeline");
    assert!(svg.contains("<polygon"));
    assert!(svg.contains("<polyline"));
    assert_eq!(chart.accessibility_summary().series_count, 3);
}

// ===========================================================================
// 2. 2D Spatial Aggregations (`hexbin`, `density_contour`, `voronoi`)
// ===========================================================================

#[test]
fn hexbin_validates_inputs_and_supports_count_and_weighted_aggregation() {
    let x = [0.0, 0.2, 0.3, 1.0, 1.1, 2.0, 2.3, 2.4];
    let y = [0.1, 0.2, 0.25, 1.2, 1.0, 2.1, 2.2, 2.0];
    let w = [1.0, 2.0, 3.0, 4.0, 5.0, 1.5, 2.5, 3.5];

    assert!(matches!(
        hexbin(&[], &[]).build(),
        Err(ChartError::EmptyData { field: "x" })
    ));
    assert!(matches!(
        hexbin(&x, &[1.0, 2.0]).build(),
        Err(ChartError::DataLengthMismatch { .. })
    ));
    assert!(matches!(
        hexbin(&x, &y).radius(0.0).build(),
        Err(ChartError::InvalidData {
            field: "radius",
            ..
        })
    ));

    let chart = hexbin(&x, &y)
        .title("Spatial Hexbins")
        .radius(20.0)
        .weights(&w)
        .aggregation(HexbinAggregation::Mean)
        .color_scale(ColorScale::Inferno)
        .show_colorbar(true)
        .x_label("X")
        .y_label("Y")
        .build()
        .expect("weighted hexbin chart should build");

    let svg = chart.to_svg();
    assert_valid_svg(&svg, "hexbin");
    assert!(svg.contains("<polygon"));
    assert!(svg.contains("gpui-px-colorbar"));
    assert_eq!(chart.accessibility_summary().datum_count, x.len());
}

#[test]
fn density_contour_validates_and_renders_filled_bands_and_isolines() {
    let x = [0.1, 0.2, 0.25, 0.3, 0.7, 0.75, 0.8, 0.85, 0.5, 0.52];
    let y = [0.2, 0.22, 0.28, 0.3, 0.7, 0.72, 0.78, 0.8, 0.5, 0.48];

    assert!(matches!(
        density_contour(&x, &y).thresholds(0).build(),
        Err(ChartError::InvalidData {
            field: "thresholds",
            ..
        })
    ));
    assert!(matches!(
        density_contour(&x, &y).bandwidth(0.0).build(),
        Err(ChartError::InvalidData {
            field: "bandwidth",
            ..
        })
    ));
    assert!(matches!(
        density_contour(&x, &y).grid_size(1, 10).build(),
        Err(ChartError::InvalidData {
            field: "grid_size",
            ..
        })
    ));

    let filled_chart = density_contour(&x, &y)
        .title("Filled 2D KDE")
        .thresholds(6)
        .filled(true)
        .show_points(true)
        .color_scale(ColorScale::Magma)
        .build()
        .expect("filled density contour should build");
    let svg_filled = filled_chart.to_svg();
    assert_valid_svg(&svg_filled, "density-contour");
    assert!(svg_filled.contains("<path"));
    assert!(svg_filled.contains("<circle"));

    let line_chart = density_contour(&x, &y)
        .kernel(KernelType::Epanechnikov)
        .bandwidth(0.25)
        .thresholds(5)
        .filled(false)
        .show_colorbar(false)
        .build()
        .expect("unfilled density contour should build");
    let svg_lines = line_chart.to_svg();
    assert_valid_svg(&svg_lines, "density-contour");
}

#[test]
fn voronoi_validates_and_renders_clipped_cells_and_delaunay_overlay() {
    let x = [10.0, 40.0, 75.0, 25.0, 60.0, 85.0];
    let y = [15.0, 80.0, 25.0, 50.0, 60.0, 75.0];
    let vals = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];

    assert!(matches!(
        voronoi(&x, &[1.0]).build(),
        Err(ChartError::DataLengthMismatch { .. })
    ));
    assert!(matches!(
        voronoi(&x, &y).values(&[1.0, 2.0]).build(),
        Err(ChartError::DataLengthMismatch { .. })
    ));

    let chart = voronoi(&x, &y)
        .title("Voronoi Tessellation")
        .values(&vals)
        .color_scale(ColorScale::Coolwarm)
        .show_delaunay(true)
        .show_points(true)
        .build()
        .expect("voronoi chart should build");

    let svg = chart.to_svg();
    assert_valid_svg(&svg, "voronoi");
    assert!(svg.contains("<polygon"));
    assert!(svg.contains("stroke-dasharray"));
    assert!(svg.contains("<circle"));
    assert_eq!(chart.accessibility_summary().datum_count, x.len());
}

// ===========================================================================
// 3. Flow & Relational Diagrams (`sankey`, `chord`, `network`)
// ===========================================================================

#[test]
fn sankey_validates_and_renders_all_node_alignments() {
    let nodes = ["Solar", "Grid", "Battery", "Home", "EV"];
    let links = [(0, 1, 40.0), (0, 2, 25.0), (2, 3, 20.0), (1, 3, 30.0), (1, 4, 15.0)];

    assert!(matches!(
        sankey::<&str>(&[], &links).build(),
        Err(ChartError::EmptyData { field: "nodes" })
    ));
    assert!(matches!(
        sankey(&["A", "A"], &[(0, 1, 5.0)]).build(),
        Err(ChartError::InvalidData { field: "nodes", .. })
    ));
    assert!(matches!(
        sankey(&nodes, &[(0, 99, 5.0)]).build(),
        Err(ChartError::InvalidData { field: "links", .. })
    ));

    for align in [
        NodeAlignment::Justify,
        NodeAlignment::Left,
        NodeAlignment::Right,
        NodeAlignment::Center,
    ] {
        let chart = sankey(&nodes, &links)
            .title("Energy Flow")
            .node_alignment(align)
            .node_width(18.0)
            .node_padding(10.0)
            .link_color_mode(SankeyLinkColor::Source)
            .build()
            .expect("sankey should build");
        let svg = chart.to_svg();
        assert_valid_svg(&svg, "sankey");
        assert!(svg.contains("<path d=\"M"));
        assert!(svg.contains("<rect"));
        assert!(svg.contains("Solar"));
    }
}

#[test]
fn chord_validates_square_matrix_and_supports_directed_ribbons() {
    let labels = ["North", "South", "East", "West"];
    let matrix = vec![
        vec![0.0, 12.0, 8.0, 4.0],
        vec![10.0, 0.0, 6.0, 9.0],
        vec![5.0, 14.0, 0.0, 7.0],
        vec![3.0, 8.0, 11.0, 0.0],
    ];

    assert!(matches!(
        chord(&labels, &[vec![1.0, 2.0]]).build(),
        Err(ChartError::DataLengthMismatch { .. })
    ));
    assert!(matches!(
        chord(&["A", "B"], &[vec![0.0, -1.0], vec![1.0, 0.0]]).build(),
        Err(ChartError::InvalidData {
            field: "matrix",
            ..
        })
    ));

    let chart = chord(&labels, &matrix)
        .title("Regional Trade")
        .directed(true)
        .pad_angle(0.05)
        .build()
        .expect("directed chord chart should build");
    let svg = chart.to_svg();
    assert_valid_svg(&svg, "chord");
    assert!(svg.matches("<path").count() >= 8);
    assert!(svg.contains("North"));
}

#[test]
fn network_validates_and_produces_deterministic_force_layouts() {
    let nodes = ["Gateway", "Auth", "Billing", "Search", "Storage", "Cache"];
    let edges = [(0, 1), (0, 2), (0, 3), (1, 5), (2, 4), (3, 4), (3, 5)];

    assert!(matches!(
        network::<&str>(&[], &[]).build(),
        Err(ChartError::EmptyData { field: "nodes" })
    ));
    assert!(matches!(
        network(&nodes, &[(0, 99)]).build(),
        Err(ChartError::InvalidData { field: "edges", .. })
    ));

    let builder = network(&nodes, &edges)
        .title("Service Topology")
        .node_groups(&[0, 1, 1, 2, 2, 1])
        .node_sizes(&[10.0, 7.0, 7.0, 8.0, 9.0, 6.5])
        .edge_weights(&[3.0, 2.0, 4.0, 1.5, 2.5, 3.5, 2.0])
        .iterations(90);

    let svg_a = builder.clone().build().unwrap().to_svg();
    let svg_b = builder.build().unwrap().to_svg();
    assert_eq!(svg_a, svg_b, "force layout must converge deterministically");
    assert_valid_svg(&svg_a, "network");
    assert!(svg_a.contains("<circle"));
    assert!(svg_a.contains("<line"));
}

// ===========================================================================
// 4. Hierarchical Layouts (`sunburst`, `icicle`, `pack`, `tree`, `dendrogram`)
// ===========================================================================

#[test]
fn hierarchy_input_supports_stratify_and_treemap_conversion() {
    let ids = ["root", "a", "b", "a1", "a2"];
    let parents = [None, Some("root"), Some("root"), Some("a"), Some("a")];
    let values = [0.0, 0.0, 25.0, 15.0, 30.0];

    let root = HierarchyInputNode::from_stratify(&ids, &parents, &values)
        .expect("valid stratify table should build HierarchyInputNode");
    assert_eq!(root.node_count(), 5);
    assert!((root.total_value() - 70.0).abs() < 1e-9);

    // Cycle rejection
    assert!(matches!(
        HierarchyInputNode::from_stratify(&["a", "b"], &[Some("b"), Some("a")], &[1.0, 1.0]),
        Err(ChartError::InvalidData { .. })
    ));

    // TreemapNode conversion
    let tm = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("Left", 12.0))
        .add_child(TreemapNode::new("Right", 18.0));
    let converted = HierarchyInputNode::from(&tm);
    assert_eq!(converted.node_count(), 3);
    assert!((converted.total_value() - 30.0).abs() < 1e-9);
}

#[test]
fn sunburst_icicle_pack_tree_and_dendrogram_validate_and_export_svg() {
    let root = sample_hierarchy();
    let zero_root = HierarchyInputNode::new("Empty", 0.0);

    assert!(sunburst(&zero_root).build().is_err());
    assert!(icicle(&zero_root).build().is_err());
    assert!(pack(&zero_root).build().is_err());

    let sb = sunburst(&root)
        .title("Sunburst")
        .hole(0.2)
        .build()
        .expect("sunburst should build");
    assert_valid_svg(&sb.to_svg(), "sunburst");

    for orient in [IcicleOrientation::Horizontal, IcicleOrientation::Vertical] {
        let ic = icicle(&root)
            .title("Icicle")
            .orientation(orient)
            .padding(2.0)
            .build()
            .expect("icicle should build");
        let svg = ic.to_svg();
        assert_valid_svg(&svg, "icicle");
        assert!(svg.contains("<rect"));
    }

    let pk = pack(&root)
        .title("Circle Pack")
        .padding(4.0)
        .build()
        .expect("pack should build");
    let pk_svg = pk.to_svg();
    assert_valid_svg(&pk_svg, "pack");
    assert!(pk_svg.matches("<circle").count() >= root.node_count());

    for orient in [
        TreeOrientation::LeftRight,
        TreeOrientation::TopDown,
        TreeOrientation::Radial,
    ] {
        let tr = tree(&root)
            .title("Tidy Tree")
            .orientation(orient)
            .build()
            .expect("tree should build");
        let tr_svg = tr.to_svg();
        assert_valid_svg(&tr_svg, "tree");
        assert!(tr_svg.contains("<path d=\"M"));

        let dg = dendrogram(&root)
            .title("Cluster Dendrogram")
            .orientation(orient)
            .build()
            .expect("dendrogram should build");
        assert_valid_svg(&dg.to_svg(), "dendrogram");
    }
}

// ===========================================================================
// 5. Polar, Radar & Geographic (`polar`, `radar`, `choropleth`, `scatter_geo`)
// ===========================================================================

#[test]
fn polar_and_radar_validate_and_render_multi_series_grids() {
    let angles: Vec<f64> = (0..=12_u16).map(|i| f64::from(i) * 30.0).collect();
    let r1: Vec<f64> = angles
        .iter()
        .map(|a| 0.6 + 0.4 * a.to_radians().cos())
        .collect();
    let r2: Vec<f64> = angles
        .iter()
        .map(|a| 0.5 + 0.3 * a.to_radians().sin().abs())
        .collect();

    assert!(matches!(
        radar(&["OnlyTwo", "Axes"], &[1.0, 2.0]).build(),
        Err(ChartError::InvalidData { field: "axes", .. })
    ));

    let p_chart = polar(&angles, &r1)
        .title("Speaker Dispersion")
        .label("1 kHz")
        .add_series("4 kHz", &r2, 0xd62728)
        .closed(true)
        .build()
        .expect("polar chart should build");
    let p_svg = p_chart.to_svg();
    assert_valid_svg(&p_svg, "polar");
    assert!(p_svg.contains("<circle"));
    assert!(p_svg.contains("<polygon") || p_svg.contains("<polyline"));

    let r_chart = radar(
        &["Latency", "Throughput", "Memory", "Accuracy", "DX"],
        &[88.0, 92.0, 79.0, 95.0, 90.0],
    )
    .title("Engine Profile")
    .add_series("Baseline", &[70.0, 75.0, 82.0, 80.0, 68.0], 0xff7f0e)
    .filled(true)
    .build()
    .expect("radar chart should build");
    let r_svg = r_chart.to_svg();
    assert_valid_svg(&r_svg, "radar");
    assert!(r_svg.contains("Latency"));
}

#[test]
fn choropleth_and_scatter_geo_support_projections_and_validate_coords() {
    let features = vec![
        GeoFeature::polygon(
            "RegionWest",
            vec![
                (-125.0, 32.0),
                (-100.0, 32.0),
                (-100.0, 49.0),
                (-125.0, 49.0),
                (-125.0, 32.0),
            ],
        ),
        GeoFeature::polygon(
            "RegionEast",
            vec![
                (-95.0, 30.0),
                (-70.0, 30.0),
                (-70.0, 47.0),
                (-95.0, 47.0),
                (-95.0, 30.0),
            ],
        ),
    ];

    assert!(matches!(
        choropleth(&[], &[]).build(),
        Err(ChartError::EmptyData { field: "features" })
    ));
    assert!(matches!(
        scatter_geo(&[0.0], &[95.0]).build(),
        Err(ChartError::InvalidData { field: "lats", .. })
    ));

    for proj in [
        GeoProjectionKind::EqualEarth,
        GeoProjectionKind::NaturalEarth1,
        GeoProjectionKind::Mercator,
        GeoProjectionKind::Equirectangular,
        GeoProjectionKind::Orthographic {
            lon: -95.0,
            lat: 38.0,
        },
        GeoProjectionKind::Albers,
        GeoProjectionKind::Stereographic,
        GeoProjectionKind::ConicEqualArea,
    ] {
        let ch = choropleth(&features, &[42.5, 78.0])
            .title("Regional Metric")
            .projection(proj)
            .color_scale(ColorScale::Viridis)
            .build()
            .expect("choropleth should build for every projection");
        let svg = ch.to_svg();
        assert_valid_svg(&svg, "choropleth");
        assert!(svg.contains("<path"));
    }

    let sg = scatter_geo(
        &[-122.4, -74.0, -0.12, 139.69],
        &[37.77, 40.71, 51.50, 35.68],
    )
    .title("Global Hubs")
    .labels(&["SF", "NYC", "LDN", "TYO"])
    .sizes(&[6.0, 8.0, 7.5, 9.0])
    .values(&[1.2, 3.4, 2.8, 4.1])
    .projection(GeoProjectionKind::NaturalEarth1)
    .build()
    .expect("scatter_geo should build");
    let sg_svg = sg.to_svg();
    assert_valid_svg(&sg_svg, "scatter-geo");
    assert!(sg_svg.contains("<circle"));
    assert!(sg_svg.contains("TYO"));
}

// ===========================================================================
// 6. 3D Line/Scatter, CPU Isometric Surface & FacetGrid
// ===========================================================================

#[test]
fn plot3d_and_surface_isometric_validate_and_depth_sort_on_cpu() {
    let x: Vec<f64> = (0..16_u16).map(|i| (f64::from(i) * 0.4).cos()).collect();
    let y: Vec<f64> = (0..16_u16).map(|i| (f64::from(i) * 0.4).sin()).collect();
    let z: Vec<f64> = (0..16_u16).map(|i| f64::from(i) * 0.15).collect();

    assert!(matches!(
        line3d(&[], &[], &[]).build(),
        Err(ChartError::EmptyData { field: "x" })
    ));
    assert!(matches!(
        scatter3d(&x, &y, &[1.0, 2.0]).build(),
        Err(ChartError::DataLengthMismatch { .. })
    ));

    for proj in [
        Projection3DKind::Isometric,
        Projection3DKind::Orthographic,
        Projection3DKind::Perspective,
    ] {
        let l3 = line3d(&x, &y, &z)
            .title("3D Helix")
            .projection(proj)
            .view_angles(40.0, 28.0)
            .color_values(&z)
            .show_points(true)
            .x_label("X")
            .y_label("Y")
            .z_label("Height")
            .build()
            .expect("line3d should build");
        assert_valid_svg(&l3.to_svg(), "line3d");

        let s3 = scatter3d(&x, &y, &z)
            .projection(proj)
            .color_values(&z)
            .color_scale(ColorScale::Plasma)
            .build()
            .expect("scatter3d should build");
        assert_valid_svg(&s3.to_svg(), "scatter3d");
    }

    assert!(matches!(
        surface_isometric(&[1.0, 2.0, 3.0], 2, 2).build(),
        Err(ChartError::GridDimensionMismatch { .. })
    ));
    assert!(matches!(
        surface_isometric(&[1.0], 1, 1).build(),
        Err(ChartError::InvalidData { field: "grid", .. })
    ));

    let mut surf_z = Vec::with_capacity(36);
    for r in 0..6_u16 {
        for c in 0..6_u16 {
            let fx = (f64::from(c) - 2.5) * 0.6;
            let fy = (f64::from(r) - 2.5) * 0.6;
            surf_z.push((fx * fx + fy * fy).cos());
        }
    }
    let surf = surface_isometric(&surf_z, 6, 6)
        .title("CPU Ripple Surface")
        .wireframe(true)
        .lighting(true)
        .color_scale(ColorScale::Viridis)
        .build()
        .expect("surface_isometric should build without gpu-3d");
    let surf_svg = surf.to_svg();
    assert_valid_svg(&surf_svg, "surface-isometric");
    assert!(surf_svg.matches("<polygon").count() >= 25);
}

#[test]
fn facet_grid_validates_and_exports_translated_sub_svgs() {
    assert!(facet_grid(0, 2).build().is_err());
    let h = histogram(&[1.0, 2.0, 3.0, 4.0]).build().unwrap();
    assert!(facet_grid(1, 1).set(2, 0, h.clone()).build().is_err());

    let v = violin(&["A", "B"], &[vec![1.0, 2.0, 3.0], vec![2.0, 3.0, 4.0]])
        .build()
        .unwrap();
    let pk = pack(&sample_hierarchy()).build().unwrap();
    let std_line_svg = line(&[0.0, 1.0, 2.0], &[1.0, 3.0, 2.0]).to_svg().unwrap();
    let std_line_el = line(&[0.0, 1.0, 2.0], &[1.0, 3.0, 2.0]).build().unwrap();

    let fg = facet_grid(2, 2)
        .title("Small Multiples Overview")
        .col_labels(&["Col A", "Col B"])
        .row_labels(&["Row 1", "Row 2"])
        .gap(10.0)
        .size(800.0, 560.0)
        .set(0, 0, h)
        .set(0, 1, v)
        .set(1, 0, pk)
        .set_element(1, 1, std_line_el, std_line_svg)
        .build()
        .expect("2x2 facet_grid should build");

    let svg = fg.to_svg();
    assert_valid_svg(&svg, "facet-grid");
    assert_eq!(svg.matches("class=\"gpui-px-facet-cell\"").count(), 4);
    assert!(svg.contains("transform=\"translate("));
    assert!(svg.contains("Col A"));
    assert!(svg.contains("Row 2"));
    assert_eq!(fg.accessibility_summary().series_count, 4);
}

// ===========================================================================
// 7. Headless GPUI Window Rendering (`#[gpui::test]`) Across All Builders
// ===========================================================================

struct AllExpressChartsGalleryView {
    renderer: Renderer2D,
}

impl Render for AllExpressChartsGalleryView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl gpui::IntoElement {
        let r2d = self.renderer;
        let root = sample_hierarchy();

        let c_hist = histogram(&[1.0, 2.0, 2.5, 3.0, 4.5, 5.0])
            .title("Hist")
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_violin = violin(&["A", "B"], &[vec![1.0, 2.0, 3.0], vec![2.0, 3.5, 4.0]])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_ridge = ridgeline(&["R1", "R2"], &[vec![1.0, 2.0, 3.0], vec![2.0, 3.0, 4.0]])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_hex = hexbin(&[0.0, 1.0, 2.0, 1.2], &[0.0, 1.0, 2.0, 0.9])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_dens = density_contour(&[0.1, 0.2, 0.8, 0.9], &[0.1, 0.3, 0.7, 0.9])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_vor = voronoi(&[0.0, 1.0, 0.5, 0.2], &[0.0, 0.0, 1.0, 0.4])
            .show_delaunay(true)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_sankey = sankey(&["In", "Mid", "Out"], &[(0, 1, 10.0), (1, 2, 10.0)])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_chord = chord(&["X", "Y"], &[vec![0.0, 5.0], vec![3.0, 0.0]])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_net = network(&["N1", "N2", "N3"], &[(0, 1), (1, 2)])
            .iterations(30)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_sun = sunburst(&root)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_icicle = icicle(&root)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_pack = pack(&root)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_tree = tree(&root)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_dendro = dendrogram(&root)
            .orientation(TreeOrientation::Radial)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_polar = polar(&[0.0, 90.0, 180.0, 270.0], &[1.0, 0.8, 0.6, 0.9])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_radar = radar(&["A", "B", "C"], &[3.0, 4.0, 5.0])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_choro = choropleth(
            &[GeoFeature::polygon(
                "Box",
                vec![
                    (-10.0, -10.0),
                    (10.0, -10.0),
                    (10.0, 10.0),
                    (-10.0, 10.0),
                    (-10.0, -10.0),
                ],
            )],
            &[10.0],
        )
        .renderer_2d(r2d)
        .vello_backend(VelloBackend::Cpu)
        .size(240.0, 160.0)
        .build()
        .unwrap();
        let c_sgeo = scatter_geo(&[0.0, 20.0], &[0.0, 30.0])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_l3d = line3d(&[0.0, 1.0, 2.0], &[0.0, 1.0, 0.0], &[0.0, 1.0, 2.0])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_s3d = scatter3d(&[0.0, 1.0, 2.0], &[0.0, 1.0, 0.0], &[0.0, 1.0, 2.0])
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();
        let c_surf = surface_isometric(&[0.0, 1.0, 1.0, 2.0], 2, 2)
            .renderer_2d(r2d)
            .vello_backend(VelloBackend::Cpu)
            .size(240.0, 160.0)
            .build()
            .unwrap();

        let grid = facet_grid(1, 2)
            .title("Facet Pair")
            .col_labels(&["Left", "Right"])
            .size(480.0, 200.0)
            .push(c_hist.clone())
            .push(c_pack.clone())
            .build()
            .unwrap();

        div()
            .flex()
            .flex_col()
            .child(c_hist)
            .child(c_violin)
            .child(c_ridge)
            .child(c_hex)
            .child(c_dens)
            .child(c_vor)
            .child(c_sankey)
            .child(c_chord)
            .child(c_net)
            .child(c_sun)
            .child(c_icicle)
            .child(c_pack)
            .child(c_tree)
            .child(c_dendro)
            .child(c_polar)
            .child(c_radar)
            .child(c_choro)
            .child(c_sgeo)
            .child(c_l3d)
            .child(c_s3d)
            .child(c_surf)
            .child(grid)
    }
}

#[gpui::test]
async fn all_express_charts_render_in_headless_gpui_window_vello_and_canvas(
    cx: &mut TestAppContext,
) {
    cx.update(|cx| cx.set_global(AccessibilityTree::new()));

    // 1. Vello 2D CPU rasterizer path
    let win_vello = cx.add_window(|_window, _cx| AllExpressChartsGalleryView {
        renderer: Renderer2D::Vello,
    });
    cx.run_until_parked();
    cx.update_window(win_vello.into(), |_, window, _| window.remove_window())
        .expect("close Vello gallery test window");

    // 2. Native GPUI PathBuilder canvas fallback path
    let win_canvas = cx.add_window(|_window, _cx| AllExpressChartsGalleryView {
        renderer: Renderer2D::Legacy,
    });
    cx.run_until_parked();
    cx.update_window(win_canvas.into(), |_, window, _| window.remove_window())
        .expect("close Legacy canvas gallery test window");

    // 3. Verify accessibility bridge conversion
    let summary = sankey(&["Source", "Sink"], &[(0, 1, 50.0)])
        .title("Flow Bridge")
        .build()
        .unwrap()
        .accessibility_summary();
    let snap = summary.to_bridge_snapshot("express-sankey-a11y");
    assert_eq!(snap.nodes.len(), 1);
    assert_eq!(snap.nodes[0].role, AriaRole::Img);
    assert_eq!(snap.nodes[0].label.as_ref(), "Flow Bridge");
}
