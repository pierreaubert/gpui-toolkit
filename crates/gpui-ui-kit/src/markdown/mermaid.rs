//! Native GPUI `Scene2D` Mermaid diagram parser, layout engine, and renderer.
//!
//! Renders ```` ```mermaid ```` fenced blocks directly through [`crate::scene2d::GameSurface`]
//! with zero browser, DOM, or external SVG dependencies:
//! - `flowchart` / `graph` (`TD`, `TB`, `BT`, `LR`, `RL`) with Sugiyama layering & barycenter ordering,
//! - `sequenceDiagram` with participant headers, dashed lifelines, and message arrows,
//! - `stateDiagram-v2` / `stateDiagram` with start/end pseudo-states and rounded state cards,
//! - `xychart-beta` / `xychart` with axes, gridlines, bar series, and line markers.
//!
//! Unsupported or malformed Mermaid syntax falls back gracefully to a styled
//! `"Mermaid (source)"` code block without panicking or hiding user content.

use super::MarkdownTheme;
use crate::accessibility::{AccessibilityExt, AccessibilityNode, AriaProps, AriaRole};
use crate::scene2d::{
    GameSurface, Scene2DBrush, Scene2DColor, Scene2DInputConfig, Scene2DNode, Scene2DNodeKind,
    Scene2DPathCommand, Scene2DScene, Scene2DSemantic, Scene2DSemanticRole, Scene2DStroke,
    Scene2DTextAlign, Scene2DTransform, ScenePoint, SceneRect,
};
use gpui::prelude::{InteractiveElement, ParentElement, StatefulInteractiveElement, Styled};
use gpui::{
    App, ClipboardItem, ElementId, FontWeight, MouseButton, Rgba, SharedString, Window, div, px,
};
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Error returned when a Mermaid snippet uses unsupported or empty syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MermaidError {
    /// Human-readable reason for fallback.
    pub message: String,
}

impl std::fmt::Display for MermaidError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MermaidError {}

/// Color palette used to materialize a [`MermaidDiagram`] into a [`Scene2DScene`].
#[derive(Debug, Clone, Copy)]
pub struct MermaidPalette {
    /// Diagram canvas background.
    pub background: Scene2DColor,
    /// Node card fill.
    pub node_fill: Scene2DColor,
    /// Node border stroke.
    pub node_stroke: Scene2DColor,
    /// Primary label text color.
    pub text: Scene2DColor,
    /// Muted caption/grid/lifeline color.
    pub muted: Scene2DColor,
    /// Connector / arrow stroke color.
    pub edge: Scene2DColor,
    /// Primary series / accent color.
    pub accent: Scene2DColor,
    /// Secondary series color.
    pub secondary: Scene2DColor,
}

impl Default for MermaidPalette {
    fn default() -> Self {
        Self::from_markdown_theme(&MarkdownTheme::default(), gpui::rgba(0x007accff))
    }
}

impl MermaidPalette {
    /// Construct a diagram palette from [`MarkdownTheme`] and an accent color.
    pub fn from_markdown_theme(theme: &MarkdownTheme, accent: Rgba) -> Self {
        let bg = rgba_to_scene(theme.code_background);
        let is_dark = (bg.r * 0.299 + bg.g * 0.587 + bg.b * 0.114) < 0.5;
        let node_fill = if is_dark {
            Scene2DColor::rgba(
                (bg.r + 0.07).clamp(0.0, 1.0),
                (bg.g + 0.08).clamp(0.0, 1.0),
                (bg.b + 0.10).clamp(0.0, 1.0),
                1.0,
            )
        } else {
            Scene2DColor::rgba(
                (bg.r - 0.03).clamp(0.0, 1.0),
                (bg.g - 0.03).clamp(0.0, 1.0),
                (bg.b - 0.02).clamp(0.0, 1.0),
                1.0,
            )
        };
        let accent_sc = rgba_to_scene(accent);
        Self {
            background: bg,
            node_fill,
            node_stroke: accent_sc,
            text: rgba_to_scene(theme.heading),
            muted: rgba_to_scene(theme.quote),
            edge: rgba_to_scene(theme.body),
            accent: accent_sc,
            secondary: Scene2DColor::rgba(0.31, 0.78, 0.69, 1.0),
        }
    }
}

fn rgba_to_scene(c: Rgba) -> Scene2DColor {
    let clamp = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    Scene2DColor::rgba(clamp(c.r), clamp(c.g), clamp(c.b), clamp(c.a))
}

/// Flow direction for flowcharts and state diagrams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowDirection {
    /// Top-to-bottom (`TD` / `TB`).
    TopDown,
    /// Bottom-to-top (`BT`).
    BottomTop,
    /// Left-to-right (`LR`).
    LeftRight,
    /// Right-to-left (`RL`).
    RightLeft,
}

/// Visual shape for a flowchart or state node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowNodeShape {
    /// Sharp/lightly-rounded rectangle `A[Label]`.
    Rect,
    /// Rounded card `B("Rounded")`.
    Rounded,
    /// Pill / stadium `E([Stadium])`.
    Stadium,
    /// Decision rhombus `C{Diamond}`.
    Diamond,
    /// Circle `D((Circle))`.
    Circle,
    /// Filled start circle `[*]`.
    StartState,
    /// Bullseye end circle `[*]`.
    EndState,
}

/// Connector stroke & arrowhead style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowEdgeStyle {
    /// `-->`
    SolidArrow,
    /// `---`
    SolidLine,
    /// `-.->`
    DashedArrow,
    /// `==>`
    ThickArrow,
    /// `<-->`
    BiArrow,
}

