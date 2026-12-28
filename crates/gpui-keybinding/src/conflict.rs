use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use gpui::Keystroke;

use crate::DocumentedKeybinding;

/// Maximum nesting depth permitted by [`WhenExpr::parse`].
pub const MAX_WHEN_DEPTH: usize = 64;

const MAX_SAT_SEARCH_STEPS: usize = 10_000;

/// A detected keybinding conflict: multiple bindings with the same display key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyConflict {
    /// The display key string that has duplicates.
    pub key: String,
    /// Normalized `when`-clause context shared by the conflicting bindings, or
    /// `None` when the conflict is unscoped or spans multiple distinct contexts.
    pub context: Option<String>,
    /// Descriptions of the conflicting bindings.
    pub descriptions: Vec<String>,
    /// Number of bindings with this key.
    pub count: usize,
}

#[derive(Debug, Eq, Hash, PartialEq)]
enum ConflictIdentity {
    Parsed(Vec<Keystroke>),
    Literal(String),
}

struct ConflictGroup<'a> {
    key: &'a str,
    context: Option<String>,
    descriptions: Vec<&'a str>,
}

fn conflict_identity(key_spec: &str) -> ConflictIdentity {
    match key_spec
        .split_whitespace()
        .map(Keystroke::parse)
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(keystrokes) if !keystrokes.is_empty() => ConflictIdentity::Parsed(keystrokes),
        _ => ConflictIdentity::Literal(key_spec.to_ascii_lowercase()),
    }
}

/// Errors produced when parsing a VSCode-style `when`-clause expression.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WhenParseError {
    /// Input was empty or whitespace-only.
    Empty,
    /// Unexpected token encountered at `position`.
    UnexpectedToken { position: usize, found: String },
    /// Unclosed opening parenthesis at `position`.
    UnclosedParen { position: usize },
    /// Expected an expression operand at `position`.
    ExpectedExpr { position: usize },
    /// Expression nesting exceeded [`MAX_WHEN_DEPTH`].
    DepthExceeded { max: usize },
}

impl fmt::Display for WhenParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("when-clause expression is empty"),
            Self::UnexpectedToken { position, found } => {
                write!(f, "unexpected token '{found}' at byte {position}")
            }
            Self::UnclosedParen { position } => {
                write!(f, "unclosed '(' starting at byte {position}")
            }
            Self::ExpectedExpr { position } => {
                write!(f, "expected expression at byte {position}")
            }
            Self::DepthExceeded { max } => {
                write!(f, "when-clause nesting depth exceeded maximum of {max}")
            }
        }
    }
}

impl std::error::Error for WhenParseError {}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Atom {
    text: String,
    quoted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WhenNode {
    Ident(String),
    Eq(Atom, Atom),
    NotEq(Atom, Atom),
    Not(Box<WhenNode>),
    And(Vec<WhenNode>),
    Or(Vec<WhenNode>),
}

/// Parsed VSCode-style boolean `when`-clause expression.
///
/// Supports identifiers, `!`, `&&`, `||`, parentheses, `==`, and `!=`, with a
/// hard nesting cap of [`MAX_WHEN_DEPTH`] (`64`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhenExpr {
    root: WhenNode,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    LParen,
    RParen,
    Bang,
    And,
    Or,
    Eq,
    NotEq,
    Atom { text: String, quoted: bool },
}

#[derive(Debug, Clone)]
struct Token {
    pos: usize,
    kind: TokenKind,
}

