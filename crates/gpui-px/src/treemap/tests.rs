use super::tile::tile_dice;
use super::tile::tile_slice;
use super::tile::tile_squarify;
use super::tiling_method::{compute_treemap, treemap};
use super::treemap_node::TreemapNode;
use super::types::TilingMethod;
use super::{RectDrawData, treemap_canvas_handles};
use crate::{StaticSvgOptions, error::ChartError};
use std::collections::BTreeMap;
use std::rc::Rc;

#[test]
fn treemap_canvas_prepaint_reuses_retained_draw_data_and_groups() {
    let draw_data = Rc::<Vec<RectDrawData>>::default();
    let groups = Rc::<BTreeMap<(u32, u32, u32, u32), Vec<usize>>>::default();

    let (canvas_draw_data, canvas_groups) = treemap_canvas_handles(&draw_data, &groups);

    assert!(Rc::ptr_eq(&draw_data, &canvas_draw_data));
    assert!(Rc::ptr_eq(&groups, &canvas_groups));
}

#[test]
fn test_treemap_node_creation() {
    let node = TreemapNode::new("Test", 100.0);
    assert_eq!(node.name, "Test");
    assert_eq!(node.value, 100.0);
    assert_eq!(node.total_value(), 100.0);
    assert!(node.is_leaf());
}

#[test]
fn test_treemap_node_with_children() {
    let child1 = TreemapNode::new("Child1", 30.0);
    let child2 = TreemapNode::new("Child2", 70.0);
    let parent = TreemapNode::with_children("Parent", vec![child1, child2]);

    assert_eq!(parent.total_value(), 100.0);
    assert!(!parent.is_leaf());
}

#[test]
fn test_treemap_node_builder() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 20.0))
        .add_child(TreemapNode::new("B", 30.0))
        .add_child(TreemapNode::new("C", 50.0));

    assert_eq!(root.total_value(), 100.0);
    assert_eq!(root.children.len(), 3);
}

#[test]
fn test_treemap_total_value_cached() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 10.0))
        .add_child(TreemapNode::new("B", 20.0));
    // Multiple calls should return the same value and use the cache.
    assert_eq!(root.total_value(), 30.0);
    assert_eq!(root.total_value(), 30.0);
    assert_eq!(root.children[0].total_value(), 10.0);
    assert_eq!(root.children[0].total_value(), 10.0);
}

#[test]
fn test_treemap_zero_value() {
    let root = TreemapNode::new("Empty", 0.0);
    let result = treemap(&root).build();
    assert!(matches!(result, Err(ChartError::InvalidData { .. })));
}

#[test]
fn test_treemap_negative_dimensions() {
    let root = TreemapNode::new("Test", 100.0);
    let result = treemap(&root).size(-100.0, 400.0).build();
    assert!(matches!(result, Err(ChartError::InvalidDimension { .. })));
}

#[test]
fn test_treemap_successful_build() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 30.0))
        .add_child(TreemapNode::new("B", 70.0));

    let result = treemap(&root)
        .title("Test Treemap")
        .tiling_method(TilingMethod::Squarify)
        .padding(2.0)
        .build();

    result.unwrap();
}

#[test]
fn test_treemap_all_tiling_methods() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 25.0))
        .add_child(TreemapNode::new("B", 35.0))
        .add_child(TreemapNode::new("C", 40.0));

    for method in [
        TilingMethod::Squarify,
        TilingMethod::Binary,
        TilingMethod::Slice,
        TilingMethod::Dice,
        TilingMethod::SliceDice,
    ] {
        let result = treemap(&root).tiling_method(method).build();
        assert!(result.is_ok(), "Failed for method {method:?}");
    }
}