#[derive(Debug, Clone, PartialEq)]
struct PositionedNode {
    id: String,
    label: String,
    shape: FlowNodeShape,
    cx: f32,
    cy: f32,
    width: f32,
    height: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct PositionedEdge {
    from: usize,
    to: usize,
    style: FlowEdgeStyle,
    label: Option<String>,
}

/// Pre-laid-out graph shared by `flowchart`/`graph` and `stateDiagram`.
#[derive(Debug, Clone, PartialEq)]
pub struct LayeredGraphLayout {
    direction: FlowDirection,
    nodes: Vec<PositionedNode>,
    edges: Vec<PositionedEdge>,
    width: f32,
    height: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct SeqParticipant {
    id: String,
    label: String,
    is_actor: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct SeqMessage {
    from: usize,
    to: usize,
    label: String,
    dashed: bool,
}

/// Parsed `sequenceDiagram` model.
#[derive(Debug, Clone, PartialEq)]
pub struct SequenceDiagram {
    participants: Vec<SeqParticipant>,
    messages: Vec<SeqMessage>,
}

#[derive(Debug, Clone, PartialEq)]
enum XySeries {
    Bar(Vec<f32>),
    Line(Vec<f32>),
}

/// Parsed `xychart-beta` model.
#[derive(Debug, Clone, PartialEq)]
pub struct XyChartDiagram {
    title: Option<String>,
    x_title: Option<String>,
    x_categories: Vec<String>,
    y_title: Option<String>,
    y_range: Option<(f32, f32)>,
    series: Vec<XySeries>,
}

/// Theme-independent pre-parsed and laid-out Mermaid diagram.
#[derive(Debug, Clone, PartialEq)]
pub enum MermaidDiagram {
    /// `flowchart` / `graph` diagram.
    Flowchart(LayeredGraphLayout),
    /// `sequenceDiagram` interaction chart.
    Sequence(SequenceDiagram),
    /// `stateDiagram` / `stateDiagram-v2` automaton.
    State(LayeredGraphLayout),
    /// `xychart-beta` / `xychart` Cartesian plot.
    XyChart(XyChartDiagram),
}

impl MermaidDiagram {
    /// Estimated pixel height when embedded inside a document view.
    pub fn estimated_height(&self) -> f32 {
        match self {
            Self::Flowchart(g) | Self::State(g) => g.height.clamp(130.0, 420.0),
            Self::Sequence(seq) => {
                let h = 110.0 + seq.messages.len() as f32 * 44.0;
                h.clamp(150.0, 440.0)
            }
            Self::XyChart(_) => 260.0,
        }
    }
}

/// Caps for untrusted markdown input: beyond these, parsing fails
/// with a clean error instead of spending unbounded layout time.
const MAX_MERMAID_SOURCE_BYTES: usize = 256 * 1024;
const MAX_MERMAID_LINES: usize = 8_192;
const MAX_MERMAID_NODES: usize = 2_048;
const MAX_MERMAID_EDGES: usize = 8_192;

/// Parse a Mermaid source snippet into a theme-independent [`MermaidDiagram`].
pub fn parse_mermaid(source: &str) -> Result<MermaidDiagram, MermaidError> {
    if source.len() > MAX_MERMAID_SOURCE_BYTES {
        return Err(MermaidError {
            message: format!("Mermaid diagram exceeds maximum of {MAX_MERMAID_SOURCE_BYTES} bytes"),
        });
    }
    let cleaned = strip_comments_and_frontmatter(source);
    let mut lines = cleaned
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .peekable();

    let Some(header) = lines.next() else {
        return Err(MermaidError {
            message: "empty Mermaid diagram".into(),
        });
    };

    let rest: Vec<&str> = lines.collect();
    if rest.len() > MAX_MERMAID_LINES {
        return Err(MermaidError {
            message: format!("Mermaid diagram exceeds maximum of {MAX_MERMAID_LINES} lines"),
        });
    }

    let header_lower = header.to_ascii_lowercase();
    if header_lower.starts_with("flowchart") || header_lower.starts_with("graph") {
        let dir_token = header
            .split_whitespace()
            .nth(1)
            .unwrap_or("TD")
            .trim_end_matches(';');
        let direction = parse_direction(dir_token)?;
        parse_flowchart(direction, &rest).map(MermaidDiagram::Flowchart)
    } else if header_lower == "sequencediagram" || header_lower.starts_with("sequencediagram ") {
        parse_sequence_diagram(&rest).map(MermaidDiagram::Sequence)
    } else if header_lower == "statediagram-v2"
        || header_lower == "statediagram"
        || header_lower.starts_with("statediagram ")
        || header_lower.starts_with("statediagram-v2 ")
    {
        parse_state_diagram(&rest).map(MermaidDiagram::State)
    } else if header_lower.starts_with("xychart-beta") || header_lower.starts_with("xychart") {
        parse_xychart(&rest).map(MermaidDiagram::XyChart)
    } else {
        Err(MermaidError {
            message: format!("unsupported Mermaid diagram header: {header}"),
        })
    }
}

/// Parse and materialize a Mermaid source string directly into a validated [`Scene2DScene`].
pub fn render_mermaid_scene(
    source: &str,
    palette: &MermaidPalette,
) -> Result<Scene2DScene, MermaidError> {
    let diagram = parse_mermaid(source)?;
    build_mermaid_scene(&diagram, palette)
}

/// Materialize a pre-parsed [`MermaidDiagram`] into a validated [`Scene2DScene`].
pub fn build_mermaid_scene(
    diagram: &MermaidDiagram,
    palette: &MermaidPalette,
) -> Result<Scene2DScene, MermaidError> {
    let mut scene = match diagram {
        MermaidDiagram::Flowchart(layout) => {
            build_layered_graph_scene(layout, palette, "Flowchart")
        }
        MermaidDiagram::State(layout) => {
            build_layered_graph_scene(layout, palette, "State diagram")
        }
        MermaidDiagram::Sequence(seq) => build_sequence_scene(seq, palette),
        MermaidDiagram::XyChart(xy) => build_xychart_scene(xy, palette),
    };
    scene.input = Scene2DInputConfig {
        pointer: false,
        continuous: false,
        capture: false,
        keyboard: false,
    };
    scene.validate().map_err(|err| MermaidError {
        message: err.message().to_string(),
    })?;
    Ok(scene)
}

fn strip_comments_and_frontmatter(source: &str) -> String {
    let mut raw_lines = source.lines().peekable();
    // Optional `--- ... ---` frontmatter
    if raw_lines.peek().is_some_and(|l| l.trim() == "---") {
        raw_lines.next();
        for line in raw_lines.by_ref() {
            if line.trim() == "---" {
                break;
            }
        }
    }
    let mut out = String::new();
    for line in raw_lines {
        let trimmed = line.trim();
        if trimmed.starts_with("%%") {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn parse_direction(token: &str) -> Result<FlowDirection, MermaidError> {
    match token.to_ascii_uppercase().as_str() {
        "TD" | "TB" => Ok(FlowDirection::TopDown),
        "BT" => Ok(FlowDirection::BottomTop),
        "LR" => Ok(FlowDirection::LeftRight),
        "RL" => Ok(FlowDirection::RightLeft),
        other => Err(MermaidError {
            message: format!("unknown flowchart direction: {other}"),
        }),
    }
}

// ============================================================================
// Flowchart & Sugiyama Layered Graph Parser + Layout
// ============================================================================

#[derive(Debug, Clone)]
struct RawFlowNode {
    id: String,
    label: String,
    shape: FlowNodeShape,
    explicit_shape: bool,
}

#[derive(Debug, Clone)]
struct RawFlowEdge {
    from: usize,
    to: usize,
    style: FlowEdgeStyle,
    label: Option<String>,
}

fn parse_flowchart(
    mut direction: FlowDirection,
    lines: &[&str],
) -> Result<LayeredGraphLayout, MermaidError> {
    let mut nodes: Vec<RawFlowNode> = Vec::new();
    let mut node_map: FxHashMap<String, usize> = FxHashMap::default();
    let mut edges: Vec<RawFlowEdge> = Vec::new();

    for raw_line in lines {
        for stmt in split_statements_outside_quotes(raw_line) {
            let stmt = stmt.trim();
            if stmt.is_empty() {
                continue;
            }
            let lower = stmt.to_ascii_lowercase();
            if lower == "end"
                || lower.starts_with("subgraph ")
                || lower == "subgraph"
                || lower.starts_with("classdef ")
                || lower.starts_with("class ")
                || lower.starts_with("style ")
                || lower.starts_with("linkstyle ")
                || lower.starts_with("click ")
            {
                continue;
            }
            if let Some(rest) = lower.strip_prefix("direction ")
                && let Ok(dir) = parse_direction(rest.trim())
            {
                direction = dir;
                continue;
            }

            parse_flowchart_statement(stmt, &mut nodes, &mut node_map, &mut edges)?;
        }
    }

    if nodes.is_empty() {
        return Err(MermaidError {
            message: "flowchart contains no nodes".into(),
        });
    }

    check_graph_size(&nodes, &edges)?;
    Ok(layout_sugiyama(direction, nodes, edges))
}

fn split_statements_outside_quotes(line: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let bytes = line.as_bytes();
    let mut in_quotes = false;
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            in_quotes = !in_quotes;
        } else if !in_quotes {
            match b {
                b'[' | b'(' | b'{' => depth += 1,
                b']' | b')' | b'}' => depth = depth.saturating_sub(1),
                b';' if depth == 0 => {
                    parts.push(&line[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    if start <= line.len() {
        parts.push(&line[start..]);
    }
    parts
}

fn upsert_node(
    nodes: &mut Vec<RawFlowNode>,
    node_map: &mut FxHashMap<String, usize>,
    spec: (String, Option<(String, FlowNodeShape)>),
) -> usize {
    let (id, explicit) = spec;
    if let Some(&idx) = node_map.get(&id) {
        if let Some((label, shape)) = explicit {
            nodes[idx].label = label;
            nodes[idx].shape = shape;
            nodes[idx].explicit_shape = true;
        }
        idx
    } else {
        let idx = nodes.len();
        let (label, shape, explicit_shape) = match explicit {
            Some((l, s)) => (l, s, true),
            None => (id.clone(), FlowNodeShape::Rect, false),
        };
        nodes.push(RawFlowNode {
            id: id.clone(),
            label,
            shape,
            explicit_shape,
        });
        node_map.insert(id, idx);
        idx
    }
}

fn parse_flowchart_statement(
    stmt: &str,
    nodes: &mut Vec<RawFlowNode>,
    node_map: &mut FxHashMap<String, usize>,
    edges: &mut Vec<RawFlowEdge>,
) -> Result<(), MermaidError> {
    let mut cursor = stmt.trim();
    let Some((first_node, rest)) = consume_node_token(cursor) else {
        return Err(MermaidError {
            message: format!("invalid flowchart node syntax: {stmt}"),
        });
    };
    let mut prev_idx = upsert_node(nodes, node_map, first_node);
    cursor = rest.trim_start();

    while !cursor.is_empty() {
        // Strip optional `:::className`
        if let Some(after_class) = cursor.strip_prefix(":::") {
            let trim_len = after_class
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .map(char::len_utf8)
                .sum::<usize>();
            cursor = after_class[trim_len..].trim_start();
            if cursor.is_empty() {
                break;
            }
        }

        let Some((style, label, after_edge)) = consume_edge_operator(cursor) else {
            return Err(MermaidError {
                message: format!("unsupported flowchart connector near: {cursor}"),
            });
        };
        cursor = after_edge.trim_start();
        let Some((next_node, after_node)) = consume_node_token(cursor) else {
            return Err(MermaidError {
                message: format!("missing target node after edge in: {stmt}"),
            });
        };
        let next_idx = upsert_node(nodes, node_map, next_node);
        edges.push(RawFlowEdge {
            from: prev_idx,
            to: next_idx,
            style,
            label,
        });
        prev_idx = next_idx;
        cursor = after_node.trim_start();
    }

    Ok(())
}

fn consume_node_token(s: &str) -> Option<((String, Option<(String, FlowNodeShape)>), &str)> {
    let s = s.trim_start();
    let id_len = s
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(*c, '_' | '-' | '.'))
        .map(char::len_utf8)
        .sum::<usize>();
    if id_len == 0 {
        return None;
    }
    let id = s[..id_len].to_string();
    let rest = &s[id_len..];

    // Check multi-char delimiters first: `([ ... ])`, `(( ... ))`, `[[ ... ]]`, `{{ ... }}`
    if let Some((inner, tail)) = consume_wrapped(rest, "([", "])") {
        return Some((
            (
                id,
                Some((clean_mermaid_label(inner), FlowNodeShape::Stadium)),
            ),
            tail,
        ));
    }
    if let Some((inner, tail)) = consume_wrapped(rest, "((", "))") {
        return Some((
            (
                id,
                Some((clean_mermaid_label(inner), FlowNodeShape::Circle)),
            ),
            tail,
        ));
    }
    if let Some((inner, tail)) = consume_wrapped(rest, "[[", "]]") {
        return Some((
            (id, Some((clean_mermaid_label(inner), FlowNodeShape::Rect))),
            tail,
        ));
    }
    if let Some((inner, tail)) = consume_wrapped(rest, "{{", "}}") {
        return Some((
            (
                id,
                Some((clean_mermaid_label(inner), FlowNodeShape::Diamond)),
            ),
            tail,
        ));
    }
    if let Some((inner, tail)) = consume_wrapped(rest, "[", "]") {
        return Some((
            (id, Some((clean_mermaid_label(inner), FlowNodeShape::Rect))),
            tail,
        ));
    }
    if let Some((inner, tail)) = consume_wrapped(rest, "(", ")") {
        return Some((
            (
                id,
                Some((clean_mermaid_label(inner), FlowNodeShape::Rounded)),
            ),
            tail,
        ));
    }
    if let Some((inner, tail)) = consume_wrapped(rest, "{", "}") {
        return Some((
            (
                id,
                Some((clean_mermaid_label(inner), FlowNodeShape::Diamond)),
            ),
            tail,
        ));
    }

    Some(((id, None), rest))
}

fn consume_wrapped<'a>(s: &'a str, open: &str, close: &str) -> Option<(&'a str, &'a str)> {
    let after_open = s.strip_prefix(open)?;
    let bytes = after_open.as_bytes();
    let close_bytes = close.as_bytes();
    let mut in_quotes = false;
    let mut nested = 0usize;
    let open_first = open.as_bytes()[0];
    let close_first = close_bytes[0];
    let single_delim = open.len() == 1 && close.len() == 1;

    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && in_quotes && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if b == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            if bytes[i..].starts_with(close_bytes) && nested == 0 {
                return Some((&after_open[..i], &after_open[i + close.len()..]));
            }
            if single_delim {
                if b == open_first {
                    nested += 1;
                } else if b == close_first {
                    nested = nested.saturating_sub(1);
                }
            }
        }
        i += 1;
    }
    None
}

fn clean_mermaid_label(raw: &str) -> String {
    let trimmed = raw.trim();
    let unquoted = if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    unquoted
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("<br>", "\n")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn consume_pipe_label(s: &str) -> (Option<String>, &str) {
    let trimmed = s.trim_start();
    if let Some(after_pipe) = trimmed.strip_prefix('|')
        && let Some(end) = after_pipe.find('|')
    {
        let label = clean_mermaid_label(&after_pipe[..end]);
        return ((!label.is_empty()).then_some(label), &after_pipe[end + 1..]);
    }
    (None, s)
}

fn consume_edge_operator(s: &str) -> Option<(FlowEdgeStyle, Option<String>, &str)> {
    let s = s.trim_start();

    if let Some(rest) = s.strip_prefix("<-->") {
        let (lbl, tail) = consume_pipe_label(rest);
        return Some((FlowEdgeStyle::BiArrow, lbl, tail));
    }
    if let Some(rest) = s.strip_prefix("-.->") {
        let (lbl, tail) = consume_pipe_label(rest);
        return Some((FlowEdgeStyle::DashedArrow, lbl, tail));
    }
    if let Some(rest) = s.strip_prefix("==>") {
        let (lbl, tail) = consume_pipe_label(rest);
        return Some((FlowEdgeStyle::ThickArrow, lbl, tail));
    }
    if let Some(rest) = s.strip_prefix("-->") {
        let (lbl, tail) = consume_pipe_label(rest);
        return Some((FlowEdgeStyle::SolidArrow, lbl, tail));
    }

    // Inline labeled connectors:
    // `-. text .->`, `== text ==>`, `-- text -->`, `-- text ---`
    if let Some(after_open) = s.strip_prefix("-.")
        && let Some(idx) = after_open.find(".->")
    {
        let lbl = clean_mermaid_label(&after_open[..idx]);
        return Some((
            FlowEdgeStyle::DashedArrow,
            (!lbl.is_empty()).then_some(lbl),
            &after_open[idx + 3..],
        ));
    }
    if let Some(after_open) = s.strip_prefix("==")
        && let Some(idx) = after_open.find("==>")
    {
        let lbl = clean_mermaid_label(&after_open[..idx]);
        return Some((
            FlowEdgeStyle::ThickArrow,
            (!lbl.is_empty()).then_some(lbl),
            &after_open[idx + 3..],
        ));
    }
    if let Some(rest) = s.strip_prefix("---") {
        let (lbl, tail) = consume_pipe_label(rest);
        return Some((FlowEdgeStyle::SolidLine, lbl, tail));
    }
    if let Some(after_open) = s.strip_prefix("--") {
        let arrow_pos = after_open.find("-->");
        let line_pos = after_open.find("---");
        match (arrow_pos, line_pos) {
            (Some(a), Some(l)) if l < a => {
                let lbl = clean_mermaid_label(&after_open[..l]);
                return Some((
                    FlowEdgeStyle::SolidLine,
                    (!lbl.is_empty()).then_some(lbl),
                    &after_open[l + 3..],
                ));
            }
            (Some(a), _) => {
                let lbl = clean_mermaid_label(&after_open[..a]);
                return Some((
                    FlowEdgeStyle::SolidArrow,
                    (!lbl.is_empty()).then_some(lbl),
                    &after_open[a + 3..],
                ));
            }
            (None, Some(l)) => {
                let lbl = clean_mermaid_label(&after_open[..l]);
                return Some((
                    FlowEdgeStyle::SolidLine,
                    (!lbl.is_empty()).then_some(lbl),
                    &after_open[l + 3..],
                ));
            }
            (None, None) => {}
        }
    }

    None
}

fn measure_node_box(label: &str, shape: FlowNodeShape) -> (f32, f32) {
    match shape {
        FlowNodeShape::StartState => (20.0, 20.0),
        FlowNodeShape::EndState => (24.0, 24.0),
        FlowNodeShape::Circle => {
            let max_chars = label
                .split('\n')
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(1) as f32;
            let lines = label.split('\n').count() as f32;
            let d = (max_chars * 8.0 + 28.0).max(lines * 20.0 + 24.0).max(54.0);
            (d, d)
        }
        FlowNodeShape::Diamond => {
            let max_chars = label
                .split('\n')
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(1) as f32;
            let lines = label.split('\n').count() as f32;
            let w = (max_chars * 8.4 + 48.0).max(108.0);
            let h = (lines * 18.0 + 34.0).max(58.0);
            (w, h)
        }
        FlowNodeShape::Rect | FlowNodeShape::Rounded | FlowNodeShape::Stadium => {
            let max_chars = label
                .split('\n')
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(1) as f32;
            let lines = label.split('\n').count() as f32;
            let w = (max_chars * 8.0 + 34.0).max(88.0);
            let h = (lines * 18.0 + 22.0).max(40.0);
            (w, h)
        }
    }
}

/// Enforces the node/edge caps before the super-linear layout passes.
fn check_graph_size(nodes: &[RawFlowNode], edges: &[RawFlowEdge]) -> Result<(), MermaidError> {
    if nodes.len() > MAX_MERMAID_NODES || edges.len() > MAX_MERMAID_EDGES {
        return Err(MermaidError {
            message: format!(
                "Mermaid diagram exceeds maximum of {MAX_MERMAID_NODES} nodes / {MAX_MERMAID_EDGES} edges ({} nodes, {} edges)",
                nodes.len(),
                edges.len()
            ),
        });
    }
    Ok(())
}

fn layout_sugiyama(
    direction: FlowDirection,
    raw_nodes: Vec<RawFlowNode>,
    raw_edges: Vec<RawFlowEdge>,
) -> LayeredGraphLayout {
    let n = raw_nodes.len();
    // 1. Cycle-breaking via DFS color marking so longest-path layering terminates cleanly.
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dag_edges: Vec<(usize, usize)> = Vec::with_capacity(raw_edges.len());
    for e in &raw_edges {
        if e.from != e.to {
            adj[e.from].push(e.to);
        }
    }
    let mut color = vec![0u8; n]; // 0 = unvisited, 1 = active, 2 = done
    let mut reversed_pairs: FxHashSet<(usize, usize)> = FxHashSet::default();
    // Iterative DFS with an explicit (node, child-index) stack: a
    // recursive walk overflows the call stack on a long user-supplied
    // chain (`A-->B-->C...`). Same color/back-edge semantics.
    fn dfs_cycle(
        start: usize,
        adj: &[Vec<usize>],
        color: &mut [u8],
        reversed: &mut FxHashSet<(usize, usize)>,
    ) {
        color[start] = 1;
        let mut stack: Vec<(usize, usize)> = vec![(start, 0)];
        while let Some(&mut (u, ref mut child_idx)) = stack.last_mut() {
            if *child_idx >= adj[u].len() {
                color[u] = 2;
                stack.pop();
                continue;
            }
            let v = adj[u][*child_idx];
            *child_idx += 1;
            if color[v] == 1 {
                reversed.insert((u, v));
            } else if color[v] == 0 {
                color[v] = 1;
                stack.push((v, 0));
            }
        }
    }
    for i in 0..n {
        if color[i] == 0 {
            dfs_cycle(i, &adj, &mut color, &mut reversed_pairs);
        }
    }
    for e in &raw_edges {
        if e.from == e.to {
            continue;
        }
        if reversed_pairs.contains(&(e.from, e.to)) {
            dag_edges.push((e.to, e.from));
        } else {
            dag_edges.push((e.from, e.to));
        }
    }

    // 2. Topological longest-path layer assignment
    let mut indegree = vec![0usize; n];
    let mut dag_out: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut dag_in: Vec<Vec<usize>> = vec![Vec::new(); n];
    for &(u, v) in &dag_edges {
        dag_out[u].push(v);
        dag_in[v].push(u);
        indegree[v] += 1;
    }

    let mut queue: std::collections::VecDeque<usize> =
        (0..n).filter(|&i| indegree[i] == 0).collect();
    let mut layers = vec![0usize; n];
    let mut visited = 0usize;
    while let Some(u) = queue.pop_front() {
        visited += 1;
        for &v in &dag_out[u] {
            layers[v] = layers[v].max(layers[u] + 1);
            indegree[v] -= 1;
            if indegree[v] == 0 {
                queue.push_back(v);
            }
        }
    }
    if visited < n {
        // Fallback if multi-edge residual cycle remained
        for (i, layer) in layers.iter_mut().enumerate() {
            if indegree[i] > 0 {
                *layer = i;
            }
        }
    }

    let max_layer = layers.iter().copied().max().unwrap_or(0);
    if matches!(
        direction,
        FlowDirection::BottomTop | FlowDirection::RightLeft
    ) {
        for l in &mut layers {
            *l = max_layer - *l;
        }
    }

    let num_layers = max_layer + 1;
    let mut layer_nodes: Vec<Vec<usize>> = vec![Vec::new(); num_layers];
    for (idx, &l) in layers.iter().enumerate() {
        layer_nodes[l].push(idx);
    }

    // 3. Barycenter crossing minimization (forward & backward sweeps)
    let mut pos_in_layer = vec![0usize; n];
    let update_positions = |layer_nodes: &[Vec<usize>], pos_in_layer: &mut [usize]| {
        for nodes_in_l in layer_nodes {
            for (rank, &u) in nodes_in_l.iter().enumerate() {
                pos_in_layer[u] = rank;
            }
        }
    };
    update_positions(&layer_nodes, &mut pos_in_layer);

    for pass in 0..6usize {
        if pass.is_multiple_of(2) {
            for (l, nodes_at_l) in layer_nodes.iter_mut().enumerate().take(num_layers).skip(1) {
                sort_by_barycenter(nodes_at_l, l - 1, &dag_in, &dag_out, &layers, &pos_in_layer);
                for (rank, &u) in nodes_at_l.iter().enumerate() {
                    pos_in_layer[u] = rank;
                }
            }
        } else {
            for l in (0..num_layers.saturating_sub(1)).rev() {
                sort_by_barycenter(
                    &mut layer_nodes[l],
                    l + 1,
                    &dag_in,
                    &dag_out,
                    &layers,
                    &pos_in_layer,
                );
                for (rank, &u) in layer_nodes[l].iter().enumerate() {
                    pos_in_layer[u] = rank;
                }
            }
        }
    }

    // 4. Coordinate assignment
    let sizes: Vec<(f32, f32)> = raw_nodes
        .iter()
        .map(|nd| measure_node_box(&nd.label, nd.shape))
        .collect();

    let pad = 28.0_f32;
    let sibling_gap = 34.0_f32;
    let has_edge_labels = raw_edges.iter().any(|e| e.label.is_some());
    let layer_gap = if has_edge_labels { 76.0_f32 } else { 56.0_f32 };

    let mut positioned = vec![
        PositionedNode {
            id: String::new(),
            label: String::new(),
            shape: FlowNodeShape::Rect,
            cx: 0.0,
            cy: 0.0,
            width: 0.0,
            height: 0.0,
        };
        n
    ];

    let horizontal = matches!(
        direction,
        FlowDirection::LeftRight | FlowDirection::RightLeft
    );
    let (total_w, total_h) = if horizontal {
        let layer_heights: Vec<f32> = layer_nodes
            .iter()
            .map(|ln| {
                if ln.is_empty() {
                    0.0
                } else {
                    ln.iter().map(|&u| sizes[u].1).sum::<f32>()
                        + sibling_gap * (ln.len().saturating_sub(1) as f32)
                }
            })
            .collect();
        let layer_widths: Vec<f32> = layer_nodes
            .iter()
            .map(|ln| ln.iter().map(|&u| sizes[u].0).fold(0.0_f32, f32::max))
            .collect();

        let max_h = layer_heights.iter().copied().fold(80.0_f32, f32::max);
        let mut cur_x = pad;
        for (l, ln) in layer_nodes.iter().enumerate() {
            let lw = layer_widths[l];
            let lh = layer_heights[l];
            let mut cur_y = pad + (max_h - lh) * 0.5;
            for &u in ln {
                let (w, h) = sizes[u];
                positioned[u] = PositionedNode {
                    id: raw_nodes[u].id.clone(),
                    label: raw_nodes[u].label.clone(),
                    shape: raw_nodes[u].shape,
                    cx: cur_x + lw * 0.5,
                    cy: cur_y + h * 0.5,
                    width: w,
                    height: h,
                };
                cur_y += h + sibling_gap;
            }
            cur_x += lw + layer_gap;
        }
        let total_w = (cur_x - layer_gap + pad).max(160.0);
        (total_w, max_h + pad * 2.0)
    } else {
        let layer_widths: Vec<f32> = layer_nodes
            .iter()
            .map(|ln| {
                if ln.is_empty() {
                    0.0
                } else {
                    ln.iter().map(|&u| sizes[u].0).sum::<f32>()
                        + sibling_gap * (ln.len().saturating_sub(1) as f32)
                }
            })
            .collect();
        let layer_heights: Vec<f32> = layer_nodes
            .iter()
            .map(|ln| ln.iter().map(|&u| sizes[u].1).fold(0.0_f32, f32::max))
            .collect();

        let max_w = layer_widths.iter().copied().fold(120.0_f32, f32::max);
        let mut cur_y = pad;
        for (l, ln) in layer_nodes.iter().enumerate() {
            let lh = layer_heights[l];
            let lw = layer_widths[l];
            let mut cur_x = pad + (max_w - lw) * 0.5;
            for &u in ln {
                let (w, h) = sizes[u];
                positioned[u] = PositionedNode {
                    id: raw_nodes[u].id.clone(),
                    label: raw_nodes[u].label.clone(),
                    shape: raw_nodes[u].shape,
                    cx: cur_x + w * 0.5,
                    cy: cur_y + lh * 0.5,
                    width: w,
                    height: h,
                };
                cur_x += w + sibling_gap;
            }
            cur_y += lh + layer_gap;
        }
        let total_h = (cur_y - layer_gap + pad).max(100.0);
        (max_w + pad * 2.0, total_h)
    };

    let edges = raw_edges
        .into_iter()
        .map(|e| PositionedEdge {
            from: e.from,
            to: e.to,
            style: e.style,
            label: e.label,
        })
        .collect();

    LayeredGraphLayout {
        direction,
        nodes: positioned,
        edges,
        width: total_w,
        height: total_h,
    }
}

/// Sorts one layer by neighbor barycenter with keys computed once per
/// node. (A comparator recomputing barycenters would re-walk
/// adjacency inside every comparison: O(L log L * degree).) The key
/// depends only on the *adjacent* layer's positions, which do not
/// change while this layer sorts, so precomputing is exact.
fn sort_by_barycenter(
    layer: &mut [usize],
    neighbor_layer: usize,
    dag_in: &[Vec<usize>],
    dag_out: &[Vec<usize>],
    layers: &[usize],
    pos_in_layer: &[usize],
) {
    let mut keyed: Vec<(usize, f32)> = layer
        .iter()
        .map(|&node| {
            (
                node,
                neighbor_barycenter(node, neighbor_layer, dag_in, dag_out, layers, pos_in_layer),
            )
        })
        .collect();
    keyed.sort_by(|&(a, bary_a), &(b, bary_b)| {
        bary_a
            .partial_cmp(&bary_b)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.cmp(&b))
    });
    for (slot, (node, _)) in layer.iter_mut().zip(keyed) {
        *slot = node;
    }
}

fn neighbor_barycenter(
    u: usize,
    target_layer: usize,
    dag_in: &[Vec<usize>],
    dag_out: &[Vec<usize>],
    layers: &[usize],
    pos_in_layer: &[usize],
) -> f32 {
    let mut sum = 0.0_f32;
    let mut count = 0usize;
    for &v in dag_in[u].iter().chain(dag_out[u].iter()) {
        if layers[v] == target_layer {
            sum += pos_in_layer[v] as f32;
            count += 1;
        }
    }
    if count == 0 {
        pos_in_layer[u] as f32
    } else {
        sum / (count as f32)
    }
}

// ============================================================================
// State Diagram Parser
// ============================================================================

fn parse_state_diagram(lines: &[&str]) -> Result<LayeredGraphLayout, MermaidError> {
    let mut direction = FlowDirection::TopDown;
    let mut nodes: Vec<RawFlowNode> = Vec::new();
    let mut node_map: FxHashMap<String, usize> = FxHashMap::default();
    let mut edges: Vec<RawFlowEdge> = Vec::new();
    let mut start_id: Option<usize> = None;
    let mut end_id: Option<usize> = None;

    for raw_line in lines {
        let stmt = raw_line.trim();
        if stmt.is_empty() || stmt == "{" || stmt == "}" {
            continue;
        }
        let lower = stmt.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("direction ") {
            if let Ok(dir) = parse_direction(rest.trim()) {
                direction = dir;
            }
            continue;
        }
        if lower.starts_with("note ") || lower == "end note" {
            continue;
        }

        // `state "Description" as S1`
        if let Some(after_state) = stmt.strip_prefix("state ") {
            let after_state = after_state.trim();
            if let Some(as_pos) = after_state.rfind(" as ") {
                let desc = clean_mermaid_label(&after_state[..as_pos]);
                let id = after_state[as_pos + 4..]
                    .trim()
                    .trim_end_matches('{')
                    .trim();
                if !id.is_empty() {
                    upsert_node(
                        &mut nodes,
                        &mut node_map,
                        (id.to_string(), Some((desc, FlowNodeShape::Rounded))),
                    );
                    continue;
                }
            }
        }

        // Transition: `A --> B : event` or `[*] --> StateA`
        if let Some(arrow_pos) = stmt.find("-->") {
            let lhs = stmt[..arrow_pos].trim();
            let rhs_full = stmt[arrow_pos + 3..].trim();
            let (rhs, label) = if let Some(colon_pos) = rhs_full.find(':') {
                let lbl = clean_mermaid_label(&rhs_full[colon_pos + 1..]);
                (
                    rhs_full[..colon_pos].trim(),
                    (!lbl.is_empty()).then_some(lbl),
                )
            } else {
                (rhs_full, None)
            };

            if lhs.is_empty() || rhs.is_empty() {
                return Err(MermaidError {
                    message: format!("malformed state transition: {stmt}"),
                });
            }

            let from_idx = if lhs == "[*]" {
                *start_id.get_or_insert_with(|| {
                    let idx = nodes.len();
                    nodes.push(RawFlowNode {
                        id: "__start__".into(),
                        label: String::new(),
                        shape: FlowNodeShape::StartState,
                        explicit_shape: true,
                    });
                    idx
                })
            } else {
                ensure_state_node(&mut nodes, &mut node_map, lhs)
            };

            let to_idx = if rhs == "[*]" {
                *end_id.get_or_insert_with(|| {
                    let idx = nodes.len();
                    nodes.push(RawFlowNode {
                        id: "__end__".into(),
                        label: String::new(),
                        shape: FlowNodeShape::EndState,
                        explicit_shape: true,
                    });
                    idx
                })
            } else {
                ensure_state_node(&mut nodes, &mut node_map, rhs)
            };

            edges.push(RawFlowEdge {
                from: from_idx,
                to: to_idx,
                style: FlowEdgeStyle::SolidArrow,
                label,
            });
            continue;
        }

        // `StateA : Description`
        if let Some(colon_pos) = stmt.find(':') {
            let id = stmt[..colon_pos].trim();
            let desc = clean_mermaid_label(&stmt[colon_pos + 1..]);
            if !id.is_empty() && !id.contains(' ') {
                let label = if desc.is_empty() {
                    id.to_string()
                } else {
                    format!("{id}\n{desc}")
                };
                upsert_node(
                    &mut nodes,
                    &mut node_map,
                    (id.to_string(), Some((label, FlowNodeShape::Rounded))),
                );
                continue;
            }
        }

        // Standalone state identifier
        if stmt
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
        {
            ensure_state_node(&mut nodes, &mut node_map, stmt);
        } else {
            return Err(MermaidError {
                message: format!("unsupported stateDiagram statement: {stmt}"),
            });
        }
    }

    if nodes.is_empty() {
        return Err(MermaidError {
            message: "stateDiagram contains no states".into(),
        });
    }

    check_graph_size(&nodes, &edges)?;
    Ok(layout_sugiyama(direction, nodes, edges))
}

fn ensure_state_node(
    nodes: &mut Vec<RawFlowNode>,
    node_map: &mut FxHashMap<String, usize>,
    id: &str,
) -> usize {
    if let Some(&idx) = node_map.get(id) {
        idx
    } else {
        let idx = nodes.len();
        nodes.push(RawFlowNode {
            id: id.to_string(),
            label: id.to_string(),
            shape: FlowNodeShape::Rounded,
            explicit_shape: false,
        });
        node_map.insert(id.to_string(), idx);
        idx
    }
}

// ============================================================================
// Sequence Diagram Parser
// ============================================================================

fn parse_sequence_diagram(lines: &[&str]) -> Result<SequenceDiagram, MermaidError> {
    let mut participants: Vec<SeqParticipant> = Vec::new();
    let mut part_map: FxHashMap<String, usize> = FxHashMap::default();
    let mut messages: Vec<SeqMessage> = Vec::new();

    let ensure_part = |id: &str,
                       label: Option<String>,
                       is_actor: bool,
                       participants: &mut Vec<SeqParticipant>,
                       part_map: &mut FxHashMap<String, usize>|
     -> usize {
        if let Some(&idx) = part_map.get(id) {
            if let Some(lbl) = label {
                participants[idx].label = lbl;
            }
            if is_actor {
                participants[idx].is_actor = true;
            }
            idx
        } else {
            let idx = participants.len();
            participants.push(SeqParticipant {
                id: id.to_string(),
                label: label.unwrap_or_else(|| id.to_string()),
                is_actor,
            });
            part_map.insert(id.to_string(), idx);
            idx
        }
    };

    for raw_line in lines {
        let stmt = raw_line.trim();
        if stmt.is_empty() {
            continue;
        }
        let lower = stmt.to_ascii_lowercase();
        if lower == "autonumber"
            || lower == "end"
            || lower.starts_with("activate ")
            || lower.starts_with("deactivate ")
            || lower.starts_with("note ")
            || lower.starts_with("loop ")
            || lower.starts_with("alt ")
            || lower.starts_with("else")
            || lower.starts_with("opt ")
            || lower.starts_with("par ")
            || lower.starts_with("rect ")
        {
            continue;
        }

        if let Some(rest) = stmt
            .strip_prefix("participant ")
            .or_else(|| stmt.strip_prefix("Participant "))
        {
            let (id, lbl) = parse_participant_decl(rest);
            if !id.is_empty() {
                ensure_part(&id, Some(lbl), false, &mut participants, &mut part_map);
            }
            continue;
        }
        if let Some(rest) = stmt
            .strip_prefix("actor ")
            .or_else(|| stmt.strip_prefix("Actor "))
        {
            let (id, lbl) = parse_participant_decl(rest);
            if !id.is_empty() {
                ensure_part(&id, Some(lbl), true, &mut participants, &mut part_map);
            }
            continue;
        }

        if let Some((lhs, dashed, rhs_and_msg)) = split_sequence_arrow(stmt) {
            let Some(colon_idx) = rhs_and_msg.find(':') else {
                return Err(MermaidError {
                    message: format!("sequence message missing ':': {stmt}"),
                });
            };
            let rhs = rhs_and_msg[..colon_idx]
                .trim()
                .trim_start_matches(['+', '-'])
                .trim();
            let msg = clean_mermaid_label(&rhs_and_msg[colon_idx + 1..]);
            let lhs = lhs.trim();
            if lhs.is_empty() || rhs.is_empty() {
                return Err(MermaidError {
                    message: format!("invalid sequence participants in: {stmt}"),
                });
            }
            let from = ensure_part(lhs, None, false, &mut participants, &mut part_map);
            let to = ensure_part(rhs, None, false, &mut participants, &mut part_map);
            messages.push(SeqMessage {
                from,
                to,
                label: msg,
                dashed,
            });
            continue;
        }

        return Err(MermaidError {
            message: format!("unsupported sequenceDiagram statement: {stmt}"),
        });
    }

    if participants.is_empty() {
        return Err(MermaidError {
            message: "sequenceDiagram has no participants".into(),
        });
    }

    Ok(SequenceDiagram {
        participants,
        messages,
    })
}

fn parse_participant_decl(rest: &str) -> (String, String) {
    let rest = rest.trim().trim_end_matches(';').trim();
    if let Some(as_pos) = rest.find(" as ") {
        let id = clean_mermaid_label(&rest[..as_pos]);
        let label = clean_mermaid_label(&rest[as_pos + 4..]);
        (id, label)
    } else {
        let id = clean_mermaid_label(rest);
        (id.clone(), id)
    }
}

fn split_sequence_arrow(stmt: &str) -> Option<(&str, bool, &str)> {
    // Check longer arrow operators before shorter prefixes!
    for (pat, dashed) in [
        ("-->>", true),
        ("->>", false),
        ("--x", true),
        ("-x", false),
        ("-->", true),
        ("->", false),
    ] {
        if let Some(pos) = stmt.find(pat) {
            return Some((&stmt[..pos], dashed, &stmt[pos + pat.len()..]));
        }
    }
    None
}

// ============================================================================
// XYChart Parser
// ============================================================================

fn parse_xychart(lines: &[&str]) -> Result<XyChartDiagram, MermaidError> {
    let mut title = None;
    let mut x_title = None;
    let mut x_categories = Vec::new();
    let mut y_title = None;
    let mut y_range = None;
    let mut series = Vec::new();

    for raw_line in lines {
        let stmt = raw_line.trim();
        if stmt.is_empty() {
            continue;
        }
        let lower = stmt.to_ascii_lowercase();
        if let Some(rest) = stmt
            .strip_prefix("title ")
            .or_else(|| lower.starts_with("title ").then(|| &stmt["title ".len()..]))
        {
            title = Some(clean_mermaid_label(rest));
        } else if lower.starts_with("x-axis") {
            let rest = stmt["x-axis".len()..].trim();
            let (axis_lbl, after_lbl) = extract_optional_axis_title(rest);
            if !axis_lbl.is_empty() {
                x_title = Some(axis_lbl);
            }
            if let Some(open_b) = after_lbl.find('[')
                && let Some(close_b) = after_lbl.rfind(']')
                && close_b > open_b
            {
                x_categories = after_lbl[open_b + 1..close_b]
                    .split(',')
                    .map(clean_mermaid_label)
                    .filter(|s| !s.is_empty())
                    .collect();
            } else if let Some((lo, hi)) = parse_arrow_range(after_lbl) {
                let steps = 5usize;
                for i in 0..=steps {
                    let v = lo + (hi - lo) * (i as f32 / steps as f32);
                    x_categories.push(format_compact_number(v));
                }
            }
        } else if lower.starts_with("y-axis") {
            let rest = stmt["y-axis".len()..].trim();
            let (axis_lbl, after_lbl) = extract_optional_axis_title(rest);
            if !axis_lbl.is_empty() {
                y_title = Some(axis_lbl);
            }
            if let Some(range) = parse_arrow_range(after_lbl) {
                y_range = Some(range);
            }
        } else if lower.starts_with("bar") {
            let values = parse_numeric_bracket_list(&stmt["bar".len()..])?;
            series.push(XySeries::Bar(values));
        } else if lower.starts_with("line") {
            let values = parse_numeric_bracket_list(&stmt["line".len()..])?;
            series.push(XySeries::Line(values));
        } else {
            return Err(MermaidError {
                message: format!("unsupported xychart statement: {stmt}"),
            });
        }
    }

    if series.is_empty() {
        return Err(MermaidError {
            message: "xychart-beta requires at least one bar or line series".into(),
        });
    }

    Ok(XyChartDiagram {
        title,
        x_title,
        x_categories,
        y_title,
        y_range,
        series,
    })
}

fn extract_optional_axis_title(rest: &str) -> (String, &str) {
    let rest = rest.trim();
    if let Some(after_q) = rest.strip_prefix('"')
        && let Some(end_q) = after_q.find('"')
    {
        return (
            clean_mermaid_label(&after_q[..end_q]),
            after_q[end_q + 1..].trim(),
        );
    }
    if rest.starts_with('[') {
        return (String::new(), rest);
    }
    if let Some(b_pos) = rest.find('[') {
        return (clean_mermaid_label(&rest[..b_pos]), &rest[b_pos..]);
    }
    if let Some(arrow_pos) = rest.find("-->") {
        let before = rest[..arrow_pos].trim();
        // Split last numeric token from preceding title words
        if let Some(space_idx) = before.rfind(' ') {
            if before[space_idx + 1..].trim().parse::<f32>().is_ok() {
                return (
                    clean_mermaid_label(&before[..space_idx]),
                    &rest[space_idx + 1..],
                );
            }
        } else if before.parse::<f32>().is_ok() {
            return (String::new(), rest);
        }
    }
    (clean_mermaid_label(rest), "")
}

fn parse_arrow_range(s: &str) -> Option<(f32, f32)> {
    let arrow = s.find("-->")?;
    let lo: f32 = s[..arrow].trim().parse().ok()?;
    let hi: f32 = s[arrow + 3..].trim().parse().ok()?;
    (lo.is_finite() && hi.is_finite() && hi > lo).then_some((lo, hi))
}

fn parse_numeric_bracket_list(s: &str) -> Result<Vec<f32>, MermaidError> {
    let Some(open) = s.find('[') else {
        return Err(MermaidError {
            message: format!("expected '[...]' numeric array in: {s}"),
        });
    };
    let Some(close) = s.rfind(']') else {
        return Err(MermaidError {
            message: format!("unclosed '[...]' array in: {s}"),
        });
    };
    let mut vals = Vec::new();
    for part in s[open + 1..close].split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: f32 = trimmed.parse().map_err(|_| MermaidError {
            message: format!("invalid number '{trimmed}' in xychart series"),
        })?;
        if !v.is_finite() {
            return Err(MermaidError {
                message: "non-finite number in xychart series".into(),
            });
        }
        vals.push(v);
    }
    if vals.is_empty() {
        return Err(MermaidError {
            message: "empty xychart series".into(),
        });
    }
    Ok(vals)
}

fn format_compact_number(v: f32) -> String {
    if (v - v.round()).abs() < 1e-4 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.1}")
    }
}

// ============================================================================
// Scene2D Builders
// ============================================================================

struct IdGen(usize);

impl IdGen {
    fn next(&mut self, prefix: &str) -> String {
        let id = format!("{prefix}-{}", self.0);
        self.0 += 1;
        id
    }
}

fn base_node(id: String, kind: Scene2DNodeKind) -> Scene2DNode {
    Scene2DNode {
        id,
        hit_id: None,
        hit_bounds: None,
        clip: None,
        shadow: None,
        semantic: None,
        transform: Scene2DTransform::identity(),
        opacity: 1.0,
        transition: None,
        kind,
    }
}

fn push_multiline_centered_text(
    nodes: &mut Vec<Scene2DNode>,
    ids: &mut IdGen,
    cx: f32,
    cy: f32,
    label: &str,
    font_size: f32,
    color: Scene2DColor,
) {
    let lines: Vec<&str> = label
        .split('\n')
        .map(|l| l.trim_matches('\r'))
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() {
        return;
    }
    let line_step = font_size * 1.28;
    let total_h = line_step * lines.len() as f32;
    let start_y = cy - total_h * 0.5;
    for (idx, line) in lines.iter().enumerate() {
        nodes.push(base_node(
            ids.next("txt"),
            Scene2DNodeKind::Text {
                origin: ScenePoint::new(cx, start_y + idx as f32 * line_step),
                content: (*line).to_string(),
                size: font_size,
                color,
                font: None,
                align: Scene2DTextAlign::Center,
            },
        ));
    }
}

fn push_arrowhead(
    nodes: &mut Vec<Scene2DNode>,
    ids: &mut IdGen,
    tip: ScenePoint,
    dir_dx: f32,
    dir_dy: f32,
    size: f32,
    color: Scene2DColor,
) {
    let len = (dir_dx * dir_dx + dir_dy * dir_dy).sqrt();
    if len <= 1e-4 {
        return;
    }
    let ux = dir_dx / len;
    let uy = dir_dy / len;
    let px = -uy;
    let py = ux;
    let base_x = tip.x - ux * size;
    let base_y = tip.y - uy * size;
    let wing = size * 0.52;
    nodes.push(base_node(
        ids.next("arrow"),
        Scene2DNodeKind::Path {
            commands: vec![
                Scene2DPathCommand::MoveTo { point: tip },
                Scene2DPathCommand::LineTo {
                    point: ScenePoint::new(base_x + px * wing, base_y + py * wing),
                },
                Scene2DPathCommand::LineTo {
                    point: ScenePoint::new(base_x - px * wing, base_y - py * wing),
                },
                Scene2DPathCommand::Close,
            ],
            fill: Some(Scene2DBrush::solid(color)),
            stroke: None,
        },
    ));
}

fn push_dashed_segment(
    nodes: &mut Vec<Scene2DNode>,
    ids: &mut IdGen,
    start: ScenePoint,
    end: ScenePoint,
    dash_len: f32,
    gap_len: f32,
    stroke: Scene2DStroke,
) {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let dist = (dx * dx + dy * dy).sqrt();
    if dist <= 1e-3 {
        return;
    }
    let ux = dx / dist;
    let uy = dy / dist;
    let mut t = 0.0_f32;
    while t < dist {
        let t_end = (t + dash_len).min(dist);
        nodes.push(base_node(
            ids.next("dash"),
            Scene2DNodeKind::Line {
                start: ScenePoint::new(start.x + ux * t, start.y + uy * t),
                end: ScenePoint::new(start.x + ux * t_end, start.y + uy * t_end),
                stroke,
            },
        ));
        t += dash_len + gap_len;
    }
}

fn shape_anchor(node: &PositionedNode, toward: ScenePoint) -> ScenePoint {
    let dx = toward.x - node.cx;
    let dy = toward.y - node.cy;
    if dx.abs() < 1e-4 && dy.abs() < 1e-4 {
        return ScenePoint::new(node.cx, node.cy + node.height * 0.5);
    }
    match node.shape {
        FlowNodeShape::Circle | FlowNodeShape::StartState | FlowNodeShape::EndState => {
            let r = node.width * 0.5;
            let d = (dx * dx + dy * dy).sqrt();
            ScenePoint::new(node.cx + dx / d * r, node.cy + dy / d * r)
        }
        FlowNodeShape::Diamond => {
            let hw = (node.width * 0.5).max(1.0);
            let hh = (node.height * 0.5).max(1.0);
            let denom = dx.abs() / hw + dy.abs() / hh;
            let t = if denom > 1e-5 { 1.0 / denom } else { 0.0 };
            ScenePoint::new(node.cx + dx * t, node.cy + dy * t)
        }
        FlowNodeShape::Rect | FlowNodeShape::Rounded | FlowNodeShape::Stadium => {
            let hw = (node.width * 0.5).max(1.0);
            let hh = (node.height * 0.5).max(1.0);
            let tx = if dx.abs() > 1e-5 {
                hw / dx.abs()
            } else {
                f32::INFINITY
            };
            let ty = if dy.abs() > 1e-5 {
                hh / dy.abs()
            } else {
                f32::INFINITY
            };
            let t = tx.min(ty);
            ScenePoint::new(node.cx + dx * t, node.cy + dy * t)
        }
    }
}

fn build_layered_graph_scene(
    layout: &LayeredGraphLayout,
    palette: &MermaidPalette,
    accessible_kind: &str,
) -> Scene2DScene {
    let mut scene = Scene2DScene::new(SceneRect::new(0.0, 0.0, layout.width, layout.height));
    scene.background = Some(Scene2DBrush::solid(palette.background));
    scene.semantic = Some(Scene2DSemantic {
        role: Scene2DSemanticRole::Image,
        label: format!("{accessible_kind} ({} nodes)", layout.nodes.len()),
        ..Default::default()
    });

    let mut ids = IdGen(0);
    let horizontal = matches!(
        layout.direction,
        FlowDirection::LeftRight | FlowDirection::RightLeft
    );

    // 1. Edges
    for edge in &layout.edges {
        let src = &layout.nodes[edge.from];
        let dst = &layout.nodes[edge.to];
        let stroke_width = match edge.style {
            FlowEdgeStyle::ThickArrow => 2.8,
            _ => 1.7,
        };
        let stroke = Scene2DStroke {
            width: stroke_width,
            color: palette.edge,
        };

        if edge.from == edge.to {
            // Self-loop above/right of the node
            let sx = src.cx + src.width * 0.25;
            let sy = src.cy - src.height * 0.5;
            let ex = src.cx + src.width * 0.5;
            let ey = src.cy - src.height * 0.15;
            let c1 = ScenePoint::new(sx + 24.0, sy - 28.0);
            let c2 = ScenePoint::new(ex + 28.0, ey - 24.0);
            let end_pt = ScenePoint::new(ex, ey);
            scene.nodes.push(base_node(
                ids.next("loop"),
                Scene2DNodeKind::Path {
                    commands: vec![
                        Scene2DPathCommand::MoveTo {
                            point: ScenePoint::new(sx, sy),
                        },
                        Scene2DPathCommand::CubicTo {
                            control_a: c1,
                            control_b: c2,
                            point: end_pt,
                        },
                    ],
                    fill: None,
                    stroke: Some(stroke),
                },
            ));
            push_arrowhead(
                &mut scene.nodes,
                &mut ids,
                end_pt,
                end_pt.x - c2.x,
                end_pt.y - c2.y,
                8.5,
                palette.edge,
            );
            continue;
        }

        let start = shape_anchor(src, ScenePoint::new(dst.cx, dst.cy));
        let end = shape_anchor(dst, ScenePoint::new(src.cx, src.cy));

        if edge.style == FlowEdgeStyle::DashedArrow {
            push_dashed_segment(&mut scene.nodes, &mut ids, start, end, 6.0, 4.0, stroke);
            push_arrowhead(
                &mut scene.nodes,
                &mut ids,
                end,
                end.x - start.x,
                end.y - start.y,
                8.5,
                palette.edge,
            );
        } else {
            let (c1, c2) = if horizontal {
                let mid_x = f32::midpoint(start.x, end.x);
                (
                    ScenePoint::new(mid_x, start.y),
                    ScenePoint::new(mid_x, end.y),
                )
            } else {
                let mid_y = f32::midpoint(start.y, end.y);
                (
                    ScenePoint::new(start.x, mid_y),
                    ScenePoint::new(end.x, mid_y),
                )
            };
            scene.nodes.push(base_node(
                ids.next("edge"),
                Scene2DNodeKind::Path {
                    commands: vec![
                        Scene2DPathCommand::MoveTo { point: start },
                        Scene2DPathCommand::CubicTo {
                            control_a: c1,
                            control_b: c2,
                            point: end,
                        },
                    ],
                    fill: None,
                    stroke: Some(stroke),
                },
            ));
            if matches!(
                edge.style,
                FlowEdgeStyle::SolidArrow | FlowEdgeStyle::ThickArrow | FlowEdgeStyle::BiArrow
            ) {
                let mut tx = end.x - c2.x;
                let mut ty = end.y - c2.y;
                if tx.abs() < 1e-3 && ty.abs() < 1e-3 {
                    tx = end.x - start.x;
                    ty = end.y - start.y;
                }
                push_arrowhead(&mut scene.nodes, &mut ids, end, tx, ty, 9.0, palette.edge);
            }
            if edge.style == FlowEdgeStyle::BiArrow {
                let mut tx = start.x - c1.x;
                let mut ty = start.y - c1.y;
                if tx.abs() < 1e-3 && ty.abs() < 1e-3 {
                    tx = start.x - end.x;
                    ty = start.y - end.y;
                }
                push_arrowhead(&mut scene.nodes, &mut ids, start, tx, ty, 9.0, palette.edge);
            }
        }

        if let Some(lbl) = &edge.label {
            let mx = f32::midpoint(start.x, end.x);
            let my = f32::midpoint(start.y, end.y);
            let pill_w = (lbl.chars().count() as f32 * 7.0 + 14.0).max(28.0);
            let pill_h = 20.0;
            scene.nodes.push(base_node(
                ids.next("elbl-bg"),
                Scene2DNodeKind::RoundedRect {
                    rect: SceneRect::new(mx - pill_w * 0.5, my - pill_h * 0.5, pill_w, pill_h),
                    radius: 4.0,
                    fill: Some(Scene2DBrush::solid(palette.background)),
                    stroke: Some(Scene2DStroke {
                        width: 1.0,
                        color: palette.muted,
                    }),
                },
            ));
            push_multiline_centered_text(
                &mut scene.nodes,
                &mut ids,
                mx,
                my,
                lbl,
                11.5,
                palette.text,
            );
        }
    }

    // 2. Nodes
    for node in &layout.nodes {
        let node_stroke = Scene2DStroke {
            width: 1.6,
            color: palette.node_stroke,
        };
        let node_fill = Some(Scene2DBrush::solid(palette.node_fill));

        match node.shape {
            FlowNodeShape::StartState => {
                scene.nodes.push(base_node(
                    ids.next("start"),
                    Scene2DNodeKind::Circle {
                        center: ScenePoint::new(node.cx, node.cy),
                        radius: node.width * 0.5,
                        fill: Some(Scene2DBrush::solid(palette.accent)),
                        stroke: None,
                    },
                ));
            }
            FlowNodeShape::EndState => {
                scene.nodes.push(base_node(
                    ids.next("end-outer"),
                    Scene2DNodeKind::Circle {
                        center: ScenePoint::new(node.cx, node.cy),
                        radius: node.width * 0.5,
                        fill: Some(Scene2DBrush::solid(palette.background)),
                        stroke: Some(Scene2DStroke {
                            width: 2.0,
                            color: palette.accent,
                        }),
                    },
                ));
                scene.nodes.push(base_node(
                    ids.next("end-inner"),
                    Scene2DNodeKind::Circle {
                        center: ScenePoint::new(node.cx, node.cy),
                        radius: node.width * 0.27,
                        fill: Some(Scene2DBrush::solid(palette.accent)),
                        stroke: None,
                    },
                ));
            }
            FlowNodeShape::Circle => {
                scene.nodes.push(base_node(
                    ids.next("circle"),
                    Scene2DNodeKind::Circle {
                        center: ScenePoint::new(node.cx, node.cy),
                        radius: node.width * 0.5,
                        fill: node_fill,
                        stroke: Some(node_stroke),
                    },
                ));
                push_multiline_centered_text(
                    &mut scene.nodes,
                    &mut ids,
                    node.cx,
                    node.cy,
                    &node.label,
                    13.0,
                    palette.text,
                );
            }
            FlowNodeShape::Diamond => {
                let hw = node.width * 0.5;
                let hh = node.height * 0.5;
                scene.nodes.push(base_node(
                    ids.next("diamond"),
                    Scene2DNodeKind::Path {
                        commands: vec![
                            Scene2DPathCommand::MoveTo {
                                point: ScenePoint::new(node.cx, node.cy - hh),
                            },
                            Scene2DPathCommand::LineTo {
                                point: ScenePoint::new(node.cx + hw, node.cy),
                            },
                            Scene2DPathCommand::LineTo {
                                point: ScenePoint::new(node.cx, node.cy + hh),
                            },
                            Scene2DPathCommand::LineTo {
                                point: ScenePoint::new(node.cx - hw, node.cy),
                            },
                            Scene2DPathCommand::Close,
                        ],
                        fill: node_fill,
                        stroke: Some(node_stroke),
                    },
                ));
                push_multiline_centered_text(
                    &mut scene.nodes,
                    &mut ids,
                    node.cx,
                    node.cy,
                    &node.label,
                    12.5,
                    palette.text,
                );
            }
            FlowNodeShape::Rect | FlowNodeShape::Rounded | FlowNodeShape::Stadium => {
                let radius = match node.shape {
                    FlowNodeShape::Rect => 4.0,
                    FlowNodeShape::Rounded => 10.0,
                    FlowNodeShape::Stadium => node.height * 0.5,
                    _ => 4.0,
                };
                scene.nodes.push(base_node(
                    ids.next("box"),
                    Scene2DNodeKind::RoundedRect {
                        rect: SceneRect::new(
                            node.cx - node.width * 0.5,
                            node.cy - node.height * 0.5,
                            node.width,
                            node.height,
                        ),
                        radius,
                        fill: node_fill,
                        stroke: Some(node_stroke),
                    },
                ));
                push_multiline_centered_text(
                    &mut scene.nodes,
                    &mut ids,
                    node.cx,
                    node.cy,
                    &node.label,
                    13.0,
                    palette.text,
                );
            }
        }
    }

    scene
}

fn build_sequence_scene(seq: &SequenceDiagram, palette: &MermaidPalette) -> Scene2DScene {
    let p_count = seq.participants.len();
    let box_h = 36.0_f32;
    let top_pad = 20.0_f32;
    let side_pad = 32.0_f32;

    // Spacing wide enough for participant boxes and longest message labels
    let max_part_w = seq
        .participants
        .iter()
        .map(|p| (p.label.chars().count() as f32 * 8.0 + 28.0).max(92.0))
        .fold(96.0_f32, f32::max);
    let max_msg_w = seq
        .messages
        .iter()
        .filter(|m| m.from != m.to)
        .map(|m| m.label.chars().count() as f32 * 7.2 + 36.0)
        .fold(130.0_f32, f32::max);
    let col_step = max_part_w.max(max_msg_w).clamp(130.0, 230.0);

    let width = if p_count <= 1 {
        max_part_w + side_pad * 2.0 + 80.0
    } else {
        side_pad * 2.0 + max_part_w + (p_count - 1) as f32 * col_step
    };
    let msg_start_y = top_pad + box_h + 34.0;
    let row_step = 44.0_f32;
    let lifeline_end_y = msg_start_y + (seq.messages.len() as f32 * row_step).max(24.0);
    let height = lifeline_end_y + 24.0;

    let mut scene = Scene2DScene::new(SceneRect::new(0.0, 0.0, width, height));
    scene.background = Some(Scene2DBrush::solid(palette.background));
    scene.semantic = Some(Scene2DSemantic {
        role: Scene2DSemanticRole::Image,
        label: format!("Sequence diagram ({p_count} participants)"),
        ..Default::default()
    });

    let mut ids = IdGen(0);
    let centers_x: Vec<f32> = (0..p_count)
        .map(|i| side_pad + max_part_w * 0.5 + i as f32 * col_step)
        .collect();

    // Lifelines
    for &cx in &centers_x {
        push_dashed_segment(
            &mut scene.nodes,
            &mut ids,
            ScenePoint::new(cx, top_pad + box_h),
            ScenePoint::new(cx, lifeline_end_y),
            6.0,
            5.0,
            Scene2DStroke {
                width: 1.3,
                color: palette.muted,
            },
        );
    }

    // Participant header cards
    for (i, p) in seq.participants.iter().enumerate() {
        let cx = centers_x[i];
        let bw = (p.label.chars().count() as f32 * 8.0 + 28.0).max(92.0);
        scene.nodes.push(base_node(
            ids.next("part"),
            Scene2DNodeKind::RoundedRect {
                rect: SceneRect::new(cx - bw * 0.5, top_pad, bw, box_h),
                radius: if p.is_actor { 16.0 } else { 6.0 },
                fill: Some(Scene2DBrush::solid(palette.node_fill)),
                stroke: Some(Scene2DStroke {
                    width: 1.6,
                    color: palette.node_stroke,
                }),
            },
        ));
        push_multiline_centered_text(
            &mut scene.nodes,
            &mut ids,
            cx,
            top_pad + box_h * 0.5,
            &p.label,
            13.0,
            palette.text,
        );
    }

    // Messages
    for (idx, msg) in seq.messages.iter().enumerate() {
        let y = msg_start_y + idx as f32 * row_step;
        let x1 = centers_x[msg.from];
        let x2 = centers_x[msg.to];
        let stroke = Scene2DStroke {
            width: 1.6,
            color: palette.edge,
        };

        if msg.from == msg.to {
            let loop_w = 42.0_f32;
            let loop_h = 20.0_f32;
            scene.nodes.push(base_node(
                ids.next("self-msg"),
                Scene2DNodeKind::Path {
                    commands: vec![
                        Scene2DPathCommand::MoveTo {
                            point: ScenePoint::new(x1, y - 6.0),
                        },
                        Scene2DPathCommand::LineTo {
                            point: ScenePoint::new(x1 + loop_w, y - 6.0),
                        },
                        Scene2DPathCommand::LineTo {
                            point: ScenePoint::new(x1 + loop_w, y + loop_h - 6.0),
                        },
                        Scene2DPathCommand::LineTo {
                            point: ScenePoint::new(x1, y + loop_h - 6.0),
                        },
                    ],
                    fill: None,
                    stroke: Some(stroke),
                },
            ));
            push_arrowhead(
                &mut scene.nodes,
                &mut ids,
                ScenePoint::new(x1, y + loop_h - 6.0),
                -1.0,
                0.0,
                8.0,
                palette.edge,
            );
            if !msg.label.is_empty() {
                push_multiline_centered_text(
                    &mut scene.nodes,
                    &mut ids,
                    x1 + loop_w * 0.5 + 16.0,
                    y - 16.0,
                    &msg.label,
                    11.5,
                    palette.text,
                );
            }
        } else {
            let start = ScenePoint::new(x1, y);
            let end = ScenePoint::new(x2, y);
            if msg.dashed {
                push_dashed_segment(&mut scene.nodes, &mut ids, start, end, 6.0, 4.0, stroke);
            } else {
                scene.nodes.push(base_node(
                    ids.next("msg"),
                    Scene2DNodeKind::Line { start, end, stroke },
                ));
            }
            push_arrowhead(
                &mut scene.nodes,
                &mut ids,
                end,
                x2 - x1,
                0.0,
                8.5,
                palette.edge,
            );
            if !msg.label.is_empty() {
                push_multiline_centered_text(
                    &mut scene.nodes,
                    &mut ids,
                    f32::midpoint(x1, x2),
                    y - 11.0,
                    &msg.label,
                    11.5,
                    palette.text,
                );
            }
        }
    }

    scene
}

fn build_xychart_scene(xy: &XyChartDiagram, palette: &MermaidPalette) -> Scene2DScene {
    let width = 560.0_f32;
    let height = 280.0_f32;
    let left_margin = if xy.y_title.is_some() { 68.0 } else { 52.0 };
    let right_margin = 24.0_f32;
    let top_margin = if xy.title.is_some() { 44.0 } else { 22.0 };
    let bottom_margin = if xy.x_title.is_some() { 54.0 } else { 38.0 };

    let plot_w = (width - left_margin - right_margin).max(120.0);
    let plot_h = (height - top_margin - bottom_margin).max(90.0);

    let mut scene = Scene2DScene::new(SceneRect::new(0.0, 0.0, width, height));
    scene.background = Some(Scene2DBrush::solid(palette.background));
    scene.semantic = Some(Scene2DSemantic {
        role: Scene2DSemanticRole::Image,
        label: xy
            .title
            .clone()
            .unwrap_or_else(|| "XY chart diagram".to_string()),
        ..Default::default()
    });

    let mut ids = IdGen(0);

    if let Some(title) = &xy.title {
        push_multiline_centered_text(
            &mut scene.nodes,
            &mut ids,
            width * 0.5,
            20.0,
            title,
            14.5,
            palette.text,
        );
    }

    // Compute Y domain
    let has_bars = xy.series.iter().any(|s| matches!(s, XySeries::Bar(_)));
    let (mut min_v, mut max_v) = (f32::INFINITY, f32::NEG_INFINITY);
    let mut max_len = xy.x_categories.len();
    for s in &xy.series {
        let vals = match s {
            XySeries::Bar(v) | XySeries::Line(v) => v,
        };
        max_len = max_len.max(vals.len());
        for &v in vals {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
    }
    if has_bars {
        min_v = min_v.min(0.0);
        max_v = max_v.max(0.0);
    }
    if !min_v.is_finite() || !max_v.is_finite() {
        min_v = 0.0;
        max_v = 10.0;
    }
    if (max_v - min_v).abs() < 1e-5 {
        max_v = min_v + 1.0;
    } else if xy.y_range.is_none() {
        let pad = (max_v - min_v) * 0.08;
        max_v += pad;
        if min_v < 0.0 {
            min_v -= pad;
        }
    }
    let (y_min, y_max) = xy.y_range.unwrap_or((min_v, max_v));
    let y_span = (y_max - y_min).max(1e-5);
    let map_y = |v: f32| -> f32 {
        let t = ((v - y_min) / y_span).clamp(0.0, 1.0);
        top_margin + plot_h * (1.0 - t)
    };

    // Gridlines & Y ticks
    let ticks = 4usize;
    for i in 0..=ticks {
        let frac = i as f32 / ticks as f32;
        let val = y_min + frac * y_span;
        let y = top_margin + plot_h * (1.0 - frac);
        scene.nodes.push(base_node(
            ids.next("grid"),
            Scene2DNodeKind::Line {
                start: ScenePoint::new(left_margin, y),
                end: ScenePoint::new(left_margin + plot_w, y),
                stroke: Scene2DStroke {
                    width: 1.0,
                    color: Scene2DColor::rgba(
                        palette.muted.r,
                        palette.muted.g,
                        palette.muted.b,
                        0.32,
                    ),
                },
            },
        ));
        scene.nodes.push(base_node(
            ids.next("ytick"),
            Scene2DNodeKind::Text {
                origin: ScenePoint::new(left_margin - 8.0, y - 6.0),
                content: format_compact_number(val),
                size: 10.5,
                color: palette.muted,
                font: None,
                align: Scene2DTextAlign::Right,
            },
        ));
    }

    let n_slots = max_len.max(1);
    let slot_w = plot_w / n_slots as f32;

    // Bar series
    let bar_series: Vec<&Vec<f32>> = xy
        .series
        .iter()
        .filter_map(|s| match s {
            XySeries::Bar(v) => Some(v),
            XySeries::Line(_) => None,
        })
        .collect();
    if !bar_series.is_empty() {
        let b_count = bar_series.len() as f32;
        let group_w = slot_w * 0.68;
        let single_w = (group_w / b_count).max(4.0);
        let zero_y = map_y(0.0_f32.clamp(y_min, y_max));

        for (s_idx, vals) in bar_series.iter().enumerate() {
            let color = if s_idx.is_multiple_of(2) {
                palette.accent
            } else {
                palette.secondary
            };
            for (i, &v) in vals.iter().enumerate() {
                let slot_left = left_margin + i as f32 * slot_w + (slot_w - group_w) * 0.5;
                let bx = slot_left + s_idx as f32 * single_w;
                let vy = map_y(v);
                let top = vy.min(zero_y);
                let bh = (vy - zero_y).abs().max(1.5);
                scene.nodes.push(base_node(
                    ids.next("bar"),
                    Scene2DNodeKind::RoundedRect {
                        rect: SceneRect::new(bx, top, (single_w - 2.0).max(2.0), bh),
                        radius: 2.5,
                        fill: Some(Scene2DBrush::solid(color)),
                        stroke: None,
                    },
                ));
            }
        }
    }

    // Line series
    let mut line_idx = 0usize;
    for s in &xy.series {
        let XySeries::Line(vals) = s else {
            continue;
        };
        let color = if line_idx.is_multiple_of(2) && bar_series.is_empty() {
            palette.accent
        } else {
            palette.secondary
        };
        line_idx += 1;

        let pts: Vec<ScenePoint> = vals
            .iter()
            .enumerate()
            .map(|(i, &v)| ScenePoint::new(left_margin + (i as f32 + 0.5) * slot_w, map_y(v)))
            .collect();
        if pts.len() >= 2 {
            let mut cmds = Vec::with_capacity(pts.len());
            cmds.push(Scene2DPathCommand::MoveTo { point: pts[0] });
            for &pt in &pts[1..] {
                cmds.push(Scene2DPathCommand::LineTo { point: pt });
            }
            scene.nodes.push(base_node(
                ids.next("line"),
                Scene2DNodeKind::Path {
                    commands: cmds,
                    fill: None,
                    stroke: Some(Scene2DStroke { width: 2.2, color }),
                },
            ));
        }
        for pt in pts {
            scene.nodes.push(base_node(
                ids.next("pt"),
                Scene2DNodeKind::Circle {
                    center: pt,
                    radius: 3.5,
                    fill: Some(Scene2DBrush::solid(color)),
                    stroke: Some(Scene2DStroke {
                        width: 1.2,
                        color: palette.background,
                    }),
                },
            ));
        }
    }

    // Axes lines
    let axis_stroke = Scene2DStroke {
        width: 1.4,
        color: palette.edge,
    };
    scene.nodes.push(base_node(
        ids.next("yaxis"),
        Scene2DNodeKind::Line {
            start: ScenePoint::new(left_margin, top_margin),
            end: ScenePoint::new(left_margin, top_margin + plot_h),
            stroke: axis_stroke,
        },
    ));
    scene.nodes.push(base_node(
        ids.next("xaxis"),
        Scene2DNodeKind::Line {
            start: ScenePoint::new(left_margin, top_margin + plot_h),
            end: ScenePoint::new(left_margin + plot_w, top_margin + plot_h),
            stroke: axis_stroke,
        },
    ));

    // X category labels
    for i in 0..n_slots {
        let label = xy
            .x_categories
            .get(i)
            .cloned()
            .unwrap_or_else(|| format!("{}", i + 1));
        let cx = left_margin + (i as f32 + 0.5) * slot_w;
        push_multiline_centered_text(
            &mut scene.nodes,
            &mut ids,
            cx,
            top_margin + plot_h + 14.0,
            &label,
            10.5,
            palette.muted,
        );
    }

    if let Some(xt) = &xy.x_title {
        push_multiline_centered_text(
            &mut scene.nodes,
            &mut ids,
            left_margin + plot_w * 0.5,
            height - 12.0,
            xt,
            11.0,
            palette.text,
        );
    }
    if let Some(yt) = &xy.y_title {
        scene.nodes.push(base_node(
            ids.next("ytitle"),
            Scene2DNodeKind::Text {
                origin: ScenePoint::new(8.0, top_margin - 16.0),
                content: yt.replace(['\r', '\n'], " "),
                size: 10.5,
                color: palette.muted,
                font: None,
                align: Scene2DTextAlign::Left,
            },
        ));
    }

    scene
}

// ============================================================================
// Mermaid Scene Cache + GPUI Block Element Builder + Fallback
// ============================================================================

const MAX_MERMAID_SCENE_CACHE_ENTRIES: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MermaidSceneCacheKey {
    source_hash: u64,
    source_len: usize,
    palette_hash: u64,
}

#[derive(Default)]
struct MermaidSceneCache {
    entries: FxHashMap<MermaidSceneCacheKey, Arc<Scene2DScene>>,
    order: VecDeque<MermaidSceneCacheKey>,
    #[cfg(test)]
    misses: usize,
}

fn hash_mermaid_palette(palette: &MermaidPalette) -> u64 {
    let mut hasher = FxHasher::default();
    for color in [
        palette.background,
        palette.node_fill,
        palette.node_stroke,
        palette.text,
        palette.muted,
        palette.edge,
        palette.accent,
        palette.secondary,
    ] {
        color.r.to_bits().hash(&mut hasher);
        color.g.to_bits().hash(&mut hasher);
        color.b.to_bits().hash(&mut hasher);
        color.a.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

thread_local! {
    static MERMAID_SCENE_CACHE: RefCell<MermaidSceneCache> =
        RefCell::new(MermaidSceneCache::default());
}

fn build_mermaid_scene_cached(
    source: &str,
    diagram: &MermaidDiagram,
    palette: &MermaidPalette,
) -> Option<Arc<Scene2DScene>> {
    let mut hasher = FxHasher::default();
    source.hash(&mut hasher);
    let key = MermaidSceneCacheKey {
        source_hash: hasher.finish(),
        source_len: source.len(),
        palette_hash: hash_mermaid_palette(palette),
    };

    MERMAID_SCENE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some(cached) = cache.entries.get(&key) {
            return Some(Arc::clone(cached));
        }
        #[cfg(test)]
        let () = { cache.misses += 1 };
        let scene = build_mermaid_scene(diagram, palette).ok()?;
        scene.validate().ok()?;
        let scene = Arc::new(scene);
        while cache.entries.len() >= MAX_MERMAID_SCENE_CACHE_ENTRIES {
            let Some(evict) = cache.order.pop_front() else {
                break;
            };
            cache.entries.remove(&evict);
        }
        cache.order.push_back(key);
        cache.entries.insert(key, Arc::clone(&scene));
        Some(scene)
    })
}

/// Render a Mermaid diagram block into a GPUI element, falling back to a styled
/// `"Mermaid (source)"` code block if the snippet contains unsupported syntax.
pub fn render_mermaid_block(
    id: ElementId,
    source: &SharedString,
    parsed: &Result<MermaidDiagram, MermaidError>,
    theme: &MarkdownTheme,
    accent: Rgba,
    border: Rgba,
    window: &mut Window,
    cx: &mut App,
) -> gpui::Stateful<gpui::Div> {
    let palette = MermaidPalette::from_markdown_theme(theme, accent);
    if let Ok(diagram) = parsed
        && let Some(scene) = build_mermaid_scene_cached(source.as_ref(), diagram, &palette)
    {
        let surface_id = ElementId::from((id.clone(), "mermaid-surface"));
        let surface = GameSurface::from_validated_scene(surface_id, scene);
        let h = diagram.estimated_height();
        return div()
            .id(id)
            .w_full()
            .h(px(h))
            .rounded(px(6.0))
            .border_1()
            .border_color(border)
            .bg(theme.code_background)
            .overflow_hidden()
            .child(surface.aria_role(AriaRole::Img));
    }

    // Graceful fallback: styled code block with subtle "Mermaid (source)" badge + Copy button
    let copied_state = window.use_keyed_state((id.clone(), "mermaid-copied"), cx, |_, _| false);
    let is_copied = *copied_state.read(cx);
    let copy_source = source.clone();

    cx.register_accessible(AccessibilityNode {
        element_id: id.clone(),
        label: "Mermaid (source)".into(),
        props: AriaProps::with_role(AriaRole::Code),
    });

    let header = div()
        .flex()
        .items_center()
        .justify_between()
        .px_3()
        .py_1p5()
        .border_b_1()
        .border_color(border)
        .text_xs()
        .text_color(theme.quote)
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .child("Mermaid (source)"),
        )
        .child(
            div()
                .id((id.clone(), "mermaid-copy-btn"))
                .px_2()
                .py_0p5()
                .rounded(px(4.0))
                .cursor_pointer()
                .text_color(theme.body)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_source.to_string()));
                    copied_state.update(cx, |v, _| *v = true);
                    window.refresh();
                })
                .child(if is_copied { "Copied ✓" } else { "Copy" }),
        );

    let scroll_id = ElementId::from((id.clone(), "mermaid-fallback-scroll"));
    div()
        .id(id)
        .w_full()
        .rounded(px(6.0))
        .border_1()
        .border_color(border)
        .bg(theme.code_background)
        .flex()
        .flex_col()
        .child(header)
        .child(
            div()
                .id(scroll_id)
                .overflow_x_scroll()
                .px_3()
                .py_2()
                .font_family(theme.code_font_family.clone())
                .text_color(theme.code_text)
                .child(source.clone()),
        )
}