fn tokenize_when(input: &str) -> Result<Vec<Token>, WhenParseError> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        let ch = input[i..].chars().next().unwrap();
        if ch.is_whitespace() {
            i += ch.len_utf8();
            continue;
        }
        let pos = i;
        if bytes[i] == b'(' {
            tokens.push(Token {
                pos,
                kind: TokenKind::LParen,
            });
            i += 1;
        } else if bytes[i] == b')' {
            tokens.push(Token {
                pos,
                kind: TokenKind::RParen,
            });
            i += 1;
        } else if bytes[i..].starts_with(b"!=") {
            tokens.push(Token {
                pos,
                kind: TokenKind::NotEq,
            });
            i += 2;
        } else if bytes[i] == b'!' {
            tokens.push(Token {
                pos,
                kind: TokenKind::Bang,
            });
            i += 1;
        } else if bytes[i..].starts_with(b"==") {
            tokens.push(Token {
                pos,
                kind: TokenKind::Eq,
            });
            i += 2;
        } else if bytes[i..].starts_with(b"&&") {
            tokens.push(Token {
                pos,
                kind: TokenKind::And,
            });
            i += 2;
        } else if bytes[i..].starts_with(b"||") {
            tokens.push(Token {
                pos,
                kind: TokenKind::Or,
            });
            i += 2;
        } else if bytes[i] == b'\'' || bytes[i] == b'"' {
            let quote = bytes[i];
            i += 1;
            let mut text = String::new();
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    let next = input[i + 1..].chars().next().unwrap();
                    text.push(next);
                    i += 1 + next.len_utf8();
                } else if bytes[i] == quote {
                    closed = true;
                    i += 1;
                    break;
                } else {
                    let c = input[i..].chars().next().unwrap();
                    text.push(c);
                    i += c.len_utf8();
                }
            }
            if !closed {
                return Err(WhenParseError::UnexpectedToken {
                    position: pos,
                    found: input[pos..].to_string(),
                });
            }
            tokens.push(Token {
                pos,
                kind: TokenKind::Atom { text, quoted: true },
            });
        } else if is_atom_char(ch) {
            let start = i;
            while i < bytes.len() {
                let c = input[i..].chars().next().unwrap();
                if !is_atom_char(c) {
                    break;
                }
                i += c.len_utf8();
            }
            tokens.push(Token {
                pos,
                kind: TokenKind::Atom {
                    text: input[start..i].to_string(),
                    quoted: false,
                },
            });
        } else {
            return Err(WhenParseError::UnexpectedToken {
                position: pos,
                found: ch.to_string(),
            });
        }
    }

    Ok(tokens)
}

