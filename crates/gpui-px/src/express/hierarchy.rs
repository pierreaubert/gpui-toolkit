//! Hierarchical layout chart builders: `sunburst`, `icicle`, `pack`, `tree`, and `dendrogram`.

use super::common::{
    DrawPrimitive, ExpressStyle, PreparedExpressChart, TextAnchor, d3_color_to_u32,
    d3_path_to_subpaths, darken_u32, impl_express_builder_methods, impl_express_chart,
    palette_color, svg_path_to_subpaths,
};
use crate::error::ChartError;
use crate::{
    ChartAccessibilitySummary, ColorScale, TreemapNode, finite_range_owned, format_range,
    validate_data_array, validate_data_length,
};
use d3rs::hierarchy::{
    ClusterLayout, HierarchyNode, PackLayout, PartitionLayout, TreeLayout, stratify,
};
use d3rs::shape::{Arc as D3Arc, ArcDatum};
use gpui::IntoElement;
use std::cell::RefCell;
use std::f64::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Shared HierarchyInputNode
// ---------------------------------------------------------------------------

/// Shared hierarchical input node for `sunburst`, `icicle`, `pack`, `tree`, and `dendrogram`.
#[derive(Debug, Clone, PartialEq)]
pub struct HierarchyInputNode {
    /// Display name of this node.
    pub name: String,
    /// Intrinsic value of this node (summed bottom-up across descendants).
    pub value: f64,
    /// Child subtrees.
    pub children: Vec<HierarchyInputNode>,
}

impl HierarchyInputNode {
    /// Create a leaf or root node with a name and intrinsic value.
    pub fn new(name: impl Into<String>, value: f64) -> Self {
        Self {
            name: name.into(),
            value,
            children: Vec::new(),
        }
    }

    /// Create an internal branch node (`value = 0.0`) with children.
    pub fn branch(
        name: impl Into<String>,
        children: impl IntoIterator<Item = HierarchyInputNode>,
    ) -> Self {
        Self {
            name: name.into(),
            value: 0.0,
            children: children.into_iter().collect(),
        }
    }

    /// Append a child subtree (fluent builder).
    pub fn add_child(mut self, child: HierarchyInputNode) -> Self {
        self.children.push(child);
        self
    }

    /// Append multiple child subtrees (fluent builder).
    pub fn children(mut self, children: impl IntoIterator<Item = HierarchyInputNode>) -> Self {
        self.children.extend(children);
        self
    }

    /// Returns `true` when this node has no children.
    pub fn is_leaf(&self) -> bool {
        self.children.is_empty()
    }

    /// Total subtree value (sum of all `value` fields).
    pub fn total_value(&self) -> f64 {
        self.value + self.children.iter().map(Self::total_value).sum::<f64>()
    }

    /// Total number of nodes in the subtree.
    pub fn node_count(&self) -> usize {
        1 + self.children.iter().map(Self::node_count).sum::<usize>()
    }

    /// Construct a [`HierarchyInputNode`] tree from flat tabular `(id, parent_id, value)` columns
    /// using `d3rs::hierarchy::stratify` (`d3.stratify()`).
    pub fn from_stratify<SId, SParent>(
        ids: &[SId],
        parent_ids: &[Option<SParent>],
        values: &[f64],
    ) -> Result<Self, ChartError>
    where
        SId: AsRef<str>,
        SParent: AsRef<str>,
    {
        if ids.is_empty() {
            return Err(ChartError::EmptyData { field: "ids" });
        }
        validate_data_length(ids.len(), parent_ids.len(), "ids", "parent_ids")?;
        validate_data_length(ids.len(), values.len(), "ids", "values")?;
        validate_data_array(values, "values")?;
        if values.iter().any(|&v| v < 0.0) {
            return Err(ChartError::InvalidData {
                field: "values",
                reason: "stratify node values must be non-negative",
            });
        }

        #[derive(Clone)]
        struct FlatRow {
            id: String,
            parent: Option<String>,
            value: f64,
        }

        let rows: Vec<FlatRow> = (0..ids.len())
            .map(|i| FlatRow {
                id: ids[i].as_ref().to_string(),
                parent: parent_ids[i]
                    .as_ref()
                    .map(|p| p.as_ref().to_string())
                    .filter(|p| !p.is_empty()),
                value: values[i],
            })
            .collect();

        let d3_root = stratify(rows, |r| r.id.clone(), |r| r.parent.clone()).map_err(|_| {
            ChartError::InvalidData {
                field: "parent_ids",
                reason: "stratify failed (duplicate id, missing parent, multiple roots, or cycle)",
            }
        })?;

        fn convert_from_d3(rc: &Rc<RefCell<HierarchyNode<FlatRow>>>) -> HierarchyInputNode {
            let b = rc.borrow();
            let children = b
                .children
                .as_ref()
                .map_or_else(Vec::new, |ch| ch.iter().map(convert_from_d3).collect());
            HierarchyInputNode {
                name: b.data.id.clone(),
                value: b.data.value,
                children,
            }
        }

        Ok(convert_from_d3(&d3_root))
    }
}

