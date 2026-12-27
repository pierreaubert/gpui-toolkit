//! Canonical re-serialization and node counting.
//!
//! [`canonical_layout`] renders the normalized form `layout check`
//! echoes: fixed suffix order, single spaces, children parenthesized
//! when plural. Canonical output always reparses to an equal forest,
//! which round-trip tests assert.

// Rust guideline compliant 2026-02-21

use super::LayoutNode;
use std::fmt::Write as _;

/// Renders the canonical form of a node forest.
///
/// # Examples
///
/// ```rust
/// use gpui_layout_expr::{canonical_layout, parse_layout};
///
/// let nodes = parse_layout("V>B\"Hi\"").unwrap();
/// assert_eq!(canonical_layout(&nodes), "V > B\"Hi\"");
/// ```
pub fn canonical_layout(nodes: &[LayoutNode]) -> String {
    // Iterative writer over an explicit work stack: a recursive
    // renderer overflows on deep programmatic trees and copies
    // O(depth^2) bytes on single-child chains (each level formats
    // the whole subtree again). One output buffer, O(n) total.
    enum Work<'a> {
        Node(&'a LayoutNode),
        Text(&'static str),
    }
    let mut out = String::with_capacity(nodes.len().saturating_mul(16));
    let mut stack: Vec<Work<'_>> = Vec::with_capacity(nodes.len().saturating_mul(2));
    if let Some((first, rest)) = nodes.split_first() {
        for node in rest.iter().rev() {
            stack.push(Work::Node(node));
            stack.push(Work::Text(" + "));
        }
        stack.push(Work::Node(first));
    }
    while let Some(work) = stack.pop() {
        match work {
            Work::Text(text) => out.push_str(text),
            Work::Node(node) => {
                write_node_head(&mut out, node);
                match node.children.as_slice() {
                    [] => {}
                    [single] => {
                        out.push_str(" > ");
                        stack.push(Work::Node(single));
                    }
                    children => {
                        out.push_str(" > (");
                        stack.push(Work::Text(")"));
                        if let Some((first, rest)) = children.split_first() {
                            for child in rest.iter().rev() {
                                stack.push(Work::Node(child));
                                stack.push(Work::Text(" + "));
                            }
                            stack.push(Work::Node(first));
                        }
                    }
                }
            }
        }
    }
    out
}

/// Renders one node's head (name and suffixes, no children).
fn write_node_head(out: &mut String, node: &LayoutNode) {
    out.push_str(&node.name);
    if let Some(id) = &node.id {
        out.push('#');
        out.push_str(id);
    }
    if let Some(modifier) = &node.modifier {
        out.push('.');
        out.push_str(modifier);
    }
    if let Some(payload) = &node.payload {
        out.push('"');
        write_escaped_quoted(out, payload);
        out.push('"');
    }
    if !node.attrs.is_empty() {
        out.push('[');
        for (idx, attr) in node.attrs.iter().enumerate() {
            if idx > 0 {
                out.push(' ');
            }
            out.push_str(&attr.key);
            if let Some(value) = &attr.value {
                out.push('=');
                write_attr_value(out, value);
            }
        }
        out.push(']');
    }
    if node.repeat > 1 {
        let _ = write!(out, "*{}", node.repeat);
    }
}

/// Writes `text` directly into `out`, escaping backslashes and quotes without
/// allocating an intermediate `String`.
fn write_escaped_quoted(out: &mut String, text: &str) {
    let bytes = text.as_bytes();
    let mut chunk_start = 0usize;
    for (idx, &byte) in bytes.iter().enumerate() {
        if byte == b'\\' || byte == b'"' {
            out.push_str(&text[chunk_start..idx]);
            out.push('\\');
            out.push(char::from(byte));
            chunk_start = idx + 1;
        }
    }
    out.push_str(&text[chunk_start..]);
}

/// Writes an attr value directly into `out`, quoting it only when needed for reparsing.
fn write_attr_value(out: &mut String, value: &str) {
    if value.is_empty()
        || value
            .bytes()
            .any(|b| matches!(b, b' ' | b'\t' | b']' | b'"'))
    {
        out.push('"');
        write_escaped_quoted(out, value);
        out.push('"');
    } else {
        out.push_str(value);
    }
}

/// Counts nodes with repeats expanded.
///
/// A node with `repeat` 3 counts 3, so the total matches the emitted
/// element count.
///
/// # Examples
///
/// ```rust
/// use gpui_layout_expr::{layout_node_count, parse_layout};
///
/// let nodes = parse_layout("V > (B\"a\" + B\"b\"*2)").unwrap();
/// assert_eq!(layout_node_count(&nodes), 4);
/// ```
pub fn layout_node_count(nodes: &[LayoutNode]) -> usize {
    count_forest(nodes, false).unwrap_or(usize::MAX)
}

/// Checked expanded node count; returns `None` on arithmetic overflow.
pub(crate) fn checked_layout_node_count(nodes: &[LayoutNode]) -> Option<usize> {
    count_forest(nodes, true)
}

/// Iterative post-order expanded count (`repeat * (1 + children)` per
/// node), so deep programmatic trees cannot overflow the call stack.
/// With `checked`, arithmetic overflow yields `None`; otherwise it
/// saturates.
fn count_forest(nodes: &[LayoutNode], checked: bool) -> Option<usize> {
    fn add(a: usize, b: usize, checked: bool) -> Option<usize> {
        if checked {
            a.checked_add(b)
        } else {
            Some(a.saturating_add(b))
        }
    }
    fn mul(a: usize, b: usize, checked: bool) -> Option<usize> {
        if checked {
            a.checked_mul(b)
        } else {
            Some(a.saturating_mul(b))
        }
    }
    enum Frame<'a> {
        Enter(&'a LayoutNode),
        Exit(&'a LayoutNode),
    }
    let mut stack: Vec<Frame<'_>> =
        nodes.iter().rev().map(Frame::Enter).collect();
    let mut results: Vec<usize> = Vec::new();
    while let Some(frame) = stack.pop() {
        match frame {
            Frame::Enter(node) => {
                stack.push(Frame::Exit(node));
                for child in node.children.iter().rev() {
                    stack.push(Frame::Enter(child));
                }
            }
            Frame::Exit(node) => {
                let mut children_sum = 0usize;
                for _ in 0..node.children.len() {
                    let child_count = results.pop().expect("child count computed");
                    children_sum = add(children_sum, child_count, checked)?;
                }
                let expanded = mul(add(1, children_sum, checked)?, node.repeat, checked)?;
                results.push(expanded);
            }
        }
    }
    let mut total = 0usize;
    for count in results {
        total = add(total, count, checked)?;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::{canonical_layout, layout_node_count};
    use crate::{LayoutNode, parse_layout};

    /// Builds a single-child chain of `depth` nested `V` nodes.
    fn deep_chain(depth: usize) -> Vec<LayoutNode> {
        let mut node = LayoutNode {
            name: "V".to_owned(),
            id: None,
            modifier: None,
            payload: None,
            attrs: Vec::new(),
            repeat: 1,
            children: Vec::new(),
            offset: 0,
        };
        for _ in 0..depth {
            node = LayoutNode {
                children: vec![node],
                ..LayoutNode {
                    name: "V".to_owned(),
                    id: None,
                    modifier: None,
                    payload: None,
                    attrs: Vec::new(),
                    repeat: 1,
                    children: Vec::new(),
                    offset: 0,
                }
            };
        }
        vec![node]
    }

    #[test]
    fn deep_programmatic_trees_do_not_overflow() {
        // Way past the parser/validator depth cap: counting and
        // canonicalizing are iterative total functions.
        let nodes = deep_chain(1_000);
        assert_eq!(layout_node_count(&nodes), 1_001);
        let canonical = canonical_layout(&nodes);
        assert!(canonical.starts_with("V > V > V"));
        assert_eq!(canonical.matches(" > ").count(), 1_000);
        // Avoid recursive Vec drop of the 1000-deep tree itself.
        std::mem::forget(nodes);
    }

    /// Parses, canonicalizes, and reparses, returning both forests.
    fn round_trip(text: &str) -> bool {
        let first = parse_layout(text).unwrap();
        let canonical = canonical_layout(&first);
        let second = parse_layout(&canonical).unwrap();
        canonical_layout(&second) == canonical
    }

    #[test]
    fn canonicalizes_spacing_and_order() {
        let nodes = parse_layout("V>(Tx\"Hi\"+B\"Ok\")").unwrap();
        assert_eq!(canonical_layout(&nodes), "V > (Tx\"Hi\" + B\"Ok\")");
        let nodes = parse_layout("B\"Save\".primary#save").unwrap();
        assert_eq!(canonical_layout(&nodes), "B#save.primary\"Save\"");
    }

    #[test]
    fn round_trips() {
        for text in [
            "V > (H > B.primary\"Save\"#save + I#name[label=\"Display name\"])",
            "D > Tx\"Hi \\\"there\\\"\"",
            "V > (B\"a\" + B\"b\")*2",
            "I#n[label=\"A B\" value=x]",
            "I#n[label=\"\"]",
            "I#n[label=\"\" placeholder=\"\"]",
            "V*2",
            "V[g6] > (Hd\"Analytics\"[level=2] + H[g2] > Tx.lg\"$42k\")",
            "V[spacing=lg] > Tx.sm\"Hi\"[weight=bold muted]",
        ] {
            assert!(round_trip(text), "{text}");
        }
    }

    #[test]
    fn canonicalizes_empty_attr_values_with_quotes() {
        let nodes = parse_layout("I#n[label=\"\"]").unwrap();
        let canonical = canonical_layout(&nodes);
        assert_eq!(canonical, "I#n[label=\"\"]");
        let reparsed = parse_layout(&canonical).unwrap();
        assert_eq!(reparsed[0].attrs[0].value.as_deref(), Some(""));
    }
}