fn is_atom_char(ch: char) -> bool {
    !ch.is_whitespace() && !matches!(ch, '(' | ')' | '!' | '=' | '&' | '|' | '\'' | '"')
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    input_len: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn current_byte_pos(&self) -> usize {
        self.peek().map_or(self.input_len, |tok| tok.pos)
    }

    fn parse_or(&mut self, depth: usize) -> Result<WhenNode, WhenParseError> {
        if depth > MAX_WHEN_DEPTH {
            return Err(WhenParseError::DepthExceeded {
                max: MAX_WHEN_DEPTH,
            });
        }
        let first = self.parse_and(depth)?;
        if !matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Or)) {
            return Ok(first);
        }
        let mut items = vec![first];
        while matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Or)) {
            self.pos += 1;
            items.push(self.parse_and(depth)?);
        }
        Ok(WhenNode::Or(items))
    }

    fn parse_and(&mut self, depth: usize) -> Result<WhenNode, WhenParseError> {
        if depth > MAX_WHEN_DEPTH {
            return Err(WhenParseError::DepthExceeded {
                max: MAX_WHEN_DEPTH,
            });
        }
        let first = self.parse_not(depth)?;
        if !matches!(self.peek().map(|t| &t.kind), Some(TokenKind::And)) {
            return Ok(first);
        }
        let mut items = vec![first];
        while matches!(self.peek().map(|t| &t.kind), Some(TokenKind::And)) {
            self.pos += 1;
            items.push(self.parse_not(depth)?);
        }
        Ok(WhenNode::And(items))
    }

    fn parse_not(&mut self, depth: usize) -> Result<WhenNode, WhenParseError> {
        if depth > MAX_WHEN_DEPTH {
            return Err(WhenParseError::DepthExceeded {
                max: MAX_WHEN_DEPTH,
            });
        }
        if matches!(self.peek().map(|t| &t.kind), Some(TokenKind::Bang)) {
            self.pos += 1;
            let inner = self.parse_not(depth + 1)?;
            return Ok(WhenNode::Not(Box::new(inner)));
        }
        self.parse_primary(depth)
    }

    fn parse_primary(&mut self, depth: usize) -> Result<WhenNode, WhenParseError> {
        if depth > MAX_WHEN_DEPTH {
            return Err(WhenParseError::DepthExceeded {
                max: MAX_WHEN_DEPTH,
            });
        }
        let tok = self.peek().ok_or_else(|| WhenParseError::ExpectedExpr {
            position: self.current_byte_pos(),
        })?;
        match &tok.kind {
            TokenKind::LParen => {
                let open_pos = tok.pos;
                self.pos += 1;
                let inner = self.parse_or(depth + 1)?;
                match self.peek() {
                    Some(Token {
                        kind: TokenKind::RParen,
                        ..
                    }) => {
                        self.pos += 1;
                        Ok(inner)
                    }
                    _ => Err(WhenParseError::UnclosedParen { position: open_pos }),
                }
            }
            TokenKind::Atom { text, quoted } => {
                let lhs = Atom {
                    text: text.clone(),
                    quoted: *quoted,
                };
                self.pos += 1;
                match self.peek().map(|t| &t.kind) {
                    Some(TokenKind::Eq) => {
                        self.pos += 1;
                        let rhs = self.parse_atom()?;
                        Ok(WhenNode::Eq(lhs, rhs))
                    }
                    Some(TokenKind::NotEq) => {
                        self.pos += 1;
                        let rhs = self.parse_atom()?;
                        Ok(WhenNode::NotEq(lhs, rhs))
                    }
                    _ => Ok(WhenNode::Ident(lhs.text)),
                }
            }
            other => Err(WhenParseError::UnexpectedToken {
                position: tok.pos,
                found: token_label(other).to_string(),
            }),
        }
    }

    fn parse_atom(&mut self) -> Result<Atom, WhenParseError> {
        let tok = self.peek().ok_or_else(|| WhenParseError::ExpectedExpr {
            position: self.current_byte_pos(),
        })?;
        match &tok.kind {
            TokenKind::Atom { text, quoted } => {
                self.pos += 1;
                Ok(Atom {
                    text: text.clone(),
                    quoted: *quoted,
                })
            }
            other => Err(WhenParseError::UnexpectedToken {
                position: tok.pos,
                found: token_label(other).to_string(),
            }),
        }
    }
}

fn token_label(kind: &TokenKind) -> &str {
    match kind {
        TokenKind::LParen => "(",
        TokenKind::RParen => ")",
        TokenKind::Bang => "!",
        TokenKind::And => "&&",
        TokenKind::Or => "||",
        TokenKind::Eq => "==",
        TokenKind::NotEq => "!=",
        TokenKind::Atom { text, .. } => text,
    }
}

fn truthy_value(val: &str) -> bool {
    !val.is_empty() && !val.eq_ignore_ascii_case("false") && val != "0"
}

fn eval_node<F>(node: &WhenNode, lookup: &mut F) -> bool
where
    F: FnMut(&str) -> Option<&str>,
{
    match node {
        WhenNode::Ident(name) => {
            if name == "true" {
                true
            } else if name == "false" {
                false
            } else {
                lookup(name).is_some_and(truthy_value)
            }
        }
        WhenNode::Eq(lhs, rhs) => eval_eq(lhs, rhs, lookup),
        WhenNode::NotEq(lhs, rhs) => !eval_eq(lhs, rhs, lookup),
        WhenNode::Not(inner) => !eval_node(inner, lookup),
        WhenNode::And(items) => items.iter().all(|item| eval_node(item, lookup)),
        WhenNode::Or(items) => items.iter().any(|item| eval_node(item, lookup)),
    }
}

fn eval_eq<F>(lhs: &Atom, rhs: &Atom, lookup: &mut F) -> bool
where
    F: FnMut(&str) -> Option<&str>,
{
    let lhs_val: Option<&str> = if lhs.quoted || lhs.text == "true" || lhs.text == "false" {
        Some(lhs.text.as_str())
    } else {
        lookup(&lhs.text)
    };
    let rhs_val: &str = rhs.text.as_str();
    lhs_val == Some(rhs_val)
}

#[derive(Default)]
struct DomainCollector {
    ident_keys: BTreeSet<String>,
    compared_values: BTreeMap<String, BTreeSet<String>>,
}