impl From<&TreemapNode> for HierarchyInputNode {
    fn from(node: &TreemapNode) -> Self {
        Self {
            name: node.name.clone(),
            value: node.value,
            children: node.children.iter().map(Self::from).collect(),
        }
    }
}

impl From<TreemapNode> for HierarchyInputNode {
    fn from(node: TreemapNode) -> Self {
        Self::from(&node)
    }
}

#[derive(Clone, Debug)]
struct NodePayload {
    name: String,
    raw_value: f64,
    branch_index: usize,
    is_leaf: bool,
}

struct BuiltD3Hierarchy {
    root: Rc<RefCell<HierarchyNode<NodePayload>>>,
    node_count: usize,
    leaf_values: Vec<f64>,
    leaf_labels: Vec<String>,
}

fn build_d3_hierarchy(
    root: &HierarchyInputNode,
    require_positive_total: bool,
) -> Result<BuiltD3Hierarchy, ChartError> {
    fn validate_rec(
        node: &HierarchyInputNode,
        count: &mut usize,
        leaf_values: &mut Vec<f64>,
        leaf_labels: &mut Vec<String>,
    ) -> Result<(), ChartError> {
        if node.name.trim().is_empty() {
            return Err(ChartError::InvalidData {
                field: "root",
                reason: "hierarchy node names must not be empty",
            });
        }
        if !node.value.is_finite() || node.value < 0.0 {
            return Err(ChartError::InvalidData {
                field: "node",
                reason: "hierarchy node values must be finite and non-negative",
            });
        }
        *count += 1;
        if node.is_leaf() {
            leaf_values.push(node.value);
            leaf_labels.push(node.name.clone());
        }
        for child in &node.children {
            validate_rec(child, count, leaf_values, leaf_labels)?;
        }
        Ok(())
    }

    let mut node_count = 0usize;
    let mut leaf_values = Vec::new();
    let mut leaf_labels = Vec::new();
    validate_rec(root, &mut node_count, &mut leaf_values, &mut leaf_labels)?;

    let total = root.total_value();
    if !total.is_finite() || (require_positive_total && total <= 0.0) {
        return Err(ChartError::InvalidData {
            field: "root",
            reason: "hierarchy total value must be finite and positive",
        });
    }

    fn build_rec(
        input: &HierarchyInputNode,
        depth: usize,
        branch_index: usize,
    ) -> Rc<RefCell<HierarchyNode<NodePayload>>> {
        let rc = HierarchyNode::new(NodePayload {
            name: input.name.clone(),
            raw_value: input.value,
            branch_index,
            is_leaf: input.is_leaf(),
        });
        rc.borrow_mut().depth = depth;
        if !input.children.is_empty() {
            let mut ch_vec = Vec::with_capacity(input.children.len());
            for (idx, ch_in) in input.children.iter().enumerate() {
                let b_idx = if depth == 0 { idx } else { branch_index };
                let ch_rc = build_rec(ch_in, depth + 1, b_idx);
                ch_rc.borrow_mut().parent = Some(Rc::downgrade(&rc));
                ch_vec.push(ch_rc);
            }
            rc.borrow_mut().children = Some(ch_vec);
        }
        rc
    }

    let d3_root = build_rec(root, 0, 0);
    let d3_root = if total > 0.0 {
        HierarchyNode::try_sum(d3_root, |d| {
            // Match TreemapNode semantics: leaf contributes `raw_value`; when an internal node has
            // positive children sum, avoid double-counting unless its children sum to 0.
            if d.is_leaf { d.raw_value } else { 0.0 }
        })
        .map_err(|_| ChartError::InvalidData {
            field: "root",
            reason: "hierarchy sum validation failed",
        })?
    } else {
        HierarchyNode::count(d3_root)
    };

    // Fallback if only the root had a positive value (`children` all 0 or leaf root):
    if d3_root.borrow().value.unwrap_or(0.0) <= 0.0 && total > 0.0 {
        let d3_root = HierarchyNode::sum(d3_root, |d| d.raw_value);
        return Ok(BuiltD3Hierarchy {
            root: d3_root,
            node_count,
            leaf_values,
            leaf_labels,
        });
    }

    Ok(BuiltD3Hierarchy {
        root: d3_root,
        node_count,
        leaf_values,
        leaf_labels,
    })
}

