//! Recursive-descent parser for layout expressions.
//!
//! The parser is intentionally dependency-free and total: every input
//! either yields a node forest or a [`ParseError`] with a byte offset
//! and a 1-based column. Nesting depth is capped so adversarial input
//! cannot overflow the stack.

// Rust guideline compliant 2026-02-21

use super::{LayoutAttr, LayoutNode};
use std::fmt::{Display, Formatter};

/// Maximum nesting depth for chains and groups.
///
/// Recursive descent recurses per `>` and per parenthesis level; the
/// cap keeps hostile input (a 200KB run of `A>`) from overflowing the
/// stack. Legitimate layouts never approach it.
pub(crate) const MAX_DEPTH: usize = 256;

/// Maximum total expanded node count allowed across an expression.
///
/// Guards both `parse_layout` and `validate_layout` against combinatorial
/// repeat bombs such as `((((B"x")*100)*100)*100)*100` or `(B"x")*9999999999`.
pub const MAX_EXPANDED_NODES: usize = 4096;

/// Maximum input byte length accepted by [`parse_layout`].
///
/// Rejects oversized expressions at entry before scanning or descending.
pub const MAX_INPUT_BYTES: usize = 256 * 1024;

/// Syntax failure with source position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Byte offset of the offense.
    pub offset: usize,
    /// 1-based column of the offense.
    pub column: usize,
    /// What went wrong.
    pub message: String,
}

impl Display for ParseError {
    /// Renders `column N: message`.
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(f, "column {}: {}", self.column, self.message)
    }
}

impl std::error::Error for ParseError {}

/// Computes the 1-based column for a byte offset.
///
/// # Examples
///
/// ```rust
/// use gpui_layout_expr::column_for_offset;
///
/// assert_eq!(column_for_offset("V > B", 4), 5);
/// ```
pub fn column_for_offset(text: &str, offset: usize) -> usize {
    // Floor to a char boundary: offsets come from byte-oriented
    // parsing and public callers, and may land inside a multibyte
    // character (e.g. in a quoted payload), where slicing would panic.
    let mut end = offset.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].chars().count() + 1
}

/// Parses a full expression into a sibling forest.
///
/// Returns [`ParseError`] on any syntax failure; use
/// [`super::validate_layout`] afterwards for registry checks.
///
/// # Errors
///
/// Returns [`ParseError`] for empty input, input exceeding
/// [`MAX_INPUT_BYTES`], malformed nodes, bad repeats, unterminated
/// groups, or trailing input.
///
/// # Examples
///
/// ```rust
/// use gpui_layout_expr::parse_layout;
///
/// let nodes = parse_layout("V > B\"Hi\"").unwrap();
/// assert_eq!(nodes.len(), 1);
/// assert_eq!(nodes[0].children.len(), 1);
/// ```
pub fn parse_layout(text: &str) -> Result<Vec<LayoutNode>, ParseError> {
    if text.len() > MAX_INPUT_BYTES {
        return Err(ParseError {
            offset: 0,
            column: 1,
            message: format!(
                "input length {} exceeds maximum of {MAX_INPUT_BYTES} bytes",
                text.len()
            ),
        });
    }
    let mut parser = Parser {
        bytes: text.as_bytes(),
        offset: 0,
        depth: 0,
        text,
    };
    parser.skip_ws();
    if parser.at_end() {
        return Err(parser.error("empty expression"));
    }
    let (nodes, _) = parser.parse_seq()?;
    parser.skip_ws();
    if !parser.at_end() {
        return Err(parser.error("unexpected trailing input"));
    }
    Ok(nodes)
}

/// Byte-walking parser state.
struct Parser<'a> {
    bytes: &'a [u8],
    offset: usize,
    depth: usize,
    text: &'a str,
}

/// One parsed atom: spliced nodes, singularity, and expanded node count.
struct Atom {
    nodes: Vec<LayoutNode>,
    single: bool,
    expanded: usize,
}