impl DomainCollector {
    fn visit(&mut self, node: &WhenNode) {
        match node {
            WhenNode::Ident(name) => {
                if name != "true" && name != "false" {
                    self.ident_keys.insert(name.clone());
                }
            }
            WhenNode::Eq(lhs, rhs) | WhenNode::NotEq(lhs, rhs) => {
                if !lhs.quoted && lhs.text != "true" && lhs.text != "false" {
                    self.compared_values
                        .entry(lhs.text.clone())
                        .or_default()
                        .insert(rhs.text.clone());
                }
            }
            WhenNode::Not(inner) => self.visit(inner),
            WhenNode::And(items) | WhenNode::Or(items) => {
                for item in items {
                    self.visit(item);
                }
            }
        }
    }

    fn build_domains(self) -> Vec<(String, Vec<Option<String>>)> {
        let mut all_keys: BTreeSet<String> = self.ident_keys.iter().cloned().collect();
        all_keys.extend(self.compared_values.keys().cloned());

        all_keys
            .into_iter()
            .map(|key| {
                let is_ident = self.ident_keys.contains(&key);
                let values = self.compared_values.get(&key);
                let mut domain = Vec::new();
                if is_ident {
                    domain.push(Some("true".to_string()));
                    domain.push(Some("false".to_string()));
                }
                if let Some(vals) = values {
                    for v in vals {
                        if !domain.iter().any(|existing| existing.as_deref() == Some(v)) {
                            domain.push(Some(v.clone()));
                        }
                    }
                    // Include an unset (`None`) sentinel so `k != 'v'` can hold
                    // without colliding with any explicit literal value.
                    domain.push(None);
                }
                (key, domain)
            })
            .collect()
    }
}

fn eval_partial(node: &WhenNode, env: &HashMap<&str, Option<&str>>) -> Option<bool> {
    match node {
        WhenNode::Ident(name) => {
            if name == "true" {
                Some(true)
            } else if name == "false" {
                Some(false)
            } else {
                env.get(name.as_str())
                    .map(|val| val.is_some_and(truthy_value))
            }
        }
        WhenNode::Eq(lhs, rhs) => eval_partial_eq(lhs, rhs, env),
        WhenNode::NotEq(lhs, rhs) => eval_partial_eq(lhs, rhs, env).map(|b| !b),
        WhenNode::Not(inner) => eval_partial(inner, env).map(|b| !b),
        WhenNode::And(items) => {
            let mut all_true = true;
            for item in items {
                match eval_partial(item, env) {
                    Some(false) => return Some(false),
                    Some(true) => {}
                    None => all_true = false,
                }
            }
            all_true.then_some(true)
        }
        WhenNode::Or(items) => {
            let mut all_false = true;
            for item in items {
                match eval_partial(item, env) {
                    Some(true) => return Some(true),
                    Some(false) => {}
                    None => all_false = false,
                }
            }
            all_false.then_some(false)
        }
    }
}

fn eval_partial_eq(
    lhs: &Atom,
    rhs: &Atom,
    env: &HashMap<&str, Option<&str>>,
) -> Option<bool> {
    let lhs_val: Option<Option<&str>> = if lhs.quoted || lhs.text == "true" || lhs.text == "false" {
        Some(Some(lhs.text.as_str()))
    } else {
        env.get(lhs.text.as_str()).copied()
    };
    lhs_val.map(|val| val == Some(rhs.text.as_str()))
}

fn check_sat<'a>(
    node: &WhenNode,
    domains: &'a [(String, Vec<Option<String>>)],
    idx: usize,
    env: &mut HashMap<&'a str, Option<&'a str>>,
    steps: &mut usize,
) -> bool {
    *steps += 1;
    if *steps > MAX_SAT_SEARCH_STEPS {
        // Conservative on pathological expressions: assume potentially satisfiable.
        return true;
    }
    match eval_partial(node, env) {
        Some(true) => return true,
        Some(false) => return false,
        None => {}
    }
    if idx >= domains.len() {
        return false;
    }
    let (key, vals) = &domains[idx];
    for val in vals {
        env.insert(key.as_str(), val.as_deref());
        if check_sat(node, domains, idx + 1, env, steps) {
            env.remove(key.as_str());
            return true;
        }
    }
    env.remove(key.as_str());
    false
}

