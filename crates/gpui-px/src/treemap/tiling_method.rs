use super::Treemap;
use super::tile::tile_binary;
use super::tile::tile_dice;
use super::tile::tile_slice;
use super::tile::tile_slice_dice;
use super::tile::tile_squarify;
use super::treemap_node::TreemapNode;
use super::treemap_rect::TreemapRect;
use super::types::TilingMethod;
use crate::{ChartSize, DEFAULT_HEIGHT, DEFAULT_WIDTH};

/// Create a treemap chart from hierarchical data.
///
/// # Arguments
/// * `root` - Root node of the hierarchy
///
/// # Example
/// ```ignore
/// let root = TreemapNode::new("Sales", 0.0)
///     .add_child(TreemapNode::new("East", 45.0))
///     .add_child(TreemapNode::new("West", 55.0));
///
/// let chart = treemap(&root)
///     .title("Regional Sales")
///     .build()
///     .unwrap();
/// ```
#[track_caller]
pub fn treemap(root: &TreemapNode) -> Treemap {
    Treemap {
        id: None,
        caller: std::panic::Location::caller(),
        root: root.clone(),
        title: None,
        tiling_method: TilingMethod::default(),
        padding: 1.0,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
        chart_size: ChartSize::default(),
        color_scheme: None,
        on_click: None,
        hover_enabled: true,
        design: None,
        renderer_2d: d3rs::render2d::Renderer2D::default(),
        vello_backend: d3rs::render2d::VelloBackend::default(),
    }
}

/// Compute treemap layout recursively.
pub(super) fn compute_treemap(
    node: &TreemapNode,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    method: TilingMethod,
    padding: f64,
    depth: usize,
    category_index: usize,
    results: &mut Vec<TreemapRect>,
) {
    let total_value = node.total_value();
    if total_value == 0.0 {
        return;
    }

    // Apply padding
    let px0 = x0 + padding;
    let py0 = y0 + padding;
    let px1 = x1 - padding;
    let py1 = y1 - padding;

    if px1 <= px0 || py1 <= py0 {
        return;
    }

    if node.is_leaf() {
        // Add leaf rectangle
        results.push(TreemapRect {
            x0: px0,
            y0: py0,
            x1: px1,
            y1: py1,
            name: node.name.clone(),
            value: node.value,
            depth,
            category_index,
        });
    } else {
        // Layout children based on tiling method. total_value is cached on each
        // node, so calling it repeatedly inside the tile helpers is cheap.
        let children = &node.children;

        let rects = match method {
            TilingMethod::Squarify => tile_squarify(children, px0, py0, px1, py1, total_value),
            TilingMethod::Binary => tile_binary(children, px0, py0, px1, py1, total_value),
            TilingMethod::Slice => tile_slice(children, px0, py0, px1, py1, total_value),
            TilingMethod::Dice => tile_dice(children, px0, py0, px1, py1, total_value),
            TilingMethod::SliceDice => {
                tile_slice_dice(children, px0, py0, px1, py1, total_value, depth)
            }
        };

        // Recursively process children
        for (i, (child, (cx0, cy0, cx1, cy1))) in children.iter().zip(rects.iter()).enumerate() {
            let child_category = if depth == 0 { i } else { category_index };
            compute_treemap(
                child,
                *cx0,
                *cy0,
                *cx1,
                *cy1,
                method,
                padding,
                depth + 1,
                child_category,
                results,
            );
        }
    }
}