fn hierarchy_color(
    branch_index: usize,
    depth: usize,
    max_depth: usize,
    custom_colors: Option<&[u32]>,
    color_scale: Option<&ColorScale>,
) -> u32 {
    if let Some(scale) = color_scale {
        let t = if max_depth == 0 {
            0.5
        } else {
            depth as f64 / max_depth as f64
        };
        return d3_color_to_u32(scale.map(t));
    }
    let base = palette_color(custom_colors, branch_index);
    if depth <= 1 {
        base
    } else {
        let c = d3rs::color::D3Color::from_hex(base);
        let blend = ((depth - 1) as f32 * 0.14).clamp(0.0, 0.48);
        d3_color_to_u32(d3rs::color::D3Color {
            r: c.r + (1.0 - c.r) * blend,
            g: c.g + (1.0 - c.g) * blend,
            b: c.b + (1.0 - c.b) * blend,
            a: 1.0,
        })
    }
}

// ---------------------------------------------------------------------------
// 1. Sunburst Chart (Radial Partition)
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for radial Sunburst hierarchy charts.
#[derive(Clone)]
pub struct SunburstBuilder {
    root: HierarchyInputNode,
    hole_fraction: f64,
    pad_angle: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    style: ExpressStyle,
}

/// Built, validated Sunburst chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct SunburstChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(SunburstBuilder);
impl_express_chart!(SunburstChart);

/// Create a radial Sunburst chart builder from a [`HierarchyInputNode`] root.
#[track_caller]
pub fn sunburst(root: &HierarchyInputNode) -> SunburstBuilder {
    SunburstBuilder {
        root: root.clone(),
        hole_fraction: 0.16,
        pad_angle: 0.008,
        show_labels: true,
        colors: None,
        color_scale: None,
        style: ExpressStyle::with_defaults(0.90, false),
    }
}

impl SunburstBuilder {
    /// Set center hole fraction in `[0.0, 0.85]` (default `0.16`).
    pub fn hole(mut self, fraction: f64) -> Self {
        self.hole_fraction = fraction.clamp(0.0, 0.85);
        self
    }

