//! Flow and relational diagram builders: `sankey`, `chord`, and `network`.

use super::common::{
    DrawPrimitive, ExpressStyle, LegendEntry, PreparedExpressChart, TextAnchor,
    d3_path_to_subpaths, darken_u32, impl_express_builder_methods, impl_express_chart,
    palette_color, svg_path_to_subpaths,
};
use crate::error::ChartError;
use crate::{
    ChartAccessibilitySummary, finite_range_owned, format_range, validate_data_array,
    validate_data_length,
};
use d3rs::chord::{ChordLayout, RibbonGenerator};
use d3rs::force::{
    ForceCenter, ForceCollide, ForceLink, ForceManyBody, Simulation, SimulationNode,
};
use d3rs::sankey::{SankeyLayout, SankeyLinkInput, SankeyNodeAlign};
use d3rs::shape::{Arc as D3Arc, ArcDatum};
use gpui::IntoElement;
use std::collections::HashSet;
use std::f64::consts::PI;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// 1. Sankey Flow Diagram
// ---------------------------------------------------------------------------

/// Horizontal column alignment strategy for Sankey nodes (`d3-sankey`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NodeAlignment {
    /// Sources left, sinks right, intermediate nodes by depth (default).
    #[default]
    Justify,
    /// Align nodes by longest path from any source.
    Left,
    /// Align nodes by longest path to any sink.
    Right,
    /// Place sources left, sinks right, and center interior layers.
    Center,
}

impl From<NodeAlignment> for SankeyNodeAlign {
    fn from(align: NodeAlignment) -> Self {
        match align {
            NodeAlignment::Justify => SankeyNodeAlign::Justify,
            NodeAlignment::Left => SankeyNodeAlign::Left,
            NodeAlignment::Right => SankeyNodeAlign::Right,
            NodeAlignment::Center => SankeyNodeAlign::Center,
        }
    }
}

impl From<SankeyNodeAlign> for NodeAlignment {
    fn from(align: SankeyNodeAlign) -> Self {
        match align {
            SankeyNodeAlign::Justify => NodeAlignment::Justify,
            SankeyNodeAlign::Left => NodeAlignment::Left,
            SankeyNodeAlign::Right => NodeAlignment::Right,
            SankeyNodeAlign::Center => NodeAlignment::Center,
        }
    }
}

/// Coloring rule for Sankey cubic Bézier flow links.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SankeyLinkColor {
    /// Inherit the source node's categorical color (default).
    #[default]
    Source,
    /// Inherit the target node's categorical color.
    Target,
    /// Color each link independently from the categorical palette.
    Palette,
    /// Uniform RGB hex color for all links.
    Fixed(u32),
}

/// Fluent Plotly Express-style builder for Sankey flow diagrams.
#[derive(Clone)]
pub struct SankeyBuilder {
    nodes: Vec<String>,
    links: Vec<(usize, usize, f64)>,
    alignment: NodeAlignment,
    node_width: f64,
    node_padding: f64,
    iterations: usize,
    link_color: SankeyLinkColor,
    colors: Option<Vec<u32>>,
    style: ExpressStyle,
}

/// Built, validated Sankey diagram implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct SankeyChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(SankeyBuilder);
impl_express_chart!(SankeyChart);

/// Create a Sankey diagram builder from node labels and `(source_idx, target_idx, value)` links.
#[track_caller]
pub fn sankey<S: AsRef<str>>(nodes: &[S], links: &[(usize, usize, f64)]) -> SankeyBuilder {
    SankeyBuilder {
        nodes: nodes.iter().map(|n| n.as_ref().to_string()).collect(),
        links: links.to_vec(),
        alignment: NodeAlignment::Justify,
        node_width: 16.0,
        node_padding: 12.0,
        iterations: 8,
        link_color: SankeyLinkColor::Source,
        colors: None,
        style: ExpressStyle::with_defaults(0.45, false),
    }
}