#[cfg(test)]
mod tests {
    use super::{MermaidDiagram, parse_mermaid};

    #[test]
    fn long_chain_layouts_without_stack_overflow() {
        // 1500-node chain: recursive cycle-DFS used to overflow here.
        let mut source = String::from("flowchart TD\n");
        for i in 0..1_499 {
            source.push_str(&format!("n{i} --> n{}\n", i + 1));
        }
        let diagram = parse_mermaid(&source).expect("long chain parses");
        let MermaidDiagram::Flowchart(layout) = diagram else {
            panic!("expected flowchart");
        };
        assert_eq!(layout.nodes.len(), 1_500);
    }

    #[test]
    fn oversized_diagrams_fail_with_clean_error() {
        let mut source = String::from("flowchart TD\n");
        for i in 0..2_100 {
            source.push_str(&format!("n{i} --> n{}\n", i + 1));
        }
        let error = parse_mermaid(&source).unwrap_err();
        assert!(error.message.contains("exceeds maximum"), "{error:?}");

        let huge = format!("flowchart TD\n{}", "A --> B\n".repeat(40_000));
        let error = parse_mermaid(&huge).unwrap_err();
        assert!(error.message.contains("exceeds maximum"), "{error:?}");
    }

    #[test]
    fn mermaid_scene_cache_reuses_compiled_scene() {
        let source = "flowchart TD\nCacheA --> CacheB\n";
        let diagram = parse_mermaid(source).expect("parses");
        let palette = super::MermaidPalette::default();
        let before = super::MERMAID_SCENE_CACHE.with(|c| c.borrow().misses);
        let first = super::build_mermaid_scene_cached(source, &diagram, &palette).expect("scene");
        let after_first = super::MERMAID_SCENE_CACHE.with(|c| c.borrow().misses);
        let second = super::build_mermaid_scene_cached(source, &diagram, &palette).expect("scene");
        let after_second = super::MERMAID_SCENE_CACHE.with(|c| c.borrow().misses);

        assert_eq!(after_first, before + 1);
        assert_eq!(after_second, after_first, "second call should hit cache");
        assert!(std::sync::Arc::ptr_eq(&first, &second));
    }
}