    /// Set angular padding in radians between sibling sectors.
    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = angle;
        self
    }

    /// Toggle sector text labels (default `true`).
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Set custom categorical branch colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Color rings by depth using a [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Return structured accessibility metadata for this Sunburst chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "sunburst",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.root.node_count(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: vec![self.root.name.clone()],
            description: "Invalid Sunburst chart".to_string(),
        }
    }

    /// Validate hierarchy, run `d3rs::hierarchy::PartitionLayout` onto radial `Arc`s, and build [`SunburstChart`].
    pub fn build(self) -> Result<SunburstChart, ChartError> {
        if !self.pad_angle.is_finite() || self.pad_angle < 0.0 {
            return Err(ChartError::InvalidData {
                field: "pad_angle",
                reason: "sunburst pad_angle must be finite and non-negative",
            });
        }
        let BuiltD3Hierarchy {
            root: d3_root,
            node_count,
            leaf_values,
            leaf_labels,
        } = build_d3_hierarchy(&self.root, true)?;
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;

        let cx = f64::from(plot_w) * 0.5;
        let cy = f64::from(plot_h) * 0.5;
        let outer_r = (f64::from(plot_w.min(plot_h)) * 0.5 - 16.0).max(20.0);
        let inner_hole = outer_r * self.hole_fraction;

        let rects = PartitionLayout::new()
            .size((TAU, outer_r - inner_hole))
            .try_layout(d3_root)
            .map_err(|_| ChartError::InvalidData {
                field: "root",
                reason: "sunburst partition layout failed validation",
            })?;

        let max_depth = rects.iter().map(|r| r.depth).max().unwrap_or(0);
        let skip_root = max_depth > 0 && self.hole_fraction > 0.0;
        let radial_shift = if skip_root {
            rects
                .iter()
                .find(|r| r.depth == 0)
                .map_or(0.0, |r| r.y1 - r.y0)
        } else {
            0.0
        };
        let radial_scale = if outer_r - inner_hole - radial_shift > 1e-6 {
            (outer_r - inner_hole) / (outer_r - inner_hole - radial_shift)
        } else {
            1.0
        };

        let arc_gen = D3Arc::new().center(cx, cy);
        let mut prims = Vec::new();

        for r in &rects {
            if skip_root && r.depth == 0 {
                continue;
            }
            let a0 = r.x0;
            let a1 = r.x1;
            if a1 - a0 <= 1e-5 {
                continue;
            }
            let r0 = inner_hole + ((r.y0 - radial_shift).max(0.0)) * radial_scale;
            let r1 = (inner_hole + ((r.y1 - radial_shift).max(0.0)) * radial_scale - 1.0)
                .max(r0 + 1.5);

            let nb = r.node.borrow();
            let color = hierarchy_color(
                nb.data.branch_index,
                r.depth,
                max_depth,
                self.colors.as_deref(),
                self.color_scale.as_ref(),
            );
            let datum = ArcDatum::new()
                .inner_radius(r0)
                .outer_radius(r1)
                .start_angle(a0)
                .end_angle(a1)
                .pad_angle(self.pad_angle.min((a1 - a0) * 0.25));
            let d3_path = arc_gen.generate(&datum);
            let mut d_str = String::new();
            d3_path.write_svg_string_rounded(2, &mut d_str);
            let subpaths = d3_path_to_subpaths(&d3_path, 0.6);

            prims.push(DrawPrimitive::SvgPath {
                d: d_str,
                subpaths,
                fill: Some((color, self.style.opacity)),
                stroke: Some((0xffffff, 1.0, 0.92)),
                title: Some(format!("{}: {:.3}", nb.data.name, r.value)),
            });

            let arc_len = f64::midpoint(r0, r1) * (a1 - a0);
            if self.show_labels && (r1 - r0) >= 16.0 && arc_len >= 28.0 {
                let mid_a = f64::midpoint(a0, a1) - PI * 0.5;
                let mid_r = f64::midpoint(r0, r1);
                prims.push(DrawPrimitive::Text {
                    x: cx + mid_r * mid_a.cos(),
                    y: cy + mid_r * mid_a.sin(),
                    text: nb.data.name.clone(),
                    font_size: 9.5,
                    color: 0x0f172a,
                    opacity: 1.0,
                    anchor: TextAnchor::Middle,
                });
            }
        }

        let value_range = finite_range_owned(leaf_values);
        let name = self.style.title.as_deref().unwrap_or("Sunburst chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "sunburst",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: node_count,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: leaf_labels,
            description: format!(
                "{name}: radial sunburst chart with {node_count} nodes (max depth {max_depth}). {}.",
                format_range("Leaf value", value_range)
            ),
        };

        Ok(SunburstChart {
            prepared: PreparedExpressChart {
                chart_class: "sunburst",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar: None,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 2. Icicle Chart (Rectangular Partition)
// ---------------------------------------------------------------------------

/// Layout orientation for rectangular [`IcicleBuilder`] partition charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IcicleOrientation {
    /// Root at left, depth progressing left-to-right (default).
    #[default]
    Horizontal,
    /// Root at top, depth progressing top-to-bottom.
    Vertical,
}

/// Fluent Plotly Express-style builder for rectangular Icicle partition charts.
#[derive(Clone)]
pub struct IcicleBuilder {
    root: HierarchyInputNode,
    orientation: IcicleOrientation,
    padding: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    style: ExpressStyle,
}

/// Built, validated Icicle chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct IcicleChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(IcicleBuilder);
impl_express_chart!(IcicleChart);

/// Create a rectangular Icicle partition chart builder from a [`HierarchyInputNode`] root.
#[track_caller]
pub fn icicle(root: &HierarchyInputNode) -> IcicleBuilder {
    IcicleBuilder {
        root: root.clone(),
        orientation: IcicleOrientation::Horizontal,
        padding: 1.5,
        show_labels: true,
        colors: None,
        color_scale: None,
        style: ExpressStyle::with_defaults(0.90, false),
    }
}

impl IcicleBuilder {
    /// Set partition orientation (`Horizontal` left-to-right or `Vertical` top-to-bottom).
    pub fn orientation(mut self, orientation: IcicleOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Set pixel padding between partition cells (`>= 0.0`, default `1.5`).
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding;
        self
    }

    /// Toggle cell text labels (default `true`).
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Set custom categorical branch colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Color partition levels using a [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Return structured accessibility metadata for this Icicle chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "icicle",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.root.node_count(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: vec![self.root.name.clone()],
            description: "Invalid Icicle chart".to_string(),
        }
    }

    /// Validate hierarchy, run `d3rs::hierarchy::PartitionLayout`, and build [`IcicleChart`].
    pub fn build(self) -> Result<IcicleChart, ChartError> {
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::InvalidData {
                field: "padding",
                reason: "icicle padding must be finite and non-negative",
            });
        }
        let BuiltD3Hierarchy {
            root: d3_root,
            node_count,
            leaf_values,
            leaf_labels,
        } = build_d3_hierarchy(&self.root, true)?;
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;

        let margin = 12.0_f64;
        let avail_w = (f64::from(plot_w) - 2.0 * margin).max(16.0);
        let avail_h = (f64::from(plot_h) - 2.0 * margin).max(16.0);

        let part_size = match self.orientation {
            IcicleOrientation::Vertical => (avail_w, avail_h),
            IcicleOrientation::Horizontal => (avail_h, avail_w),
        };

        let rects = PartitionLayout::new()
            .size(part_size)
            .padding(self.padding)
            .try_layout(d3_root)
            .map_err(|_| ChartError::InvalidData {
                field: "root",
                reason: "icicle partition layout failed validation",
            })?;

        let max_depth = rects.iter().map(|r| r.depth).max().unwrap_or(0);
        let mut prims = Vec::new();

        for r in &rects {
            let (x0, y0, x1, y1) = match self.orientation {
                IcicleOrientation::Vertical => {
                    (margin + r.x0, margin + r.y0, margin + r.x1, margin + r.y1)
                }
                IcicleOrientation::Horizontal => {
                    (margin + r.y0, margin + r.x0, margin + r.y1, margin + r.x1)
                }
            };
            let w = (x1 - x0).max(0.0);
            let h = (y1 - y0).max(0.0);
            if w <= 0.5 || h <= 0.5 {
                continue;
            }

            let nb = r.node.borrow();
            let color = hierarchy_color(
                nb.data.branch_index,
                r.depth,
                max_depth,
                self.colors.as_deref(),
                self.color_scale.as_ref(),
            );
            let border = darken_u32(color, 0.72);
            prims.push(DrawPrimitive::Rect {
                x: x0,
                y: y0,
                w,
                h,
                rx: 2.0,
                fill: Some((color, self.style.opacity)),
                stroke: Some((border, 0.8, 0.9)),
                title: Some(format!("{}: {:.3}", nb.data.name, r.value)),
            });

            if self.show_labels && w >= 32.0 && h >= 14.0 {
                prims.push(DrawPrimitive::Text {
                    x: x0 + w * 0.5,
                    y: y0 + h * 0.5,
                    text: nb.data.name.clone(),
                    font_size: 10.0,
                    color: 0x0f172a,
                    opacity: 1.0,
                    anchor: TextAnchor::Middle,
                });
            }
        }

        let value_range = finite_range_owned(leaf_values);
        let name = self.style.title.as_deref().unwrap_or("Icicle chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "icicle",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: node_count,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: leaf_labels,
            description: format!(
                "{name}: {:?} icicle partition chart with {node_count} nodes. {}.",
                self.orientation,
                format_range("Leaf value", value_range)
            ),
        };

        Ok(IcicleChart {
            prepared: PreparedExpressChart {
                chart_class: "icicle",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar: None,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 3. Circle Packing Chart (`PackLayout`)
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for nested tangent Circle Packing charts.
#[derive(Clone)]
pub struct PackBuilder {
    root: HierarchyInputNode,
    padding: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    color_scale: Option<ColorScale>,
    style: ExpressStyle,
}

/// Built, validated Circle Packing chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct PackChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(PackBuilder);
impl_express_chart!(PackChart);

/// Create a nested Circle Packing chart builder from a [`HierarchyInputNode`] root.
#[track_caller]
pub fn pack(root: &HierarchyInputNode) -> PackBuilder {
    PackBuilder {
        root: root.clone(),
        padding: 3.0,
        show_labels: true,
        colors: None,
        color_scale: None,
        style: ExpressStyle::with_defaults(0.85, false),
    }
}

impl PackBuilder {
    /// Set tangent sibling padding in pixels (`>= 0.0`, default `3.0`).
    pub fn padding(mut self, padding: f64) -> Self {
        self.padding = padding;
        self
    }

    /// Toggle leaf circle labels (default `true`).
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Set custom categorical colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Color circles by depth using a [`ColorScale`].
    pub fn color_scale(mut self, scale: ColorScale) -> Self {
        self.color_scale = Some(scale);
        self
    }

    /// Return structured accessibility metadata for this Circle Packing chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "pack",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.root.node_count(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: vec![self.root.name.clone()],
            description: "Invalid Pack chart".to_string(),
        }
    }

    /// Validate hierarchy, run Wang front-chain `d3rs::hierarchy::PackLayout`, and build [`PackChart`].
    pub fn build(self) -> Result<PackChart, ChartError> {
        if !self.padding.is_finite() || self.padding < 0.0 {
            return Err(ChartError::InvalidData {
                field: "padding",
                reason: "pack padding must be finite and non-negative",
            });
        }
        let BuiltD3Hierarchy {
            root: d3_root,
            node_count,
            leaf_values,
            leaf_labels,
        } = build_d3_hierarchy(&self.root, true)?;
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;

        let margin = 10.0_f64;
        let avail_w = (f64::from(plot_w) - 2.0 * margin).max(20.0);
        let avail_h = (f64::from(plot_h) - 2.0 * margin).max(20.0);

        let mut circles = PackLayout::new()
            .size((avail_w, avail_h))
            .padding(self.padding)
            .layout(d3_root);
        // Sort shallow-to-deep so parent enclosing circles paint behind children.
        circles.sort_by_key(|c| c.depth);
        let max_depth = circles.iter().map(|c| c.depth).max().unwrap_or(0);

        let mut prims = Vec::new();
        for c in &circles {
            if c.r <= 0.5 {
                continue;
            }
            let nb = c.node.borrow();
            let base_c = hierarchy_color(
                nb.data.branch_index,
                c.depth,
                max_depth,
                self.colors.as_deref(),
                self.color_scale.as_ref(),
            );
            let fill_alpha = if nb.data.is_leaf {
                self.style.opacity
            } else {
                0.16 + 0.08 * (c.depth as f32)
            };
            let stroke_c = darken_u32(base_c, 0.68);
            let cx = margin + c.x;
            let cy = margin + c.y;
            prims.push(DrawPrimitive::Circle {
                cx,
                cy,
                r: c.r,
                fill: Some((base_c, fill_alpha.clamp(0.10, 0.96))),
                stroke: Some((stroke_c, 1.2, 0.92)),
                title: Some(format!("{}: {:.3}", nb.data.name, c.value)),
            });

            if self.show_labels && nb.data.is_leaf && c.r >= 14.0 {
                prims.push(DrawPrimitive::Text {
                    x: cx,
                    y: cy,
                    text: nb.data.name.clone(),
                    font_size: 9.5,
                    color: 0x0f172a,
                    opacity: 1.0,
                    anchor: TextAnchor::Middle,
                });
            }
        }

        let value_range = finite_range_owned(leaf_values);
        let name = self.style.title.as_deref().unwrap_or("Circle packing chart");
        let summary = ChartAccessibilitySummary {
            chart_type: "pack",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: node_count,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: leaf_labels,
            description: format!(
                "{name}: nested tangent circle-packing chart with {node_count} circles. {}.",
                format_range("Leaf value", value_range)
            ),
        };

        Ok(PackChart {
            prepared: PreparedExpressChart {
                chart_class: "pack",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar: None,
                summary,
            },
        })
    }
}

// ---------------------------------------------------------------------------
// 4. Tidy Tree & Cluster Dendrogram (`TreeLayout` & `ClusterLayout`)
// ---------------------------------------------------------------------------

/// Geometric orientation for [`TreeBuilder`] (`tree` and `dendrogram`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TreeOrientation {
    /// Root at left, branches flowing left-to-right (default).
    #[default]
    LeftRight,
    /// Root at top, branches flowing top-to-bottom.
    TopDown,
    /// Root at center, branches radiating `0..2π`.
    Radial,
}

/// Fluent Plotly Express-style builder for Tidy Trees (`tree`) and Cluster Dendrograms (`dendrogram`).
#[derive(Clone)]
pub struct TreeBuilder {
    root: HierarchyInputNode,
    cluster: bool,
    orientation: TreeOrientation,
    node_radius: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    style: ExpressStyle,
}

/// Built, validated Tree or Dendrogram chart implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct TreeChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(TreeBuilder);
impl_express_chart!(TreeChart);

/// Create a Tidy Tree diagram builder (`d3.tree()`) from a [`HierarchyInputNode`] root.
#[track_caller]
pub fn tree(root: &HierarchyInputNode) -> TreeBuilder {
    TreeBuilder {
        root: root.clone(),
        cluster: false,
        orientation: TreeOrientation::LeftRight,
        node_radius: 4.5,
        show_labels: true,
        colors: None,
        style: ExpressStyle::with_defaults(0.95, false),
    }
}

/// Create a Cluster Dendrogram builder (`d3.cluster()`, aligning all leaves at equal depth).
#[track_caller]
pub fn dendrogram(root: &HierarchyInputNode) -> TreeBuilder {
    let mut b = tree(root);
    b.cluster = true;
    b
}

impl TreeBuilder {
    /// Set tree layout orientation (`LeftRight`, `TopDown`, or `Radial`).
    pub fn orientation(mut self, orientation: TreeOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Set node badge circle radius in pixels (`> 0.0`, default `4.5`).
    pub fn node_radius(mut self, radius: f64) -> Self {
        self.node_radius = radius;
        self
    }

    /// Toggle node text labels (default `true`).
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Set custom categorical branch colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Set single uniform color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.colors = Some(vec![color]);
        self
    }

    /// Return structured accessibility metadata for this tree/dendrogram chart.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: if self.cluster { "dendrogram" } else { "tree" },
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.root.node_count(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: vec![self.root.name.clone()],
            description: "Invalid tree chart".to_string(),
        }
    }

    /// Validate hierarchy, run `TreeLayout` or `ClusterLayout`, and build [`TreeChart`].
    pub fn build(self) -> Result<TreeChart, ChartError> {
        if !self.node_radius.is_finite() || self.node_radius <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "node_radius",
                reason: "tree node_radius must be finite and positive",
            });
        }
        let BuiltD3Hierarchy {
            root: d3_root,
            node_count,
            leaf_values,
            leaf_labels,
        } = build_d3_hierarchy(&self.root, false)?;
        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;

        let pw = f64::from(plot_w);
        let ph = f64::from(plot_h);
        let pad_x = 68.0_f64.min(pw * 0.22);
        let pad_y = 32.0_f64.min(ph * 0.20);
        let cx = pw * 0.5;
        let cy = ph * 0.5;
        let radial_r = (pw.min(ph) * 0.5 - 48.0).max(20.0);

        // `TreeLayout` and `ClusterLayout` set `node.x` = breadth across siblings `[0..size.0]`
        // and `node.y` = depth from root `[0..size.1]`.
        let layout_size = match self.orientation {
            TreeOrientation::TopDown => ((pw - 2.0 * pad_x).max(16.0), (ph - 2.0 * pad_y).max(16.0)),
            TreeOrientation::LeftRight => {
                ((ph - 2.0 * pad_y).max(16.0), (pw - 2.0 * pad_x).max(16.0))
            }
            TreeOrientation::Radial => (TAU, radial_r),
        };

        if self.cluster {
            ClusterLayout::new()
                .size(layout_size)
                .try_layout(d3_root.clone())
                .map_err(|_| ChartError::InvalidData {
                    field: "root",
                    reason: "dendrogram ClusterLayout failed validation",
                })?;
        } else {
            TreeLayout::new()
                .size(layout_size)
                .try_layout(d3_root.clone())
                .map_err(|_| ChartError::InvalidData {
                    field: "root",
                    reason: "tidy TreeLayout failed validation",
                })?;
        }

        let map_coords = |breadth: f64, depth_coord: f64| -> (f64, f64) {
            match self.orientation {
                TreeOrientation::TopDown => (pad_x + breadth, pad_y + depth_coord),
                TreeOrientation::LeftRight => (pad_x + depth_coord, pad_y + breadth),
                TreeOrientation::Radial => {
                    let ang = breadth - PI * 0.5;
                    (cx + depth_coord * ang.cos(), cy + depth_coord * ang.sin())
                }
            }
        };

        // Collect all nodes & parent-child links in pre-order.
        let mut nodes_flat = Vec::with_capacity(node_count);
        HierarchyNode::each(d3_root, |rc| nodes_flat.push(rc));

        let mut prims = Vec::new();

        // 1. Cubic Bézier link curves
        for rc in &nodes_flat {
            let b = rc.borrow();
            if let Some(children) = &b.children {
                let (sx, sy) = map_coords(b.x, b.y);
                for ch in children {
                    let cb = ch.borrow();
                    let (tx, ty) = map_coords(cb.x, cb.y);
                    let d = match self.orientation {
                        TreeOrientation::LeftRight => {
                            let mx = f64::midpoint(sx, tx);
                            format!("M{sx:.2},{sy:.2}C{mx:.2},{sy:.2},{mx:.2},{ty:.2},{tx:.2},{ty:.2}")
                        }
                        TreeOrientation::TopDown => {
                            let my = f64::midpoint(sy, ty);
                            format!("M{sx:.2},{sy:.2}C{sx:.2},{my:.2},{tx:.2},{my:.2},{tx:.2},{ty:.2}")
                        }
                        TreeOrientation::Radial => {
                            let a0 = b.x - PI * 0.5;
                            let a1 = cb.x - PI * 0.5;
                            let mr = f64::midpoint(b.y, cb.y);
                            let c0x = cx + mr * a0.cos();
                            let c0y = cy + mr * a0.sin();
                            let c1x = cx + mr * a1.cos();
                            let c1y = cy + mr * a1.sin();
                            format!(
                                "M{sx:.2},{sy:.2}C{c0x:.2},{c0y:.2},{c1x:.2},{c1y:.2},{tx:.2},{ty:.2}"
                            )
                        }
                    };
                    let subpaths = svg_path_to_subpaths(&d);
                    let link_c = palette_color(self.colors.as_deref(), cb.data.branch_index);
                    prims.push(DrawPrimitive::SvgPath {
                        d,
                        subpaths,
                        fill: None,
                        stroke: Some((link_c, 1.5, 0.58)),
                        title: Some(format!("{} -> {}", b.data.name, cb.data.name)),
                    });
                }
            }
        }

        // 2. Node badges & labels
        for rc in &nodes_flat {
            let b = rc.borrow();
            let (nx, ny) = map_coords(b.x, b.y);
            let base_c = palette_color(self.colors.as_deref(), b.data.branch_index);
            let (fill_c, stroke_c) = if b.data.is_leaf {
                (base_c, darken_u32(base_c, 0.68))
            } else {
                (0xffffff, base_c)
            };
            prims.push(DrawPrimitive::Circle {
                cx: nx,
                cy: ny,
                r: self.node_radius,
                fill: Some((fill_c, 1.0)),
                stroke: Some((stroke_c, 1.8, 1.0)),
                title: Some(b.data.name.clone()),
            });

            if self.show_labels {
                let (lx, ly, anchor) = match self.orientation {
                    TreeOrientation::LeftRight => {
                        if b.data.is_leaf {
                            (nx + self.node_radius + 5.0, ny, TextAnchor::Start)
                        } else {
                            (nx - self.node_radius - 5.0, ny, TextAnchor::End)
                        }
                    }
                    TreeOrientation::TopDown => {
                        if b.data.is_leaf {
                            (nx, ny + self.node_radius + 11.0, TextAnchor::Middle)
                        } else {
                            (nx, ny - self.node_radius - 8.0, TextAnchor::Middle)
                        }
                    }
                    TreeOrientation::Radial => {
                        let ang = b.x - PI * 0.5;
                        let offset = self.node_radius + 7.0;
                        let anchor = if ang.cos() >= 0.0 {
                            TextAnchor::Start
                        } else {
                            TextAnchor::End
                        };
                        (nx + offset * ang.cos(), ny + offset * ang.sin(), anchor)
                    }
                };
                prims.push(DrawPrimitive::Text {
                    x: lx,
                    y: ly,
                    text: b.data.name.clone(),
                    font_size: 9.8,
                    color: 0x1e293b,
                    opacity: 1.0,
                    anchor,
                });
            }
        }

        let chart_kind = if self.cluster { "dendrogram" } else { "tree" };
        let value_range = finite_range_owned(leaf_values);
        let name = self.style.title.as_deref().unwrap_or(if self.cluster {
            "Dendrogram"
        } else {
            "Tree chart"
        });
        let summary = ChartAccessibilitySummary {
            chart_type: chart_kind,
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: node_count,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: leaf_labels,
            description: format!(
                "{name}: {:?} {chart_kind} diagram with {node_count} nodes.",
                self.orientation
            ),
        };

        Ok(TreeChart {
            prepared: PreparedExpressChart {
                chart_class: chart_kind,
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: Arc::from([]),
                colorbar: None,
                summary,
            },
        })
    }
}