#[test]
fn test_treemap_nested_hierarchy() {
    let level2_a = TreemapNode::new("L2-A", 0.0)
        .add_child(TreemapNode::new("L3-A1", 10.0))
        .add_child(TreemapNode::new("L3-A2", 15.0));

    let level2_b = TreemapNode::new("L2-B", 0.0)
        .add_child(TreemapNode::new("L3-B1", 25.0))
        .add_child(TreemapNode::new("L3-B2", 50.0));

    let root = TreemapNode::new("Root", 0.0)
        .add_child(level2_a)
        .add_child(level2_b);

    assert_eq!(root.total_value(), 100.0);

    let result = treemap(&root).build();
    result.unwrap();
}

#[test]
fn test_tile_slice() {
    let nodes = vec![TreemapNode::new("A", 30.0), TreemapNode::new("B", 70.0)];

    let rects = tile_slice(&nodes, 0.0, 0.0, 100.0, 100.0, 100.0);
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0], (0.0, 0.0, 100.0, 30.0));
    assert_eq!(rects[1], (0.0, 30.0, 100.0, 100.0));
}

#[test]
fn test_tile_dice() {
    let nodes = vec![TreemapNode::new("A", 40.0), TreemapNode::new("B", 60.0)];

    let rects = tile_dice(&nodes, 0.0, 0.0, 100.0, 100.0, 100.0);
    assert_eq!(rects.len(), 2);
    assert_eq!(rects[0], (0.0, 0.0, 40.0, 100.0));
    assert_eq!(rects[1], (40.0, 0.0, 100.0, 100.0));
}

#[test]
fn test_builder_chaining() {
    let root = TreemapNode::new("Root", 100.0);
    let result = treemap(&root)
        .title("Chained")
        .tiling_method(TilingMethod::Binary)
        .padding(3.0)
        .size(800.0, 600.0)
        .build();

    result.unwrap();
}

#[test]
fn test_treemap_nan_value() {
    let root = TreemapNode::new("Root", f64::NAN);
    let result = treemap(&root).build();
    assert!(matches!(result, Err(ChartError::InvalidData { .. })));
}

#[test]
fn test_treemap_infinite_value() {
    let root = TreemapNode::new("Root", f64::INFINITY);
    let result = treemap(&root).build();
    assert!(matches!(result, Err(ChartError::InvalidData { .. })));
}

#[test]
fn test_treemap_zero_value_child() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 30.0))
        .add_child(TreemapNode::new("B", 0.0))
        .add_child(TreemapNode::new("C", 70.0));

    // Should build without panicking (zero-value child filtered)
    let result = treemap(&root).tiling_method(TilingMethod::Squarify).build();
    result.unwrap();
}

#[test]
fn test_treemap_all_zero_children() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 0.0))
        .add_child(TreemapNode::new("B", 0.0));

    let result = treemap(&root).build();
    assert!(matches!(result, Err(ChartError::InvalidData { .. })));
}

#[test]
fn test_tile_squarify_with_zero_value_children() {
    let children = vec![
        TreemapNode::new("A", 10.0),
        TreemapNode::new("B", 0.0),
        TreemapNode::new("C", 0.0),
    ];

    let rects = tile_squarify(&children, 0.0, 0.0, 100.0, 100.0, 10.0);
    // Should not panic and should return at least the non-zero child's rect
    assert_eq!(rects.len(), children.len());
    assert_eq!(rects[1], (0.0, 0.0, 0.0, 0.0));
    assert!(rects.iter().all(|(x0, y0, x1, y1)| x0.is_finite()
        && y0.is_finite()
        && x1.is_finite()
        && y1.is_finite()));
}

#[test]
fn squarify_rectangles_stay_associated_with_declaration_order_children() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("Small", 10.0))
        .add_child(TreemapNode::new("Large", 90.0));
    let mut rects = Vec::new();

    compute_treemap(
        &root,
        0.0,
        0.0,
        100.0,
        100.0,
        TilingMethod::Squarify,
        0.0,
        0,
        0,
        &mut rects,
    );

    let area = |name: &str| {
        let rect = rects.iter().find(|rect| rect.name == name).unwrap();
        (rect.x1 - rect.x0) * (rect.y1 - rect.y0)
    };
    assert!(area("Small") < area("Large"));
}