impl WhenExpr {
    /// Parse a VSCode-style `when`-clause expression, enforcing [`MAX_WHEN_DEPTH`].
    pub fn parse(input: &str) -> Result<Self, WhenParseError> {
        let tokens = tokenize_when(input)?;
        if tokens.is_empty() {
            return Err(WhenParseError::Empty);
        }
        let mut parser = Parser {
            tokens: &tokens,
            pos: 0,
            input_len: input.len(),
        };
        let root = parser.parse_or(1)?;
        if let Some(extra) = parser.peek() {
            return Err(WhenParseError::UnexpectedToken {
                position: extra.pos,
                found: token_label(&extra.kind).to_string(),
            });
        }
        Ok(Self { root })
    }

    /// Evaluate the expression against a context lookup function.
    pub fn evaluate<F>(&self, mut lookup: F) -> bool
    where
        F: FnMut(&str) -> Option<&str>,
    {
        eval_node(&self.root, &mut lookup)
    }

    /// Return true when there exists a context assignment making this expression true.
    pub fn is_satisfiable(&self) -> bool {
        let mut collector = DomainCollector::default();
        collector.visit(&self.root);
        let domains = collector.build_domains();
        let mut env = HashMap::with_capacity(domains.len());
        let mut steps = 0;
        check_sat(&self.root, &domains, 0, &mut env, &mut steps)
    }

    /// Return true when `self` and `other` can both evaluate to `true` under
    /// the same context assignment.
    pub fn is_overlapping(&self, other: &Self) -> bool {
        let combined = WhenNode::And(vec![self.root.clone(), other.root.clone()]);
        let mut collector = DomainCollector::default();
        collector.visit(&combined);
        let domains = collector.build_domains();
        let mut env = HashMap::with_capacity(domains.len());
        let mut steps = 0;
        check_sat(&combined, &domains, 0, &mut env, &mut steps)
    }
}

/// Detect conflicting keybindings in a set of documented bindings.
///
/// Returns conflicts where the same raw key spec (or display key when no raw
/// spec is present) appears more than once *in the same `when`-clause
/// context*. Bindings scoped to different contexts never conflict with each
/// other; always-active bindings (no context) only conflict with other
/// always-active bindings. For cross-context and unscoped-vs-scoped shadowing,
/// see [`detect_conflicts_with_shadowing`].
pub fn detect_conflicts(bindings: &[DocumentedKeybinding]) -> Vec<KeyConflict> {
    let mut group_indices: HashMap<(ConflictIdentity, Option<String>), usize> = HashMap::new();
    let mut groups: Vec<ConflictGroup<'_>> = Vec::new();

    for binding in bindings {
        let conflict_key = binding.raw_key_spec.as_deref().unwrap_or(&binding.key);
        let context_key = binding.normalized_context().map(str::to_string);
        let map_key = (conflict_identity(conflict_key), context_key.clone());
        if let Some(&idx) = group_indices.get(&map_key) {
            groups[idx].descriptions.push(&binding.description);
        } else {
            let idx = groups.len();
            group_indices.insert(map_key, idx);
            groups.push(ConflictGroup {
                key: conflict_key,
                context: context_key,
                descriptions: vec![&binding.description],
            });
        }
    }

    groups
        .into_iter()
        .filter(|group| group.descriptions.len() > 1)
        .map(|group| KeyConflict {
            count: group.descriptions.len(),
            key: group.key.to_string(),
            context: group.context,
            descriptions: group.descriptions.into_iter().map(str::to_string).collect(),
        })
        .collect()
}

fn contexts_overlap(a: Option<&WhenExpr>, b: Option<&WhenExpr>, raw_a: Option<&str>, raw_b: Option<&str>) -> bool {
    match (raw_a, raw_b) {
        (None, None) => true,
        (None, Some(_)) => b.is_none_or(WhenExpr::is_satisfiable),
        (Some(_), None) => a.is_none_or(WhenExpr::is_satisfiable),
        (Some(sa), Some(sb)) => {
            if sa == sb {
                return true;
            }
            match (a, b) {
                (Some(ea), Some(eb)) => ea.is_overlapping(eb),
                _ => false,
            }
        }
    }
}