impl Parser<'_> {
    /// Builds an error at the current offset.
    fn error(&self, message: impl Into<String>) -> ParseError {
        ParseError {
            offset: self.offset,
            column: column_for_offset(self.text, self.offset),
            message: message.into(),
        }
    }

    /// Whether input remains.
    fn at_end(&self) -> bool {
        self.offset >= self.bytes.len()
    }

    /// Peeks the current byte without consuming it.
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.offset).copied()
    }

    /// Consumes the current byte when it matches.
    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    /// Skips ASCII whitespace.
    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.offset += 1;
        }
    }

    /// Guards recursion depth against hostile input.
    fn descend(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("nesting too deep"));
        }
        Ok(())
    }

    /// Parses `chain ("+" chain)*`, tracking checked expanded node count.
    fn parse_seq(&mut self) -> Result<(Vec<LayoutNode>, usize), ParseError> {
        let (mut nodes, mut total) = self.parse_chain()?;
        loop {
            self.skip_ws();
            if !self.eat(b'+') {
                return Ok((nodes, total));
            }
            self.skip_ws();
            if self.at_end() || matches!(self.peek(), Some(b')')) {
                return Err(self.error("expected node after '+'"));
            }
            let (more, more_expanded) = self.parse_chain()?;
            total = total
                .checked_add(more_expanded)
                .filter(|&n| n <= MAX_EXPANDED_NODES)
                .ok_or_else(|| {
                    self.error(format!(
                        "expanded layout exceeds maximum of {MAX_EXPANDED_NODES} nodes"
                    ))
                })?;
            nodes.extend(more);
        }
    }

    /// Parses `atom (">" seq)?`, attaching the whole sibling run.
    ///
    /// The right-hand side is a full sequence, so `A > B + C` gives A
    /// the children [B, C]; right-nesting (`A > B > C` is A(B(C)))
    /// falls out of the recursion.
    fn parse_chain(&mut self) -> Result<(Vec<LayoutNode>, usize), ParseError> {
        let first = self.parse_atom()?;
        self.skip_ws();
        if !self.eat(b'>') {
            return Ok((first.nodes, first.expanded));
        }
        if !first.single {
            return Err(self.error("only single nodes take children with '>'"));
        }
        self.descend()?;
        let mut node = first.nodes.into_iter().next().expect("single atom");
        self.skip_ws();
        let (mut children, children_expanded) = self.parse_seq()?;
        let expanded = 1usize
            .checked_add(children_expanded)
            .and_then(|c| c.checked_mul(node.repeat))
            .filter(|&n| n <= MAX_EXPANDED_NODES)
            .ok_or_else(|| {
                self.error(format!(
                    "expanded layout exceeds maximum of {MAX_EXPANDED_NODES} nodes"
                ))
            })?;
        node.children.append(&mut children);
        self.depth -= 1;
        Ok((vec![node], expanded))
    }

    /// Parses one atom: a node or a parenthesized group.
    fn parse_atom(&mut self) -> Result<Atom, ParseError> {
        self.skip_ws();
        if self.eat(b'(') {
            self.descend()?;
            self.skip_ws();
            if matches!(self.peek(), Some(b')')) {
                return Err(self.error("empty group"));
            }
            let (mut nodes, seq_expanded) = self.parse_seq()?;
            self.skip_ws();
            if !self.eat(b')') {
                return Err(self.error("expected ')'"));
            }
            self.depth -= 1;
            let repeat = self.parse_repeat_suffix()?;
            let expanded = seq_expanded
                .checked_mul(repeat)
                .filter(|&n| n <= MAX_EXPANDED_NODES)
                .ok_or_else(|| {
                    self.error(format!(
                        "expanded layout exceeds maximum of {MAX_EXPANDED_NODES} nodes"
                    ))
                })?;
            if repeat > 1 {
                let base_len = nodes.len();
                nodes.reserve(base_len * (repeat - 1));
                for _ in 1..repeat {
                    nodes.extend_from_within(..base_len);
                }
            }
            let single = nodes.len() == 1;
            return Ok(Atom {
                nodes,
                single,
                expanded,
            });
        }
        let node = self.parse_node()?;
        let expanded = node.repeat;
        Ok(Atom {
            nodes: vec![node],
            single: true,
            expanded,
        })
    }

    /// Parses an optional `*N` suffix, defaulting to 1.
    fn parse_repeat_suffix(&mut self) -> Result<usize, ParseError> {
        self.skip_ws();
        if !self.eat(b'*') {
            return Ok(1);
        }
        self.skip_ws();
        let start = self.offset;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.offset += 1;
        }
        if start == self.offset {
            return Err(self.error("expected repeat count after '*'"));
        }
        let count: usize = self.text[start..self.offset]
            .parse()
            .map_err(|_| self.error("repeat count out of range"))?;
        if count < 1 {
            return Err(self.error("repeat count must be at least 1"));
        }
        if count > MAX_EXPANDED_NODES {
            return Err(self.error(format!(
                "repeat count {count} exceeds maximum of {MAX_EXPANDED_NODES} expanded nodes"
            )));
        }
        Ok(count)
    }

    /// Parses one node with unordered at-most-once suffixes.
    fn parse_node(&mut self) -> Result<LayoutNode, ParseError> {
        self.skip_ws();
        let offset = self.offset;
        let name = self.parse_name()?;
        let mut node = LayoutNode {
            name,
            id: None,
            modifier: None,
            payload: None,
            attrs: Vec::new(),
            repeat: 1,
            children: Vec::new(),
            offset,
        };
        let mut seen_repeat = false;
        loop {
            self.skip_ws();
            match self.peek() {
                Some(b'#') => {
                    if node.id.is_some() {
                        return Err(self.error("duplicate '#id'"));
                    }
                    self.offset += 1;
                    node.id = Some(self.parse_id()?);
                }
                Some(b'.') => {
                    if node.modifier.is_some() {
                        return Err(self.error("duplicate '.modifier'"));
                    }
                    self.offset += 1;
                    node.modifier = Some(self.parse_modifier()?);
                }
                Some(b'"') => {
                    if node.payload.is_some() {
                        return Err(self.error("duplicate payload"));
                    }
                    node.payload = Some(self.parse_quoted()?);
                }
                Some(b'[') => {
                    if !node.attrs.is_empty() {
                        return Err(self.error("duplicate '[attrs]'"));
                    }
                    self.offset += 1;
                    node.attrs = self.parse_attrs()?;
                }
                Some(b'*') => {
                    if seen_repeat {
                        return Err(self.error("duplicate '*N'"));
                    }
                    seen_repeat = true;
                    node.repeat = self.parse_repeat_suffix()?;
                }
                _ => return Ok(node),
            }
        }
    }

    /// Parses a component name.
    fn parse_name(&mut self) -> Result<String, ParseError> {
        match self.peek() {
            Some(b'A'..=b'Z' | b'a'..=b'z') => {}
            _ => return Err(self.error("expected node name")),
        }
        let start = self.offset;
        while matches!(
            self.peek(),
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
        ) {
            self.offset += 1;
        }
        Ok(self.text[start..self.offset].to_owned())
    }

    /// Parses an element id after `#`.
    fn parse_id(&mut self) -> Result<String, ParseError> {
        let start = self.offset;
        while matches!(
            self.peek(),
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-')
        ) {
            self.offset += 1;
        }
        if start == self.offset {
            return Err(self.error("expected id after '#'"));
        }
        Ok(self.text[start..self.offset].to_owned())
    }

    /// Parses a dot modifier.
    fn parse_modifier(&mut self) -> Result<String, ParseError> {
        let start = self.offset;
        while matches!(
            self.peek(),
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
        ) {
            self.offset += 1;
        }
        if start == self.offset {
            return Err(self.error("expected modifier after '.'"));
        }
        Ok(self.text[start..self.offset].to_owned())
    }

    /// Parses a double-quoted string with `\"` and `\\` escapes.
    fn parse_quoted(&mut self) -> Result<String, ParseError> {
        self.offset += 1;
        let start = self.offset;
        // Fast path: scan directly over `self.text` (already valid UTF-8) and
        // slice once when there are no backslash escapes. Both `"` and `\` are
        // ASCII so byte offsets at them are guaranteed UTF-8 char boundaries.
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    let s = self.text[start..self.offset].to_owned();
                    self.offset += 1;
                    return Ok(s);
                }
                b'\\' => break,
                _ => self.offset += 1,
            }
        }
        if self.at_end() {
            return Err(self.error("unterminated string"));
        }

        // Slow path: at least one escape is present; copy unescaped chunks
        // directly from `self.text` into a `String` without intermediate `Vec<u8>`.
        let mut out = String::from(&self.text[start..self.offset]);
        loop {
            match self.peek() {
                None => return Err(self.error("unterminated string")),
                Some(b'"') => {
                    self.offset += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.offset += 1;
                    match self.peek() {
                        Some(b'"') => out.push('"'),
                        Some(b'\\') => out.push('\\'),
                        _ => return Err(self.error("unknown escape; use \\\" or \\\\")),
                    }
                    self.offset += 1;
                }
                Some(_) => {
                    let chunk_start = self.offset;
                    while let Some(byte) = self.peek() {
                        if byte == b'"' || byte == b'\\' {
                            break;
                        }
                        self.offset += 1;
                    }
                    out.push_str(&self.text[chunk_start..self.offset]);
                }
            }
        }
    }

    /// Parses bracket attributes up to `]`.
    fn parse_attrs(&mut self) -> Result<Vec<LayoutAttr>, ParseError> {
        let mut attrs = Vec::new();
        loop {
            self.skip_ws();
            if self.eat(b']') {
                if attrs.is_empty() {
                    return Err(self.error("expected attribute"));
                }
                return Ok(attrs);
            }
            if self.at_end() {
                return Err(self.error("unterminated '['"));
            }
            attrs.push(self.parse_attr()?);
        }
    }

    /// Parses one attribute: a flag or `key=value`.
    fn parse_attr(&mut self) -> Result<LayoutAttr, ParseError> {
        let start = self.offset;
        while matches!(
            self.peek(),
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.')
        ) {
            self.offset += 1;
        }
        if start == self.offset {
            return Err(self.error("expected attribute key"));
        }
        let key = self.text[start..self.offset].to_owned();
        if !self.eat(b'=') {
            return Ok(LayoutAttr { key, value: None });
        }
        self.skip_ws();
        let value = if self.peek() == Some(b'"') {
            self.parse_quoted()?
        } else {
            let start = self.offset;
            while let Some(byte) = self.peek() {
                if byte == b' ' || byte == b'\t' || byte == b']' {
                    break;
                }
                self.offset += 1;
            }
            if start == self.offset {
                return Err(self.error("expected attribute value"));
            }
            self.text[start..self.offset].to_owned()
        };
        Ok(LayoutAttr {
            key,
            value: Some(value),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_DEPTH, column_for_offset, parse_layout};

    #[test]
    fn depth_cap_boundary_for_chains_and_groups() {
        // Exactly MAX_DEPTH edges parse; one more is a clean error.
        let ok_chain = format!("{}V", "V>".repeat(MAX_DEPTH));
        parse_layout(&ok_chain).expect("nesting at the cap must parse");
        let deep_chain = format!("{}V", "V>".repeat(MAX_DEPTH + 1));
        let error = parse_layout(&deep_chain).unwrap_err();
        assert!(error.message.contains("nesting too deep"), "{error}");

        let ok_group = format!("{}V{}", "(".repeat(MAX_DEPTH), ")".repeat(MAX_DEPTH));
        parse_layout(&ok_group).expect("nesting at the cap must parse");
        let deep_group = format!(
            "{}V{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        let error = parse_layout(&deep_group).unwrap_err();
        assert!(error.message.contains("nesting too deep"), "{error}");
    }

    #[test]
    fn column_for_offset_floors_to_char_boundary() {
        // 'é' is two bytes; offsets 1 and 3 land mid-character and
        // must floor instead of panicking on the slice.
        assert_eq!(column_for_offset("éé", 0), 1);
        assert_eq!(column_for_offset("éé", 1), 1);
        assert_eq!(column_for_offset("éé", 2), 2);
        assert_eq!(column_for_offset("éé", 3), 2);
        assert_eq!(column_for_offset("éé", 99), 3);
    }

    #[test]
    fn parses_nesting_and_siblings() {
        let nodes = parse_layout("V > (H > B\"Go\" + I#name)").unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "V");
        assert_eq!(nodes[0].children.len(), 1);
        assert_eq!(nodes[0].children[0].children.len(), 2);
    }

    #[test]
    fn siblings_attach_to_parent() {
        let nodes = parse_layout("V > Tx\"Hi\" + B\"Ok\"").unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].children.len(), 2);
    }

    #[test]
    fn nests_right_associatively() {
        let nodes = parse_layout("V > H > B\"Go\"").unwrap();
        assert_eq!(nodes[0].children[0].name, "H");
        assert_eq!(nodes[0].children[0].children[0].name, "B");
    }

    #[test]
    fn expands_group_repeats() {
        let nodes = parse_layout("(B\"a\" + B\"b\")*2").unwrap();
        assert_eq!(nodes.len(), 4);
        assert_eq!(nodes[0].payload.as_deref(), Some("a"));
        assert_eq!(nodes[1].payload.as_deref(), Some("b"));
        assert_eq!(nodes[2].payload.as_deref(), Some("a"));
        assert_eq!(nodes[3].payload.as_deref(), Some("b"));
    }

    #[test]
    fn parses_quoted_strings_with_utf8_and_escapes() {
        let nodes = parse_layout("Tx\"héllo \\\"wörld\\\" \\\\ é\"").unwrap();
        assert_eq!(nodes[0].payload.as_deref(), Some("héllo \"wörld\" \\ é"));

        let empty = parse_layout("Tx\"\"").unwrap();
        assert_eq!(empty[0].payload.as_deref(), Some(""));

        let plain = parse_layout("Tx\"café\"").unwrap();
        assert_eq!(plain[0].payload.as_deref(), Some("café"));

        let err = parse_layout("Tx\"unterminated").unwrap_err();
        assert!(err.message.contains("unterminated"));

        let err = parse_layout("Tx\"bad\\x\"").unwrap_err();
        assert!(err.message.contains("unknown escape"));
    }

    #[test]
    fn rejects_group_children() {
        let error = parse_layout("(V + H) > B\"x\"").unwrap_err();
        assert!(error.message.contains("only single nodes"));
    }

    #[test]
    fn reports_columns() {
        let error = parse_layout("V > *").unwrap_err();
        assert_eq!(error.column, 5);
    }

    #[test]
    fn rejects_adversarial_nested_and_huge_repeats_without_oom() {
        use super::MAX_EXPANDED_NODES;

        // Exact cap succeeds.
        let ok = parse_layout(&format!("(B\"x\")*{MAX_EXPANDED_NODES}")).unwrap();
        assert_eq!(ok.len(), MAX_EXPANDED_NODES);

        // Adversarial inputs fail fast with a clean ParseError.
        for hostile in [
            "((((B\"x\")*100)*100)*100)*100",
            "(B\"x\")*9999999999",
            "B\"x\"*9999999999",
            "B\"x\"*4097",
            "(B\"x\"*64)*65",
            "V*100 > V*100 > B\"x\"*100",
            "(B\"x\")*2048 + (B\"y\")*2049",
        ] {
            let err = parse_layout(hostile).unwrap_err();
            assert!(
                err.message.contains("exceeds maximum") || err.message.contains("out of range"),
                "unexpected error for {hostile}: {err}"
            );
        }
    }

    #[test]
    fn enforces_max_input_bytes_at_entry() {
        use super::MAX_INPUT_BYTES;

        let mut at_limit = " ".repeat(MAX_INPUT_BYTES - 1);
        at_limit.push('V');
        assert_eq!(at_limit.len(), MAX_INPUT_BYTES);
        let nodes = parse_layout(&at_limit).expect("input at MAX_INPUT_BYTES must parse");
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].name, "V");

        let mut over_limit = " ".repeat(MAX_INPUT_BYTES);
        over_limit.push('V');
        assert_eq!(over_limit.len(), MAX_INPUT_BYTES + 1);
        let err = parse_layout(&over_limit).unwrap_err();
        assert_eq!(err.offset, 0);
        assert_eq!(err.column, 1);
        assert!(err.message.contains("exceeds maximum"), "{err}");
    }

    #[test]
    fn rejects_duplicate_repeat_suffix_including_repeat_one() {
        let ok = parse_layout("B\"x\"*1").unwrap();
        assert_eq!(ok[0].repeat, 1);

        for invalid in ["B\"x\"*1*2", "B\"x\"*1*1", "B\"x\"*2*1"] {
            let err = parse_layout(invalid).unwrap_err();
            assert!(
                err.message.contains("duplicate '*N'"),
                "unexpected error for {invalid}: {err}"
            );
        }
    }
}