#[test]
fn squarify_fills_the_parent_rectangle_across_multiple_rows() {
    let children = vec![
        TreemapNode::new("Large", 60.0),
        TreemapNode::new("Medium", 30.0),
        TreemapNode::new("Small", 10.0),
    ];
    let rects = tile_squarify(&children, 0.0, 0.0, 100.0, 100.0, 100.0);

    let total_area: f64 = rects
        .iter()
        .map(|(x0, y0, x1, y1)| (x1 - x0) * (y1 - y0))
        .sum();
    assert!((total_area - 10_000.0).abs() < 1e-9);
}

#[test]
fn test_treemap_responsive_size_defaults_and_fixed_opt_in() {
    let root = TreemapNode::new("Root", 100.0);

    crate::assert_default_chart_size(treemap(&root).chart_size);
    crate::assert_fixed_chart_size(treemap(&root).size(420.0, 260.0).chart_size, 420.0, 260.0);
    crate::assert_fill_chart_size(
        treemap(&root)
            .size(420.0, 260.0)
            .fill()
            .min_size(360.0, 240.0)
            .aspect_ratio(1.5)
            .chart_size,
        360.0,
        240.0,
        Some(1.5),
    );
}

#[test]
fn build_uses_single_canvas() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 30.0))
        .add_child(TreemapNode::new("B", 70.0));

    let result = treemap(&root)
        .title("Test Treemap")
        .tiling_method(TilingMethod::Squarify)
        .padding(2.0)
        .build();

    assert!(
        result.is_ok(),
        "treemap should build with single canvas: {:?}",
        result.err()
    );
}

#[test]
fn test_treemap_negative_root_value() {
    let root = TreemapNode::new("Root", -10.0);
    let result = treemap(&root).build();
    assert!(matches!(result, Err(ChartError::InvalidData { .. })));
}

#[test]
fn test_treemap_child_negative_value() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 30.0))
        .add_child(TreemapNode::new("B", -5.0));
    let result = treemap(&root).build();
    assert!(matches!(result, Err(ChartError::InvalidData { .. })));
}

#[test]
fn test_treemap_invalid_dimensions() {
    let root = TreemapNode::new("Root", 100.0);
    let result = treemap(&root).size(0.0, 400.0).build();
    assert!(matches!(
        result,
        Err(ChartError::InvalidDimension {
            field: "width",
            value: 0.0
        })
    ));
}

#[test]
fn test_treemap_builder_chain() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 30.0))
        .add_child(TreemapNode::new("B", 70.0));

    let clicked: std::rc::Rc<std::cell::RefCell<Option<(String, f64)>>> =
        std::rc::Rc::new(std::cell::RefCell::new(None));
    let clicked_for_handler = clicked.clone();
    let result = treemap(&root)
        .title("Chained")
        .tiling_method(TilingMethod::SliceDice)
        .padding(3.0)
        .size(800.0, 600.0)
        .hover(false)
        .on_click(move |name, value| {
            *clicked_for_handler.borrow_mut() = Some((name.to_string(), value));
        })
        .build();

    result.unwrap();
    assert!(clicked.borrow().is_none()); // handler not invoked during build
}

#[test]
fn test_treemap_color_scheme() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 30.0))
        .add_child(TreemapNode::new("B", 70.0));

    let result = treemap(&root)
        .color_scheme(d3rs::color::ColorScheme::category10())
        .build();
    result.unwrap();
}

#[test]
fn treemap_static_export_writes_rects_labels_and_title() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("East <A>", 30.0))
        .add_child(TreemapNode::new("West", 70.0));

    let svg = treemap(&root)
        .title("tree <map>")
        .padding(0.0)
        .tiling_method(TilingMethod::Dice)
        .to_svg_with_options(StaticSvgOptions::new(420.0, 260.0))
        .expect("treemap svg export should succeed");

    assert!(svg.contains("width=\"420\""));
    assert!(svg.contains("tree &lt;map&gt;"));
    assert!(svg.contains("class=\"gpui-px-treemap\""));
    assert_eq!(svg.matches("<rect").count(), 3);
    assert!(svg.contains("East &lt;A&gt;: 30.000"));
    assert!(svg.contains(">West<"));
    assert!(svg.contains("fill=\"#4e79a7\""));
}