/// Detect conflicting and shadowing keybindings across `when`-clause contexts.
///
/// In addition to exact-context duplicates reported by [`detect_conflicts`],
/// this detects:
/// - Unscoped bindings (`context: None`) shadowed by or shadowing scoped bindings
///   whose `when` clause is satisfiable.
/// - Distinct `when`-clause expressions whose conjunction is satisfiable (for
///   example `"editorTextFocus"` vs `"editorTextFocus && !editorReadonly"`),
///   while leaving provably disjoint clauses (such as `"a"` vs `"!a"` or
///   `"lang == 'rust'"` vs `"lang == 'python'"`) unflagged.
pub fn detect_conflicts_with_shadowing(bindings: &[DocumentedKeybinding]) -> Vec<KeyConflict> {
    let mut key_indices: HashMap<ConflictIdentity, usize> = HashMap::new();
    let mut per_key: Vec<Vec<ConflictGroup<'_>>> = Vec::new();

    for binding in bindings {
        let conflict_key = binding.raw_key_spec.as_deref().unwrap_or(&binding.key);
        let context_key = binding.normalized_context().map(str::to_string);
        let id = conflict_identity(conflict_key);

        let key_idx = if let Some(&idx) = key_indices.get(&id) {
            idx
        } else {
            let idx = per_key.len();
            key_indices.insert(id, idx);
            per_key.push(Vec::new());
            idx
        };

        let ctx_groups = &mut per_key[key_idx];
        if let Some(group) = ctx_groups.iter_mut().find(|g| g.context == context_key) {
            group.descriptions.push(&binding.description);
        } else {
            ctx_groups.push(ConflictGroup {
                key: conflict_key,
                context: context_key,
                descriptions: vec![&binding.description],
            });
        }
    }

    let mut conflicts = Vec::new();
    for ctx_groups in per_key {
        if ctx_groups.len() == 1 {
            let group = &ctx_groups[0];
            if group.descriptions.len() > 1 {
                conflicts.push(KeyConflict {
                    key: group.key.to_string(),
                    context: group.context.clone(),
                    descriptions: group.descriptions.iter().map(|s| (*s).to_string()).collect(),
                    count: group.descriptions.len(),
                });
            }
            continue;
        }

        let parsed: Vec<Option<WhenExpr>> = ctx_groups
            .iter()
            .map(|g| g.context.as_deref().and_then(|c| WhenExpr::parse(c).ok()))
            .collect();

        let mut all_overlap = true;
        let mut overlapping_pairs = Vec::new();
        for i in 0..ctx_groups.len() {
            for j in (i + 1)..ctx_groups.len() {
                if contexts_overlap(
                    parsed[i].as_ref(),
                    parsed[j].as_ref(),
                    ctx_groups[i].context.as_deref(),
                    ctx_groups[j].context.as_deref(),
                ) {
                    overlapping_pairs.push((i, j));
                } else {
                    all_overlap = false;
                }
            }
        }

        if all_overlap {
            let mut descriptions = Vec::new();
            for group in &ctx_groups {
                descriptions.extend(group.descriptions.iter().map(|s| (*s).to_string()));
            }
            conflicts.push(KeyConflict {
                key: ctx_groups[0].key.to_string(),
                context: None,
                count: descriptions.len(),
                descriptions,
            });
        } else {
            for group in &ctx_groups {
                if group.descriptions.len() > 1 {
                    conflicts.push(KeyConflict {
                        key: group.key.to_string(),
                        context: group.context.clone(),
                        descriptions: group.descriptions.iter().map(|s| (*s).to_string()).collect(),
                        count: group.descriptions.len(),
                    });
                }
            }
            for (i, j) in overlapping_pairs {
                let mut descriptions: Vec<String> = ctx_groups[i]
                    .descriptions
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect();
                descriptions.extend(ctx_groups[j].descriptions.iter().map(|s| (*s).to_string()));
                conflicts.push(KeyConflict {
                    key: ctx_groups[i].key.to_string(),
                    context: None,
                    count: descriptions.len(),
                    descriptions,
                });
            }
        }
    }

    conflicts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::KeybindingCategory;

    #[test]
    fn test_no_conflicts() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+A", "Select all", KeybindingCategory::Editing),
            DocumentedKeybinding::new("Ctrl+B", "Bold", KeybindingCategory::Formatting),
        ];
        assert!(detect_conflicts(&bindings).is_empty());
    }

    #[test]
    fn test_detects_conflict() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+F", "Find", KeybindingCategory::Search),
            DocumentedKeybinding::new("Ctrl+F", "Forward", KeybindingCategory::Navigation),
        ];
        let conflicts = detect_conflicts(&bindings);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].key, "Ctrl+F");
        assert_eq!(conflicts[0].context, None);
        assert_eq!(conflicts[0].count, 2);
    }

    #[test]
    fn test_detects_conflict_on_raw_key_spec() {
        // Two bindings with different display strings but same raw key spec.
        let bindings = vec![
            DocumentedKeybinding::new("⌘S", "Save", KeybindingCategory::FileOps)
                .with_raw_key_spec("secondary-s"),
            DocumentedKeybinding::new("Ctrl+S", "Save", KeybindingCategory::FileOps)
                .with_raw_key_spec("secondary-s"),
        ];
        let conflicts = detect_conflicts(&bindings);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].key, "secondary-s");
        assert_eq!(conflicts[0].context, None);
        assert_eq!(conflicts[0].count, 2);
    }

    #[test]
    fn test_detects_conflict_for_case_insensitive_raw_key_specs() {
        let bindings = vec![
            DocumentedKeybinding::new("⌘S", "Save", KeybindingCategory::FileOps)
                .with_raw_key_spec("Secondary-s"),
            DocumentedKeybinding::new("Ctrl+S", "Save copy", KeybindingCategory::FileOps)
                .with_raw_key_spec("secondary-s"),
        ];

        assert_eq!(detect_conflicts(&bindings).len(), 1);
    }

    #[test]
    fn test_uppercase_raw_key_is_distinct_from_unshifted_key() {
        let bindings = vec![
            DocumentedKeybinding::new("G", "Go to end", KeybindingCategory::Navigation)
                .with_raw_key_spec("G"),
            DocumentedKeybinding::new("g", "Go to start", KeybindingCategory::Navigation)
                .with_raw_key_spec("g"),
        ];

        assert!(detect_conflicts(&bindings).is_empty());
    }

    #[test]
    fn test_no_conflict_when_raw_key_spec_differs() {
        let bindings = vec![
            DocumentedKeybinding::new("⌘S", "Save", KeybindingCategory::FileOps)
                .with_raw_key_spec("secondary-s"),
            DocumentedKeybinding::new("Ctrl+O", "Open", KeybindingCategory::FileOps)
                .with_raw_key_spec("secondary-o"),
        ];
        assert!(detect_conflicts(&bindings).is_empty());
    }

    #[test]
    fn test_no_conflict_when_contexts_differ() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+S", "Save in editor", KeybindingCategory::FileOps)
                .with_context("editorTextFocus"),
            DocumentedKeybinding::new("Ctrl+S", "Save in terminal", KeybindingCategory::FileOps)
                .with_context("terminalFocus"),
        ];
        assert!(detect_conflicts(&bindings).is_empty());
    }

    #[test]
    fn test_no_conflict_between_scoped_and_unscoped_binding() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+S", "Save", KeybindingCategory::FileOps),
            DocumentedKeybinding::new("Ctrl+S", "Save in editor", KeybindingCategory::FileOps)
                .with_context("editorTextFocus"),
        ];
        assert!(detect_conflicts(&bindings).is_empty());
    }

    #[test]
    fn test_detects_conflict_within_same_context() {
        let bindings = vec![
            DocumentedKeybinding::new("Ctrl+S", "Save", KeybindingCategory::FileOps)
                .with_context("editorTextFocus"),
            DocumentedKeybinding::new("Ctrl+S", "Save all", KeybindingCategory::FileOps)
                .with_context("editorTextFocus"),
        ];
        let conflicts = detect_conflicts(&bindings);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].context.as_deref(), Some("editorTextFocus"));
        assert_eq!(conflicts[0].count, 2);
    }

    #[test]
    fn when_expr_evaluates_boolean_and_comparison_operators() {
        let expr = WhenExpr::parse(
            "(editorTextFocus && !editorReadonly) || (editorLangId == 'rust' && view != \"diff\")",
        )
        .expect("parses");

        let mut map = HashMap::new();
        map.insert("editorTextFocus", "true");
        map.insert("editorReadonly", "false");
        assert!(expr.evaluate(|k| map.get(k).copied()));

        map.insert("editorReadonly", "true");
        assert!(!expr.evaluate(|k| map.get(k).copied()));

        map.insert("editorLangId", "rust");
        map.insert("view", "editor");
        assert!(expr.evaluate(|k| map.get(k).copied()));

        map.insert("view", "diff");
        assert!(!expr.evaluate(|k| map.get(k).copied()));
    }

    #[test]
    fn when_expr_enforces_depth_cap_64() {
        let ok_parens = format!(
            "{}editorTextFocus{}",
            "(".repeat(MAX_WHEN_DEPTH - 1),
            ")".repeat(MAX_WHEN_DEPTH - 1)
        );
        WhenExpr::parse(&ok_parens).unwrap();

        let too_deep_parens = format!(
            "{}editorTextFocus{}",
            "(".repeat(MAX_WHEN_DEPTH),
            ")".repeat(MAX_WHEN_DEPTH)
        );
        assert_eq!(
            WhenExpr::parse(&too_deep_parens),
            Err(WhenParseError::DepthExceeded {
                max: MAX_WHEN_DEPTH
            })
        );

        let ok_not = format!("{}flag", "!".repeat(MAX_WHEN_DEPTH - 1));
        WhenExpr::parse(&ok_not).unwrap();

        let too_deep_not = format!("{}flag", "!".repeat(MAX_WHEN_DEPTH));
        assert_eq!(
            WhenExpr::parse(&too_deep_not),
            Err(WhenParseError::DepthExceeded {
                max: MAX_WHEN_DEPTH
            })
        );
    }

    #[test]
    fn detect_conflicts_with_shadowing_reports_unscoped_and_overlapping_clauses() {
        let unscoped_vs_scoped = vec![
            DocumentedKeybinding::new("Ctrl+S", "Global Save", KeybindingCategory::FileOps),
            DocumentedKeybinding::new("Ctrl+S", "Editor Save", KeybindingCategory::FileOps)
                .with_context("editorTextFocus"),
        ];
        let conflicts = detect_conflicts_with_shadowing(&unscoped_vs_scoped);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].context, None);
        assert_eq!(conflicts[0].count, 2);

        let overlapping_clauses = vec![
            DocumentedKeybinding::new("Ctrl+K", "Base action", KeybindingCategory::Editing)
                .with_context("editorTextFocus"),
            DocumentedKeybinding::new("Ctrl+K", "Writable action", KeybindingCategory::Editing)
                .with_context("editorTextFocus && !editorReadonly"),
        ];
        let conflicts = detect_conflicts_with_shadowing(&overlapping_clauses);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].count, 2);

        let disjoint_clauses = vec![
            DocumentedKeybinding::new("Ctrl+M", "In editor", KeybindingCategory::Editing)
                .with_context("editorTextFocus"),
            DocumentedKeybinding::new("Ctrl+M", "Outside editor", KeybindingCategory::Editing)
                .with_context("!editorTextFocus"),
            DocumentedKeybinding::new("Ctrl+L", "Rust format", KeybindingCategory::Formatting)
                .with_context("editorLangId == 'rust'"),
            DocumentedKeybinding::new("Ctrl+L", "Python format", KeybindingCategory::Formatting)
                .with_context("editorLangId == 'python'"),
        ];
        assert!(detect_conflicts_with_shadowing(&disjoint_clauses).is_empty());
    }
}