impl SankeyBuilder {
    /// Set horizontal node column alignment (`Justify`, `Left`, `Right`, `Center`).
    pub fn node_alignment(mut self, alignment: NodeAlignment) -> Self {
        self.alignment = alignment;
        self
    }

    /// Alias for [`Self::node_alignment`].
    pub fn align(self, alignment: NodeAlignment) -> Self {
        self.node_alignment(alignment)
    }

    /// Set Sankey node bar width in pixels (`> 0.0`, default `16.0`).
    pub fn node_width(mut self, width: f64) -> Self {
        self.node_width = width;
        self
    }

    /// Set vertical padding between nodes in the same column (`>= 0.0`, default `12.0`).
    pub fn node_padding(mut self, padding: f64) -> Self {
        self.node_padding = padding;
        self
    }

    /// Set relaxation iteration count (default `8`).
    pub fn iterations(mut self, iterations: usize) -> Self {
        self.iterations = iterations;
        self
    }

    /// Configure link coloring strategy (`Source`, `Target`, `Palette`, `Fixed`).
    pub fn link_color_mode(mut self, mode: SankeyLinkColor) -> Self {
        self.link_color = mode;
        self
    }

    /// Set custom categorical node colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Set uniform link color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.link_color = SankeyLinkColor::Fixed(color);
        self
    }

    /// Return structured accessibility metadata for this Sankey diagram.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "sankey",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.nodes.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: self.nodes.clone(),
            description: "Invalid or empty Sankey diagram".to_string(),
        }
    }

    /// Validate nodes & links, run `d3rs::sankey::SankeyLayout`, and build [`SankeyChart`].
    pub fn build(self) -> Result<SankeyChart, ChartError> {
        if self.nodes.is_empty() {
            return Err(ChartError::EmptyData { field: "nodes" });
        }
        if self.links.is_empty() {
            return Err(ChartError::EmptyData { field: "links" });
        }
        let mut seen = HashSet::with_capacity(self.nodes.len());
        for name in &self.nodes {
            if name.trim().is_empty() {
                return Err(ChartError::InvalidData {
                    field: "nodes",
                    reason: "Sankey node names must not be empty",
                });
            }
            if !seen.insert(name.as_str()) {
                return Err(ChartError::InvalidData {
                    field: "nodes",
                    reason: "Sankey node names must be unique",
                });
            }
        }
        if !self.node_width.is_finite() || self.node_width <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "node_width",
                reason: "Sankey node_width must be finite and positive",
            });
        }
        if !self.node_padding.is_finite() || self.node_padding < 0.0 {
            return Err(ChartError::InvalidData {
                field: "node_padding",
                reason: "Sankey node_padding must be finite and non-negative",
            });
        }

        let n = self.nodes.len();
        let mut total_flow = 0.0_f64;
        let mut link_inputs = Vec::with_capacity(self.links.len());
        for &(src, dst, val) in &self.links {
            if src >= n || dst >= n {
                return Err(ChartError::InvalidData {
                    field: "links",
                    reason: "Sankey link endpoint index is out of bounds",
                });
            }
            if !val.is_finite() || val < 0.0 {
                return Err(ChartError::InvalidData {
                    field: "links",
                    reason: "Sankey link values must be finite and non-negative",
                });
            }
            total_flow += val;
            link_inputs.push(SankeyLinkInput {
                source: self.nodes[src].clone(),
                target: self.nodes[dst].clone(),
                value: val,
            });
        }
        if total_flow <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "links",
                reason: "Sankey links must sum to a positive total flow",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;
        let pw = f64::from(plot_w);
        let ph = f64::from(plot_h);
        let pad_x = 24.0_f64.min(pw * 0.12);
        let pad_y = 18.0_f64.min(ph * 0.12);

        let result = SankeyLayout::new()
            .width(pw)
            .height(ph)
            .margins(pad_y, pad_x, pad_y, pad_x)
            .node_width(self.node_width.min((pw - 2.0 * pad_x) * 0.35).max(2.0))
            .node_padding(self.node_padding)
            .iterations(self.iterations)
            .node_align(self.alignment.into())
            .try_compute(&self.nodes, &link_inputs)
            .map_err(|_| ChartError::InvalidData {
                field: "links",
                reason: "Sankey layout failed geometry validation",
            })?;

        let mut prims = Vec::new();
        let mid_x = pw * 0.5;

        // 1. Cubic Bézier ribbons (behind nodes)
        for (l_idx, link) in result.links.iter().enumerate() {
            if link.value <= 0.0 || link.path.is_empty() {
                continue;
            }
            let c = match self.link_color {
                SankeyLinkColor::Source => palette_color(self.colors.as_deref(), link.source),
                SankeyLinkColor::Target => palette_color(self.colors.as_deref(), link.target),
                SankeyLinkColor::Palette => palette_color(self.colors.as_deref(), l_idx),
                SankeyLinkColor::Fixed(hex) => hex,
            };
            let subpaths = svg_path_to_subpaths(&link.path);
            prims.push(DrawPrimitive::SvgPath {
                d: link.path.clone(),
                subpaths,
                fill: None,
                stroke: Some((c, (link.width as f32).max(1.5), self.style.opacity)),
                title: Some(format!(
                    "{} -> {}: {:.3}",
                    self.nodes[link.source], self.nodes[link.target], link.value
                )),
            });
        }

        // 2. Node rectangles + labels
        for node in &result.nodes {
            let color = palette_color(self.colors.as_deref(), node.index);
            let stroke = darken_u32(color, 0.70);
            let w = (node.x1 - node.x0).max(2.0);
            let h = (node.y1 - node.y0).max(2.0);
            prims.push(DrawPrimitive::Rect {
                x: node.x0,
                y: node.y0,
                w,
                h,
                rx: 2.0,
                fill: Some((color, 0.94)),
                stroke: Some((stroke, 1.0, 1.0)),
                title: Some(format!("{}: {:.3}", node.id, node.value)),
            });

            let (lx, anchor) = if node.x0 < mid_x {
                (node.x1 + 6.0, TextAnchor::Start)
            } else {
                (node.x0 - 6.0, TextAnchor::End)
            };
            prims.push(DrawPrimitive::Text {
                x: lx,
                y: f64::midpoint(node.y0, node.y1),
                text: node.id.clone(),
                font_size: 10.5,
                color: 0x0f172a,
                opacity: 1.0,
                anchor,
            });
        }

        let value_range = finite_range_owned(self.links.iter().map(|l| l.2));
        let name = self.style.title.as_deref().unwrap_or("Sankey diagram");
        let summary = ChartAccessibilitySummary {
            chart_type: "sankey",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.nodes.len(),
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: self.nodes,
            description: format!(
                "{name}: Sankey diagram with {} nodes and {} flow links (total flow {total_flow:.3}). {}.",
                result.nodes.len(),
                result.links.len(),
                format_range("Link flow", value_range)
            ),
        };

        Ok(SankeyChart {
            prepared: PreparedExpressChart {
                chart_class: "sankey",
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
// 2. Chord Diagram
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for circular Chord & Ribbon diagrams.
#[derive(Clone)]
pub struct ChordBuilder {
    labels: Vec<String>,
    matrix: Vec<Vec<f64>>,
    directed: bool,
    transpose: bool,
    pad_angle: f64,
    colors: Option<Vec<u32>>,
    style: ExpressStyle,
}

/// Built, validated Chord diagram implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct ChordChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(ChordBuilder);
impl_express_chart!(ChordChart);

/// Create a circular Chord diagram builder from group labels and a square flow matrix.
#[track_caller]
pub fn chord<S: AsRef<str>>(labels: &[S], matrix: &[Vec<f64>]) -> ChordBuilder {
    ChordBuilder {
        labels: labels.iter().map(|s| s.as_ref().to_string()).collect(),
        matrix: matrix.to_vec(),
        directed: false,
        transpose: false,
        pad_angle: 0.04,
        colors: None,
        style: ExpressStyle::with_defaults(0.65, false),
    }
}

impl ChordBuilder {
    /// Enable directed chords with directional arrowheads (`d3.chordDirected()`).
    pub fn directed(mut self, directed: bool) -> Self {
        self.directed = directed;
        self
    }

    /// Transpose matrix orientation (`matrix[j][i]` instead of `matrix[i][j]`).
    pub fn transpose(mut self, transpose: bool) -> Self {
        self.transpose = transpose;
        self
    }

    /// Set angular padding in radians between outer group arcs (default `0.04`).
    pub fn pad_angle(mut self, angle: f64) -> Self {
        self.pad_angle = angle;
        self
    }

    /// Set custom categorical group colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Return structured accessibility metadata for this Chord diagram.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "chord",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.labels.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: self.labels.clone(),
            description: "Invalid or empty Chord diagram".to_string(),
        }
    }

    /// Validate flow matrix, run `d3rs::chord::{ChordLayout, RibbonGenerator}`, and build [`ChordChart`].
    pub fn build(self) -> Result<ChordChart, ChartError> {
        if self.labels.is_empty() {
            return Err(ChartError::EmptyData { field: "labels" });
        }
        if self.matrix.is_empty() {
            return Err(ChartError::EmptyData { field: "matrix" });
        }
        validate_data_length(
            self.labels.len(),
            self.matrix.len(),
            "labels",
            "matrix",
        )?;
        let n = self.matrix.len();
        let mut total_flow = 0.0_f64;
        for row in &self.matrix {
            validate_data_length(n, row.len(), "matrix", "matrix.row")?;
            validate_data_array(row, "matrix")?;
            if row.iter().any(|&v| v < 0.0) {
                return Err(ChartError::InvalidData {
                    field: "matrix",
                    reason: "chord matrix values must be non-negative",
                });
            }
            total_flow += row.iter().sum::<f64>();
        }
        if total_flow <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "matrix",
                reason: "chord matrix must contain a positive total flow",
            });
        }
        if !self.pad_angle.is_finite() || self.pad_angle < 0.0 {
            return Err(ChartError::InvalidData {
                field: "pad_angle",
                reason: "chord pad_angle must be finite and non-negative",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;
        let cx = f64::from(plot_w) * 0.5;
        let cy = f64::from(plot_h) * 0.5;
        let outer_r = (f64::from(plot_w.min(plot_h)) * 0.5 - 42.0).max(20.0);
        let arc_thickness = (outer_r * 0.10).clamp(8.0, 18.0);
        let inner_r = (outer_r - arc_thickness - 2.0).max(10.0);

        let mut layout = ChordLayout::new().pad_angle(self.pad_angle);
        if self.directed {
            layout = layout.directed();
        }
        if self.transpose {
            layout = layout.transpose();
        }
        let result = layout
            .try_compute(&self.matrix)
            .map_err(|_| ChartError::InvalidData {
                field: "matrix",
                reason: "chord matrix failed validation",
            })?;

        let mut prims = Vec::new();
        let ribbon_gen = RibbonGenerator::new(inner_r)
            .center(cx, cy)
            .arrow_head_radius(if self.directed {
                (inner_r * 0.08).clamp(4.0, 10.0)
            } else {
                0.0
            });
        let arc_gen = D3Arc::new().center(cx, cy);

        // 1. Inner translucent ribbons
        for c in &result.chords {
            let d3_path = ribbon_gen.generate_path(c);
            let d_str = ribbon_gen.generate(c);
            let subpaths = d3_path_to_subpaths(&d3_path, 0.75);
            let color = palette_color(self.colors.as_deref(), c.source.index);
            let stroke = darken_u32(color, 0.72);
            prims.push(DrawPrimitive::SvgPath {
                d: d_str,
                subpaths,
                fill: Some((color, self.style.opacity)),
                stroke: Some((stroke, 0.8, 0.85)),
                title: Some(format!(
                    "{} <-> {}: {:.3}",
                    self.labels[c.source.index], self.labels[c.target.index], c.source.value
                )),
            });
        }

        // 2. Outer group arcs + radial labels
        for grp in &result.groups {
            let color = palette_color(self.colors.as_deref(), grp.index);
            let stroke = darken_u32(color, 0.68);
            let datum = ArcDatum::new()
                .inner_radius(inner_r + 2.0)
                .outer_radius(outer_r)
                .start_angle(grp.start_angle)
                .end_angle(grp.end_angle);
            let d3_path = arc_gen.generate(&datum);
            let mut d_str = String::new();
            d3_path.write_svg_string_rounded(2, &mut d_str);
            let subpaths = d3_path_to_subpaths(&d3_path, 0.6);
            prims.push(DrawPrimitive::SvgPath {
                d: d_str,
                subpaths,
                fill: Some((color, 0.94)),
                stroke: Some((stroke, 1.0, 1.0)),
                title: Some(format!("{}: {:.3}", self.labels[grp.index], grp.value)),
            });

            let mid_ang = f64::midpoint(grp.start_angle, grp.end_angle) - PI * 0.5;
            let label_r = outer_r + 12.0;
            let lx = cx + label_r * mid_ang.cos();
            let ly = cy + label_r * mid_ang.sin();
            let anchor = if mid_ang.cos() > 0.2 {
                TextAnchor::Start
            } else if mid_ang.cos() < -0.2 {
                TextAnchor::End
            } else {
                TextAnchor::Middle
            };
            prims.push(DrawPrimitive::Text {
                x: lx,
                y: ly,
                text: self.labels[grp.index].clone(),
                font_size: 10.5,
                color: 0x1e293b,
                opacity: 1.0,
                anchor,
            });
        }

        let value_range = finite_range_owned(
            self.matrix
                .iter()
                .flat_map(|r| r.iter().copied())
                .filter(|&v| v > 0.0),
        );
        let name = self.style.title.as_deref().unwrap_or("Chord diagram");
        let summary = ChartAccessibilitySummary {
            chart_type: "chord",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: n,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: self.labels,
            description: format!(
                "{name}: {}chord diagram with {n} groups and {} ribbons (total flow {total_flow:.3}). {}.",
                if self.directed { "directed " } else { "" },
                result.chords.len(),
                format_range("Flow", value_range)
            ),
        };

        Ok(ChordChart {
            prepared: PreparedExpressChart {
                chart_class: "chord",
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
// 3. Force-Directed Network Graph
// ---------------------------------------------------------------------------

/// Fluent Plotly Express-style builder for force-directed network graphs.
#[derive(Clone)]
pub struct NetworkBuilder {
    nodes: Vec<String>,
    edges: Vec<(usize, usize)>,
    node_groups: Option<Vec<usize>>,
    node_sizes: Option<Vec<f64>>,
    edge_weights: Option<Vec<f64>>,
    node_positions: Option<Vec<(f64, f64)>>,
    iterations: usize,
    link_distance: f64,
    charge_strength: f64,
    show_labels: bool,
    colors: Option<Vec<u32>>,
    style: ExpressStyle,
}

/// Built, validated force-directed network graph implementing GPUI `IntoElement` and `.to_svg()`.
#[derive(Clone, IntoElement)]
pub struct NetworkChart {
    prepared: PreparedExpressChart,
}

impl_express_builder_methods!(NetworkBuilder);
impl_express_chart!(NetworkChart);

/// Create a force-directed network graph builder from node labels and `(source, target)` edges.
#[track_caller]
pub fn network<S: AsRef<str>>(nodes: &[S], edges: &[(usize, usize)]) -> NetworkBuilder {
    NetworkBuilder {
        nodes: nodes.iter().map(|s| s.as_ref().to_string()).collect(),
        edges: edges.to_vec(),
        node_groups: None,
        node_sizes: None,
        edge_weights: None,
        node_positions: None,
        iterations: 140,
        link_distance: 42.0,
        charge_strength: -45.0,
        show_labels: true,
        colors: None,
        style: ExpressStyle::with_defaults(0.92, false),
    }
}

impl NetworkBuilder {
    /// Assign categorical group indices per node for color encoding.
    pub fn node_groups(mut self, groups: &[usize]) -> Self {
        self.node_groups = Some(groups.to_vec());
        self.style.show_legend = true;
        self
    }

    /// Assign explicit node radii in pixels (`> 0.0`).
    pub fn node_sizes(mut self, sizes: &[f64]) -> Self {
        self.node_sizes = Some(sizes.to_vec());
        self
    }

    /// Assign scalar edge weights controlling edge stroke width.
    pub fn edge_weights(mut self, weights: &[f64]) -> Self {
        self.edge_weights = Some(weights.to_vec());
        self
    }

    /// Supply explicit `(x, y)` node positions instead of running force-simulation ticks.
    pub fn node_positions(mut self, positions: &[(f64, f64)]) -> Self {
        self.node_positions = Some(positions.to_vec());
        self
    }

    /// Set force-simulation tick count for deterministic convergence (default `140`).
    pub fn iterations(mut self, iterations: usize) -> Self {
        self.iterations = iterations;
        self
    }

    /// Set target spring link distance (default `42.0`).
    pub fn link_distance(mut self, distance: f64) -> Self {
        self.link_distance = distance;
        self
    }

    /// Set many-body charge strength (negative = repulsion, default `-45.0`).
    pub fn charge_strength(mut self, strength: f64) -> Self {
        self.charge_strength = strength;
        self
    }

    /// Toggle node text labels (default `true`).
    pub fn show_labels(mut self, show: bool) -> Self {
        self.show_labels = show;
        self
    }

    /// Set custom categorical node colors (`0xRRGGBB`).
    pub fn colors(mut self, colors: &[u32]) -> Self {
        self.colors = Some(colors.to_vec());
        self
    }

    /// Set single uniform node color (`0xRRGGBB`).
    pub fn color(mut self, color: u32) -> Self {
        self.colors = Some(vec![color]);
        self
    }

    /// Return structured accessibility metadata for this network graph.
    pub fn accessibility_summary(&self) -> ChartAccessibilitySummary {
        if let Ok(chart) = self.clone().build() {
            return chart.accessibility_summary();
        }
        ChartAccessibilitySummary {
            chart_type: "network",
            title: self.style.title.clone(),
            series_count: 1,
            datum_count: self.nodes.len(),
            x_range: None,
            y_range: None,
            value_range: None,
            x_scale: None,
            y_scale: None,
            series_labels: self.nodes.clone(),
            description: "Invalid or empty network graph".to_string(),
        }
    }

    /// Validate graph inputs, converge `d3rs::force::Simulation`, and build [`NetworkChart`].
    pub fn build(self) -> Result<NetworkChart, ChartError> {
        if self.nodes.is_empty() {
            return Err(ChartError::EmptyData { field: "nodes" });
        }
        let n = self.nodes.len();
        for &(u, v) in &self.edges {
            if u >= n || v >= n {
                return Err(ChartError::InvalidData {
                    field: "edges",
                    reason: "network edge endpoint index is out of bounds",
                });
            }
        }
        if let Some(ref groups) = self.node_groups {
            validate_data_length(n, groups.len(), "nodes", "node_groups")?;
        }
        if let Some(ref sizes) = self.node_sizes {
            validate_data_length(n, sizes.len(), "nodes", "node_sizes")?;
            validate_data_array(sizes, "node_sizes")?;
            if sizes.iter().any(|&r| r <= 0.0) {
                return Err(ChartError::InvalidData {
                    field: "node_sizes",
                    reason: "network node_sizes must be positive",
                });
            }
        }
        if let Some(ref weights) = self.edge_weights {
            validate_data_length(self.edges.len(), weights.len(), "edges", "edge_weights")?;
            if !weights.is_empty() {
                validate_data_array(weights, "edge_weights")?;
                if weights.iter().any(|&w| w < 0.0) {
                    return Err(ChartError::InvalidData {
                        field: "edge_weights",
                        reason: "network edge_weights must be non-negative",
                    });
                }
            }
        }
        if let Some(ref pos) = self.node_positions {
            validate_data_length(n, pos.len(), "nodes", "node_positions")?;
            for &(px_x, px_y) in pos {
                if !px_x.is_finite() || !px_y.is_finite() {
                    return Err(ChartError::InvalidData {
                        field: "node_positions",
                        reason: "network node_positions must be finite",
                    });
                }
            }
        }
        if !self.link_distance.is_finite() || self.link_distance <= 0.0 {
            return Err(ChartError::InvalidData {
                field: "link_distance",
                reason: "network link_distance must be finite and positive",
            });
        }
        if !self.charge_strength.is_finite() {
            return Err(ChartError::InvalidData {
                field: "charge_strength",
                reason: "network charge_strength must be finite",
            });
        }

        let (plot_w, plot_h, title_h) = self.style.plot_dimensions(false)?;
        let radii: Vec<f64> = self
            .node_sizes
            .clone()
            .unwrap_or_else(|| vec![7.0; n]);

        let raw_coords: Vec<(f64, f64)> = if let Some(pos) = self.node_positions {
            pos
        } else {
            let sim_nodes: Vec<_> = (0..n).map(SimulationNode::unpositioned).collect();
            let collide_radii: Vec<f64> = radii.iter().map(|r| r + 4.0).collect();
            let many_body = ForceManyBody::barnes_hut()
                .try_strength(self.charge_strength)
                .map_err(|_| ChartError::InvalidData {
                    field: "charge_strength",
                    reason: "invalid many-body charge strength",
                })?;
            let link_force = ForceLink::try_new_for_nodes(self.edges.clone(), n)
                .map_err(|_| ChartError::InvalidData {
                    field: "edges",
                    reason: "invalid network edge indices",
                })?
                .distance(self.link_distance);
            let collide = ForceCollide::new().radii(collide_radii);
            let mut sim = Simulation::new(sim_nodes)
                .force(Box::new(many_body))
                .force(Box::new(link_force))
                .force(Box::new(ForceCenter::new(0.0, 0.0)))
                .force(Box::new(collide));
            for _ in 0..self.iterations {
                sim.tick();
            }
            sim.nodes
                .iter()
                .map(|rc| {
                    let b = rc.borrow();
                    (b.x, b.y)
                })
                .collect()
        };

        // Fit converged coordinates into viewport with padding.
        let pw = f64::from(plot_w);
        let ph = f64::from(plot_h);
        let pad = 34.0_f64.min(pw.min(ph) * 0.18);
        let right_reserve = if self.style.show_legend && self.node_groups.is_some() {
            92.0_f64.min(pw * 0.28)
        } else {
            pad
        };
        let (min_x, max_x, min_y, max_y) = raw_coords.iter().fold(
            (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ),
            |(x0, x1, y0, y1), &(x, y)| (x0.min(x), x1.max(x), y0.min(y), y1.max(y)),
        );
        let span_x = (max_x - min_x).max(1e-6);
        let span_y = (max_y - min_y).max(1e-6);
        let avail_w = (pw - pad - right_reserve).max(16.0);
        let avail_h = (ph - 2.0 * pad).max(16.0);

        let screen_pts: Vec<(f64, f64)> = raw_coords
            .iter()
            .map(|&(x, y)| {
                let sx = if n == 1 {
                    pad + avail_w * 0.5
                } else {
                    pad + ((x - min_x) / span_x) * avail_w
                };
                let sy = if n == 1 {
                    pad + avail_h * 0.5
                } else {
                    pad + ((y - min_y) / span_y) * avail_h
                };
                (sx, sy)
            })
            .collect();

        let (w_lo, w_hi) = if let Some(ref ws) = self.edge_weights
            && !ws.is_empty()
        {
            let lo = ws.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = ws.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            (lo, hi.max(lo + 1e-6))
        } else {
            (1.0, 1.0)
        };

        let mut prims = Vec::new();
        for (e_idx, &(u, v)) in self.edges.iter().enumerate() {
            let (x0, y0) = screen_pts[u];
            let (x1, y1) = screen_pts[v];
            let sw = if let Some(ref ws) = self.edge_weights {
                let t = ((ws[e_idx] - w_lo) / (w_hi - w_lo)).clamp(0.0, 1.0);
                1.0 + (t as f32) * 3.5
            } else {
                1.4
            };
            prims.push(DrawPrimitive::Line {
                x1: x0,
                y1: y0,
                x2: x1,
                y2: y1,
                stroke: (0x94a3b8, sw, 0.72),
                dash: None,
            });
        }

        let mut unique_groups = Vec::new();
        for i in 0..n {
            let grp = self
                .node_groups
                .as_ref()
                .map_or(0, |gs| gs[i]);
            if !unique_groups.contains(&grp) {
                unique_groups.push(grp);
            }
            let color = palette_color(self.colors.as_deref(), grp);
            let stroke = darken_u32(color, 0.68);
            let (cx, cy) = screen_pts[i];
            let r = radii[i].clamp(2.5, 28.0);
            prims.push(DrawPrimitive::Circle {
                cx,
                cy,
                r,
                fill: Some((color, self.style.opacity)),
                stroke: Some((stroke, 1.4, 1.0)),
                title: Some(format!("{} (group {grp})", self.nodes[i])),
            });
            if self.show_labels {
                prims.push(DrawPrimitive::Text {
                    x: cx,
                    y: (cy - r - 7.0).max(8.0),
                    text: self.nodes[i].clone(),
                    font_size: 10.0,
                    color: 0x1e293b,
                    opacity: 1.0,
                    anchor: TextAnchor::Middle,
                });
            }
        }

        let mut legend = Vec::new();
        if self.node_groups.is_some() && self.style.show_legend {
            unique_groups.sort_unstable();
            for g in unique_groups {
                legend.push(LegendEntry {
                    label: format!("Group {g}"),
                    color: palette_color(self.colors.as_deref(), g),
                });
            }
        }

        let value_range = self
            .edge_weights
            .as_ref()
            .and_then(|ws| crate::finite_range(ws.iter()));
        let name = self.style.title.as_deref().unwrap_or("Network graph");
        let summary = ChartAccessibilitySummary {
            chart_type: "network",
            title: self.style.title.clone(),
            series_count: legend.len().max(1),
            datum_count: n,
            x_range: None,
            y_range: None,
            value_range,
            x_scale: None,
            y_scale: None,
            series_labels: self.nodes,
            description: format!(
                "{name}: force-directed network graph with {n} nodes and {} edges ({} simulation ticks). {}.",
                self.edges.len(),
                self.iterations,
                format_range("Edge weight", value_range)
            ),
        };

        Ok(NetworkChart {
            prepared: PreparedExpressChart {
                chart_class: "network",
                style: self.style,
                plot_width: plot_w,
                plot_height: plot_h,
                title_height: title_h,
                primitives: prims.into(),
                legend: legend.into(),
                colorbar: None,
                summary,
            },
        })
    }
}