#[test]
fn treemap_static_export_preserves_root_validation_errors() {
    let root = TreemapNode::new("Root", 0.0);
    let result = treemap(&root).to_svg();

    assert!(matches!(
        result,
        Err(ChartError::InvalidData {
            field: "root",
            reason: "Total value must be positive and finite"
        })
    ));
}

#[test]
fn treemap_static_export_preserves_node_validation_errors() {
    let root = TreemapNode::new("Root", 2.0)
        .add_child(TreemapNode::new("A", 1.0))
        .add_child(TreemapNode::new("B", -1.0));
    let result = treemap(&root).to_svg();

    assert!(matches!(
        result,
        Err(ChartError::InvalidData {
            field: "node",
            reason: "All node values must be finite and non-negative"
        })
    ));
}

#[test]
fn test_treemap_add_rect_to_path() {
    use gpui::PathBuilder;
    let mut builder = PathBuilder::fill();
    super::add_rect_to_path(&mut builder, 0.0, 0.0, 10.0, 20.0);
    let _ = builder.build();
}

#[test]
fn public_layout_is_deterministic_bounded_and_value_proportional() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(TreemapNode::new("A", 20.0))
        .add_child(TreemapNode::new("B", 30.0))
        .add_child(TreemapNode::new("C", 50.0));

    for method in [
        TilingMethod::Squarify,
        TilingMethod::Binary,
        TilingMethod::Slice,
        TilingMethod::Dice,
        TilingMethod::SliceDice,
    ] {
        let chart = treemap(&root).tiling_method(method).padding(0.0);
        let first = chart.layout(400.0, 200.0).expect("layout succeeds");
        let second = chart.layout(400.0, 200.0).expect("layout is repeatable");

        assert_eq!(first, second, "{method:?} must be deterministic");
        assert_eq!(first.len(), 3);
        for rect in &first {
            assert!(rect.x0 >= 0.0 && rect.y0 >= 0.0);
            assert!(rect.x1 <= 400.0 && rect.y1 <= 200.0);
            assert!(rect.x1 >= rect.x0 && rect.y1 >= rect.y0);
        }

        let total_area: f64 = first
            .iter()
            .map(|rect| (rect.x1 - rect.x0) * (rect.y1 - rect.y0))
            .sum();
        assert!((total_area - 80_000.0).abs() < 1e-6);
        for rect in &first {
            let area = (rect.x1 - rect.x0) * (rect.y1 - rect.y0);
            assert!((area / total_area - rect.value / 100.0).abs() < 1e-9);
        }
    }
}

#[test]
fn public_layout_preserves_depth_and_top_level_category() {
    let root = TreemapNode::new("Root", 0.0)
        .add_child(
            TreemapNode::new("Group A", 0.0)
                .add_child(TreemapNode::new("A1", 10.0))
                .add_child(TreemapNode::new("A2", 20.0)),
        )
        .add_child(TreemapNode::new("B", 70.0));

    let rects = treemap(&root)
        .padding(0.0)
        .layout(300.0, 200.0)
        .expect("layout succeeds");
    let a1 = rects.iter().find(|rect| rect.name == "A1").unwrap();
    let a2 = rects.iter().find(|rect| rect.name == "A2").unwrap();
    let b = rects.iter().find(|rect| rect.name == "B").unwrap();

    assert_eq!((a1.depth, a1.category_index), (2, 0));
    assert_eq!((a2.depth, a2.category_index), (2, 0));
    assert_eq!((b.depth, b.category_index), (1, 1));
}

