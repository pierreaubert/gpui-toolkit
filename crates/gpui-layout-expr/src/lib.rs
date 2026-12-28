#![forbid(unsafe_code)]

//! Compact layout expression AST, parser, and validation.
//!
//! Expressions describe a component tree in one line (`V > (H >
//! B.primary"Save"#save + I#name)`); the parser builds [`LayoutNode`]
//! trees, validation enforces the node registry, and [`canonical_layout`]
//! re-serializes the normalized form. This crate is pure `std` with no
//! GPUI dependencies, so both the CLI string emitter and the `layout!`
//! proc macro share it without bloating macro builds.
//!
//! Grammar summary (`>` nests right-associatively, `+` separates
//! siblings, suffixes take any order at most once):
//!
//! ```text
//! seq    := chain ("+" chain)*
//! chain  := atom (">" seq)?
//! atom   := node | "(" seq ")" ["*" N]
//! node   := Name suffix*
//! suffix := "#" id | "." modifier | '"' payload '"' | "[" attrs "]" | "*" N
//! ```
//!
//! See `docs/superpowers/2026-10-07-layout-expressions.md` for the
//! full design.

// Rust guideline compliant 2026-02-21

mod canonical;
mod parser;
mod registry;
mod validate;

#[doc(inline)]
pub use canonical::{canonical_layout, layout_node_count};
#[doc(inline)]
pub use parser::{
    MAX_EXPANDED_NODES, MAX_INPUT_BYTES, ParseError, column_for_offset, parse_layout,
};
#[doc(inline)]
pub use registry::{
    CustomComponent, CustomComponents, CustomRegistryError, resolve_layout, validate_layout_with,
};
#[doc(inline)]
pub use validate::{
    ComponentKind, ValidationError, button_variant_ident, component_kind, gap_spacing_ident,
    heading_level_ident, heading_level_of, stack_spacing_ident, stack_spacing_of, text_size_ident,
    text_weight_ident, validate_layout,
};

/// One parsed layout node.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutNode {
    /// Component name as written, such as `V` or `Button`.
    pub name: String,
    /// Explicit `#id`, if any.
    pub id: Option<String>,
    /// Dot modifier, such as `primary`, if any.
    pub modifier: Option<String>,
    /// Double-quoted payload, unescaped, if any.
    pub payload: Option<String>,
    /// Bracket attributes in written order.
    pub attrs: Vec<LayoutAttr>,
    /// Repeat count; always at least 1.
    pub repeat: usize,
    /// Nested children.
    pub children: Vec<LayoutNode>,
    /// Byte offset of the node name for error reporting.
    pub offset: usize,
}

impl Drop for LayoutNode {
    fn drop(&mut self) {
        if self.children.is_empty() {
            return;
        }
        let mut stack = std::mem::take(&mut self.children);
        while let Some(mut node) = stack.pop() {
            if !node.children.is_empty() {
                stack.append(&mut node.children);
            }
        }
    }
}

/// One bracket attribute: a flag or a key/value pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutAttr {
    /// Attribute key.
    pub key: String,
    /// Value; `None` for bare flags.
    pub value: Option<String>,
}

/// Collect explicit IDs so emitters can avoid them when assigning automatic IDs.
#[must_use]
pub fn explicit_layout_ids(nodes: &[LayoutNode]) -> std::collections::HashSet<String> {
    let mut ids = std::collections::HashSet::new();
    let mut stack: Vec<&LayoutNode> = nodes.iter().rev().collect();
    while let Some(node) = stack.pop() {
        if let Some(id) = &node.id {
            ids.insert(id.clone());
        }
        for child in node.children.iter().rev() {
            stack.push(child);
        }
    }
    ids
}

/// Normative grammar reference printed by `layout grammar`.
pub const GRAMMAR: &str = "\
layout expressions — one line describes a component tree

  seq    := chain (\"+\" chain)*
  chain  := atom (\">\" seq)?
  atom   := node | \"(\" seq \")\" [\"*\" N]
  node   := Name suffix*
  suffix := \"#\" id | \".\" modifier | '\"' payload '\"' | \"[\" attrs \"]\" | \"*\" N

`>` attaches the whole following sibling run (A > B + C gives A the
children [B, C]); A > B > C nests as A(B(C)). Suffixes take any order,
each at most once. Groups splice in place; only single nodes take `>`
children. `*N` repeats (N >= 1); explicit `#id` may not repeat.

nodes: V (VStack), H (HStack), B (Button, label payload required),
  I (Input, attrs: label, placeholder, value), Tx (text, payload
  required), Hd (heading, payload required), D (plain div).
  Button modifiers: primary, secondary, destructive, ghost, outline.
  Text size modifier: xs, sm, md, lg, xl, xxl (Tx.lg\"Hi\").
  Text attrs: weight (light, normal, medium, semibold, bold), muted
  flag. Heading attr: level (1-4, default 1). Stack attr: spacing
  (none, xs, sm, md, lg, xl, xxl) or fused Astryx-style gap gN
  (N×4px; g0, g1, g2, g4, g6, g8). Auto ids (`layout-N`) fill in
  where no `#id` is given.

examples:
  V > (Tx\"Hi\" + B.primary\"Save\"#save)
  H > (I#name[label=\"Name\"] + B\"Go\")
  V[g6] > (Hd\"Analytics\"[level=2] + H[g2] > Tx.lg\"$42k\")
";

#[cfg(test)]
mod tests {
    use super::{LayoutNode, explicit_layout_ids};

    #[test]
    fn explicit_layout_ids_walks_deep_trees_iteratively() {
        let mut node = LayoutNode {
            name: "B".to_owned(),
            id: Some("leaf".to_owned()),
            modifier: None,
            payload: Some("Go".to_owned()),
            attrs: Vec::new(),
            repeat: 1,
            children: Vec::new(),
            offset: 0,
        };
        for depth in 0..1_000 {
            node = LayoutNode {
                name: "V".to_owned(),
                id: if depth == 500 {
                    Some("mid".to_owned())
                } else if depth == 999 {
                    Some("root".to_owned())
                } else {
                    None
                },
                modifier: None,
                payload: None,
                attrs: Vec::new(),
                repeat: 1,
                children: vec![node],
                offset: 0,
            };
        }
        let nodes = vec![node];
        let ids = explicit_layout_ids(&nodes);
        assert_eq!(ids.len(), 3);
        assert!(ids.contains("root"));
        assert!(ids.contains("mid"));
        assert!(ids.contains("leaf"));
    }

    #[test]
    fn drop_deep_layout_node_does_not_overflow() {
        let mut node = LayoutNode {
            name: "B".to_owned(),
            id: Some("leaf".to_owned()),
            modifier: None,
            payload: Some("Go".to_owned()),
            attrs: Vec::new(),
            repeat: 1,
            children: Vec::new(),
            offset: 0,
        };
        for _ in 0..10_000 {
            node = LayoutNode {
                name: "V".to_owned(),
                id: None,
                modifier: None,
                payload: None,
                attrs: Vec::new(),
                repeat: 1,
                children: vec![node],
                offset: 0,
            };
        }
        drop(node);
    }
}