#[test]
fn public_layout_rejects_invalid_viewport_padding_and_values() {
    let root = TreemapNode::new("Root", 1.0);
    for (width, height) in [
        (0.0, 100.0),
        (100.0, -1.0),
        (f64::NAN, 100.0),
        (100.0, f64::INFINITY),
    ] {
        assert!(matches!(
            treemap(&root).layout(width, height),
            Err(ChartError::InvalidDimension { .. })
        ));
    }

    assert!(matches!(
        treemap(&root).padding(-1.0).layout(100.0, 100.0),
        Err(ChartError::InvalidData {
            field: "padding",
            ..
        })
    ));
    assert!(matches!(
        treemap(&TreemapNode::new("Bad", -1.0)).layout(100.0, 100.0),
        Err(ChartError::InvalidData { .. })
    ));
}

#[test]
fn treemap_sibling_element_ids_do_not_collide_and_explicit_id_overrides() {
    let root = TreemapNode::new("Root", 100.0);
    let a = treemap(&root);
    let b = treemap(&root);
    assert_ne!(a.resolved_vello_id(), b.resolved_vello_id());

    let make = |title: &str| treemap(&root).title(title);
    assert_ne!(make("T1").resolved_vello_id(), make("T2").resolved_vello_id());

    let explicit = treemap(&root).id("custom-treemap");
    assert_eq!(
        explicit.resolved_vello_id(),
        gpui::ElementId::Name("custom-treemap".into())
    );
}

#[test]
fn treemap_single_overlay_hit_test_finds_matching_tile_and_ignores_misses() {
    let rgba = gpui::Rgba {
        r: 0.2,
        g: 0.4,
        b: 0.6,
        a: 0.8,
    };
    let rects = vec![
        RectDrawData {
            x0: 0.0,
            y0: 0.0,
            x1: 60.0,
            y1: 100.0,
            name: "West".to_string(),
            value: 60.0,
            fill: rgba,
            border: rgba,
        },
        RectDrawData {
            x0: 60.0,
            y0: 0.0,
            x1: 100.0,
            y1: 100.0,
            name: "East".to_string(),
            value: 40.0,
            fill: rgba,
            border: rgba,
        },
    ];
    let hit_west = super::hit_test_treemap_rect(&rects, 30.0, 50.0).expect("hits West");
    assert_eq!((hit_west.name.as_str(), hit_west.value), ("West", 60.0));
    let hit_east = super::hit_test_treemap_rect(&rects, 80.0, 50.0).expect("hits East");
    assert_eq!((hit_east.name.as_str(), hit_east.value), ("East", 40.0));
    assert!(super::hit_test_treemap_rect(&rects, -1.0, 50.0).is_none());
    assert!(super::hit_test_treemap_rect(&rects, 120.0, 50.0).is_none());
}

#[cfg(feature = "vello")]
#[test]
fn treemap_vello_scene_batches_rectangles_by_color_without_per_tile_commands() {
    let fill_a = gpui::Rgba {
        r: 0.1,
        g: 0.2,
        b: 0.3,
        a: 0.8,
    };
    let border_a = gpui::Rgba {
        r: 0.07,
        g: 0.14,
        b: 0.21,
        a: 1.0,
    };
    let fill_b = gpui::Rgba {
        r: 0.8,
        g: 0.3,
        b: 0.1,
        a: 0.8,
    };
    let border_b = gpui::Rgba {
        r: 0.56,
        g: 0.21,
        b: 0.07,
        a: 1.0,
    };
    let mut rectangles = Vec::new();
    for i in 0..20 {
        let x0 = f64::from(i) * 10.0;
        let (fill, border) = if i % 2 == 0 {
            (fill_a, border_a)
        } else {
            (fill_b, border_b)
        };
        rectangles.push((x0, 0.0, x0 + 9.0, 50.0, fill, border));
    }
    let scene = super::treemap_chart_scene(&rectangles, 200.0, 50.0, 200.0, 50.0);
    // 20 tiles across 2 colors => 2 fill cmds + 2 border cmds = 4 cmds (not 40!).
    assert_eq!(scene.commands().len(), 4);
}
